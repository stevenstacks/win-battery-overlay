//! Parser for hotkey text such as "Ctrl+Alt+B".

use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN,
};

/// Returns modifiers and a virtual key code. A hotkey needs a modifier.
pub fn parse(text: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in text.split('+') {
        let part = part.trim().to_ascii_lowercase();
        let modifier = match part.as_str() {
            "ctrl" | "control" => MOD_CONTROL,
            "alt" => MOD_ALT,
            "shift" => MOD_SHIFT,
            "win" | "super" => MOD_WIN,
            _ => {
                if key.replace(key_code(&part)?).is_some() {
                    return None;
                }
                continue;
            }
        };
        mods |= modifier;
    }
    (mods.0 != 0).then_some(())?;
    Some((mods, key?))
}

fn key_code(name: &str) -> Option<u32> {
    let bytes = name.as_bytes();
    match bytes {
        [c @ b'a'..=b'z'] => return Some(u32::from(c.to_ascii_uppercase())),
        [c @ b'0'..=b'9'] => return Some(u32::from(*c)),
        [b'f', rest @ ..] => {
            if let Some(n) = std::str::from_utf8(rest).ok().and_then(|s| s.parse::<u32>().ok()) {
                return (1..=24).contains(&n).then_some(0x6F + n);
            }
        }
        _ => {}
    }
    Some(match name {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "insert" => 0x2D,
        "delete" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hotkey() {
        assert_eq!(parse("Ctrl+Alt+B"), Some((MOD_CONTROL | MOD_ALT, u32::from(b'B'))));
    }

    #[test]
    fn case_and_spaces_do_not_matter() {
        assert_eq!(parse(" shift + WIN + f12 "), Some((MOD_SHIFT | MOD_WIN, 0x7B)));
        assert_eq!(parse("alt+7"), Some((MOD_ALT, u32::from(b'7'))));
        assert_eq!(parse("ctrl+PageUp"), Some((MOD_CONTROL, 0x21)));
    }

    #[test]
    fn bad_text_is_refused() {
        for text in
            ["", "B", "Ctrl", "Ctrl+", "Ctrl+A+B", "Ctrl+F25", "Ctrl+F0", "Ctrl+Foo", "Ctrl++B"]
        {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
