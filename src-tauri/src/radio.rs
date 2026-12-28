// Only the configured push-to-talk key is synthesized. The overlay never
// forwards typed text, triggers a game action on translation, or injects into a background window.
use cybervoice::Result;
use std::sync::Mutex;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

static HELD: Mutex<Option<u16>> = Mutex::new(None);

pub fn virtual_key(code: &str) -> Result<u16> {
    let v = match code {
        "Space" => VK_SPACE,
        "Backquote" => VK_OEM_3,
        "Minus" => VK_OEM_MINUS,
        "Equal" => VK_OEM_PLUS,
        "Comma" => VK_OEM_COMMA,
        "Period" => VK_OEM_PERIOD,
        "Slash" => VK_OEM_2,
        "BracketLeft" => VK_OEM_4,
        "BracketRight" => VK_OEM_6,
        "Backslash" => VK_OEM_5,
        "Semicolon" => VK_OEM_1,
        "Quote" => VK_OEM_7,
        _ if code.len() == 4
            && code.starts_with("Key")
            && code.as_bytes()[3].is_ascii_uppercase() =>
        {
            code.as_bytes()[3] as u16
        }
        _ if code.len() == 6
            && code.starts_with("Digit")
            && code.as_bytes()[5].is_ascii_digit() =>
        {
            code.as_bytes()[5] as u16
        }
        _ if code.len() == 7
            && code.starts_with("Numpad")
            && code.as_bytes()[6].is_ascii_digit() =>
        {
            VK_NUMPAD0 + (code.as_bytes()[6] - b'0') as u16
        }
        _ => match code.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
            Some(n @ 1..=24) => VK_F1 + n - 1,
            _ => {
                return Err(
                    "Для чата выберите одну букву, цифру, знак, пробел или F-клавишу".into(),
                );
            }
        },
    };
    Ok(v)
}

fn is_game(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        ok != 0
            && String::from_utf16_lossy(&path[..len as usize])
                .rsplit('\\')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("Cyberpunk2077.exe"))
    }
}

pub fn foreground_game() -> Option<usize> {
    let hwnd = unsafe { GetForegroundWindow() };
    is_game(hwnd).then_some(hwnd as usize)
}

pub fn restore(overlay: HWND, saved: usize) {
    unsafe {
        if GetForegroundWindow() == overlay && is_game(saved as HWND) {
            SetForegroundWindow(saved as HWND);
        }
    }
}

pub fn passive_visibility(hwnd: HWND, visible: bool) {
    unsafe {
        ShowWindow(hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
    }
}

fn key(vk: u16, up: bool) -> bool {
    unsafe {
        let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16;
        if scan == 0 {
            return false;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wScan: scan,
                    dwFlags: KEYEVENTF_SCANCODE | if up { KEYEVENTF_KEYUP } else { 0 },
                    ..Default::default()
                },
            },
        };
        SendInput(1, &input, size_of::<INPUT>() as i32) == 1
    }
}

pub fn release() {
    let mut held = HELD.lock().unwrap();
    if let Some(vk) = *held
        && key(vk, true)
    {
        *held = None;
    }
}

pub struct Transmission {
    window: usize,
}

impl Transmission {
    pub fn start(vk: u16, job: &crate::audio::Control) -> Result<Self> {
        // A chord used to confirm can still be down on an immediate cache hit.
        // Never synthesize e.g. Ctrl+V when the game's binding is just V.
        let started = std::time::Instant::now();
        while [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, vk]
            .iter()
            .any(|k| unsafe { GetAsyncKeyState(*k as i32) < 0 })
        {
            job.check()?;
            if started.elapsed() >= std::time::Duration::from_secs(2) {
                return Err("Отпустите клавиши и повторите отправку".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let mut held = HELD.lock().unwrap();
        job.check()?;
        let window = foreground_game().ok_or("Вернитесь в Cyberpunk 2077 и подтвердите ещё раз")?;
        if held.is_some() || unsafe { GetAsyncKeyState(vk as i32) < 0 } {
            return Err("Отпустите кнопку голосового чата".into());
        }
        if unsafe { GetForegroundWindow() as usize } != window || !key(vk, false) {
            return Err("Windows не передала нажатие в игру".into());
        }
        *held = Some(vk);
        Ok(Self { window })
    }

    pub fn check(&self) -> Result<()> {
        if unsafe { GetForegroundWindow() as usize } != self.window {
            return Err("Передача остановлена при смене окна".into());
        }
        Ok(())
    }
}

impl Drop for Transmission {
    fn drop(&mut self) {
        release();
    }
}
