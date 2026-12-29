// Feed one mono WAV path per line. Timings are microseconds, excluding file I/O.
use cybervoice::{Engine, Result};
use std::{
    io::{self, BufRead},
    sync::{Arc, mpsc},
    time::Instant,
};
fn main() -> Result<()> {
    let mut engine = Engine::new(std::env::current_dir().map_err(|e| e.to_string())?);
    let chain = std::env::args().any(|a| a == "--chain");
    let slang = !std::env::args().any(|a| a == "--plain");
    if chain {
        engine.warmup_with_slang(slang)?;
    } else {
        engine.warm_recognition(slang)?;
    }
    for line in io::stdin().lock().lines() {
        let path = line.map_err(|e| e.to_string())?;
        let wav = sherpa_onnx::Wave::read(&path).ok_or("WAV")?;
        let start = Instant::now();
        let ru = engine.recognize_with_slang(wav.sample_rate(), wav.samples(), slang);
        let asr = start.elapsed().as_micros();
        let ru = match ru {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{path}: {e}");
                println!("{path}\t{asr}\t");
                continue;
            }
        };
        if !chain {
            println!("{path}\t{asr}\t{ru}");
            continue;
        }
        let en = engine.translate(&ru, slang)?;
        let preview = start.elapsed().as_micros();
        let (tx, rx) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for part in rx.iter() {
                let part: cybervoice::Chunk = part;
                if part.samples.iter().any(|s| s.abs() > 0.003) {
                    let first = start.elapsed().as_micros();
                    for _ in rx.iter() {}
                    return Some(first);
                }
            }
            None
        });
        engine.render(&en, None, 100, 1.0, tx, Arc::default())?;
        let first = reader.join().unwrap().ok_or("Silent")?;
        println!("{path}\t{asr}\t{ru}\t{preview}\t{en}\t{first}");
    }
    Ok(())
}
