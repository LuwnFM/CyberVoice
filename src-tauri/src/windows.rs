use crate::{desktop::App, radio};
use cybervoice::Result;
use serde::{Deserialize, Serialize};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering::SeqCst},
};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Settings {
    pub binds: [String; 5],
    pub enabled: bool,
    pub ptt: bool,
    pub input: String,
    pub output: String,
    pub voice: i32,
    pub speed: f32,
    pub slang: bool,
    pub hide: bool,
}

#[derive(Default)]
pub struct Desktop {
    pub settings: Mutex<Option<Settings>>,
    game: AtomicUsize,
}

fn register(handle: &AppHandle, settings: &Settings) -> Result<()> {
    let mut keys = Vec::new();
    for code in &settings.binds {
        let shortcut = code
            .parse::<Shortcut>()
            .map_err(|_| format!("Неизвестная клавиша {code}"))?;
        if keys.contains(&shortcut) {
            return Err("Для каждой команды нужна своя клавиша".into());
        }
        keys.push(shortcut);
    }
    radio::virtual_key(&settings.binds[4])?;
    if !settings.enabled {
        return Ok(());
    }
    for (i, action) in ["text", "record", "confirm", "stop"]
        .into_iter()
        .enumerate()
    {
        handle
            .global_shortcut()
            .on_shortcut(keys[i], move |app, _, event| {
                let pressed = event.state == ShortcutState::Pressed;
                if pressed || action == "record" {
                    if action == "stop" {
                        app.state::<App>().stop();
                    }
                    let _ = app.emit_to("overlay", "action", (action, pressed));
                }
            })
            .map_err(|_| format!("Клавиша {} занята другой программой", settings.binds[i]))?;
    }
    Ok(())
}

#[tauri::command]
pub fn options(desk: State<Desktop>) -> Option<Settings> {
    desk.settings.lock().unwrap().clone()
}

#[tauri::command]
pub fn configure(handle: AppHandle, desk: State<Desktop>, settings: Settings) -> Result<()> {
    let mut saved = desk.settings.lock().unwrap();
    let changed = saved
        .as_ref()
        .is_none_or(|old| old.enabled != settings.enabled || old.binds != settings.binds);
    if changed {
        let keys = handle.global_shortcut();
        keys.unregister_all().map_err(|e| e.to_string())?;
        if let Err(message) = register(&handle, &settings) {
            let _ = keys.unregister_all();
            if let Some(old) = saved.as_ref() {
                if register(&handle, old).is_err() {
                    let _ = keys.unregister_all();
                    return Err(format!("{message}. Проверьте прежние сочетания."));
                }
            }
            return Err(message);
        }
    }
    *saved = Some(settings.clone());
    drop(saved);
    handle
        .emit_to("overlay", "settings", settings)
        .map_err(|e| e.to_string())
}

pub fn save_position(w: &WebviewWindow) {
    if let (Ok(dir), Ok(p)) = (w.app_handle().path().app_config_dir(), w.outer_position()) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("overlay.pos"), format!("{} {}", p.x, p.y));
    }
}

pub fn restore_position(w: &WebviewWindow) -> Option<()> {
    let file = w
        .app_handle()
        .path()
        .app_config_dir()
        .ok()?
        .join("overlay.pos");
    let raw = std::fs::read_to_string(file).ok()?;
    let (a, b) = raw.split_once(' ')?;
    let p = PhysicalPosition::<i32>::new(a.parse().ok()?, b.parse().ok()?);
    let s = w.outer_size().ok()?;
    if w.available_monitors().ok()?.iter().any(|m| {
        let o = m.position();
        p.x >= o.x
            && p.y >= o.y
            && p.x as i64 + s.width as i64 <= o.x as i64 + m.size().width as i64
            && p.y as i64 + s.height as i64 <= o.y as i64 + m.size().height as i64
    }) {
        w.set_position(p).ok()?;
    }
    Some(())
}

#[tauri::command]
pub fn panel(handle: AppHandle, desk: State<Desktop>, action: &str) -> Result<()> {
    let w = handle
        .get_webview_window("overlay")
        .ok_or("Оверлей недоступен")?;
    let hwnd = w.hwnd().map_err(|e| e.to_string())?.0;
    match action {
        "text" | "record" => {
            if let Some(game) = radio::foreground_game() {
                desk.game.store(game, SeqCst);
            } else if !w.is_focused().unwrap_or(false) {
                desk.game.store(0, SeqCst);
            }
            if action == "text" {
                // Tao only focuses a window if its own VISIBLE flag is set.
                w.show().map_err(|e| e.to_string())?;
                w.set_focus().map_err(|e| e.to_string())?;
                w.as_ref().set_focus().map_err(|e| e.to_string())?;
            } else {
                // Dictation must not steal focus or keyboard input from the game.
                radio::passive_visibility(hwnd, true);
            }
        }
        "return" | "hide" => {
            save_position(&w);
            radio::restore(hwnd, desk.game.load(SeqCst));
            if action == "hide" {
                w.hide().map_err(|e| e.to_string())?;
                // A passive show bypasses Tao, for which hide may be a no-op.
                radio::passive_visibility(hwnd, false);
            }
        }
        "center" => {
            w.center().map_err(|e| e.to_string())?;
            save_position(&w);
        }
        "drag" => w.start_dragging().map_err(|e| e.to_string())?,
        "settings" => {
            let main = handle
                .get_webview_window("main")
                .ok_or("Настройки недоступны")?;
            main.unminimize().map_err(|e| e.to_string())?;
            main.set_focus().map_err(|e| e.to_string())?;
        }
        "open" => handle
            .emit_to("overlay", "action", (action, true))
            .map_err(|e| e.to_string())?,
        _ => return Err("Неизвестная команда".into()),
    }
    Ok(())
}

#[tauri::command]
pub fn report(handle: AppHandle, text: String) {
    let _ = handle.emit_to("main", "report", text);
}
