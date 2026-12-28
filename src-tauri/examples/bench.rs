// Hardware benchmark: replays a fixed corpus through the local models and
// prints one TSV line per repetition. Never opens an audio device, so the
// numbers are pure model latency. Run from the repository root so the models
// folder is found.
//
//   cargo run --release --locked --example bench -- 5
use cybervoice::{Engine, Result};
use std::sync::{Arc, mpsc};
use std::time::Instant;

#[derive(serde::Deserialize)]
struct Phrase {
    ru: String,
    #[serde(default)]
    terms: Vec<String>,
}

fn main() -> Result<()> {
    let reps: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(5)
        .clamp(1, 50);
    let corpus: Vec<Phrase> =
        serde_json::from_str(include_str!("../../tests/corpus.json")).map_err(|e| e.to_string())?;

    let mut engine = Engine::new(std::env::current_dir().map_err(|e| e.to_string())?);
    let load = Instant::now();
    engine.warmup()?;
    eprintln!("warmup_ms\t{}", load.elapsed().as_millis());
    eprintln!("backend\t{}", cybervoice::gpu::label());
    eprintln!("case\trep\tmt_ms\ttts_ms\tfirst_ms\tcached");

    for rep in 0..reps {
        for (i, phrase) in corpus.iter().enumerate() {
            let t0 = Instant::now();
            let en = engine.translate(&phrase.ru, true)?;
            let mt_ms = t0.elapsed().as_millis() as u64;
            let t1 = Instant::now();
            let (tx, rx) = mpsc::channel();
            let reader = std::thread::spawn(move || {
                let mut first = None;
                for chunk in rx {
                    let chunk: cybervoice::Chunk = chunk;
                    if chunk.samples.iter().any(|s| s.abs() > 0.003) {
                        first.get_or_insert_with(|| t1.elapsed().as_millis() as u64);
                    }
                }
                first.unwrap_or(0)
            });
            let metrics = engine.render(&en, None, 0, 1., tx, Arc::default())?;
            let first = reader.join().map_err(|_| "reader".to_owned())?;
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}",
                i, rep, mt_ms, metrics.tts_ms, first, metrics.cached
            );
        }
    }
    Ok(())
}
