//! What is in front on Windows. It asks little, because browsers pay for each answer. The address bar is found by
//! pointing to where it is, above the page, and then only what it says is asked. Going from the window down to it
//! is a trap: even to be skipped, the page is asked what it is, and from then on Chrome gets the whole of it ready
//! for who cannot see, at each change. That was measured: a third of a core and 65 MB, in a heavy page.
#![allow(unsafe_code)]

use std::time::{Duration, Instant};

use uiautomation::patterns::UIValuePattern;
use uiautomation::types::Point;
use uiautomation::{UIAutomation, UIElement};
use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible};

use super::{Front, Kind, Sights};
use crate::windows as system;

/// The address bar: of Chrome and the others made of it, and of Firefox.
const OMNIBOX: &str = "OmniboxViewViews";
const URLBAR: &str = "urlbar-input";
/// Where its middle may be, from the top of the window and from the left: under the tabs, in the first place, and
/// at the top for who has them on the side. In pixels of a common screen.
const DOWN: &[i32] = &[60, 52, 68, 44, 76, 36, 84, 28, 20, 92, 100];
const ALONG: &[(i32, i32)] = &[(2, 5), (3, 5), (1, 4)];
/// A window without one, like a video in the whole screen, is not searched again before this. In the beginning it is
/// sooner: the browser may be still opening.
const TRIES: [Duration; 4] =
    [Duration::from_secs(1), Duration::from_secs(3), Duration::from_secs(8), Duration::from_secs(20)];
/// What is longer than this was not made to be pasted by hand.
const LONGEST_COPY: usize = 8192;

pub(super) struct WindowsSights {
    automation: UIAutomation,
    /// Of the browser that was last in front.
    bar: Option<(isize, UIElement)>,
    /// Where it was not found, when, and how many times.
    without: Option<(isize, Instant, usize)>,
}

impl WindowsSights {
    pub(super) fn new() -> Result<Self, String> {
        system::start_here_freely()?;
        let automation = UIAutomation::new_direct().map_err(|error| error.to_string())?;
        Ok(Self { automation, bar: None, without: None })
    }

    fn find_bar(&self, window: isize) -> Option<UIElement> {
        let area = system::area_of(window)?;
        let pages = system::pages_in(window);
        // It has them and does not say where: better not to look than to touch one.
        if pages.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
        let pages = pages.unwrap_or_default();
        let by = |pixels: i32| pixels * system::dots_of(window) / 96;
        for down in DOWN {
            let y = area.top + by(*down);
            for (part, of) in ALONG {
                let x = area.left + (area.right - area.left) * part / of;
                // Something else may be over it, like the character.
                let is_in_a_page = pages.iter().any(|page| page.holds(x, y, 0));
                if is_in_a_page || system::window_at(x, y) != window {
                    continue;
                }
                let Ok(there) = self.automation.element_from_point(Point::new(x, y)) else { continue };
                let is_it = there.get_classname().is_ok_and(|class| class == OMNIBOX)
                    || there.get_automation_id().is_ok_and(|id| id == URLBAR);
                if is_it {
                    return Some(there);
                }
                break;
            }
        }
        None
    }

    fn bar_of(&mut self, window: isize) -> Option<UIElement> {
        if let Some((of, bar)) = &self.bar
            && *of == window
            && bar.get_process_id().is_ok()
        {
            return Some(bar.clone());
        }
        let times = self.without.filter(|(of, ..)| *of == window).map_or(0, |(.., times)| times);
        if times > 0
            && self.without.is_some_and(|(_, when, _)| when.elapsed() < TRIES[(times - 1).min(TRIES.len() - 1)])
        {
            return None;
        }
        let bar = self.find_bar(window);
        self.without = bar.is_none().then(|| (window, Instant::now(), times + 1));
        self.bar = bar.map(|bar| (window, bar));
        self.bar.as_ref().map(|(_, bar)| bar.clone())
    }
}

impl Sights for WindowsSights {
    fn front(&mut self) -> Front {
        let window = system::in_front();
        let handle = system::handle(window);
        if window == 0 || system::is_passed_through(handle) {
            return Front::Passing;
        }
        let title = system::title(handle);
        let app = system::program_of(handle).unwrap_or_default();
        let kind = kind_of(handle, &app, &title);
        Front::Window { window, app, title, kind }
    }

    fn is_there(&mut self, window: isize) -> bool {
        system::area_of(window).is_some()
    }

    fn address(&mut self, window: isize) -> Option<String> {
        let bar = self.bar_of(window)?;
        // What is being written is not where they are.
        if bar.has_keyboard_focus().unwrap_or(false) {
            return None;
        }
        bar.get_pattern::<UIValuePattern>().and_then(|pattern| pattern.get_value()).ok()
    }

    fn copied(&mut self) -> Option<String> {
        /// `CF_UNICODETEXT`.
        const TEXT: u32 = 13;
        // SAFETY: the clipboard is closed before leaving, and its text is only read while it is open and locked, up to
        // the size that the system gives for it.
        unsafe {
            OpenClipboard(None).ok()?;
            let text = GetClipboardData(TEXT).ok().and_then(|data| {
                let memory = HGLOBAL(data.0);
                let letters = GlobalLock(memory).cast::<u16>();
                if letters.is_null() {
                    return None;
                }
                let most = (GlobalSize(memory) / size_of::<u16>()).min(LONGEST_COPY);
                let all = std::slice::from_raw_parts(letters, most);
                let text = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(most)]);
                let _ = GlobalUnlock(memory);
                Some(text)
            });
            let _ = CloseClipboard();
            text
        }
    }

    fn programs(&mut self) -> Vec<String> {
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: `add` gets this very vector back, only during the call. What fails leaves it shorter.
        unsafe {
            let _ = EnumWindows(Some(system::add), LPARAM(&raw mut windows as isize));
            windows.retain(|window| IsWindowVisible(*window).as_bool());
        }
        windows.into_iter().filter_map(system::program_of).collect()
    }
}

fn kind_of(window: HWND, app: &str, title: &str) -> Kind {
    /// The dialog of the Windows key and R is a plain one, of Windows' own program.
    const RUN: &[&str] = &["executar", "run", "ejecutar"];
    const TERMINALS: &[&str] = &["windowsterminal", "powershell", "pwsh", "cmd", "conhost", "openconsole"];
    const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "chromium"];
    let app = app.to_lowercase();
    match () {
        () if BROWSERS.contains(&app.as_str()) => Kind::Browser,
        () if TERMINALS.contains(&app.as_str()) => Kind::Terminal,
        () if app == "explorer"
            && RUN.contains(&title.to_lowercase().as_str())
            && system::class_of(window) == "#32770" =>
        {
            Kind::Run
        }
        () => Kind::Other,
    }
}
