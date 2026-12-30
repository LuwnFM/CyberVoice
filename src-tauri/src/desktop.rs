use crate::audio::{self, Control};
use crate::{
    radio,
    windows::{self, Desktop},
};
use cybervoice::{Engine, Prepared, Result};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::SeqCst},
    mpsc,
};
use std::time::Instant;
use tauri::{Emitter, Manager, State};

/// Fixed phrase for voice preview so every voice and speed is comparable.
const PREVIEW_PHRASE: &str =
    "Hey, choom. I've got a job for you. Interested, or should I find someone else?";

pub struct App {
    installed: Vec<bool>,
    dictation: bool,
    recognition: Arc<Mutex<Engine>>,
    translation: Arc<Mutex<Engine>>,
    ready: Arc<AtomicBool>,
    speech: Arc<Mutex<Engine>>,
    control: Mutex<Arc<Control>>,
    preview: Mutex<Option<Arc<Control>>>,
    prepared: Mutex<Option<Prepared>>,
    /// True while a game line is being rendered and played.
    rendering: Arc<AtomicBool>,
}

/// Clears the render flag even when the task fails or is cancelled.
struct Busy(Arc<AtomicBool>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

#[tauri::command]
fn devices(input: bool) -> Result<Vec<String>> {
    audio::names(input)
}
#[tauri::command]
fn begin(app: State<App>, confirm: bool) {
    if !confirm {
        app.discard();
    }
    // A game turn always wins over a voice preview.
    app.stop_preview();
    let mut lock = app.control.lock().unwrap();
    lock.cancelled.store(true, SeqCst);
    *lock = Arc::new(Control::default());
}
#[tauri::command]
fn finish(app: State<App>, cancel: bool) {
    let job = app.control.lock().unwrap();
    if cancel {
        app.discard();
        job.cancelled.store(true, SeqCst);
        radio::release();
    }
    job.start.get_or_init(Instant::now);
    job.released_at.get_or_init(Instant::now);
    job.released.store(true, SeqCst);
}
impl App {
    fn discard(&self) {
        if let Ok(mut slot) = self.prepared.lock() {
            *slot = None;
        }
    }
    pub fn stop(&self) {
        self.discard();
        let job = self.control.lock().unwrap();
        job.cancelled.store(true, SeqCst);
        job.released.store(true, SeqCst);
        radio::release();
        self.stop_preview();
    }
    fn stop_preview(&self) {
        if let Ok(slot) = self.preview.lock()
            && let Some(job) = slot.as_ref()
        {
            job.cancelled.store(true, SeqCst);
        }
    }
}

#[tauri::command]
fn discard_audio(app: State<App>) {
    app.discard();
}

#[tauri::command]
fn preview_stop(app: State<App>) {
    app.stop_preview();
}

#[tauri::command]
fn backend(app: State<App>) -> serde_json::Value {
    serde_json::json!({"installed": app.installed, "dictation":app.dictation, "phononCount": cybervoice::phonon::PHONON_COUNT, "names":cybervoice::phonon::NAMES, "available":cybervoice::gpu::available(),"status":cybervoice::gpu::status()})
}

/// Synthesize the fixed preview phrase with the selected voice and
/// play it on the Windows default output. Never uses the game output device.
#[tauri::command]
async fn preview(
    desk: State<'_, Desktop>,
    app: State<'_, App>,
    voice: i32,
    speed: f32,
) -> Result<()> {
    let game_output = desk
        .settings
        .lock()
        .map_err(|_| "Ошибка настроек")?
        .as_ref()
        .ok_or("Настройки не загружены")?
        .output
        .clone();
    let job = Arc::new(Control::default());
    {
        let mut slot = app
            .preview
            .lock()
            .map_err(|_| "Перезапустите приложение".to_owned())?;
        if app.rendering.load(SeqCst) || slot.is_some() {
            return Err("Дождитесь остановки звука.".into());
        }
        *slot = Some(job.clone());
    }
    let slot_job = job.clone();
    let speech = app.speech.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let device = audio::preview_route(&game_output)?;
        let (tx, rx) = mpsc::channel();
        let cancel = job.cancelled.clone();
        std::thread::scope(|scope| {
            let producer = scope.spawn(move || {
                let mut guard = speech
                    .lock()
                    .map_err(|_| "Перезапустите приложение".to_owned())?;
                if cancel.load(SeqCst) {
                    return Err("Отменено".to_owned());
                }
                let result = guard.render(PREVIEW_PHRASE, None, voice, speed, tx, cancel.clone());
                drop(guard);
                if result.is_err() {
                    cancel.store(true, SeqCst);
                }
                result
            });
            let played = audio::play(device, rx, &job, None, |_| {});
            if played.is_err() {
                job.cancelled.store(true, SeqCst);
            }
            let result = producer.join().map_err(|_| "Ошибка движка".to_owned())?;
            match (result, played) {
                (Ok(_), Ok(_)) => Ok(()),
                (_, Err(e)) if e != "Отменено" && e != "Нет звука" => Err(e),
                (Err(e), _) if e == "Отменено" => Ok(()),
                (Err(e), _) => Err(e),
                (_, Err(e)) if e == "Отменено" => Ok(()),
                (_, Err(e)) => Err(e),
            }
        })
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    if let Ok(mut slot) = app.preview.lock()
        && slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &slot_job))
    {
        *slot = None;
    }
    result
}

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Task {
    Record {
        device: String,
        slang: bool,
    },
    Translate {
        text: String,
        slang: bool,
    },
    Prepare {
        text: String,
        voice: i32,
        speed: f32,
    },
    Render {
        id: u32,
        transmit: bool,
        text: String,
        voice: i32,
        speed: f32,
        device: String,
    },
}
#[tauri::command]
async fn select_profile(
    app: State<'_, App>,
    profile: cybervoice::Profile,
    gpu: cybervoice::gpu::Settings,
) -> Result<()> {
    app.stop();
    let mt = app.translation.clone();
    let ready = app.ready.clone();
    ready.store(false, SeqCst);
    tauri::async_runtime::spawn_blocking(move || {
        let mut engine = mt.lock().map_err(|_| "Перезапустите приложение")?;
        engine.switch_profile(profile, gpu)?;
        ready.store(true, SeqCst);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn select_voice(app: State<'_, App>, voice: i32, speed: f32) -> Result<()> {
    app.stop();
    let tts = app.speech.clone();
    tauri::async_runtime::spawn_blocking(move || {
        tts.lock()
            .map_err(|_| "Перезапустите приложение")?
            .prepare("Ready.", voice, speed)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn warmup(
    app: State<'_, App>,
    slang: bool,
    tts_threads: Option<i32>,
    voice_id: i32,
    speed: f32,
) -> Result<()> {
    let asr = app.recognition.clone();
    let tts = app.speech.clone();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::scope(|scope| {
            let voice = scope.spawn(|| {
                let mut engine = tts.lock().map_err(|_| "Перезапустите приложение")?;
                if let Some(n) = tts_threads {
                    engine.set_speech_threads(n)?;
                }
                engine.prepare("Ready.", voice_id, speed)
            });
            let input = asr.lock().unwrap().warm_recognition(slang);

            voice.join().map_err(|_| "Ошибка синтеза")??;
            input
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn process(
    handle: tauri::AppHandle,
    app: State<'_, App>,
    task: Task,
) -> Result<serde_json::Value> {
    let job = app.control.lock().unwrap().clone();
    let ready = app.ready.clone();
    let radio_key = if matches!(&task, Task::Render { transmit: true, .. }) {
        let desktop = handle.state::<Desktop>();
        let config = desktop.settings.lock().unwrap();
        let prefs = config
            .as_ref()
            .filter(|c| c.ptt)
            .ok_or("Передача отключена")?;
        radio::foreground_game().ok_or("Сначала переключитесь в Cyberpunk 2077")?;
        Some(radio::virtual_key(&prefs.binds[4])?)
    } else {
        None
    };
    let engine = match &task {
        Task::Record { .. } => app.recognition.clone(),
        Task::Translate { .. } => app.translation.clone(),
        _ => app.speech.clone(),
    };
    // Publish the receiver before starting another asynchronous command.
    if let Task::Prepare { text, voice, speed } = &task {
        let mut slot = app.prepared.lock().map_err(|_| "Ошибка подготовки")?;
        job.check()?;
        if !app.rendering.load(SeqCst)
            && !slot
                .as_ref()
                .is_some_and(|p| p.matches(text, *voice, *speed))
        {
            *slot = None;
            *slot = Some(Prepared::start(engine, text, *voice, *speed)?);
        }
        return Ok(serde_json::Value::Null);
    }
    let is_render = matches!(&task, Task::Render { .. });
    let busy = if is_render {
        if app.rendering.swap(true, SeqCst) {
            return Err("Уже идёт озвучка".into());
        }
        app.stop_preview();
        Some(Busy(app.rendering.clone()))
    } else {
        None
    };
    let prepared = if is_render {
        job.start.get_or_init(Instant::now);
        app.prepared.lock().map_err(|_| "Ошибка подготовки")?.take()
    } else {
        None
    };
    tauri::async_runtime::spawn_blocking(move || {
        let _busy = busy;
        job.check()?;
        let locked = || {
            engine
                .lock()
                .map_err(|_| "Перезапустите приложение".to_owned())
        };
        match task {
            Task::Record { device, slang } => {
                let mut guard = locked()?;
                let ru = audio::capture(&device, &job, &mut guard, slang)?;
                let asr_ms = job
                    .released_at
                    .get()
                    .map(|t| t.elapsed().as_millis() as u64)
                    .unwrap_or(0);
                Ok(serde_json::json!({"text": ru, "asr_ms": asr_ms}))
            }
            Task::Translate { text, slang } => {
                let mut guard = locked()?;
                job.check()?;
                if !ready.load(SeqCst) {
                    return Err("Переводчик не готов. Проверьте профиль.".into());
                }
                Ok(guard
                    .translate_cancellable(&text, slang, job.cancelled.clone())?
                    .into())
            }
            Task::Prepare { .. } => unreachable!("prepared before dispatch"),
            Task::Render {
                id,
                text,
                voice,
                speed,
                device,
                ..
            } => {
                let matching = prepared.filter(|line| line.matches(&text, voice, speed));
                let prestarted = matching.is_some();
                let line = match matching {
                    Some(p) => p,
                    None => Prepared::start(engine.clone(), &text, voice, speed)?,
                };
                let played =
                    audio::play(audio::output(&device)?, line.audio, &job, radio_key, |ms| {
                        let _ = handle.emit_to("overlay", "onset", (id, ms));
                    });
                if let Err(e) = &played
                    && e != "Нет звука"
                {
                    return Err(e.clone());
                }
                let mut metrics = line.completion.result()?;
                let timing = played?;
                metrics.open_ms = timing.open;
                metrics.first_ms = timing.first;
                metrics.total_ms = timing.first;
                Ok(serde_json::json!({
                    "metrics": metrics,
                    "first": timing.first,
                    "pcm": timing.pcm,
                    "ptt": timing.ptt,
                    "prestarted": prestarted
                }))
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn run() {
    let root = if cfg!(debug_assertions) {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_owned()
    } else {
        std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned()
    };
    tauri::Builder::default()
        .manage(Desktop::default())
        .setup(|app| {
            windows::watch(app.handle().clone());
            if let Some(w) = app.get_webview_window("overlay") {
                windows::restore_position(&w);
                if let Ok(hwnd) = w.hwnd() {
                    windows::watch_topmost(hwnd.0);
                }
            }
            Ok(())
        })
        .on_window_event(|w, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                w.state::<App>().stop();
                if w.label() == "overlay" {
                    api.prevent_close();
                    let _ = w.emit_to("overlay", "action", ("stop", true));
                    let _ = w.hide();
                } else {
                    w.app_handle().exit(0);
                }
            }
        })
        .manage(App {
            dictation: root.join("models/gigaam-v4").is_dir(),
            installed: cybervoice::phonon::available(&root),
            recognition: Arc::new(Mutex::new(Engine::new(root.clone()))),
            ready: Arc::default(),
            translation: Arc::new(Mutex::new(Engine::new(root.clone()))),
            speech: Arc::new(Mutex::new(Engine::new(root))),
            control: Default::default(),
            preview: Default::default(),
            prepared: Default::default(),
            rendering: Default::default(),
        })
        .invoke_handler(tauri::generate_handler![
            begin,
            finish,
            process,
            devices,
            preview,
            preview_stop,
            discard_audio,
            backend,
            windows::panel,
            windows::options,
            windows::configure,
            windows::report,
            select_profile,
            select_voice,
            warmup
        ])
        .build(tauri::generate_context!())
        .expect("CyberVoice")
        .run(|handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                let state = handle.state::<App>();
                state.stop();
                windows::stop_topmost();
            }
        });
}
