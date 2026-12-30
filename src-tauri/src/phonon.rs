//! Streaming English TTS. Keep the existing Phonon preset IDs.
use crate::{Chunk, Result, pipeline::Sink};
use ptts::{
    checkpoint::{Checkpoint, ResolveOptions},
    preprocess::Lang,
    synth::{DeviceKind, Quant, SpeechOptions, Synth},
};
use std::{path::Path, sync::atomic::Ordering};

pub const FIRST: i32 = 100;
pub use crate::voices::{NAMES, PHONON_COUNT, PIPER_FIRST};
pub fn available(root: &Path) -> Vec<bool> {
    let base = installed(root);
    let piper = root
        .join("models/piper-vctk/en_GB-vctk-medium.onnx")
        .is_file();
    NAMES
        .iter()
        .enumerate()
        .map(|(i, n)| match i {
            0..7 => base,
            7..PHONON_COUNT => {
                base && root
                    .join(format!("models/phonon-extra/{n}.safetensors"))
                    .is_file()
            }
            _ => piper,
        })
        .collect()
}
const DIRECTORY: &str = "models/phonon-31m-en";

pub fn installed(root: &Path) -> bool {
    let dir = root.join(DIRECTORY);
    [
        "model.q8.gguf",
        "config.json",
        "tokenizer.json",
        "default-voice.safetensors",
    ]
    .iter()
    .all(|file| dir.join(file).is_file())
        && NAMES[1..7]
            .iter()
            .all(|name| dir.join(format!("voices/{name}.safetensors")).is_file())
}

pub(crate) fn name(id: i32) -> Result<&'static str> {
    let i = id.checked_sub(FIRST).ok_or("Нет выбранного голоса")?;
    NAMES
        .get(i as usize)
        .copied()
        .ok_or_else(|| "Нет выбранного голоса".into())
}

pub(crate) enum Speaker {
    Phonon(Phonon),
    Piper(crate::gpu::Worker),
}
impl Speaker {
    pub fn load(root: &Path, threads: i32, voice: i32) -> Result<Self> {
        if voice >= PIPER_FIRST {
            if !root
                .join("models/piper-vctk/en_GB-vctk-medium.onnx")
                .is_file()
            {
                return Err("Запустите setup.cmd -MoreVoices".into());
            }
            return crate::gpu::Worker::local_threads(root, "piper", threads).map(Self::Piper);
        }
        Phonon::load(root, threads, voice).map(Self::Phonon)
    }
    pub fn stream(&mut self, text: &str, sink: &Sink) -> Result<Chunk> {
        match self {
            Self::Phonon(model) => model.stream(text, sink),
            Self::Piper(model) => model.speak(text, sink),
        }
    }
}

pub(crate) struct Phonon {
    model: Synth,
    speed: Option<f32>,
}

fn error(e: ptts::Error) -> String {
    format!("Phonon · {e}")
}

impl Phonon {
    pub fn load(root: &Path, _threads: i32, id: i32) -> Result<Self> {
        if !installed(root) {
            return Err("Для Phonon запустите setup.cmd -VoicesOnly".into());
        }
        // xn initializes its thread pool once. On Unix set RAYON_NUM_THREADS
        // before startup, since xn's setter mutates the process environment.
        #[cfg(windows)]
        xn::utils::set_num_threads(_threads as usize);
        let cp = Checkpoint::resolve(
            root.join(DIRECTORY),
            ResolveOptions {
                quant: Quant::Q80,
                weights: Some("model.q8.gguf"),
            },
        )
        .map_err(error)?;
        let mut model = cp
            .builder(Lang::En)
            .device(DeviceKind::Cpu)
            .build()
            .map_err(error)?;
        if id == FIRST {
            model
                .add_voice_file(
                    "default",
                    &root.join(DIRECTORY).join("default-voice.safetensors"),
                )
                .map_err(error)?;
        } else {
            let selected = name(id)?;
            let dir = if id < FIRST + 7 {
                "models/phonon-31m-en/voices"
            } else {
                "models/phonon-extra"
            };
            model
                .add_voice_file(
                    selected,
                    &root.join(dir).join(format!("{selected}.safetensors")),
                )
                .map_err(error)?;
        }
        Ok(Self { model, speed: None })
    }

    pub fn stream(&mut self, text: &str, sink: &Sink) -> Result<Chunk> {
        let options = SpeechOptions::default().voice(name(sink.voice)?);
        if self.speed != Some(sink.speed) {
            // Phonon conditions duration, so this is a target, not resampling.
            let delta = (sink.speed.recip() - 1.).clamp(-0.3, 0.3);
            self.model
                .set_conditions([("duration_delta".into(), delta.to_string())].into())
                .map_err(error)?;
            self.speed = Some(sink.speed);
        }
        let stream = self.model.stream_with(text, &options).map_err(error)?;
        let rate = stream.sample_rate();
        let mut full = Vec::new();
        for part in stream {
            if sink.cancel.load(Ordering::Acquire) {
                return Err("Отменено".into());
            }
            let samples = part.map_err(error)?;
            if samples.is_empty() {
                continue;
            }
            if !crate::pcm::valid(&samples, full.len(), rate, false) {
                return Err("Ошибка потока Phonon".into());
            }
            full.extend_from_slice(&samples);
            sink.output
                .send(Chunk {
                    rate,
                    samples: samples.into(),
                })
                .map_err(|_| "Стоп")?;
        }
        if full.is_empty() || sink.cancel.load(Ordering::Acquire) {
            return Err("Синтез прерван".into());
        }
        Ok(Chunk {
            rate,
            samples: full.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_ids_and_no_implicit_downloads() {
        assert_eq!(name(100).unwrap(), "default");
        assert_eq!(name(106).unwrap(), "Hugh");
        for bad in [i32::MIN, 0, 10, 99, 252, i32::MAX] {
            assert!(name(bad).is_err());
        }
        let mut e = crate::Engine::new("nonexistent-model-folder".into());
        assert!(
            e.synthesize("Hello", 100, 1.)
                .unwrap_err()
                .contains("setup.cmd")
        );
        assert!(e.voice.speaker.is_none());
    }
}
