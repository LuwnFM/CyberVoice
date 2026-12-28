// Isolate driver and native allocator failures from the UI and speech engines.
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--check") {
        println!("OK");
        return;
    }
    #[cfg(windows)]
    cybervoice::gpu::run();
}
