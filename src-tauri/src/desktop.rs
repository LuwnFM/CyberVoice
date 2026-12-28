use crate::audio::{self, Control};
use crate::{
    radio,
    windows::{self, Desktop},
};
use cybervoice::{Engine, Result};
use std::sync::{Arc, Mutex, atomic::Ordering::SeqCst, mpsc};
use std::time::Instant;
use tauri::{Emitter, Manager, State};

pub struct App {
    recognition: Arc<Mutex<Engine>>,
    translation: Arc<Mutex<Engine>>,
    speech: Arc<Mutex<Engine>>,
    control: Mutex<Arc<Control>>,
}
#[tauri::command]
fn devices(input: bool) -> Result<Vec<String>> {
    audio::names(input)
}
#[tauri::command]
fn begin(app: State<App>) {
    let mut lock = app.control.lock().unwrap();
    lock.cancelled.store(true, SeqCst);
    *lock = Arc::new(Control::default());
}
#[tauri::command]
fn finish(app: State<App>, cancel: bool) {
    let job = app.control.lock().unwrap();
    if cancel {
        job.cancelled.store(true, SeqCst);
        radio::release();
    }
    job.start.get_or_init(Instant::now);
    job.released.store(true, SeqCst);
}
impl App {
    pub fn stop(&self) {
        let job = self.control.lock().unwrap();
        job.cancelled.store(true, SeqCst);
        job.released.store(true, SeqCst);
        radio::release();
    }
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
async fn warmup(app: State<'_, App>, slang: bool) -> Result<()> {
    let asr = app.recognition.clone();
    let mt = app.translation.clone();
    let tts = app.speech.clone();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::scope(|scope| {
            let text = scope.spawn(|| mt.lock().unwrap().translate("Добрый вечер.", false));
            let voice = scope.spawn(|| tts.lock().unwrap().prepare("Ready.", 0, 1.0));
            let input = asr.lock().unwrap().warm_recognition(slang);
            text.join().map_err(|_| "Ошибка перевода")??;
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
    tauri::async_runtime::spawn_blocking(move || {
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
                Ok(ru.into())
            }
            Task::Translate { text, slang } => {
                let mut guard = locked()?;
                job.check()?;
                Ok(guard
                    .translate_cancellable(&text, slang, job.cancelled.clone())?
                    .into())
            }
            Task::Prepare { text, voice, speed } => {
                let mut guard = locked()?;
                job.check()?;
                guard.prepare(&text, voice, speed)?;
                Ok(serde_json::Value::Null)
            }
            Task::Render {
                id,
                transmit: _,
                text,
                voice,
                speed,
                device,
            } => std::thread::scope(|scope| {
                job.start.get_or_init(Instant::now);
                let (tx, rx) = mpsc::channel();
                let cancel = job.cancelled.clone();

                let producer = scope.spawn(move || {
                    let mut guard = locked()?;
                    if cancel.load(SeqCst) {
                        return Err("Отменено".to_owned());
                    }
                    let result = guard.render(&text, None, voice, speed, tx, cancel.clone());
                    drop(guard);
                    if result.is_err() {
                        cancel.store(true, SeqCst);
                    }
                    result
                });
                let played = audio::play(&device, rx, &job, radio_key, |ms| {
                    let _ = handle.emit_to("overlay", "onset", (id, ms));
                });
                if played.is_err() {
                    job.cancelled.store(true, SeqCst);
                }
                let result = producer.join().map_err(|_| "Ошибка движка")?;
                if let Err(e) = &played
                    && e != "Отменено"
                    && e != "Нет звука"
                {
                    return Err(e.clone());
                }
                let metrics = result?;
                let first = played?;
                Ok(serde_json::json!({"metrics":metrics,"first":first}))
            }),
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
            recognition: Arc::new(Mutex::new(Engine::new(root.clone()))),
            translation: Arc::new(Mutex::new(Engine::new(root.clone()))),
            speech: Arc::new(Mutex::new(Engine::new(root))),
            control: Default::default(),
        })
        .invoke_handler(tauri::generate_handler![
            begin,
            finish,
            process,
            devices,
            windows::panel,
            windows::options,
            windows::configure,
            windows::report,
            warmup
        ])
        .build(tauri::generate_context!())
        .expect("CyberVoice")
        .run(|handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                let state = handle.state::<App>();
                state.stop();
            }
        });
}
