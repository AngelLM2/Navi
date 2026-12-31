//! What the hands do, seen from a thread of its own: while a program takes its time to say what is in it, a press
//! would be seen late, and out of its order.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_F2, VK_F5, VK_F12,
    VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RETURN, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};

use super::super::{Did, On};
use super::under::Ask;
use crate::windows as system;

/// Between one look at the hands and the next. A click takes longer than this.
const EVERY: Duration = Duration::from_millis(10);
/// A press this recent has not changed anything yet.
const PROMPT: Duration = Duration::from_millis(120);

/// By themselves, these do something in a program. No other key is asked about: what is written is nobody's
/// business until it is in its box.
const ALONE: [(VIRTUAL_KEY, &str); 7] = [
    (VK_RETURN, "enter"),
    (VK_SPACE, "space"),
    (VK_TAB, "tab"),
    (VK_DELETE, "delete"),
    (VK_F2, "f2"),
    (VK_F5, "f5"),
    (VK_F12, "f12"),
];
/// And these with Ctrl: they are asked about only while it is down.
const WITH_CTRL: &[u8] = b"ABCDFGHIKLNOPSTUVWXYZ";
/// These write nothing.
const HELD: [VIRTUAL_KEY; 5] = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];

/// When something was done, and in which window: by the time it is asked about, it may be gone.
#[derive(Clone)]
pub(super) struct Moment {
    pub when: Instant,
    pub window: isize,
    title: String,
}

impl Moment {
    fn at(x: i32, y: i32) -> Self {
        let window = system::window_at(x, y);
        Self { when: Instant::now(), window, title: system::title(system::handle(window)) }
    }

    fn in_front() -> Self {
        Self { when: Instant::now(), window: system::in_front(), title: String::new() }
    }

    /// Is what was there then still there?
    pub(super) fn stays(&self, x: i32, y: i32) -> bool {
        let now = Self::at(x, y);
        self.when.elapsed() < PROMPT || (now.window, &now.title) == (self.window, &self.title)
    }
}

pub(super) struct Hands {
    pub did: mpsc::Receiver<(Did, Moment)>,
    over: Arc<AtomicBool>,
}

impl Hands {
    /// `asks` gets each press at once, to know what it was on.
    pub(super) fn watch(asks: mpsc::Sender<Ask>) -> Self {
        let (tell, did) = mpsc::channel();
        let over = Arc::new(AtomicBool::new(false));
        let ends = over.clone();
        std::thread::spawn(move || {
            // Without it, the pointer is told in another measure where the screen is scaled.
            let _ = system::start_here_freely();
            let mut seen = Seen::default();
            // What came before was not for this.
            seen.look();
            while !ends.load(Ordering::Relaxed) {
                std::thread::sleep(EVERY);
                for (did, moment) in seen.look() {
                    let place = match &did {
                        Did::Mouse { x, y, .. } => Some(Some((*x, *y))),
                        Did::Keys { keys, .. } if matches!(keys.as_str(), "enter" | "space") => Some(None),
                        _ => None,
                    };
                    if let Some(place) = place {
                        // Without who answers, it is asked later.
                        let _ = asks.send(Ask { place, moment: moment.clone() });
                    }
                    if tell.send((did, moment)).is_err() {
                        return;
                    }
                }
            }
        });
        Self { did, over }
    }
}

impl Drop for Hands {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Seen {
    /// Which of the watched keys and buttons are down.
    down: Vec<(VIRTUAL_KEY, bool)>,
    /// When something last came from the keyboard or the mouse, and where the pointer was then.
    input: (u32, Option<(i32, i32)>),
    /// Ctrl was down the last time.
    had_ctrl: bool,
}

impl Seen {
    /// Pressed since the last time, also when it was let go in between; and whether it went up or down.
    fn came_down(&mut self, key: VIRTUAL_KEY) -> (bool, bool) {
        // SAFETY: it only asks about a key. The low bit is "pressed since the last time you asked".
        let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
        let is_down = state < 0;
        let was_down = match self.down.iter_mut().find(|(other, _)| *other == key) {
            Some((_, was)) => std::mem::replace(was, is_down),
            None => {
                self.down.push((key, is_down));
                false
            }
        };
        let came = !was_down && (is_down || state & 1 != 0);
        (came, came || was_down != is_down)
    }

    fn is_down(&self, key: VIRTUAL_KEY) -> bool {
        self.down.iter().any(|(other, is_down)| *other == key && *is_down)
    }

    /// What was done since the last time, in its order.
    fn look(&mut self) -> Vec<(Did, Moment)> {
        let mut did = Vec::new();
        // What came was one of these, and wrote nothing.
        let mut is_quiet = false;
        // SAFETY: a plain question about how the mouse is set.
        let is_swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        for (button, is_other) in [(VK_LBUTTON, is_swapped), (VK_RBUTTON, !is_swapped)] {
            let (came, changed) = self.came_down(button);
            is_quiet |= changed;
            if came && let Some((x, y)) = system::pointer() {
                did.push((Did::Mouse { x, y, other: is_other }, Moment::at(x, y)));
            }
        }
        for key in HELD {
            is_quiet |= self.came_down(key).1;
        }
        let [shift, ctrl, alt, win, other_win] = HELD.map(|key| self.is_down(key));
        let win = win || other_win;
        for (key, name) in ALONE {
            let (came, changed) = self.came_down(key);
            is_quiet |= changed && matches!(key, VK_RETURN | VK_TAB);
            // Alt and the letters with it are how some keyboards write; Shift and Enter is another line.
            if came && !alt && !win && !(shift && key == VK_RETURN) {
                let keys = if ctrl { format!("ctrl+{name}") } else { name.to_owned() };
                did.push((Did::Keys { keys, on: On::Nothing }, Moment::in_front()));
            }
        }
        let had_ctrl = std::mem::replace(&mut self.had_ctrl, ctrl);
        if !ctrl {
            self.down.retain(|(key, _)| !WITH_CTRL.iter().any(|letter| u16::from(*letter) == key.0));
        }
        for letter in WITH_CTRL.iter().filter(|_| ctrl) {
            let key = VIRTUAL_KEY(u16::from(*letter));
            let (came, _) = self.came_down(key);
            // The first answer may be about before, when nobody asked: then only one that is still down counts.
            if came && (had_ctrl || self.is_down(key)) && !alt && !win {
                let letter = char::from(*letter).to_ascii_lowercase();
                let keys = if shift { format!("ctrl+shift+{letter}") } else { format!("ctrl+{letter}") };
                did.push((Did::Keys { keys, on: On::Nothing }, Moment::in_front()));
            }
        }
        if self.has_typed() && !is_quiet && !win {
            did.push((Did::Typed, Moment::in_front()));
        }
        did
    }

    /// Something came, and the pointer is where it was: then it was a key.
    fn has_typed(&mut self) -> bool {
        let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: `last` is written during the call, and says its own size.
        if !unsafe { GetLastInputInfo(&raw mut last) }.as_bool() {
            return false;
        }
        let now = (last.dwTime, system::pointer());
        let before = std::mem::replace(&mut self.input, now);
        now.0 != before.0 && now.1 == before.1
    }
}
