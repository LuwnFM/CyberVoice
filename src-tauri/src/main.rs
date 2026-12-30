#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod audio;
#[cfg(any(windows, test))]
mod bindings;
#[cfg(any(windows, test))]
mod capture;
#[cfg(windows)]
mod desktop;
#[cfg(any(windows, test))]
mod keys;
#[cfg(any(windows, test))]
mod resample;

fn main() {
    #[cfg(windows)]
    desktop::run();
    #[cfg(not(windows))]
    eprintln!(
        "CyberVoice desktop requires Windows. Use cargo run --example probe for a local model check."
    );
}

#[cfg(windows)]
mod radio;
#[cfg(windows)]
mod windows;
