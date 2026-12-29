// Measure preview and audio readiness separately. Never open an audio device.
use cybervoice::{Engine, Result};
use std::sync::{Arc, mpsc};
use std::time::Instant;

fn main() -> Result<()> {
    let mut engine = Engine::new(std::env::current_dir().map_err(|e| e.to_string())?);
    let load = Instant::now();
    engine.warmup()?;
    println!("Warm-up {:?}", load.elapsed());
    let mut phrases = vec![
        "Не стреляй!".to_string(),
        "Привет, чумба! Где тут ближайший рипер?".to_string(),
        "Я туристка, у меня всего 250 эдди.".to_string(),
        "Не стреляй!".to_string(),
    ];
    if let Some(path) = std::env::args().nth(1) {
        let wav = sherpa_onnx::Wave::read(&path).ok_or("WAV")?;
        let now = Instant::now();
        phrases.push(engine.recognize(wav.sample_rate(), wav.samples())?);
        println!("ASR {:?}", now.elapsed());
    }
    for (i, text) in phrases.iter().enumerate() {
        let start = Instant::now();
        let en = engine.translate(text, true)?;
        let preview = start.elapsed().as_millis();
        let (output, rx) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut first = None;
            let mut parts = 0;
            for chunk in rx {
                let chunk: cybervoice::Chunk = chunk;
                if chunk.samples.iter().any(|s| s.abs() > 0.003) {
                    first.get_or_insert_with(|| start.elapsed().as_millis());
                }
                assert!(chunk.samples.iter().all(|s| s.is_finite()));
                parts += 1;
            }
            (first, parts)
        });
        let result = engine.render(&en, None, 100, 1., output, Arc::default())?;
        let (first, parts) = reader.join().unwrap();
        let first = first.ok_or("Silent output")?;
        println!(
            "Case {i}: first PCM {first} ms, preview {preview} ms, TTS {} ms, chunks {parts}, cached {}",
            result.tts_ms, result.cached
        );
        let confirm = Instant::now();
        let (tx, rx) = mpsc::channel();
        let replay = engine.render(&en, None, 100, 1., tx, Arc::default())?;
        assert!(replay.cached && rx.try_recv().is_ok());
        println!(
            "After preparation: replay {:?} (before WASAPI and game PTT)",
            confirm.elapsed()
        );
        if i == 3 && !result.cached {
            return Err("Cache miss on repeated phrase".into());
        }
    }
    Ok(())
}
