pub mod gpu;
mod pcm;
pub mod phonon;
mod pipeline;
mod prepared;
mod voices;
pub use prepared::Prepared;
mod slang;
mod translation;
pub use pipeline::{Chunk, Metrics};
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool, mpsc};

pub use cv_mt::{Result, validate};
const ASR: &str = "gigaam-v4";
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Fast,
    #[default]
    Accurate,
}

use cv_mt::threads;
pub struct Engine {
    root: PathBuf,
    mt: pipeline::Translations,
    recognizer: Option<gpu::Worker>,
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
        if !(1..=4).contains(&n) || self.voice.speaker.is_some() {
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
        self.synthesize("Ready.", phonon::FIRST, 1.0)?;
        self.warm_recognition(slang)
    }

    pub fn warm_recognition(&mut self, slang: bool) -> Result<()> {
        if self.root.join("models").join(ASR).is_dir() {
            self.load_asr()?;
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
        if !pcm::valid(pcm, 0, rate as u32, true) {
            return Err("Не слышно речи. Проверьте микрофон и повторите.".into());
        }
        let result = self.load_asr()?.recognize(rate, pcm);
        if result.is_err() {
            self.recognizer = None;
        }
        let text = result?;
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

    fn load_asr(&mut self) -> Result<&mut gpu::Worker> {
        if self.recognizer.is_none() {
            if !self.root.join("models").join(ASR).is_dir() {
                return Err("Для диктовки запустите setup.cmd без -TextOnly".into());
            }
            self.recognizer = Some(gpu::Worker::local(&self.root, "giga")?);
        }
        Ok(self.recognizer.as_mut().unwrap())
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
        assert!(engine.synthesize("ab\0cd", phonon::FIRST, 1.0).is_err());
        assert!(engine.synthesize("Привет", phonon::FIRST, 1.0).is_err());
        assert!(
            engine.mt.worker.is_none()
                && engine.voice.speaker.is_none()
                && engine.recognizer.is_none()
        );
    }
}
