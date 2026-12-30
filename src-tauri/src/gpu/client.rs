//! Single-owner inference workers. No CUDA imports in the desktop.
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
pub(crate) fn reset() {
    *STATUS.lock().unwrap() = Status::default();
}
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
    reader: Option<std::thread::JoinHandle<()>>,
    rx: mpsc::Receiver<Message>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Unblock a pending send before waiting for the status reader.
        self.rx = mpsc::channel().1;
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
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
        cmd.arg(serde_json::to_string(&settings).map_err(|e| e.to_string())?);
        Self::spawn(root, cmd, settings)
    }

    pub fn local(root: &Path, role: &str) -> Result<Self> {
        Self::local_threads(root, role, 4)
    }
    pub fn local_threads(root: &Path, role: &str, threads: i32) -> Result<Self> {
        #[cfg(windows)]
        let mut cmd = {
            let dir = std::env::current_exe()
                .map_err(|e| e.to_string())?
                .parent()
                .ok_or("Нет папки приложения")?
                .join("runtime");
            let dir = if cfg!(debug_assertions) && !dir.is_dir() {
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime")
            } else {
                dir
            };
            let mut cmd = Command::new(dir.join("python.exe"));
            cmd.args(["-I", "-u", "-X", "utf8"])
                .arg(dir.join("profile_worker.py"));
            cmd
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut cmd = Command::new("python3");
            cmd.args(["-u", "-X", "utf8"]).arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../scripts/profile_worker.py"
            ));
            cmd
        };
        cmd.arg(role).arg(threads.to_string());
        Self::spawn(root, cmd, Settings::default())
    }

    fn spawn(root: &Path, mut cmd: Command, settings: Settings) -> Result<Self> {
        let gpu = settings.mode != Mode::Cpu;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut child = cmd
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Модуль не запустился. Проверьте комплект поставки ({e})"))?;
        let output = child.stdout.take().ok_or("Недоступен канал перевода")?;
        let (tx, rx) = mpsc::sync_channel(2);
        let mut worker = Self {
            gpu,
            child,
            rx,
            reader: None,
        };
        worker.reader = Some(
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
                .map_err(|e| e.to_string())?,
        );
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

    pub fn speak(&mut self, text: &str, sink: &crate::pipeline::Sink) -> Result<crate::Chunk> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let rate = 22050;
        let mut full = Vec::new();
        let request =
            serde_json::json!([text, sink.voice - crate::phonon::PIPER_FIRST, sink.speed]);
        writeln!(
            self.child.stdin.as_mut().ok_or("Нет канала Piper")?,
            "{request}"
        )
        .map_err(|_| "Piper остановлен")?;
        loop {
            match self.receive(&sink.cancel)? {
                Message::Delta(data) => {
                    let bytes = STANDARD.decode(data).map_err(|_| "Ошибка PCM Piper")?;
                    let (pairs, rest) = bytes.as_chunks::<2>();
                    let pcm: Vec<_> = pairs
                        .iter()
                        .map(|b| i16::from_le_bytes(*b) as f32 / 32768.)
                        .collect();
                    if !rest.is_empty() || !crate::pcm::valid(&pcm, full.len(), rate, false) {
                        return Err("Ошибка PCM Piper".into());
                    }
                    full.extend_from_slice(&pcm);
                    sink.output
                        .send(crate::Chunk {
                            rate,
                            samples: pcm.into(),
                        })
                        .map_err(|_| "Стоп")?;
                }
                Message::Text(_) if !full.is_empty() => {
                    return Ok(crate::Chunk {
                        rate,
                        samples: full.into(),
                    });
                }
                _ => return Err("Ошибка синтеза Piper".into()),
            }
        }
    }

    pub fn recognize(&mut self, rate: i32, pcm: &[f32]) -> Result<String> {
        let input = self.child.stdin.as_mut().ok_or("Канал GigaAM закрыт")?;
        writeln!(input, "[{rate},{}]", pcm.len()).map_err(|_| "GigaAM остановлен")?;
        // Bounded writes avoid a second full recording in memory.
        let mut block = [0u8; 16384];
        for samples in pcm.chunks(block.len() / 4) {
            for (dst, sample) in block.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
                dst.copy_from_slice(&sample.to_le_bytes());
            }
            input
                .write_all(&block[..samples.len() * 4])
                .map_err(|_| "GigaAM остановлен")?;
        }
        match self.receive(&AtomicBool::new(false))? {
            Message::Text(answer) => Ok(answer),
            _ => Err("Некорректный ответ GigaAM".into()),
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
    #[cfg(target_os = "linux")]
    #[test]
    fn switch_reaps_previous_process_even_if_replacement_is_missing() {
        let root = std::env::temp_dir();
        let mut cmd = Command::new("python3");
        cmd.args([
            "-u",
            "-c",
            r#"
import time
print('{"Ready":[1,{"device":"CPU","layers":0,"estimate":0,"reason":""}]}')
for i in range(10):
    print('{"Delta":"queued"}')
time.sleep(30)
"#,
        ]);
        let worker = Worker::spawn(&root, cmd, Settings::default()).unwrap();
        let process = PathBuf::from(format!("/proc/{}", worker.child.id()));
        assert!(process.exists());
        let mut engine = crate::Engine::new(root.join("cybervoice-no-models"));
        engine.mt.worker = Some(worker);
        assert!(
            engine
                .switch_profile(crate::Profile::Fast, Settings::default())
                .is_err()
        );
        assert!(!process.exists());
        assert!(engine.mt.worker.is_none());
    }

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
