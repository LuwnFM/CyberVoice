use crate::translation::{Translator, replay};
use crate::{Result, validate};
use sherpa_onnx::{GenerationConfig, OfflineTts};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::SeqCst},
    mpsc,
};
use std::time::Instant;

/// Bump when the Kokoro model or its generation settings change so cached
/// audio from an older model can never be replayed.
pub(crate) const TTS_REV: u32 = 1;

#[derive(Default)]
pub(crate) struct Translations {
    pub translator: Option<Translator>,
    pub worker: Option<crate::gpu::Worker>,
    cache: VecDeque<(String, bool, String)>,
}

impl crate::Engine {
    // Configure only a fresh engine. Switching the backend requires a restart.
    pub fn configure_gpu(&mut self, settings: crate::gpu::Settings) -> Result<()> {
        settings.validate()?;
        if self.mt.translator.is_some() || self.mt.worker.is_some() {
            return Err("Перезапустите CyberVoice".into());
        }
        if settings.mode != crate::gpu::Mode::Cpu {
            match crate::gpu::Worker::start(&self.root, settings) {
                Ok(worker) => self.mt.worker = Some(worker),
                Err(reason) => crate::gpu::fallback(reason),
            }
        }
        Ok(())
    }
    pub fn clear_phrase_cache(&mut self) {
        self.mt.cache.clear();
        self.voice.cache.clear();
        self.voice.samples = 0;
    }
}

impl Translations {
    pub fn run(
        &mut self,
        root: &Path,
        ru: &str,
        slang: bool,
        cancel: Arc<AtomicBool>,
        emit: impl FnMut(&str) -> Result<()>,
    ) -> Result<String> {
        validate(ru, 400)?;
        if cancel.load(SeqCst) {
            return Err("Отменено".into());
        }
        let ru = ru.trim();
        if let Some((_, _, en)) = self.cache.iter().find(|(t, s, _)| t == ru && *s == slang) {
            replay(en, emit)?;
            return Ok(en.clone());
        }
        // The helper never sends audio. We can safely retry the same text on
        // CPU once, provided we have not forwarded any of its output yet.
        if let Some(worker) = self.worker.as_mut() {
            let result = worker.translate(ru, slang, &cancel);
            if cancel.load(SeqCst) {
                return Err("Отменено".into());
            }
            match result {
                Ok(en) => {
                    replay(&en, emit)?;
                    self.cache.push_front((ru.into(), slang, en.clone()));
                    self.cache.truncate(64);
                    return Ok(en);
                }
                Err(reason) => {
                    self.worker = None;
                    crate::gpu::fallback(reason);
                }
            }
        }
        if self.translator.is_none() {
            self.translator = Some(Translator::start(root)?);
        }
        let translator = self.translator.as_ref().unwrap();
        let result = translator.translate(ru, slang, cancel, emit);
        if let Ok(en) = &result {
            self.cache.push_front((ru.into(), slang, en.clone()));
            self.cache.truncate(64);
        } else if matches!(&result,Err(e) if e==crate::translation::OFFLINE) {
            self.translator = None;
        }
        result
    }
}

#[derive(Clone)]
pub struct Chunk {
    pub rate: u32,
    pub samples: Arc<[f32]>,
}

pub(crate) struct Sink {
    pub voice: i32,
    pub speed: f32,
    pub output: mpsc::Sender<Chunk>,
    pub cancel: Arc<AtomicBool>,
}

struct Recording {
    text: String,
    voice: i32,
    speed: f32,
    model: u32,
    audio: Chunk,
}

#[derive(Default)]
pub(crate) struct Voice {
    pub threads: Option<i32>,
    pub model: Option<OfflineTts>,
    pub phonon: Option<crate::phonon::Speaker>,
    cache: VecDeque<Recording>,
    samples: usize,
}

impl Voice {
    // At most 16 MiB of sample data, only for this process.
    fn remember(&mut self, entry: Recording) {
        const LIMIT: usize = 4 * 1024 * 1024;
        let n = entry.audio.samples.len();
        if n > LIMIT {
            return;
        }
        while self.samples + n > LIMIT || self.cache.len() >= 64 {
            self.samples -= self.cache.pop_back().unwrap().audio.samples.len();
        }
        self.samples += n;
        self.cache.push_front(entry);
    }

    pub fn say(&mut self, root: &Path, text: &str, sink: &Sink) -> Result<bool> {
        let voice = sink.voice;
        let speed = sink.speed;
        validate(text, 900)?;
        if !(0.75..=1.35).contains(&speed) || !text.chars().any(|c| c.is_ascii_alphanumeric()) {
            return Err("Проверьте английский текст и скорость".into());
        }
        if sink.cancel.load(SeqCst) {
            return Err("Отменено".into());
        }
        if let Some(hit) = self
            .cache
            .iter()
            .find(|e| e.model == TTS_REV && e.voice == voice && e.speed == speed && e.text == text)
        {
            sink.output.send(hit.audio.clone()).map_err(|_| "Стоп")?;
            return Ok(true);
        }
        if voice >= crate::phonon::FIRST {
            if self.phonon.is_none() {
                let threads = self.threads.unwrap_or_else(|| crate::threads("TTS", 4, 4));
                self.phonon = Some(crate::phonon::Speaker::load(root, threads)?);
            }
            let audio = self.phonon.as_mut().unwrap().stream(text, sink)?;
            self.remember(Recording {
                text: text.into(),
                voice,
                speed,
                model: TTS_REV,
                audio,
            });
            return Ok(false);
        }
        let tts = self.load(root, voice)?;
        let rate = tts.sample_rate() as u32;
        let output = sink.output.clone();
        let cancel = sink.cancel.clone();
        let options = GenerationConfig {
            sid: voice,
            speed,
            ..Default::default()
        };
        let send = move |data: &[f32], _: f32| {
            if cancel.load(SeqCst) {
                return false;
            }
            data.is_empty()
                || output
                    .send(Chunk {
                        rate,
                        samples: Arc::from(data),
                    })
                    .is_ok()
        };
        let audio = tts
            .generate_with_config(text, &options, Some(send))
            .ok_or("Ошибка синтеза")?;
        if sink.cancel.load(SeqCst) {
            return Err("Отменено".into());
        }
        if audio.samples().is_empty() || rate < 8000 {
            return Err("Нет звука".into());
        }
        self.remember(Recording {
            text: text.into(),
            voice,
            speed,
            model: TTS_REV,
            audio: Chunk {
                rate,
                samples: Arc::from(audio.samples()),
            },
        });
        Ok(false)
    }
}

#[derive(serde::Serialize)]
pub struct Metrics {
    pub en: String,
    pub mt_ms: u64,
    pub tts_ms: u64,
    pub cached: bool,
    /// Time spent waiting for the speech engine lock.
    pub queue_ms: u64,
    /// Time from the start of the turn until the output stream was playing.
    pub open_ms: u64,
    /// Time from the start of the turn until the first audible sample.
    pub first_ms: u64,
    /// Same as `first_ms`, kept as an explicit end-to-end figure.
    pub total_ms: u64,
}

pub(crate) fn render(
    root: &Path,
    mt: &mut Translations,
    speaker: &mut Voice,
    text: &str,
    translate: Option<bool>,
    sink: Sink,
) -> Result<Metrics> {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::scope(|scope| {
        let cancel = sink.cancel.clone();
        let producer = scope.spawn(move || {
            let start = Instant::now();
            let send = |part: &str| -> Result<()> {
                if cancel.load(SeqCst) {
                    return Err("Отменено".into());
                }
                tx.send(part.into()).map_err(|_| "Стоп".into())
            };
            let Some(slang) = translate else {
                send(text)?;
                return Ok((text.to_owned(), 0));
            };
            let en = mt.run(root, text, slang, cancel.clone(), send)?;
            Ok::<_, String>((en, start.elapsed().as_millis() as u64))
        });
        let mut cached = true;
        let mut tts_ms = 0;
        for part in rx {
            let start = Instant::now();
            cached &= speaker.say(root, &part, &sink)?;
            tts_ms += start.elapsed().as_millis() as u64;
        }
        let (en, mt_ms) = producer.join().map_err(|_| "Ошибка перевода")??;
        Ok(Metrics {
            en,
            mt_ms,
            tts_ms,
            cached,
            queue_ms: 0,
            open_ms: 0,
            first_ms: 0,
            total_ms: 0,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_uses_only_exact_settings_and_honors_stop() {
        let mut engine = crate::Engine::new(Default::default());
        engine
            .mt
            .cache
            .push_front(("Стой!".into(), true, "Stop!".into()));
        engine.voice.remember(Recording {
            text: "Stop!".into(),
            voice: 0,
            speed: 1.,
            model: TTS_REV,
            audio: Chunk {
                rate: 24000,
                samples: Arc::from([0.1]),
            },
        });
        let mut play = |voice, speed, slang, stop| {
            let (output, rx) = mpsc::channel();
            let cancel = Arc::new(AtomicBool::new(stop));
            let result = engine.render("Стой!", Some(slang), voice, speed, output, cancel);
            (result, rx.try_recv().is_ok())
        };
        let (result, played) = play(0, 1., true, false);
        assert!(played && result.unwrap().cached);
        assert!(!play(1, 1., true, false).1);
        assert!(!play(0, 1.1, true, false).1);
        assert!(!play(0, 1., false, false).1);
        assert!(!play(0, 1., true, true).1);
    }

    #[test]
    fn small_budget_stays_on_cpu_without_loading_models() {
        let mut engine = crate::Engine::new(Default::default());
        engine
            .configure_gpu(crate::gpu::Settings {
                mode: crate::gpu::Mode::Gpu,
                budget: 256,
            })
            .unwrap();
        assert!(engine.mt.worker.is_none());
        assert_eq!(crate::gpu::label(), "CPU");
        assert!(!crate::gpu::status().reason.is_empty());
    }

    #[test]
    fn bounded_cache_evicts_oldest() {
        let mut voice = Voice::default();
        for i in 0..65 {
            voice.remember(Recording {
                text: i.to_string(),
                voice: 0,
                speed: 1.,
                model: TTS_REV,
                audio: Chunk {
                    rate: 24000,
                    samples: Arc::from([0.1]),
                },
            });
        }
        assert_eq!(voice.samples, 64);
        assert_eq!(voice.cache.back().unwrap().text, "1");
    }
}
