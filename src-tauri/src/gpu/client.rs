//! CPU builds have no CUDA imports. Only a private child process loads CUDA.
//! One complete translation crosses the pipe before anything reaches the TTS.
use crate::Result;
use serde::{Deserialize, Serialize};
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

#[derive(Default, Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Cpu,
    Auto,
    Gpu,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    pub budget: u64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Cpu,
            budget: super::PREFERRED_LIMIT_MIB,
        }
    }
}
impl Settings {
    pub fn validate(self) -> Result<Self> {
        if !(256..=super::HARD_LIMIT_MIB).contains(&self.budget) || !self.budget.is_multiple_of(64)
        {
            return Err("Бюджет VRAM должен быть от 256 до 1024 МиБ с шагом 64.".into());
        }
        Ok(self)
    }
}

#[derive(Default, Clone, Serialize, Deserialize, Debug)]
pub struct Status {
    pub device: String,
    pub layers: u32,
    pub estimate: u64,
    pub used: Option<u64>,
    pub peak: Option<u64>,
    pub reason: String,
}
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

#[derive(Serialize, Deserialize)]
pub(super) enum Message {
    Ready(Status),
    Memory(u64),
    Text(String),
    Failure(String),
}
pub(crate) struct Worker {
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
        if settings.mode == Mode::Cpu {
            return Err("Выбран CPU".into());
        }
        if settings.budget <= super::FIXED_OVERHEAD_MIB {
            return Err("Недостаточный бюджет VRAM для CUDA".into());
        }
        if !available() {
            return Err("Нужен полный архив CyberVoice-windows-x64-CUDA.".into());
        }
        let mut cmd = Command::new(
            folder()
                .ok_or("Не найдена папка CUDA")?
                .join("accelerator.exe"),
        );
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
            .map_err(|e| format!("CUDA не запустилась ({e})"))?;
        let output = child.stdout.take().ok_or("Недоступен канал CUDA")?;
        let (tx, rx) = mpsc::sync_channel(2);
        let mut worker = Self { child, rx };
        std::thread::Builder::new()
            .name("cuda-status".into())
            .spawn(move || {
                for line in BufReader::new(output)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    let Ok(msg) = serde_json::from_str::<Message>(&line) else {
                        break;
                    };
                    if let Message::Memory(mib) = msg {
                        let mut s = STATUS.lock().unwrap();
                        s.used = Some(mib);
                        s.peak = Some(mib.max(s.peak.unwrap_or(0)));
                        continue;
                    }
                    if let Message::Failure(ref reason) = msg {
                        fallback(reason.clone())
                    }
                    if tx.send(msg).is_err() {
                        return;
                    }
                }
                let mut s = STATUS.lock().unwrap();
                if s.layers != 0 {
                    s.layers = 0;
                    s.used = None;
                    s.reason = "Процесс CUDA завершился".into();
                }
            })
            .map_err(|e| e.to_string())?;
        match worker.receive()? {
            Message::Ready(s)
                if s.layers > 0
                    && s.estimate <= settings.budget
                    && s.used.is_some_and(|n| n > 0 && n <= settings.budget) =>
            {
                let mut state = STATUS.lock().unwrap();
                let peak = state.peak.max(s.peak);
                *state = s;
                state.peak = peak;
                Ok(worker)
            }
            _ => Err("Не удалось подтвердить загрузку CUDA".into()),
        }
    }
    fn receive(&mut self) -> Result<Message> {
        match self.rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Message::Failure(reason)) => Err(reason),
            Ok(m) => Ok(m),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("CUDA не отвечает".into()),
            Err(_) => Err("CUDA недоступна. Проверьте драйвер NVIDIA и комплект DLL.".into()),
        }
    }
    pub fn translate(&mut self, ru: &str, slang: bool, cancel: &AtomicBool) -> Result<String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Отменено".into());
        }
        let input = self.child.stdin.as_mut().ok_or("Канал CUDA закрыт")?;
        let line = serde_json::to_string(&(ru, slang)).map_err(|e| e.to_string())?;
        writeln!(input, "{line}").map_err(|_| "Процесс CUDA завершился")?;
        match self.receive()? {
            Message::Text(s) => {
                crate::validate(&s, 900)?;
                Ok(s)
            }
            _ => Err("Некорректный ответ CUDA".into()),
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
                    mode: Mode::Gpu,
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
