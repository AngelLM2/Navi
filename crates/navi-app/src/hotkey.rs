//! The keys that call Navi from anywhere.

use std::str::FromStr;

use global_hotkey::hotkey::{Code, HotKey};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Down,
    Up,
}

pub struct Hotkey {
    manager: Option<GlobalHotKeyManager>,
    current: Option<HotKey>,
}

impl Hotkey {
    /// `pressed` is called from the system's own thread.
    pub fn new(pressed: impl Fn(Press) + Send + Sync + 'static) -> Self {
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            pressed(match event.state {
                HotKeyState::Pressed => Press::Down,
                HotKeyState::Released => Press::Up,
            });
        }));
        Self { manager: GlobalHotKeyManager::new().ok(), current: None }
    }

    /// Takes these keys. The old ones are let go only when the new ones are ours.
    pub fn take(&mut self, keys: &str) -> Result<(), String> {
        let wanted = parse(keys)?;
        if self.current == Some(wanted) {
            return Ok(());
        }
        let manager = self.manager.as_ref().ok_or("O sistema não deixou o Navi usar atalhos.")?;
        manager
            .register(wanted)
            .map_err(|_| format!("{keys} já é o atalho de outro programa. Escolha outro nos ajustes."))?;
        if let Some(old) = self.current.replace(wanted) {
            // Not ours to give back any more is as good as given back.
            let _ = manager.unregister(old);
        }
        Ok(())
    }
}

/// A key alone would stop working in every other program; only the F keys may come alone.
fn parse(keys: &str) -> Result<HotKey, String> {
    let hotkey = HotKey::from_str(keys.trim())
        .map_err(|_| format!("Não entendi o atalho “{}”. Um exemplo: Ctrl+Shift+Space.", keys.trim()))?;
    let is_function = matches!(
        hotkey.key,
        Code::F1
            | Code::F2
            | Code::F3
            | Code::F4
            | Code::F5
            | Code::F6
            | Code::F7
            | Code::F8
            | Code::F9
            | Code::F10
            | Code::F11
            | Code::F12
    );
    let only_shift = hotkey.mods.is_empty() || hotkey.mods == global_hotkey::hotkey::Modifiers::SHIFT;
    if only_shift && !is_function {
        return Err("Use Ctrl, Alt ou a tecla Windows junto, para não atrapalhar a digitação.".to_owned());
    }
    Ok(hotkey)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_would_break_typing_are_refused() {
        for keys in ["A", "Shift+A", "Space", "", "Ctrl+", "banana"] {
            assert!(parse(keys).is_err(), "{keys}");
        }
        for keys in [navi_core::data::settings::DEFAULT_HOTKEY, "Alt+N", "F9", " ctrl+alt+k ", "Super+J"] {
            assert!(parse(keys).is_ok(), "{keys}");
        }
    }
}
