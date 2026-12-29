use cv_mt::{Message, Mode, Result, Settings};
use std::io::{self, Write};
#[cfg(all(windows, feature = "cuda"))]
mod cuda;
mod translation;
fn send(msg: Message) {
    let mut out = io::stdout().lock();
    if serde_json::to_writer(&mut out, &msg).is_err()
        || writeln!(out).is_err()
        || out.flush().is_err()
    {
        std::process::exit(1)
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--check") {
        println!("OK");
        return;
    }
    if let Err(e) = serve() {
        send(Message::Failure(e));
        std::process::exit(1)
    }
}
fn serve() -> Result<()> {
    let settings = serde_json::from_str::<Settings>(&std::env::args().nth(1).ok_or("Нет профиля")?)
        .map_err(|e| e.to_string())?
        .validate()?;
    if settings.mode == Mode::Cpu {
        let root = std::env::current_dir().map_err(|e| e.to_string())?;
        return translation::serve(
            &root,
            None,
            || {
                send(Message::Ready(cv_mt::PROTOCOL, Default::default()));
                Ok(())
            },
            || Ok(()),
        );
    }
    #[cfg(all(windows, feature = "cuda"))]
    return cuda::serve(settings);
    #[cfg(not(all(windows, feature = "cuda")))]
    Err("Сборка без CUDA".into())
}
