mod unpack;
pub use unpack::unpack_model;
pub mod gpu;
pub mod phonon;
mod pipeline;
mod prepared;
pub use prepared::Prepared;
mod slang;
mod translation;
pub use pipeline::{Chunk, Metrics};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTts, OfflineTtsConfig};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::AtomicBool, mpsc};

pub type Result<T> = std::result::Result<T, String>;
pub fn validate(s: &str, limit: usize) -> Result<()> {
    if s.trim().is_empty() || s.contains('\0') || s.chars().count() > limit {
        return Err(format!("Введите реплику длиной от 1 до {limit} символов"));
    }
    Ok(())
}
const ASR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const TTS: &str = "kokoro-int8-en-v0_19";
fn required(dir: &Path, file: &str) -> Result<Option<String>> {
    let path = dir.join(file);
    if !path.exists() {
        return Err(format!(
            "Отсутствует {}. Запустите setup.cmd.",
            path.display()
        ));
    }
    Ok(Some(path.to_string_lossy().into()))
}

fn threads(stage: &str, fallback: i32, max: i32) -> i32 {
    std::env::var(format!("CYBERVOICE_{stage}_THREADS"))
        .ok()
        .and_then(|s| s.parse().ok())
        .filter(|n| (1..=max).contains(n))
        .unwrap_or(fallback)
}

pub struct Engine {
    root: PathBuf,
    mt: pipeline::Translations,
    recognizer: Option<(bool, OfflineRecognizer)>,
    voice: pipeline::Voice,
}

impl Engine {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            mt: Default::default(),
            recognizer: None,
            voice: Default::default(),
        }
    }

    pub fn set_speech_threads(&mut self, n: i32) -> Result<()> {
        if !(1..=4).contains(&n) || self.voice.model.is_some() || self.voice.phonon.is_some() {
            return Err("Выберите от 1 до 4 потоков и перезапустите приложение".into());
        }
        self.voice.threads = Some(n);
        Ok(())
    }

    pub fn warmup(&mut self) -> Result<()> {
        self.warmup_with_slang(true)
    }

    pub fn warmup_with_slang(&mut self, slang: bool) -> Result<()> {
        self.translate("Добрый вечер.", false)?;
        self.synthesize("Ready.", 0, 1.0)?;
        self.warm_recognition(slang)
    }

    pub fn warm_recognition(&mut self, slang: bool) -> Result<()> {
        if self.root.join("models").join(ASR).is_dir() {
            self.load_asr(slang)?;
            // Exercise the decoder without opening a device or keeping audio.
            let _ = self.recognize_with_slang(16000, &[0.002; 8000], slang);
        }
        Ok(())
    }

    pub fn translate(&mut self, ru: &str, cyberpunk: bool) -> Result<String> {
        self.translate_cancellable(ru, cyberpunk, Arc::default())
    }
    pub fn translate_cancellable(
        &mut self,
        ru: &str,
        cyberpunk: bool,
        cancel: Arc<AtomicBool>,
    ) -> Result<String> {
        self.mt.run(&self.root, ru, cyberpunk, cancel, |_| Ok(()))
    }

    // Prime the exact audio cache without assembling a second PCM buffer.
    pub fn prepare(&mut self, text: &str, voice: i32, speed: f32) -> Result<()> {
        let (output, _rx) = mpsc::channel();
        self.voice.say(
            &self.root,
            text,
            &pipeline::Sink {
                voice,
                speed,
                output,
                cancel: Arc::default(),
            },
        )?;
        Ok(())
    }

    pub fn render(
        &mut self,
        text: &str,
        translate: Option<bool>,
        voice: i32,
        speed: f32,
        output: mpsc::Sender<Chunk>,
        cancel: Arc<AtomicBool>,
    ) -> Result<Metrics> {
        let sink = pipeline::Sink {
            voice,
            speed,
            output,
            cancel,
        };
        pipeline::render(
            &self.root,
            &mut self.mt,
            &mut self.voice,
            text,
            translate,
            sink,
        )
    }

    pub fn recognize(&mut self, rate: i32, pcm: &[f32]) -> Result<String> {
        self.recognize_with_slang(rate, pcm, true)
    }

    pub fn recognize_with_slang(&mut self, rate: i32, pcm: &[f32], slang: bool) -> Result<String> {
        if !(8000..=192000).contains(&rate)
            || pcm.len() < rate as usize / 5
            || pcm.len() > rate as usize * 31
            || pcm.iter().all(|v| v.abs() < 0.001)
        {
            return Err("Не слышно речи. Проверьте микрофон и повторите.".into());
        }
        let (boost, asr) = self.load_asr(slang)?;
        let stream = if *boost {
            asr.create_stream_with_hotwords(slang::hotwords())
        } else {
            asr.create_stream()
        };
        stream.accept_waveform(rate, pcm);
        asr.decode(&stream);
        let text = stream
            .get_result()
            .ok_or("Нет результата распознавания")?
            .text;
        if !text.chars().any(|c| matches!(c, 'А'..='я' | 'ё' | 'Ё')) {
            return Err("Не удалось распознать русскую речь".into());
        }
        validate(&text, 400)?;
        let text = text.trim();
        if slang {
            let corrected = slang::correct(text);
            if corrected.chars().count() <= 400 {
                return Ok(corrected);
            }
        }
        Ok(text.to_owned())
    }

    fn load_asr(&mut self, slang: bool) -> Result<&(bool, OfflineRecognizer)> {
        let dir = self.root.join("models").join(ASR);
        let boost = slang && dir.join("bpe.vocab").is_file();
        if self
            .recognizer
            .as_ref()
            .is_none_or(|(mode, _)| *mode != boost)
        {
            // Drop the previous model before switching decoders to bound memory.
            self.recognizer = None;
            let mut cfg = OfflineRecognizerConfig::default();
            let m = &mut cfg.model_config;
            m.num_threads = threads("ASR", 3, 4);
            m.provider = Some("cpu".into());
            m.model_type = Some("nemo_transducer".into());
            m.tokens = required(&dir, "tokens.txt")?;
            required(&dir, "encoder.int8.weights")?;
            m.transducer.encoder = required(&dir, "encoder.int8.onnx")?;
            m.transducer.decoder = required(&dir, "decoder.int8.onnx")?;
            m.transducer.joiner = required(&dir, "joiner.int8.onnx")?;
            if boost {
                m.modeling_unit = Some("bpe".into());
                m.bpe_vocab = required(&dir, "bpe.vocab")?;
                cfg.decoding_method = Some("modified_beam_search".into());
                cfg.max_active_paths = 3;
                cfg.hotwords_score = 1.6;
            }
            self.recognizer = OfflineRecognizer::create(&cfg).map(|asr| (boost, asr));
        }
        self.recognizer
            .as_ref()
            .ok_or("Не удалось открыть Parakeet".into())
    }

    pub fn synthesize(&mut self, text: &str, voice: i32, speed: f32) -> Result<(u32, Vec<f32>)> {
        let (output, rx) = mpsc::channel();
        let sink = pipeline::Sink {
            voice,
            speed,
            output,
            cancel: Arc::default(),
        };
        self.voice.say(&self.root, text, &sink)?;
        drop(sink);
        let mut rate = 0;
        let mut samples = Vec::new();
        for chunk in rx {
            rate = chunk.rate;
            samples.extend_from_slice(&chunk.samples);
        }
        Ok((rate, samples))
    }
}

impl pipeline::Voice {
    fn load(&mut self, root: &Path, voice: i32) -> Result<&OfflineTts> {
        if self.model.is_none() {
            let dir = root.join("models").join(TTS);
            let mut cfg = OfflineTtsConfig {
                max_num_sentences: 1,
                silence_scale: 0.2,
                ..Default::default()
            };
            cfg.model.num_threads = self.threads.unwrap_or_else(|| threads("TTS", 4, 4));
            cfg.model.provider = Some("cpu".into());
            let k = &mut cfg.model.kokoro;
            k.model = required(&dir, "model.int8.onnx")?;
            k.tokens = required(&dir, "tokens.txt")?;
            k.voices = required(&dir, "voices.bin")?;
            k.data_dir = required(&dir, "espeak-ng-data")?;
            self.model = OfflineTts::create(&cfg);
        }
        let tts = self.model.as_ref().ok_or("Не удалось открыть Kokoro")?;
        if !(0..tts.num_speakers()).contains(&voice) {
            return Err("Нет выбранного голоса".into());
        }
        Ok(tts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stops_invalid_inputs_before_loading_models() {
        let mut engine = Engine::new(PathBuf::new());
        assert!(engine.recognize(16000, &[0.; 16000]).is_err());
        assert!(engine.translate(&"я".repeat(401), true).is_err());
        assert_eq!(
            engine
                .translate_cancellable("Привет", true, Arc::new(AtomicBool::new(true)))
                .unwrap_err(),
            "Отменено"
        );
        assert!(engine.synthesize("ab\0cd", 0, 1.0).is_err());
        assert!(engine.synthesize("Привет", 0, 1.0).is_err());
        assert!(
            engine.mt.translator.is_none()
                && engine.voice.model.is_none()
                && engine.recognizer.is_none()
        );
    }
}
