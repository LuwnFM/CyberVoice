// The same preparation/confirmation path as the desktop, without opening WASAPI.
use cybervoice::{Engine, Prepared, Result, gpu};
use serde::Deserialize;
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Deserialize)]
struct Phrase {
    ru: String,
    terms: Vec<String>,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let corpus: Vec<Phrase> =
        serde_json::from_str(include_str!("../../tests/corpus.json")).map_err(|e| e.to_string())?;
    if args.iter().any(|a| a == "--check") {
        assert_eq!(corpus.len(), 20);
        println!("CyberVoice {} OK", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "--voices") {
        let root = std::env::current_dir().map_err(|e| e.to_string())?;
        let installed = cybervoice::phonon::available(&root);
        if !installed[0] {
            return Err("Missing Phonon".into());
        }
        let mut engine = Engine::new(root);
        for (i, name) in cybervoice::phonon::NAMES.iter().enumerate() {
            if !installed[i] {
                continue;
            }
            let voice = cybervoice::phonon::FIRST + i as i32;
            for speed in [1.0, 0.75, 1.35] {
                let (rate, pcm) =
                    engine.synthesize("Hey, choom. I've got a job for you.", voice, speed)?;
                if rate
                    != (if voice >= cybervoice::phonon::PIPER_FIRST {
                        22050
                    } else {
                        24000
                    })
                    || !pcm.iter().any(|x| x.abs() > 0.003)
                {
                    return Err(format!("Invalid PCM for {name}"));
                }
                println!("{name} x{speed} OK");
            }
        }
        return Ok(());
    }
    let reps = args
        .first()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 50);
    let mode = match args.get(1).map(String::as_str) {
        Some("gaming") => gpu::Mode::Gaming,
        Some("gpu" | "hybrid") => gpu::Mode::Hybrid,
        Some("auto") => gpu::Mode::Auto,
        Some("cpu" | "fast") | None => gpu::Mode::Cpu,
        _ => return Err("Use fast, cpu, auto, hybrid or gaming".into()),
    };
    let budget = args
        .get(2)
        .map(|s| s.parse::<u64>())
        .transpose()
        .map_err(|_| "Invalid budget")?
        .unwrap_or(768);
    if args.get(3).is_some_and(|s| s != "phonon") {
        return Err("Use phonon".into());
    }
    let voice = cybervoice::phonon::FIRST;
    let tts = "phonon";
    let settings = gpu::Settings { mode, budget }.validate()?;
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut engine = Engine::new(root.clone());
    let load = Instant::now();
    let profile = if args.get(1).is_some_and(|s| s == "fast") {
        cybervoice::Profile::Fast
    } else {
        cybervoice::Profile::Accurate
    };
    engine.switch_profile(profile, settings)?;
    engine.prepare("Ready.", voice, 1.)?;
    let warmup = load.elapsed().as_millis();
    eprintln!("warmup_ms\t{warmup}");
    eprintln!("backend\t{}", gpu::label());
    let engine = Arc::new(Mutex::new(engine));
    let mut rows = Vec::new();
    let mut times = Vec::new();
    for rep in 0..reps {
        for (i, p) in corpus.iter().enumerate() {
            let mut session = engine.lock().map_err(|_| "engine")?;
            session.clear_phrase_cache();
            let start = Instant::now();
            let en = session.translate(&p.ru, true)?;
            let mt = start.elapsed().as_millis();
            drop(session);
            let start = Instant::now();
            let line = Prepared::start(engine.clone(), &en, voice, 1.)?;
            let mut first = None;
            let mut chunks = 0;
            for chunk in &line.audio {
                chunks += 1;
                if chunk.samples.iter().any(|s| s.abs() > 0.003) {
                    first.get_or_insert(start.elapsed().as_millis());
                }
            }
            let m = line.completion.result()?;
            let first = first.ok_or("Silent output")?;
            if m.cached {
                return Err("Unexpected cache hit".into());
            }
            println!("{i}\t{rep}\t{mt}\t{}\t{first}\tfalse", m.tts_ms);
            times.push(first);
            rows.push(json!({"case":i,"rep":rep,"ru":p.ru,"terms":p.terms,"en":en,"mt_ms":mt,"first_pcm_ms":first,"tts_ms":m.tts_ms,"chunks":chunks,"backend":gpu::label(),"gpu":gpu::status()}));
        }
    }
    times.sort_unstable();
    let median = (times[(times.len() - 1) / 2] + times[times.len() / 2]) as f64 / 2.0;
    let p95 = times[(times.len() * 95).div_ceil(100) - 1];
    let result = json!({"profile":profile,"tts":tts,"version":env!("CARGO_PKG_VERSION"),"warmup_ms":warmup,"requested":settings,"first_pcm_median_ms":median,"first_pcm_p95_ms":p95,"results":rows});
    let mut md = format!(
        "# CyberVoice {} · {tts}\n\nДо первого PCM после перевода, без WASAPI и PTT. Прогрев {warmup} мс. Медиана {median} мс, P95 {p95} мс. Кэш фраз очищен перед каждой попыткой.\n\n|Реплика|Режим|Перевод, мс|Первый PCM, мс|Весь синтез, мс|\n|---|---|---:|---:|---:|\n",
        env!("CARGO_PKG_VERSION")
    );
    for row in &rows {
        md.push_str(&format!(
            "|{}|{}|{}|{}|{}|\n",
            row["ru"].as_str().unwrap_or(""),
            row["backend"].as_str().unwrap_or(""),
            row["mt_ms"],
            row["first_pcm_ms"],
            row["tts_ms"]
        ));
    }
    std::fs::write(root.join("benchmark-results.json"), result.to_string())
        .map_err(|e| e.to_string())?;
    std::fs::write(root.join("benchmark-results.md"), md).map_err(|e| e.to_string())?;
    Ok(())
}
