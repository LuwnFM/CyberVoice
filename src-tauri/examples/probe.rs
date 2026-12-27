// Local smoke test. Use only a WAV you are comfortable printing to the console.
use cybervoice::{Engine, Result};
use std::time::Instant;

fn main() -> Result<()> {
    let mut engine = Engine::new(std::env::current_dir().map_err(|e| e.to_string())?);
    let mut phrases = vec![
        "Привет, чумба! Где тут ближайший рипер?".to_string(),
        "Не стреляй! Я туристка, у меня всего 250 эдди.".to_string(),
    ];
    if let Some(path) = std::env::args().nth(1) {
        let wav = sherpa_onnx::Wave::read(&path).ok_or("WAV")?;
        let now = Instant::now();
        phrases.push(engine.recognize(wav.sample_rate(), wav.samples())?);
        println!("ASR {:?}", now.elapsed());
    }
    for text in phrases {
        let start = Instant::now();
        let en = engine.translate(&text, true)?;
        let mt = start.elapsed();
        let (rate, samples) = engine.synthesize(&en, 0, 1.)?;
        let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(peak > 0.001 && samples.iter().all(|s| s.is_finite()));
        println!(
            "{text} → {en} | MT {mt:?} TTS {:?} WAV {:.2}s",
            start.elapsed() - mt,
            samples.len() as f32 / rate as f32
        );
    }
    Ok(())
}
