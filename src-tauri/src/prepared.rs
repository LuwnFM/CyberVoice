//! An unpublished stream of PCM. Only a matching confirmation may take it.
//! No playback device or PTT is opened from the preparation thread.
use crate::{Chunk, Engine, Metrics, Result, validate};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Instant;

pub struct Prepared {
    text: String,
    voice: i32,
    speed: f32,
    pub audio: mpsc::Receiver<Chunk>,
    pub completion: Completion,
}

pub struct Completion {
    cancel: Arc<AtomicBool>,
    done: mpsc::Receiver<Result<Metrics>>,
}

impl Prepared {
    pub fn start(engine: Arc<Mutex<Engine>>, text: &str, voice: i32, speed: f32) -> Result<Self> {
        let text = text.trim();
        validate(text, 900)?;
        let (output, audio) = mpsc::channel();
        let (tx, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let line = text.to_owned();
        let queued = Instant::now();
        std::thread::Builder::new()
            .name("speech-line".into())
            .spawn(move || {
                let render = || -> Result<Metrics> {
                    let mut guard = engine.lock().map_err(|_| "Перезапустите приложение")?;
                    if flag.load(Ordering::Acquire) {
                        return Err("Отменено".into());
                    }
                    let queue_ms = queued.elapsed().as_millis() as u64;
                    let mut result = guard.render(&line, None, voice, speed, output, flag)?;
                    result.queue_ms = queue_ms;
                    Ok(result)
                };
                let _ = tx.send(render());
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            text: text.into(),
            voice,
            speed,
            audio,
            completion: Completion { cancel, done },
        })
    }

    pub fn matches(&self, text: &str, voice: i32, speed: f32) -> bool {
        self.text == text.trim() && self.voice == voice && self.speed == speed
    }
}
impl Completion {
    pub fn result(&self) -> Result<Metrics> {
        self.done.recv().map_err(|_| "Сбой синтеза")?
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmed_audio_can_be_consumed_before_synthesis_finishes() {
        let (tx, audio) = mpsc::channel();
        let (_pending, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let line = Prepared {
            text: "Hey!".into(),
            voice: 2,
            speed: 1.05,
            audio,
            completion: Completion {
                cancel: cancel.clone(),
                done,
            },
        };
        tx.send(Chunk {
            rate: 24000,
            samples: Arc::from([0.3]),
        })
        .unwrap();
        assert!(line.matches(" Hey! ", 2, 1.05));
        assert!(!line.matches("Hey?", 2, 1.05));
        assert!(!line.matches("Hey!", 1, 1.05));
        assert!(!line.matches("Hey!", 2, 1.0));
        assert!(line.completion.done.try_recv().is_err());
        assert_eq!(line.audio.try_recv().unwrap().samples[0], 0.3);
        drop(line);
        assert!(cancel.load(Ordering::Acquire));
    }
}
