//! Keys by name, as people write them: "ctrl+shift+s".

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Ctrl,
    Alt,
    Shift,
    Win,
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Function(u8),
    Letter(char),
}

impl Key {
    fn is_modifier(self) -> bool {
        matches!(self, Self::Ctrl | Self::Alt | Self::Shift | Self::Win)
    }
}

/// The modifiers, and last the key they go with.
pub fn parse(text: &str) -> Result<Vec<Key>, String> {
    let mut keys = Vec::new();
    // "ctrl++" is Ctrl and the plus key.
    let text = text.trim();
    let (text, plus) = match text.strip_suffix("++") {
        Some(rest) => (rest, true),
        None if text == "+" => ("", true),
        None => (text, false),
    };
    for name in text.split('+').filter(|name| !(plus && name.is_empty())) {
        keys.push(one(name.trim())?);
    }
    if plus {
        keys.push(Key::Letter('+'));
    }
    let Some((last, before)) = keys.split_last() else { return Err("no key was given".to_owned()) };
    if before.iter().any(|key| !key.is_modifier()) {
        return Err("only one key at a time, with ctrl, alt, shift or win".to_owned());
    }
    // What Windows keeps for itself does nothing when sent, or locks the person out.
    if *last == Key::Delete && before.contains(&Key::Ctrl) && before.contains(&Key::Alt) {
        return Err("ctrl+alt+delete is only for the person".to_owned());
    }
    if *last == Key::Letter('l') && before == [Key::Win] {
        return Err("win+l would lock the computer".to_owned());
    }
    Ok(keys)
}

fn one(name: &str) -> Result<Key, String> {
    let lower = name.to_lowercase();
    Ok(match lower.as_str() {
        "ctrl" | "control" => Key::Ctrl,
        "alt" => Key::Alt,
        "shift" => Key::Shift,
        "win" | "windows" | "super" | "meta" | "cmd" => Key::Win,
        "enter" | "return" => Key::Enter,
        "esc" | "escape" => Key::Escape,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "insert" | "ins" => Key::Insert,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "page_up" | "pgup" => Key::PageUp,
        "pagedown" | "page_down" | "pgdn" => Key::PageDown,
        "up" | "arrowup" => Key::Up,
        "down" | "arrowdown" => Key::Down,
        "left" | "arrowleft" => Key::Left,
        "right" | "arrowright" => Key::Right,
        _ => {
            let mut letters = lower.chars();
            match (letters.next(), letters.as_str()) {
                (Some(letter), "") if !letter.is_whitespace() => Key::Letter(letter),
                (Some('f'), number) => match number.parse() {
                    Ok(number @ 1..=24) => Key::Function(number),
                    _ => return Err(format!("there is no key “{name}”")),
                },
                _ => return Err(format!("there is no key “{name}”")),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write() {
        assert_eq!(parse("ctrl+shift+S").expect("keys"), [Key::Ctrl, Key::Shift, Key::Letter('s')]);
        assert_eq!(parse(" Alt + F4 ").expect("keys"), [Key::Alt, Key::Function(4)]);
        assert_eq!(parse("ctrl++").expect("keys"), [Key::Ctrl, Key::Letter('+')]);
        assert_eq!(parse("+").expect("keys"), [Key::Letter('+')]);
        assert_eq!(parse("f").expect("keys"), [Key::Letter('f')]);
        assert_eq!(parse("win").expect("keys"), [Key::Win]);
        for wrong in ["", "banana", "a+b", "f99", "ctrl+alt+del", "win+l", "ctrl+"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
