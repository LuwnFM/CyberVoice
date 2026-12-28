#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod desktop;

#[cfg(windows)]
fn main() {
    desktop::run()
}
#[cfg(not(windows))]
fn main() {
    eprintln!(
        "CyberVoice desktop requires Windows. Use cargo run --example probe for a local model check."
    );
}

#[cfg(windows)]
mod radio;
#[cfg(windows)]
mod windows;
