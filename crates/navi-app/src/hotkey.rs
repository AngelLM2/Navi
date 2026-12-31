//! The keys that call Navi from anywhere, and those of the reading.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Down,
    Up,
}

/// What the keys are for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Which {
    /// Calls Navi, or sends it away.
    Navi,
    /// Reads the window aloud; then pauses, and goes on.
    Read,
    /// The keys for music that many keyboards have: they are Navi's only while it reads.
    Toggle,
    Back,
    Skip,
    /// Esc, while a voice speaks: it is for the voice, and not for the window it reads.
    Stop,
    /// In a lesson, to the next step and back to the one before: who learns has their hands in another window.
    Next,
    Before,
}

const OF_MUSIC: [(Which, Code); 3] = [
    (Which::Toggle, Code::MediaPlayPause),
    (Which::Back, Code::MediaTrackPrevious),
    (Which::Skip, Code::MediaTrackNext),
];

/// Kept only while a lesson is on: “próximo” and “voltar”. With the arrows, Windows puts the window on one side.
pub const OF_A_LESSON: [(Which, &str); 2] = [(Which::Next, "Win+Alt+P"), (Which::Before, "Win+Alt+V")];

type Known = Arc<Mutex<BTreeMap<u32, Which>>>;

pub struct Hotkeys {
    manager: Option<GlobalHotKeyManager>,
    current: BTreeMap<Which, HotKey>,
    /// The same, for the system's thread: it only tells the id.
    known: Known,
}

impl Hotkeys {
    /// `pressed` is called from the system's own thread.
    pub fn new(pressed: impl Fn(Which, Press) + Send + Sync + 'static) -> Self {
        let known = Known::default();
        let of = known.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            let Some(which) = lock(&of).get(&event.id).copied() else { return };
            pressed(
                which,
                match event.state {
                    HotKeyState::Pressed => Press::Down,
                    HotKeyState::Released => Press::Up,
                },
            );
        }));
        Self { manager: GlobalHotKeyManager::new().ok(), current: BTreeMap::new(), known }
    }

    /// Takes these keys. The old ones are let go only when the new ones are ours.
    pub fn take(&mut self, which: Which, keys: &str) -> Result<(), String> {
        let wanted = parse(keys)?;
        if self.current.iter().any(|(other, taken)| *other != which && *taken == wanted) {
            return Err(format!("{keys} já é outro atalho do Navi. Escolha outro."));
        }
        self.register(which, wanted, keys)
    }

    fn register(&mut self, which: Which, wanted: HotKey, keys: &str) -> Result<(), String> {
        if self.current.get(&which) == Some(&wanted) {
            return Ok(());
        }
        let manager = self.manager.as_ref().ok_or("O sistema não deixou o Navi usar atalhos.")?;
        manager
            .register(wanted)
            .map_err(|_| format!("{keys} já é o atalho de outro programa. Escolha outro nos ajustes."))?;
        self.let_go(which);
        self.current.insert(which, wanted);
        lock(&self.known).insert(wanted.id(), which);
        Ok(())
    }

    pub fn let_go(&mut self, which: Which) {
        let Some(old) = self.current.remove(&which) else { return };
        lock(&self.known).remove(&old.id());
        if let Some(manager) = &self.manager {
            // Not ours to give back any more is as good as given back.
            let _ = manager.unregister(old);
        }
    }

    pub fn take_the_escape(&mut self, on: bool) {
        if on {
            // Without it, the reading sees that it was pressed; and so does the window.
            let _ = self.register(Which::Stop, HotKey::new(None, Code::Escape), "");
        } else {
            self.let_go(Which::Stop);
        }
    }

    pub fn take_the_lesson_keys(&mut self, on: bool) {
        for (which, keys) in OF_A_LESSON {
            if on {
                // Another program may have them: the buttons are still there.
                let _ = self.take(which, keys);
            } else {
                self.let_go(which);
            }
        }
    }

    pub fn take_the_music_keys(&mut self, on: bool) {
        for (which, code) in OF_MUSIC {
            if on {
                // Another program may have them: the buttons and the other keys are still there.
                let _ = self.register(which, HotKey::new(None, code), "");
            } else {
                self.let_go(which);
            }
        }
    }
}

fn lock(known: &Known) -> MutexGuard<'_, BTreeMap<u32, Which>> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A key alone would stop working in every other program; only the F keys may come alone.
fn parse(keys: &str) -> Result<HotKey, String> {
    let keys = keys.trim();
    // What people call it, and what the library does.
    let named: Vec<&str> = keys
        .split('+')
        .map(str::trim)
        .map(|key| if ["win", "windows"].contains(&key.to_lowercase().as_str()) { "Super" } else { key })
        .collect();
    let hotkey = HotKey::from_str(&named.join("+"))
        .map_err(|_| format!("Não entendi o atalho “{keys}”. Um exemplo: Ctrl+Shift+Space."))?;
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
    let only_shift = hotkey.mods.is_empty() || hotkey.mods == Modifiers::SHIFT;
    if only_shift && !is_function {
        return Err("Use Ctrl, Alt ou a tecla Windows junto, para não atrapalhar a digitação.".to_owned());
    }
    Ok(hotkey)
}

#[cfg(test)]
mod tests {
    use navi_core::data::settings::{Access, DEFAULT_HOTKEY};

    use super::*;

    #[test]
    fn keys_that_would_break_typing_are_refused() {
        for keys in ["A", "Shift+A", "Space", "", "Ctrl+", "banana", "Win"] {
            assert!(parse(keys).is_err(), "{keys}");
        }
        for keys in [DEFAULT_HOTKEY, &Access::default().hotkey, "Alt+N", "F9", " ctrl+alt+k ", "Super+J", "windows+j"] {
            assert!(parse(keys).is_ok(), "{keys}");
        }
        assert!(OF_A_LESSON.iter().all(|(_, keys)| parse(keys).is_ok()));
        assert_eq!(parse("Win+J"), parse("Super+J"));
    }
}
