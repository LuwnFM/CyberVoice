package input

// Win32 virtual-key values. Only the overlay accepts navigation keys.
key_code :: proc "contextless" (key: string, radio: bool) -> u32 {
    if !radio {
        switch key {
        case "Insert": return 0x2d
        case "Home": return 0x24
        case "End": return 0x23
        case "Delete": return 0x2e
        case "PageUp": return 0x21
        case "PageDown": return 0x22
        case "ArrowUp": return 0x26
        case "ArrowDown": return 0x28
        case "ArrowLeft": return 0x25
        case "ArrowRight": return 0x27
        }
    }
    switch key {
    case "Space": return 0x20
    case "Backquote": return 0xc0
    case "Minus": return 0xbd
    case "Equal": return 0xbb
    case "Comma": return 0xbc
    case "Period": return 0xbe
    case "Slash": return 0xbf
    case "BracketLeft": return 0xdb
    case "BracketRight": return 0xdd
    case "Backslash": return 0xdc
    case "Semicolon": return 0xba
    case "Quote": return 0xde
    }
    if len(key) == 4 && key[:3] == "Key" && key[3] >= 'A' && key[3] <= 'Z' {
        return u32(key[3])
    }
    if len(key) == 6 && key[:5] == "Digit" && key[5] >= '0' && key[5] <= '9' {
        return u32(key[5])
    }
    if len(key) == 7 && key[:6] == "Numpad" && key[6] >= '0' && key[6] <= '9' {
        return 0x60 + u32(key[6]-'0')
    }
    if len(key) >= 2 && key[0] == 'F' {
        n: u32
        for i in 1..<len(key) {
            digit := key[i]
            if digit < '0' || digit > '9' { return 0 }
            n = 10*n + u32(digit-'0')
            if n > 24 { return 0 }
        }
        if n > 0 { return 0x70+n-1 }
    }
    return 0
}

// Low 16 bits hold VK, next three bits are Ctrl/Alt/Shift.
// Zero means an invalid key, bit 31 indicates a malformed modifier.
@(export)
cv_bind_v1 :: proc "c" (data: [^]u8, n: int, radio: u32) -> u32 {
    if n <= 0 { return 0 }
    code := string(data[:n])
    start := 0
    mods: u32
    for i in 0..<n {
        if code[i] != '+' { continue }
        if radio != 0 { return 0 }
        switch code[start:i] {
        case "Ctrl": mods |= 1
        case "Alt": mods |= 2
        case "Shift": mods |= 4
        case: return 1 << 31
        }
        start = i+1
    }
    vk := key_code(code[start:], radio != 0)
    if vk == 0 { return 0 }
    return vk | (mods << 16)
}
