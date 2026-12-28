use crate::{desktop::App, radio};
use cybervoice::Result;
use serde::{Deserialize, Serialize};
use std::sync::{
    Mutex,
    atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst},
};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Accessibility::{
    EVENT_SYSTEM_FOREGROUND, HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, HWND_TOPMOST, IsWindowVisible, MSG, PostThreadMessageW,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, TranslateMessage, WM_QUIT,
};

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
    active: Mutex<Option<[Bind; 4]>>,
}

#[derive(Clone, Copy, PartialEq)]
struct Bind {
    vk: u16,
    mods: u8,
}
fn bind(code: &str) -> Result<Bind> {
    let mut parts = code.split('+');
    let key = parts.next_back().unwrap_or("");
    let mut mods = 0;
    for part in parts {
        mods |= match part {
            "Ctrl" => 1,
            "Alt" => 2,
            "Shift" => 4,
            _ => return Err("Проверьте сочетание".into()),
        };
    }
    let vk = match key {
        "Insert" => VK_INSERT,
        "Home" => VK_HOME,
        "End" => VK_END,
        "Delete" => VK_DELETE,
        "PageUp" => VK_PRIOR,
        "PageDown" => VK_NEXT,
        "ArrowUp" => VK_UP,
        "ArrowDown" => VK_DOWN,
        "ArrowLeft" => VK_LEFT,
        "ArrowRight" => VK_RIGHT,
        _ => radio::virtual_key(key)?,
    };
    Ok(Bind { vk, mods })
}

fn down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

pub fn watch(handle: AppHandle) {
    std::thread::spawn(move || {
        let mut state = crate::keys::Edges::default();
        let mut old = None;
        loop {
            let keys = *handle.state::<Desktop>().active.lock().unwrap();
            let game = keys.and_then(|_| radio::foreground_game());
            let mut fire = |name: &str, pressed: bool| {
                if pressed && (game.is_none() || radio::foreground_game() != game) {
                    return;
                }
                if name == "stop" {
                    handle.state::<App>().stop();
                }
                let _ = handle.emit_to("overlay", "action", (name, pressed));
            };
            let current = game.zip(keys);
            if current != old {
                state.update(None, [false; 4], &mut fire);
                old = current;
            }
            if let Some((_, binds)) = current {
                let mods = u8::from(down(VK_CONTROL))
                    | (u8::from(down(VK_MENU)) << 1)
                    | (u8::from(down(VK_SHIFT)) << 2)
                    | (u8::from(down(VK_LWIN) || down(VK_RWIN)) << 3);
                let held = binds.map(|b| down(b.vk));
                state.update(Some(held), binds.map(|b| b.mods == mods), &mut fire);
            }
            std::thread::sleep(std::time::Duration::from_millis(if game.is_some() {
                8
            } else {
                35
            }));
        }
    });
}
#[tauri::command]
pub fn options(desk: State<Desktop>) -> Option<Settings> {
    desk.settings.lock().unwrap().clone()
}

#[tauri::command]
pub fn configure(handle: AppHandle, desk: State<Desktop>, settings: Settings) -> Result<()> {
    let mut saved = desk.settings.lock().unwrap();
    let mut keys = Vec::new();
    for code in &settings.binds {
        let key = bind(code)?;
        if keys.contains(&key) {
            return Err("Для каждой команды нужна своя клавиша".into());
        }
        keys.push(key);
    }
    radio::virtual_key(&settings.binds[4])?;
    *desk.active.lock().unwrap() = settings
        .enabled
        .then_some([keys[0], keys[1], keys[2], keys[3]]);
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

static OVERLAY: AtomicUsize = AtomicUsize::new(0);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);

/// Re-assert topmost without moving, resizing or activating the overlay.
///
/// `SWP_NOACTIVATE` keeps the game focused, so the overlay never steals input.
pub fn ensure_topmost(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let overlay = OVERLAY.load(SeqCst) as HWND;
    if overlay.is_null() {
        return;
    }
    if unsafe { IsWindowVisible(overlay) } != 0 {
        ensure_topmost(overlay);
    }
}

/// Event-driven topmost maintenance. There is no polling: the hook only fires
/// when the foreground window changes and does nothing while the overlay is
/// hidden. `WINEVENT_SKIPOWNPROCESS` ignores our own activation.
pub fn watch_topmost(hwnd: HWND) {
    OVERLAY.store(hwnd as usize, SeqCst);
    let _ = std::thread::Builder::new()
        .name("overlay-topmost".into())
        .spawn(move || unsafe {
            HOOK_THREAD.store(GetCurrentThreadId(), SeqCst);
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(on_foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_null() {
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWinEvent(hook);
        });
}

/// Ask the hook thread to leave its message loop and unhook.
pub fn stop_topmost() {
    let thread = HOOK_THREAD.swap(0, SeqCst);
    if thread != 0 {
        unsafe {
            PostThreadMessageW(thread, WM_QUIT, 0, 0);
        }
    }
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
                ensure_topmost(hwnd);
            } else {
                // Dictation must not steal focus or keyboard input from the game.
                radio::passive_visibility(hwnd, true);
                ensure_topmost(hwnd);
            }
        }
        "return" | "hide" => {
            save_position(&w);
            radio::restore(hwnd, desk.game.load(SeqCst));
            if action == "hide" {
                w.hide().map_err(|e| e.to_string())?;
                // A passive show bypasses Tao, for which hide may be a no-op.
                radio::passive_visibility(hwnd, false);
            } else {
                ensure_topmost(hwnd);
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
