use std::{
    io::{self, BufRead},
    time::Instant,
};
fn main() -> cybervoice::Result<()> {
    let mut engine = cybervoice::Engine::new(std::env::current_dir().unwrap());
    let slang = !std::env::args().any(|arg| arg == "--plain");
    for line in io::stdin().lock().lines() {
        let ru = line.map_err(|e| e.to_string())?;
        let start = Instant::now();
        let en = engine.translate(&ru, slang)?;
        println!(
            "{}\t{}",
            start.elapsed().as_micros(),
            en.replace(['\n', '\t'], " ")
        );
    }
    Ok(())
}
