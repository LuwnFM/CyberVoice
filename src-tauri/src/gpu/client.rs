//! Single-owner translation workers. No CUDA imports in the desktop.
use crate::Result;
use cv_mt::{Message, Mode, PROTOCOL, Settings, Status};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

static STATUS: LazyLock<Mutex<Status>> = LazyLock::new(Default::default);
pub fn status() -> Status {
    STATUS.lock().unwrap().clone()
}
pub fn label() -> &'static str {
    if status().layers > 0 {
        "CPU + GPU"
    } else {
        "CPU"
    }
}
pub(crate) fn fallback(reason: String) {
    let mut s = STATUS.lock().unwrap();
    s.layers = 0;
    s.used = None;
    s.reason = reason;
}
fn folder() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("cuda"))
}
pub fn available() -> bool {
    folder().is_some_and(|dir| {
        [
            "accelerator.exe",
            "cudart64_12.dll",
            "cublas64_12.dll",
            "cublasLt64_12.dll",
        ]
        .iter()
        .all(|file| dir.join(file).is_file())
    })
}

fn cpu_path() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let name = format!("cv-mt{}", std::env::consts::EXE_SUFFIX);
    let sibling = exe.with_file_name(&name);
    if sibling.is_file() {
        return Ok(sibling);
    }
    // Developer builds and Cargo examples run inside target/. Never look in
    // the current working directory for a code dependency.
    let dev = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/target/release")
        .join(name);
    if exe.starts_with(Path::new(env!("CARGO_MANIFEST_DIR")).join("target")) && dev.is_file() {
        return Ok(dev);
    }
    Err("Нет cv-mt. Распакуйте весь архив CyberVoice.".into())
}

pub(crate) struct Worker {
    pub gpu: bool,
    child: Child,
    rx: mpsc::Receiver<Message>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    pub fn start(root: &Path, settings: Settings) -> Result<Self> {
        settings.validate()?;
        let gpu = settings.mode != Mode::Cpu;
        let program = if gpu {
            if settings.budget <= cv_mt::FIXED_OVERHEAD_MIB {
                return Err("Недостаточный бюджет VRAM для CUDA".into());
            }
            if !available() {
                return Err("Установите пакет CUDA для этой версии CyberVoice.".into());
            }
            folder()
                .ok_or("Не найдена папка CUDA")?
                .join("accelerator.exe")
        } else {
            cpu_path()?
        };
        let mut cmd = Command::new(program);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .current_dir(root)
            .arg(serde_json::to_string(&settings).map_err(|e| e.to_string())?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Переводчик не запустился ({e})"))?;
        let output = child.stdout.take().ok_or("Недоступен канал перевода")?;
        let (tx, rx) = mpsc::sync_channel(2);
        let worker = Self { gpu, child, rx };
        std::thread::Builder::new()
            .name("mt-status".into())
            .spawn(move || {
                for line in BufReader::new(output)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    let Ok(msg) = serde_json::from_str::<Message>(&line) else {
                        break;
                    };
                    if gpu && let Message::Memory(mib) = msg {
                        let mut s = STATUS.lock().unwrap();
                        s.used = Some(mib);
                        s.peak = Some(mib.max(s.peak.unwrap_or(0)));
                        continue;
                    }
                    if gpu && let Message::Failure(ref reason) = msg {
                        fallback(reason.clone())
                    }
                    if tx.send(msg).is_err() {
                        return;
                    }
                }
                let mut s = STATUS.lock().unwrap();
                if gpu && s.layers != 0 {
                    s.layers = 0;
                    s.used = None;
                    s.reason = "Процесс CUDA завершился".into();
                }
            })
            .map_err(|e| e.to_string())?;
        match worker.receive(&AtomicBool::new(false))? {
            Message::Ready(PROTOCOL, s) if !gpu && s.layers == 0 => Ok(worker),
            Message::Ready(PROTOCOL, s)
                if gpu
                    && s.layers > 0
                    && s.estimate <= settings.limits().0
                    && s.used.is_some_and(|n| n > 0 && n <= settings.limits().0) =>
            {
                let mut state = STATUS.lock().unwrap();
                let peak = state.peak.max(s.peak);
                *state = s;
                state.peak = peak;
                Ok(worker)
            }
            _ => Err("Несовместимая версия переводчика".into()),
        }
    }
    fn receive(&self, cancel: &AtomicBool) -> Result<Message> {
        let start = std::time::Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("Отменено".into());
            }
            match self.rx.recv_timeout(Duration::from_millis(25)) {
                Ok(Message::Failure(reason)) => return Err(reason),
                Ok(m) => return Ok(m),
                Err(mpsc::RecvTimeoutError::Timeout)
                    if start.elapsed() < Duration::from_secs(60) =>
                {
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return Err("Переводчик не отвечает".into()),
                Err(_) => return Err("Процесс перевода завершился".into()),
            }
        }
    }

    pub fn translate(
        &mut self,
        prompt: &str,
        cancel: &AtomicBool,
        mut emit: impl FnMut(&str) -> Result<()>,
    ) -> Result<String> {
        let input = self.child.stdin.as_mut().ok_or("Канал перевода закрыт")?;
        let line = serde_json::to_string(prompt).map_err(|e| e.to_string())?;
        writeln!(input, "{line}").map_err(|_| "Процесс перевода завершился")?;
        let mut text = String::new();
        let mut sent = 0;
        loop {
            match self.receive(cancel)? {
                Message::Delta(part) if !self.gpu => {
                    text.push_str(&part);
                    if text.contains('\0') || text.chars().count() > 900 {
                        return Err("Слишком длинный перевод".into());
                    }
                    sent += crate::translation::sentences(&text[sent..], &mut emit)?;
                }
                Message::Text(answer) => {
                    crate::validate(&answer, 900)?;
                    // Only the caller publishes a complete GPU result.
                    if !self.gpu {
                        if answer != text.trim() {
                            return Err("Неполный ответ переводчика".into());
                        }
                        crate::translation::flush(&text[sent..], &mut emit)?;
                    }
                    return Ok(answer);
                }
                _ => return Err("Некорректный ответ переводчика".into()),
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_settings_cannot_raise_budget() {
        assert_eq!(Settings::default().mode, Mode::Cpu);
        for n in [0, 255, 257, 1025, 2048, u64::MAX] {
            assert!(
                Settings {
                    mode: Mode::Hybrid,
                    budget: n
                }
                .validate()
                .is_err()
            );
        }
        for n in (256..=1024).step_by(64) {
            assert!(
                Settings {
                    mode: Mode::Auto,
                    budget: n
                }
                .validate()
                .is_ok()
            );
        }
        for value in [
            r#"{"mode":"gpu","budget":-1}"#,
            r#"{"mode":"other","budget":768}"#,
        ] {
            assert!(serde_json::from_str::<Settings>(value).is_err());
        }
    }
}
