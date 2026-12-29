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
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|s| s == "--unpack-model") {
        let (Some(dir), Some(name)) = (args.next(), args.next()) else {
            std::process::exit(2)
        };
        if let Err(e) =
            cybervoice::unpack_model(std::path::Path::new(&dir), &name.to_string_lossy())
        {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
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
