mod translation;
use sherpa_onnx::{
    GenerationConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTts, OfflineTtsConfig,
};
use std::path::{Path, PathBuf};
use translation::Translator;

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
            "Отсутствует {}. Запустите setup.ps1.",
            path.display()
        ));
    }
    Ok(Some(path.to_string_lossy().into()))
}

pub struct Engine {
    root: PathBuf,
    translator: Option<Translator>,
    recognizer: Option<OfflineRecognizer>,
    speaker: Option<OfflineTts>,
}
impl Engine {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            translator: None,
            recognizer: None,
            speaker: None,
        }
    }
    pub fn translate(&mut self, ru: &str, cyberpunk: bool) -> Result<String> {
        validate(ru, 400)?;
        if self.translator.is_none() {
            self.translator = Some(Translator::start(&self.root)?);
        }
        let result = self
            .translator
            .as_ref()
            .unwrap()
            .translate(ru.trim(), cyberpunk);
        if result.is_err() {
            self.translator = None;
        }
        result
    }
    pub fn recognize(&mut self, rate: i32, pcm: &[f32]) -> Result<String> {
        if !(8000..=192000).contains(&rate)
            || pcm.len() < rate as usize / 5
            || pcm.len() > rate as usize * 31
            || pcm.iter().all(|v| v.abs() < 0.001)
        {
            return Err("Не слышно речи. Проверьте микрофон и повторите.".into());
        }
        if self.recognizer.is_none() {
            let dir = self.root.join("models").join(ASR);
            let mut cfg = OfflineRecognizerConfig::default();
            let m = &mut cfg.model_config;
            m.num_threads = 3;
            m.provider = Some("cpu".into());
            m.model_type = Some("nemo_transducer".into());
            m.tokens = required(&dir, "tokens.txt")?;
            required(&dir, "encoder.int8.weights")?;
            m.transducer.encoder = required(&dir, "encoder.int8.onnx")?;
            m.transducer.decoder = required(&dir, "decoder.int8.onnx")?;
            m.transducer.joiner = required(&dir, "joiner.int8.onnx")?;
            self.recognizer = OfflineRecognizer::create(&cfg);
        }
        let asr = self
            .recognizer
            .as_ref()
            .ok_or("Не удалось открыть Parakeet")?;
        let stream = asr.create_stream();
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
        Ok(text.trim().to_owned())
    }
    pub fn synthesize(&mut self, text: &str, voice: i32, speed: f32) -> Result<(u32, Vec<f32>)> {
        validate(text, 900)?;
        if !(0.75..=1.35).contains(&speed) || !text.chars().any(|c| c.is_ascii_alphanumeric()) {
            return Err("Проверьте английский текст и скорость".into());
        }
        if self.speaker.is_none() {
            let dir = self.root.join("models").join(TTS);
            let mut cfg = OfflineTtsConfig {
                max_num_sentences: 1,
                silence_scale: 0.2,
                ..Default::default()
            };
            cfg.model.num_threads = 3;
            cfg.model.provider = Some("cpu".into());
            let k = &mut cfg.model.kokoro;
            k.model = required(&dir, "model.int8.onnx")?;
            k.tokens = required(&dir, "tokens.txt")?;
            k.voices = required(&dir, "voices.bin")?;
            k.data_dir = required(&dir, "espeak-ng-data")?;
            self.speaker = OfflineTts::create(&cfg);
        }
        let tts = self.speaker.as_ref().ok_or("Не удалось открыть Kokoro")?;
        if !(0..tts.num_speakers()).contains(&voice) {
            return Err("Нет выбранного голоса".into());
        }
        let options = GenerationConfig {
            sid: voice,
            speed,
            ..Default::default()
        };
        let result = tts
            .generate_with_config(text, &options, None::<fn(&[f32], f32) -> bool>)
            .ok_or("Ошибка синтеза")?;
        if result.samples().is_empty() || result.sample_rate() < 8000 {
            return Err("Нет звука".into());
        }
        Ok((result.sample_rate() as u32, result.samples().to_vec()))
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
        assert!(engine.synthesize("ab\0cd", 0, 1.0).is_err());
        assert!(engine.synthesize("Привет", 0, 1.0).is_err());
        assert!(
            engine.translator.is_none() && engine.speaker.is_none() && engine.recognizer.is_none()
        );
    }
}
