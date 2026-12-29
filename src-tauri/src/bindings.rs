#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bind {
    pub vk: u16,
    pub mods: u8,
}

#[cfg(any(test, not(feature = "odin-input")))]
#[path = "rust_bindings.rs"]
mod reference;

#[cfg(not(feature = "odin-input"))]
pub use reference::{bind, virtual_key};

#[cfg(feature = "odin-input")]
fn parse(code: &str, radio: bool) -> Result<Bind, String> {
    unsafe extern "C" {
        fn cv_bind_v1(data: *const u8, len: usize, radio: u32) -> u32;
    }
    // SAFETY: Odin reads exactly len bytes synchronously without retaining data.
    let bits = unsafe { cv_bind_v1(code.as_ptr(), code.len(), radio.into()) };
    match bits {
        0 => Err("Для чата выберите одну букву, цифру, знак, пробел или F-клавишу".into()),
        0x8000_0000 => Err("Проверьте сочетание".into()),
        _ => Ok(Bind {
            vk: bits as u16,
            mods: (bits >> 16) as u8,
        }),
    }
}

#[cfg(feature = "odin-input")]
pub fn bind(code: &str) -> Result<Bind, String> {
    parse(code, false)
}

#[cfg(feature = "odin-input")]
pub fn virtual_key(code: &str) -> Result<u16, String> {
    Ok(parse(code, true)?.vk)
}

#[test]
fn bindings_match_reference() {
    let mut keys: Vec<String> = [
        "Insert",
        "Home",
        "End",
        "Delete",
        "PageUp",
        "PageDown",
        "ArrowUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
        "Space",
        "Backquote",
        "Minus",
        "Equal",
        "Comma",
        "Period",
        "Slash",
        "BracketLeft",
        "BracketRight",
        "Backslash",
        "Semicolon",
        "Quote",
        "",
        "Keya",
        "KeyЯ",
        "DigitX",
        "Numpad-",
        "F",
        "F001",
        "F+1",
        "F65536",
        "F-2",
        "\0",
        "Ctrl+",
        "Unknown",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    keys.extend(('A'..='Z').map(|c| format!("Key{c}")));
    keys.extend((0..10).flat_map(|i| [format!("Digit{i}"), format!("Numpad{i}")]));
    keys.extend((0..=25).map(|i| format!("F{i}")));
    for key in keys {
        for prefix in [
            "",
            "Ctrl+",
            "Alt+",
            "Shift+",
            "Ctrl+Shift+",
            "Ctrl+Alt+",
            "Alt+Shift+",
            "Ctrl+Alt+Shift+",
            "Shift+Ctrl+",
            "Ctrl+Ctrl+",
            "Meta+",
            "++",
        ] {
            let code = format!("{prefix}{key}");
            assert_eq!(bind(&code), reference::bind(&code), "{code}");
            assert_eq!(virtual_key(&code), reference::virtual_key(&code), "{code}");
        }
    }
    assert_eq!(bind("Ctrl+Shift+F10").unwrap(), Bind { vk: 0x79, mods: 5 });
    assert_eq!(virtual_key("KeyV"), Ok(0x56));
    assert!(virtual_key("Ctrl+KeyV").is_err());
    assert!(virtual_key("ArrowUp").is_err());
}
