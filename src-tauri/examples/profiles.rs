// Local end-to-end smoke test. No sound device or voice-chat key.
mod common;
use cybervoice::{Engine, Profile, Result, phonon};
use std::{
    sync::{Arc, mpsc},
    time::Instant,
};

fn main() -> Result<()> {
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut engine = Engine::new(root.clone());
    engine.switch_profile(Profile::Fast, Default::default())?;
    engine.warm_recognition(false)?;
    if let Some(path) = std::env::args().nth(1) {
        let (rate, pcm) = common::wav(&path)?;
        println!("{}", engine.recognize(rate, &pcm)?);
    }
    let text = engine.translate("Не стреляй!", false)?;
    println!("{text}");
    for id in [100, 102, 107, 140, 143, 251, 101] {
        let start = Instant::now();
        engine.prepare("Ready.", id, 1.)?;
        let cold = start.elapsed();
        let start = Instant::now();
        let (tx, rx) = mpsc::channel::<cybervoice::Chunk>();
        let reader = std::thread::spawn(move || {
            let mut first = None;
            let mut count = 0;
            let mut rate = 0;
            for chunk in rx {
                rate = chunk.rate;
                count += chunk.samples.len();
                if chunk.samples.iter().any(|x| x.abs() > 0.003) {
                    first.get_or_insert(start.elapsed());
                }
            }
            (rate, count, first)
        });
        engine.render(
            "Hey, choom. I've got a job for you.",
            None,
            id,
            1.,
            tx,
            Arc::default(),
        )?;
        let (rate, count, first) = reader.join().unwrap();
        assert_eq!(
            rate,
            if id >= phonon::PIPER_FIRST {
                22050
            } else {
                24000
            }
        );
        let first = first.ok_or("Silent voice")?;
        println!(
            "{id} cold {cold:?}, first {first:?}, warm {:?}, samples {}",
            start.elapsed(),
            count
        );
    }
    if root.join("models/translation.gguf").exists() {
        engine.switch_profile(Profile::Accurate, Default::default())?;
        println!("{}", engine.translate("Не стреляй!", false)?);
    }
    engine.switch_profile(Profile::Fast, Default::default())?;
    assert_eq!(engine.translate("Не стреляй!", false)?, text);
    Ok(())
}
