use crate::translation::{prompt, replay};
use crate::{Result, validate};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::SeqCst},
    mpsc,
};
use std::time::Instant;

/// Bump when the Phonon model or its generation settings change so cached
/// audio from an older model can never be replayed.
pub(crate) const TTS_REV: u32 = 1;

#[derive(Default)]
pub(crate) struct Translations {
    profile: crate::Profile,
    pub worker: Option<crate::gpu::Worker>,
    cache: VecDeque<(String, bool, String)>,
}

impl crate::Engine {
    pub fn switch_profile(
        &mut self,
        profile: crate::Profile,
        settings: crate::gpu::Settings,
    ) -> Result<()> {
        if profile == crate::Profile::Accurate {
            settings.validate()?;
        }
        // Drop waits for process exit. Never overlap two translation models.
        self.mt = Translations {
            profile,
            ..Default::default()
        };
        crate::gpu::reset();
        if profile == crate::Profile::Accurate {
            self.configure_gpu(settings)?;
        }
        self.translate("Добрый вечер.", false).map(|_| ())
    }

    pub fn configure_gpu(&mut self, settings: crate::gpu::Settings) -> Result<()> {
        settings.validate()?;
        if self.mt.profile == crate::Profile::Fast || self.mt.worker.is_some() {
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
        mut emit: impl FnMut(&str) -> Result<()>,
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
        let fast = self.profile == crate::Profile::Fast;
        let request = match (fast, slang) {
            (true, true) => crate::slang::for_opus(ru),
            (true, false) => ru.to_owned(),
            _ => prompt(ru, slang),
        };
        loop {
            if self.worker.is_none() {
                self.worker = Some(if fast {
                    if !root.join("models/opus-ru-en/model.bin").is_file() {
                        return Err("Нет OPUS-MT. Запустите setup.cmd".into());
                    }
                    crate::gpu::Worker::local(root, "opus")?
                } else {
                    crate::gpu::Worker::start(root, Default::default())?
                });
            }
            let worker = self.worker.as_mut().unwrap();
            let gpu = worker.gpu;
            match worker.translate(&request, &cancel, &mut emit) {
                Ok(en) => {
                    if cancel.load(SeqCst) {
                        return Err("Отменено".into());
                    }
                    if gpu {
                        replay(&en, emit)?;
                    }
                    self.cache.push_front((ru.into(), slang, en.clone()));
                    self.cache.truncate(64);
                    return Ok(en);
                }
                Err(reason) => {
                    // A cancelled or failed response must not enter the next turn.
                    self.worker = None;
                    if gpu {
                        crate::gpu::fallback(reason.clone());
                    }
                    if !gpu || cancel.load(SeqCst) {
                        return Err(reason);
                    }
                    // GPU never emitted a partial sentence. Retry once on CPU.
                }
            }
        }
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
    selected: Option<i32>,
    pub speaker: Option<crate::phonon::Speaker>,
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
        crate::phonon::name(voice)?;
        let speed = sink.speed;
        validate(text, 900)?;
        if !(0.75..=1.35).contains(&speed) || !text.chars().any(|c| c.is_ascii_alphanumeric()) {
            return Err("Проверьте английский текст и скорость".into());
        }
        if sink.cancel.load(SeqCst) {
            return Err("Отменено".into());
        }
        if self.selected.is_some_and(|id| id != voice) {
            // VCTK uses the same graph with a different speaker ID. Phonon
            // owns the selected embedding, so discard that instance as well.
            if voice < crate::phonon::PIPER_FIRST
                || !matches!(self.speaker, Some(crate::phonon::Speaker::Piper(_)))
            {
                self.speaker = None;
            }
            self.cache.clear();
            self.samples = 0;
        }
        self.selected = Some(voice);
        if let Some(hit) = self
            .cache
            .iter()
            .find(|e| e.model == TTS_REV && e.voice == voice && e.speed == speed && e.text == text)
        {
            sink.output.send(hit.audio.clone()).map_err(|_| "Стоп")?;
            return Ok(true);
        }
        if self.speaker.is_none() {
            let threads = self.threads.unwrap_or_else(|| crate::threads("TTS", 4, 4));
            self.speaker = Some(crate::phonon::Speaker::load(root, threads, voice)?);
        }
        let audio = match self.speaker.as_mut().unwrap().stream(text, sink) {
            Ok(audio) => audio,
            Err(e) => {
                // A cancelled Piper response may still be in the pipe.
                if voice >= crate::phonon::PIPER_FIRST {
                    self.speaker = None;
                }
                return Err(e);
            }
        };
        self.remember(Recording {
            text: text.into(),
            voice,
            speed,
            model: TTS_REV,
            audio,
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
            voice: 100,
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
        let (result, played) = play(100, 1., true, false);
        assert!(played && result.unwrap().cached);
        assert!(!play(101, 1., true, false).1);
        assert!(!play(100, 1.1, true, false).1);
        assert!(!play(100, 1., false, false).1);
        assert!(!play(100, 1., true, true).1);
    }

    #[test]
    fn small_budget_stays_on_cpu_without_loading_models() {
        let mut engine = crate::Engine::new(Default::default());
        engine
            .configure_gpu(crate::gpu::Settings {
                mode: crate::gpu::Mode::Hybrid,
                budget: 256,
            })
            .unwrap();
        assert!(engine.mt.worker.is_none());
        assert_eq!(crate::gpu::label(), "CPU");
        assert!(!crate::gpu::status().reason.is_empty());
    }

    #[test]
    fn missing_fast_model_clears_previous_cache_and_never_uses_hy() {
        let mut engine = crate::Engine::new("nonexistent-model-folder".into());
        engine
            .mt
            .cache
            .push_front(("Добрый вечер.".into(), false, "Stale".into()));
        let err = engine
            .switch_profile(crate::Profile::Fast, Default::default())
            .unwrap_err();
        assert!(err.contains("OPUS-MT"));
        assert!(engine.mt.cache.is_empty() && engine.mt.worker.is_none());
        assert!(engine.configure_gpu(Default::default()).is_err());
    }

    #[test]
    fn changing_voice_evicts_previous_audio_even_if_loading_fails() {
        let mut e = crate::Engine::new("nonexistent-model-folder".into());
        e.voice.selected = Some(100);
        e.voice.remember(Recording {
            text: "Test".into(),
            voice: 100,
            speed: 1.,
            model: TTS_REV,
            audio: Chunk {
                rate: 24000,
                samples: Arc::from([0.3]),
            },
        });
        assert!(
            e.synthesize("Test", crate::phonon::PIPER_FIRST, 1.)
                .is_err()
        );
        assert_eq!(e.voice.samples, 0);
        assert!(e.voice.cache.is_empty() && e.voice.speaker.is_none());
    }

    #[test]
    fn bounded_cache_evicts_oldest() {
        let mut voice = Voice::default();
        for i in 0..65 {
            voice.remember(Recording {
                text: i.to_string(),
                voice: 100,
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
