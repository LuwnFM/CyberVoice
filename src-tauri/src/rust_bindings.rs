use super::Bind;
pub fn bind(code: &str) -> Result<Bind, String> {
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
        "Insert" => 0x2d,
        "Home" => 0x24,
        "End" => 0x23,
        "Delete" => 0x2e,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "ArrowUp" => 0x26,
        "ArrowDown" => 0x28,
        "ArrowLeft" => 0x25,
        "ArrowRight" => 0x27,
        _ => virtual_key(key)?,
    };
    Ok(Bind { vk, mods })
}

pub fn virtual_key(code: &str) -> Result<u16, String> {
    let v = match code {
        "Space" => 0x20,
        "Backquote" => 0xc0,
        "Minus" => 0xbd,
        "Equal" => 0xbb,
        "Comma" => 0xbc,
        "Period" => 0xbe,
        "Slash" => 0xbf,
        "BracketLeft" => 0xdb,
        "BracketRight" => 0xdd,
        "Backslash" => 0xdc,
        "Semicolon" => 0xba,
        "Quote" => 0xde,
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
            0x60 + (code.as_bytes()[6] - b'0') as u16
        }
        _ => match code
            .strip_prefix('F')
            .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|n| n.parse::<u16>().ok())
        {
            Some(n @ 1..=24) => 0x70 + n - 1,
            _ => {
                return Err(
                    "Для чата выберите одну букву, цифру, знак, пробел или F-клавишу".into(),
                );
            }
        },
    };
    Ok(v)
}
