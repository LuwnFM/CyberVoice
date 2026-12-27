use crate::audio::{self, Control};
use cybervoice::{Engine, Result};
use std::sync::{Arc, Mutex, atomic::Ordering::SeqCst};
use tauri::{Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

struct App {
    engine: Arc<Mutex<Engine>>,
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
    }
    job.released.store(true, SeqCst);
}
#[tauri::command]
fn shortcuts(handle: tauri::AppHandle, enabled: bool) -> Result<()> {
    let keys = handle.global_shortcut();
    keys.unregister_all().map_err(|e| e.to_string())?;
    if enabled {
        keys.on_shortcut("F8", |app, _, event| {
            let _ = app.emit("ptt", event.state == ShortcutState::Pressed);
        })
        .map_err(|e| format!("F8 занята: {e}"))?;
        if let Err(e) = keys.on_shortcut("F9", |app, _, event| {
            if event.state == ShortcutState::Pressed {
                let _ = app.emit("cancel", ());
            }
        }) {
            let _ = keys.unregister_all();
            return Err(format!("F9 занята: {e}"));
        }
    }
    Ok(())
}
#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Task {
    Record {
        device: String,
    },
    Translate {
        text: String,
        slang: bool,
    },
    Speak {
        text: String,
        voice: i32,
        speed: f32,
        device: String,
    },
}
#[tauri::command]
async fn process(app: State<'_, App>, task: Task) -> Result<String> {
    let job = app.control.lock().unwrap().clone();
    let engine = app.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        job.check()?;
        let mut engine = engine.lock().map_err(|_| "Перезапустите приложение")?;
        job.check()?;
        match task {
            Task::Record { device } => {
                let (rate, pcm) = audio::capture(&device, &job)?;
                engine.recognize(rate, &pcm)
            }
            Task::Translate { text, slang } => engine.translate(&text, slang),
            Task::Speak {
                text,
                voice,
                speed,
                device,
            } => {
                let (rate, pcm) = engine.synthesize(&text, voice, speed)?;
                job.check()?;
                audio::play(&device, rate, pcm, &job)?;
                Ok(String::new())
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
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(App {
            engine: Arc::new(Mutex::new(Engine::new(root))),
            control: Default::default(),
        })
        .invoke_handler(tauri::generate_handler![
            begin, finish, process, devices, shortcuts
        ])
        .build(tauri::generate_context!())
        .expect("CyberVoice")
        .run(|handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                let state = handle.state::<App>();
                state.control.lock().unwrap().cancelled.store(true, SeqCst);
                // Tauri may exit without dropping managed state. Reap llama-server.
                if let Ok(mut engine) = state.engine.lock() {
                    *engine = Engine::new(Default::default());
                }
            }
        });
}
