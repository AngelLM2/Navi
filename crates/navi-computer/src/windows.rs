//! The hands on Windows: UI Automation to read, SendInput to act, the Start menu's own list to open apps.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use uiautomation::patterns::{
    UIExpandCollapsePattern, UIInvokePattern, UISelectionItemPattern, UITextPattern, UITextRange, UITogglePattern,
    UIValuePattern,
};
use uiautomation::types::{Handle, Point, TreeScope, UIProperty};
use uiautomation::{UIAutomation, UIElement};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Com::{
    COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetUBound, SafeArrayUnaccessData};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::IUIAutomationTextRange;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_INSERT, VK_LBUTTON, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT,
    VK_OEM_MINUS, VK_OEM_PLUS, VK_PRIOR, VK_RBUTTON, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    VkKeyScanW,
};
use windows::Win32::UI::Magnification::{MagGetFullscreenTransform, MagInitialize, MagUninitialize};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW, GetClientRect,
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW, SM_CXSCREEN, SM_CYSCREEN,
    SMTO_ABORTIFHUNG, SW_HIDE, SW_RESTORE, SW_SHOWNA, SW_SHOWNORMAL, SendMessageTimeoutW, SetCursorPos,
    SetForegroundWindow, SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    WINDOW_DISPLAY_AFFINITY, WM_MOUSEWHEEL, WS_EX_TOOLWINDOW, WindowFromPoint,
};
use windows::core::{BOOL, HSTRING, PWSTR, w};

use crate::keys::Key;
use crate::reading::Area;
use crate::{Button, Element, Focus, Hands, Shot, Size, WindowInfo};

/// Kinds that hold others and say nothing themselves.
const ONLY_HOLDERS: &[&str] = &["Pane", "Group", "Custom", "Window", "Separator", "Thumb", "ScrollBar", "TitleBar"];
const NOTCH: i32 = 120;

pub(crate) struct WindowsHands {
    automation: UIAutomation,
    /// The window the person was in, before Navi's.
    window: HWND,
    elements: Vec<UIElement>,
    /// Of the person, that it knows of.
    escapes: u64,
}

impl WindowsHands {
    pub(crate) fn new() -> Result<Self, String> {
        start_here()?;
        let automation = UIAutomation::new_direct().map_err(|error| error.to_string())?;
        let mut hands = Self { automation, window: HWND::default(), elements: Vec::new(), escapes: 0 };
        hands.look_who_is_in_front();
        hands.stopped();
        Ok(hands)
    }

    /// Remembers the window in front, unless it is Navi's own.
    fn look_who_is_in_front(&mut self) -> HWND {
        // SAFETY: it takes nothing and may give a null window, which is checked.
        let front = unsafe { GetForegroundWindow() };
        if !front.is_invalid() && !is_ours(front) && !is_shell(front) {
            self.window = front;
        }
        front
    }

    /// The person's window, in front again (Navi was, if they just answered it).
    fn go_there(&mut self) -> Result<HWND, String> {
        let front = self.look_who_is_in_front();
        // SAFETY: asking about any window is fine, even one that is gone.
        if !unsafe { IsWindow(Some(self.window)) }.as_bool() {
            return Err("there is no active window: open one, or use switch_to_window".to_owned());
        }
        if front != self.window {
            bring_to_front(self.window)?;
        }
        // Windows drops, without a word, what is sent to a program with more rights.
        if !can_reach(self.window) {
            return Err("that program runs as administrator, and Windows does not let Navi use it".to_owned());
        }
        Ok(self.window)
    }

    /// Does `act` at a place, with Navi's window out of the way if it is over it.
    fn uncovered<T>(&self, x: i32, y: i32, act: impl FnOnce() -> T) -> T {
        // SAFETY: plain questions and orders about windows; a null window answers false.
        let over = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
        if over.is_invalid() || !is_ours(over) {
            return act();
        }
        unsafe {
            let _ = ShowWindow(over, SW_HIDE);
        }
        std::thread::sleep(Duration::from_millis(60));
        let done = act();
        std::thread::sleep(Duration::from_millis(60));
        unsafe {
            let _ = ShowWindow(over, SW_SHOWNA);
        }
        done
    }
}

impl Hands for WindowsHands {
    fn window(&mut self) -> Result<WindowInfo, String> {
        self.look_who_is_in_front();
        let window = self.window;
        // SAFETY: asking about any window is fine, even one that is gone.
        if unsafe { IsWindow(Some(window)) }.as_bool() {
            Ok(info(window))
        } else {
            Err("there is no active window".to_owned())
        }
    }

    fn windows(&mut self) -> Result<Vec<WindowInfo>, String> {
        let mut found: Vec<HWND> = Vec::new();
        // SAFETY: `add` gets this very vector back, only during the call.
        unsafe { EnumWindows(Some(add), LPARAM(&raw mut found as isize)) }.map_err(|error| error.to_string())?;
        Ok(found.into_iter().filter(|window| is_for_people(*window)).map(info).collect())
    }

    fn switch_to(&mut self, window: isize) -> Result<(), String> {
        let window = HWND(window as *mut c_void);
        bring_to_front(window)?;
        self.window = window;
        Ok(())
    }

    fn is_there(&mut self, window: isize) -> bool {
        // SAFETY: it takes nothing.
        unsafe { GetForegroundWindow() }.0 as isize == window
    }

    fn elements(&mut self) -> Result<Vec<Element>, String> {
        let window = self.go_there()?;
        let read = || -> uiautomation::Result<(Vec<UIElement>, Vec<Element>)> {
            let wanted = self.automation.create_cache_request()?;
            for property in [
                UIProperty::Name,
                UIProperty::ControlType,
                UIProperty::IsEnabled,
                UIProperty::IsOffscreen,
                UIProperty::IsPassword,
                UIProperty::ValueValue,
                UIProperty::IsKeyboardFocusable,
            ] {
                wanted.add_property(property)?;
            }
            let root = self.automation.element_from_handle(Handle::from(window))?;
            let all = root.find_all_build_cache(
                TreeScope::Descendants,
                &self.automation.get_control_view_condition()?,
                &wanted,
            )?;
            Ok(all
                .into_iter()
                .filter(|element| !element.is_cached_offscreen().unwrap_or(false))
                .filter_map(|element| describe(&element).map(|described| (element, described)))
                .unzip())
        };
        let (elements, described) = read().map_err(|error| error.to_string())?;
        self.elements = elements;
        Ok(described)
    }

    fn press(&mut self, element: usize, button: Button, times: u32) -> Result<(), String> {
        self.go_there()?;
        let element = self.elements.get(element).cloned().ok_or("there is no such element")?;
        let gone = "it is no longer there: use read_window again";
        // Asking for something new tells whether it still exists.
        element.get_process_id().map_err(|_| gone)?;
        if let Ok(Some(point)) = element.get_clickable_point() {
            let (x, y) = (point.get_x(), point.get_y());
            if self.uncovered(x, y, || belongs_to(x, y, self.window)) {
                return self.click(x, y, button, times);
            }
        }
        // Under another window, or with no place of its own: used without the mouse.
        if button != Button::Left {
            return Err("it cannot be clicked where it is: scroll to it, or use look_at_screen".to_owned());
        }
        let used = if let Ok(pattern) = element.get_pattern::<UIInvokePattern>() {
            pattern.invoke()
        } else if let Ok(pattern) = element.get_pattern::<UITogglePattern>() {
            pattern.toggle()
        } else if let Ok(pattern) = element.get_pattern::<UISelectionItemPattern>() {
            pattern.select()
        } else if let Ok(pattern) = element.get_pattern::<UIExpandCollapsePattern>() {
            pattern.expand()
        } else {
            return Err("something is over it: scroll to it, or use look_at_screen".to_owned());
        };
        used.map_err(|error| error.to_string())
    }

    fn name_of(&mut self, element: usize) -> Option<String> {
        self.elements.get(element)?.get_name().ok()
    }

    fn area_of(&mut self, element: usize) -> Option<Area> {
        let element = self.elements.get(element)?;
        let place = element.get_bounding_rectangle().ok()?;
        let area =
            Area { left: place.get_left(), top: place.get_top(), right: place.get_right(), bottom: place.get_bottom() };
        // A menu that is open may be larger than its window.
        let is_out = element.is_offscreen().unwrap_or(false);
        (!is_out && area.width() > 0 && area.height() > 0).then_some(area)
    }

    fn pressed(&mut self) -> Option<(i32, i32)> {
        // SAFETY: it only asks about the two buttons. The low bit is "pressed since the last time you asked".
        let states = [VK_LBUTTON, VK_RBUTTON].map(|button| unsafe { GetAsyncKeyState(i32::from(button.0)) });
        if states.iter().all(|state| *state & 1 == 0 && *state >= 0) {
            return None;
        }
        pointer()
    }

    fn shot(&mut self, whole_screen: bool) -> Result<Shot, String> {
        let window = self.go_there()?;
        if !whole_screen {
            return picture_of(window);
        }
        let mut place = RECT::default();
        // SAFETY: `place` is written during the call.
        unsafe { GetWindowRect(window, &raw mut place) }.map_err(|error| error.to_string())?;
        let middle = (i32::midpoint(place.left, place.right), i32::midpoint(place.top, place.bottom));
        let monitor = xcap::Monitor::from_point(middle.0, middle.1).map_err(failed)?;
        let (left, top) = (monitor.x().map_err(failed)?, monitor.y().map_err(failed)?);
        let ours = our_windows();
        hide_from_pictures(&ours, WDA_EXCLUDEFROMCAPTURE);
        std::thread::sleep(Duration::from_millis(50));
        let image = monitor.capture_image();
        hide_from_pictures(&ours, WDA_NONE);
        Ok(Shot { image: image.map_err(failed)?, left, top })
    }

    fn name_at(&mut self, x: i32, y: i32) -> Option<String> {
        let found = self.uncovered(x, y, || self.automation.element_from_point(Point::new(x, y))).ok()?;
        let walker = self.automation.get_control_view_walker().ok()?;
        let mut names = Vec::new();
        let mut element = found;
        // An icon or a label inside a button: the button says what it does.
        for level in 0..5 {
            let name = element.get_name().ok()?;
            let is_pressed = element.get_pattern::<UIInvokePattern>().is_ok()
                || element.get_pattern::<UITogglePattern>().is_ok()
                || element.get_pattern::<UISelectionItemPattern>().is_ok();
            if !name.trim().is_empty() && !names.contains(&name) && (level == 0 || is_pressed) {
                names.push(name);
            }
            if is_pressed {
                return Some(names.join(" / "));
            }
            match walker.get_parent(&element) {
                Ok(parent) => element = parent,
                Err(_) => break,
            }
        }
        // Nothing to press here: a drawing, a page's empty place.
        Some(if names.is_empty() { "(nada que se aperte)".to_owned() } else { names.join(" / ") })
    }

    fn click(&mut self, x: i32, y: i32, button: Button, times: u32) -> Result<(), String> {
        self.go_there()?;
        let (down, up) = match button {
            Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        };
        self.uncovered(x, y, || {
            // SAFETY: it only moves the pointer.
            unsafe { SetCursorPos(x, y) }.map_err(|error| error.to_string())?;
            std::thread::sleep(Duration::from_millis(30));
            let events: Vec<INPUT> = (0..times).flat_map(|_| [mouse(down, 0), mouse(up, 0)]).collect();
            send(&events)
        })
    }

    fn scroll(&mut self, at: Option<(i32, i32)>, right: i32, down: i32) -> Result<(), String> {
        let window = self.go_there()?;
        let (x, y) = match at {
            Some(place) => place,
            None => {
                let mut place = RECT::default();
                // SAFETY: `place` is written during the call.
                unsafe { GetWindowRect(window, &raw mut place) }.map_err(|error| error.to_string())?;
                (i32::midpoint(place.left, place.right), i32::midpoint(place.top, place.bottom))
            }
        };
        self.uncovered(x, y, || {
            // SAFETY: it only moves the pointer.
            unsafe { SetCursorPos(x, y) }.map_err(|error| error.to_string())?;
            let (event, notch) = if down != 0 {
                (MOUSEEVENTF_WHEEL, -down.signum() * NOTCH)
            } else {
                (MOUSEEVENTF_HWHEEL, right.signum() * NOTCH)
            };
            send(&[mouse(event, notch)])?;
            std::thread::sleep(Duration::from_millis(15));
            Ok(())
        })
    }

    fn resize(&mut self, larger: bool) -> Result<(), String> {
        let window = self.go_there()?;
        let place = area_of(window.0 as isize).ok_or("that window is not in sight")?;
        let (x, y) = (i32::midpoint(place.left, place.right), i32::midpoint(place.top, place.bottom));
        self.uncovered(x, y, || {
            // SAFETY: it only moves the pointer.
            unsafe { SetCursorPos(x, y) }.map_err(|error| error.to_string())?;
            send(&[
                keyboard(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
                mouse(MOUSEEVENTF_WHEEL, if larger { NOTCH } else { -NOTCH }),
                keyboard(VK_CONTROL, KEYEVENTF_KEYUP),
            ])
        })
    }

    fn magnify(&mut self, to: Size) -> Result<f32, String> {
        let before = magnified().0;
        let key = match to {
            Size::Larger => VK_OEM_PLUS,
            Size::Smaller if before > 1.0 => VK_OEM_MINUS,
            Size::Normal if before > 1.0 => VK_ESCAPE,
            _ => return Ok(before),
        };
        if key == VK_ESCAPE {
            press_our_escape(&[VK_LWIN, key])?;
        } else {
            press_all(&[VK_LWIN, key])?;
        }
        // The first time, it has to open; and then it gets there little by little.
        let mut last = before;
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(80));
            let now = magnified().0;
            if (now - before).abs() > 0.01 && (now - last).abs() < 0.001 {
                return Ok(now);
            }
            last = now;
        }
        // At its largest already; or this Windows does not have it.
        if before > 1.0 { Ok(before) } else { Err("the Windows Magnifier did not open".to_owned()) }
    }

    fn magnified(&mut self) -> f32 {
        magnified().0
    }

    fn focus(&mut self) -> Focus {
        let Ok(window) = self.go_there() else { return Focus::default() };
        let mut focus =
            Focus { window: title(window), app: program_of(window).unwrap_or_default(), ..Focus::default() };
        let mut read = || -> uiautomation::Result<()> {
            let element = self.automation.get_focused_element()?;
            let kind = format!("{:?}", element.get_control_type()?);
            focus.password = element.is_password()?;
            focus.name = element.get_name()?;
            focus.takes_text = matches!(kind.as_str(), "Edit" | "Document" | "ComboBox");
            focus.known = true;
            Ok(())
        };
        // What failed stays unknown, and is asked about.
        let _ = read();
        focus
    }

    fn write(&mut self, text: &str) -> Result<(), String> {
        self.go_there()?;
        let events: Vec<INPUT> = text
            .encode_utf16()
            .flat_map(|unit| [character(unit, KEYBD_EVENT_FLAGS(0)), character(unit, KEYEVENTF_KEYUP)])
            .collect();
        send(&events)?;
        // Some programs lose what comes all at once.
        std::thread::sleep(Duration::from_millis(8));
        Ok(())
    }

    fn keys(&mut self, keys: &[Key]) -> Result<(), String> {
        self.go_there()?;
        let mut codes = Vec::new();
        for key in keys {
            match code(*key)? {
                (code, false) => codes.push(code),
                (code, true) => codes.extend([VK_SHIFT, code]),
            }
        }
        if keys.contains(&Key::Escape) {
            press_our_escape(&codes)?;
        } else {
            press_all(&codes)?;
        }
        Ok(())
    }

    fn apps(&mut self) -> Result<Vec<(String, String)>, String> {
        let list = || -> windows::core::Result<Vec<(String, String)>> {
            let mut apps = Vec::new();
            // SAFETY: COM was started in this thread, and `next` holds what each call writes.
            unsafe {
                let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
                let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
                loop {
                    let mut next = [None];
                    let mut count = 0;
                    items.Next(&mut next, Some(&raw mut count))?;
                    let Some(item) = next[0].take().filter(|_| count == 1) else { break };
                    if let (Ok(name), Ok(id)) =
                        (shell_name(&item, SIGDN_NORMALDISPLAY), shell_name(&item, SIGDN_PARENTRELATIVEPARSING))
                    {
                        apps.push((name, format!(r"shell:AppsFolder\{id}")));
                    }
                }
            }
            Ok(apps)
        };
        list().map_err(|error| format!("could not list the apps: {error}"))
    }

    fn open(&mut self, what: &str) -> Result<(), String> {
        let is_page = what.starts_with("https://") || what.starts_with("http://");
        // A page of Windows' own settings: it only shows it.
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let is_settings = what.strip_prefix("ms-settings:").is_some_and(|page| page.chars().all(plain));
        if !is_page && !is_settings && !what.starts_with(r"shell:AppsFolder\") && !Path::new(what).exists() {
            return Err(format!("“{what}” does not exist"));
        }
        // SAFETY: the texts live through the call.
        let code = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
        // Above 32 it worked: a rule from Windows 3.
        if code.0 as usize > 32 {
            Ok(())
        } else {
            Err(format!("Windows did not open “{what}” (error {})", code.0 as usize))
        }
    }

    fn selection(&mut self) -> Option<String> {
        self.look_who_is_in_front();
        let element = self.automation.get_focused_element().ok()?;
        if element.is_password().unwrap_or(true) || element.get_process_id().ok()? == own_process() {
            return None;
        }
        let by_pattern = || -> uiautomation::Result<String> {
            let ranges = element.get_pattern::<UITextPattern>()?.get_selection()?;
            let texts = ranges.iter().map(|range| range.get_text(-1)).collect::<uiautomation::Result<Vec<String>>>()?;
            Ok(texts.join("\n"))
        };
        by_pattern().ok().filter(|text| !text.is_empty()).or_else(|| selection_of_edit(&element))
    }

    fn stopped(&mut self) -> bool {
        escaped(&mut self.escapes)
    }

    fn wait(&mut self, milliseconds: u64) {
        std::thread::sleep(Duration::from_millis(milliseconds));
    }
}

/// What a new thread needs before it asks Windows for anything.
pub(crate) fn start_here() -> Result<(), String> {
    start_with(COINIT_APARTMENTTHREADED)
}

/// The same, and what it gets from Windows may be handed to another thread that began like this one.
pub(crate) fn start_here_freely() -> Result<(), String> {
    start_with(COINIT_MULTITHREADED)
}

fn start_with(apartment: COINIT) -> Result<(), String> {
    // SAFETY: both only set how this thread deals with the system.
    unsafe {
        // Places are real pixels on every monitor.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, apartment | COINIT_DISABLE_OLE1DDE).ok().map_err(|error| error.to_string())
    }
}

/// How many times the person pressed Esc, since Navi began to look. The system tells each of them only once,
/// to who asks first: here it is counted, for the hands and for the reading.
struct Escapes {
    count: u64,
    is_down: bool,
    /// Navi itself is pressing it: that stops nothing.
    is_ours: bool,
}

static ESCAPES: Mutex<Escapes> = Mutex::new(Escapes { count: 0, is_down: false, is_ours: false });

/// Did they press it since the last time this one asked? `seen` is what it knew then.
pub(crate) fn escaped(seen: &mut u64) -> bool {
    let mut escapes = lock(&ESCAPES);
    look_at_escape(&mut escapes);
    std::mem::replace(seen, escapes.count) != escapes.count
}

fn look_at_escape(escapes: &mut Escapes) {
    // SAFETY: it only asks about keys. The low bit is "pressed since the last time you asked".
    let state = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) };
    let escape = state(VK_ESCAPE);
    let was_pressed = escape & 1 != 0 || (escape < 0 && !escapes.is_down);
    escapes.is_down = escape < 0;
    // With the Windows key it is for the Magnifier.
    if was_pressed && !escapes.is_ours && state(VK_LWIN) >= 0 && state(VK_RWIN) >= 0 {
        escapes.count += 1;
    }
}

/// Presses keys with Esc among them, and it is not taken for the person's.
fn press_our_escape(codes: &[VIRTUAL_KEY]) -> Result<(), String> {
    let mut escapes = lock(&ESCAPES);
    // One that came before is theirs.
    look_at_escape(&mut escapes);
    escapes.is_ours = true;
    let pressed = press_all(codes);
    look_at_escape(&mut escapes);
    escapes.is_ours = false;
    pressed
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn pointer() -> Option<(i32, i32)> {
    let mut place = POINT::default();
    // SAFETY: `place` is written during the call.
    unsafe { GetCursorPos(&raw mut place) }.ok()?;
    Some((place.x, place.y))
}

/// The one the Magnifier counts from.
pub(crate) fn main_screen() -> Area {
    // SAFETY: plain questions, with a number for an answer.
    let (right, bottom) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    Area { left: 0, top: 0, right, bottom }
}

/// Moves the pointer as a hand does it: the Magnifier only follows that. Where it is then.
pub(crate) fn point_to((x, y): (i32, i32)) -> Option<(i32, i32)> {
    let screen = main_screen();
    let (x, y) = (x.clamp(0, screen.right - 1), y.clamp(0, screen.bottom - 1));
    let to = |x: i32| {
        let along = |at: i32, whole: i32| ((f64::from(at) + 0.5) * 65536.0 / f64::from(whole.max(1))) as i32;
        let place = MOUSEINPUT {
            dx: along(x, screen.right),
            dy: along(y, screen.bottom),
            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
            ..Default::default()
        };
        send(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: place } }])
    };
    // It goes where the pointer was in the move before.
    to(x).ok()?;
    std::thread::sleep(Duration::from_millis(12));
    to(if x > 0 { x - 1 } else { x + 1 }).ok()?;
    std::thread::sleep(Duration::from_millis(12));
    pointer()
}

/// How many times larger the Magnifier makes the screen, and the corner of what it shows of it.
pub(crate) fn magnified() -> (f32, i32, i32) {
    let (mut times, mut left, mut top) = (1.0, 0, 0);
    // SAFETY: the three are written during the call, between the two that go around it.
    let asked = unsafe {
        MagInitialize().as_bool() && {
            let asked = MagGetFullscreenTransform(&raw mut times, &raw mut left, &raw mut top).as_bool();
            let _ = MagUninitialize();
            asked
        }
    };
    if asked { (times, left, top) } else { (1.0, 0, 0) }
}

pub(crate) fn handle(window: isize) -> HWND {
    HWND(window as *mut c_void)
}

fn failed(error: xcap::XCapError) -> String {
    format!("the picture failed: {error}")
}

/// Of this window alone, whatever is over it.
pub(crate) fn picture_of(window: HWND) -> Result<Shot, String> {
    let id = window.0 as usize as u32;
    let found =
        xcap::Window::all().map_err(failed)?.into_iter().find(|other| other.id().is_ok_and(|other| other == id));
    // Never the whole screen instead: it would show what nobody chose to show.
    let found = found.ok_or("this window cannot be pictured")?;
    let (left, top) = (found.x().map_err(failed)?, found.y().map_err(failed)?);
    Ok(Shot { image: found.capture_image().map_err(failed)?, left, top })
}

pub(crate) fn is_open(window: isize) -> bool {
    // SAFETY: asking about any window is fine, even one that is gone.
    unsafe { IsWindow(Some(handle(window))) }.as_bool()
}

/// The window in front; 0 for the moment when there is none. Firefox, when another program opens a page in it,
/// leaves one there that nobody can see.
pub(crate) fn in_front() -> isize {
    // SAFETY: plain questions, and a null window is nobody's.
    unsafe {
        let front = GetForegroundWindow();
        if IsWindowVisible(front).as_bool() { front.0 as isize } else { 0 }
    }
}

/// The one that is over the others at this point.
pub(crate) fn window_at(x: i32, y: i32) -> isize {
    // SAFETY: a plain question about windows.
    root_of(unsafe { WindowFromPoint(POINT { x, y }) })
}

/// The window a thing is in, by the handle of any part of it.
pub(crate) fn root_of(part: HWND) -> isize {
    // SAFETY: a plain question about a window, which answers with none for one that is not there.
    unsafe { GetAncestor(part, GA_ROOT) }.0 as isize
}

/// What is inside its frame, on the screen; nothing if it is closed or put away.
pub(crate) fn area_of(window: isize) -> Option<Area> {
    let window = handle(window);
    let (mut inside, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: both are written during their calls. A window that is gone fails.
    unsafe {
        if IsIconic(window).as_bool() || !IsWindowVisible(window).as_bool() {
            return None;
        }
        GetClientRect(window, &raw mut inside).ok()?;
        ClientToScreen(window, &raw mut corner).ok().ok()?;
    }
    Some(Area { left: corner.x, top: corner.y, right: corner.x + inside.right, bottom: corner.y + inside.bottom })
}

/// Is this window what the person sees at this point? What is of Navi's own does not count: it is there
/// because of the window.
pub(crate) fn shows(window: isize, (x, y): (i32, i32)) -> bool {
    // SAFETY: plain questions about windows.
    let there = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    there.0 as isize == window || is_ours(there) || process_of(there) == process_of(handle(window))
}

/// Does it show pages, whole or in a part of it? Those get their text ready only when somebody asks.
pub(crate) fn has_pages(window: isize) -> bool {
    let is_of_pages = |window: HWND| {
        let class = class_of(window);
        class.starts_with("Chrome_") || class == "MozillaWindowClass"
    };
    let window = handle(window);
    let mut parts: Vec<HWND> = Vec::new();
    // SAFETY: as in `windows`. The answer of this one means nothing.
    let _ = unsafe { EnumChildWindows(Some(window), Some(add), LPARAM(&raw mut parts as isize)) };
    is_of_pages(window) || parts.into_iter().any(is_of_pages)
}

/// Where the pages are in a browser made of Chrome, each one a window inside the other: the one that is seen, and
/// what is open at its side. Nothing in a browser that draws them itself, like Firefox.
pub(crate) fn pages_in(window: isize) -> Option<Vec<Area>> {
    let window = handle(window);
    let mut parts: Vec<HWND> = Vec::new();
    // SAFETY: as in `windows`. The answer of this one means nothing.
    let _ = unsafe { EnumChildWindows(Some(window), Some(add), LPARAM(&raw mut parts as isize)) };
    let pages = parts.into_iter().filter(|part| class_of(*part) == "Chrome_RenderWidgetHostHWND");
    class_of(window).starts_with("Chrome_").then(|| pages.filter_map(|page| area_of(page.0 as isize)).collect())
}

/// How many dots there are in an inch, where this window is: 96 in a common screen.
pub(crate) fn dots_of(window: isize) -> i32 {
    // SAFETY: a plain question about a window, which answers with zero for one that is not there.
    match unsafe { GetDpiForWindow(handle(window)) } {
        0 => 96,
        dots => dots as i32,
    }
}

/// Another range over the same text. `clone` gives the same one again: moving it would move both.
pub(crate) fn copy_of(text: &UITextRange) -> uiautomation::Result<UITextRange> {
    let text: &IUIAutomationTextRange = text.as_ref();
    // SAFETY: a plain request to the program that has the text.
    Ok(unsafe { text.Clone() }?.into())
}

/// As if the wheel turned over this window, so many pixels, without the pointer going there.
pub(crate) fn wheel(window: isize, (x, y): (i32, i32), down: i32) -> bool {
    // Most programs go about a hundred pixels for each notch.
    let turn = (-down * NOTCH / 100).clamp(-30_000, 30_000);
    let two = |low: i32, high: i32| (low & 0xFFFF) | ((high & 0xFFFF) << 16);
    // SAFETY: a message of two numbers for the window; if it is gone, the call says so.
    unsafe {
        PostMessageW(
            Some(handle(window)),
            WM_MOUSEWHEEL,
            WPARAM(two(0, turn).cast_unsigned() as usize),
            LPARAM(two(x, y) as isize),
        )
    }
    .is_ok()
}

/// Where a piece of text is on the screen, a part for each line; what is out of sight may be left out.
pub(crate) fn areas_of(text: &UITextRange) -> Vec<Area> {
    let text: &IUIAutomationTextRange = text.as_ref();
    let mut areas = Vec::new();
    // SAFETY: the array is ours to destroy, and its numbers, four for each area, are only read while it is held.
    unsafe {
        let Ok(array) = text.GetBoundingRectangles() else { return areas };
        if array.is_null() {
            return areas;
        }
        let count = SafeArrayGetUBound(array, 1).ok().and_then(|last| usize::try_from(last + 1).ok()).unwrap_or(0);
        let mut numbers = std::ptr::null_mut();
        if count > 0 && SafeArrayAccessData(array, &raw mut numbers).is_ok() {
            for area in std::slice::from_raw_parts(numbers.cast::<f64>(), count).as_chunks::<4>().0 {
                let [left, top, wide, high] = area.map(|side| side.round() as i32);
                areas.push(Area { left, top, right: left + wide, bottom: top + high });
            }
            let _ = SafeArrayUnaccessData(array);
        }
        let _ = SafeArrayDestroy(array);
    }
    areas
}

/// The old text boxes of Windows do not tell their selection as the others do, but answer when asked where
/// it begins and ends.
fn selection_of_edit(element: &UIElement) -> Option<String> {
    const EM_GETSEL: u32 = 0x00B0;
    let window: HWND = element.get_native_window_handle().ok()?.into();
    let class = class_of(window).to_lowercase();
    if !class.contains("edit") {
        return None;
    }
    let mut packed = 0;
    // SAFETY: with no pointers given, it answers by its result alone. A window that hangs is not waited for.
    let answered = unsafe {
        SendMessageTimeoutW(window, EM_GETSEL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 200, Some(&raw mut packed))
    };
    let (start, end) = (packed & 0xFFFF, (packed >> 16) & 0xFFFF);
    // Past 65535 letters the two do not fit in the answer.
    if answered.0 == 0 || start >= end || end == 0xFFFF {
        return None;
    }
    let text = element.get_pattern::<UIValuePattern>().ok()?.get_value().ok()?;
    let letters: Vec<u16> = text.encode_utf16().collect();
    Some(String::from_utf16_lossy(letters.get(start..end.min(letters.len()))?))
}

/// What the model is told of an element; nothing for what is only a frame around others.
fn describe(element: &UIElement) -> Option<Element> {
    let kind = format!("{:?}", element.get_cached_control_type().ok()?);
    let name = element.get_cached_name().unwrap_or_default();
    let password = element.is_cached_password().unwrap_or(true);
    let value = if password {
        String::new()
    } else {
        element
            .get_cached_property_value(UIProperty::ValueValue)
            .ok()
            .and_then(|value| value.get_string().ok())
            .or_else(|| element.get_pattern::<UIValuePattern>().ok()?.get_value().ok())
            .unwrap_or_default()
    };
    let says_nothing = name.trim().is_empty() && value.trim().is_empty();
    let reachable = element.is_cached_keyboard_focusable().unwrap_or(false);
    if (says_nothing && !reachable) || (ONLY_HOLDERS.contains(&kind.as_str()) && (says_nothing || !reachable)) {
        return None;
    }
    let kind = if password && kind == "Edit" { "Password field".to_owned() } else { kind };
    Some(Element { kind, name, value, enabled: element.is_cached_enabled().unwrap_or(true) })
}

pub(crate) unsafe extern "system" fn add(window: HWND, found: LPARAM) -> BOOL {
    // SAFETY: `windows` passes its own vector, alive until EnumWindows returns.
    unsafe { (*(found.0 as *mut Vec<HWND>)).push(window) };
    BOOL(1)
}

/// The window that somebody is in, when what is in front is only passing by, like a notification.
pub(crate) fn the_one_behind(is_passing: impl Fn(HWND) -> bool) -> Option<HWND> {
    let mut windows: Vec<HWND> = Vec::new();
    // SAFETY: as in `windows`. They come from the front to the back; what fails leaves the list shorter.
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut windows as isize));
        windows
            .into_iter()
            .find(|window| is_for_people(*window) && !IsIconic(*window).as_bool() && !is_passing(*window))
    }
}

pub(crate) fn is_open_still(window: isize) -> bool {
    let window = handle(window);
    // SAFETY: plain questions, fine to ask of a window that is gone.
    unsafe { IsWindow(Some(window)).as_bool() && !IsIconic(window).as_bool() }
}

/// The ones Alt+Tab would show.
fn is_for_people(window: HWND) -> bool {
    // SAFETY: plain questions about a window.
    unsafe {
        IsWindowVisible(window).as_bool()
            && GetWindow(window, GW_OWNER).is_err()
            && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            && !is_ours(window)
            && !is_cloaked(window)
            && !title(window).is_empty()
    }
}

pub(crate) fn class_of(window: HWND) -> String {
    let mut letters = [0; 64];
    // SAFETY: the buffer is written up to its size.
    let count = unsafe { GetClassNameW(window, &mut letters) };
    String::from_utf16_lossy(&letters[..usize::try_from(count).unwrap_or(0)])
}

/// The desktop and the taskbar: the person passes through them, and is not in them.
pub(crate) fn is_shell(window: HWND) -> bool {
    let class = class_of(window);
    matches!(
        class.as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "Progman" | "WorkerW"
    ) || class.starts_with("TopLevelWindowForOverflow")
}

/// Navi's own, the taskbar, the desktop, the Start menu: people go through them to get somewhere, and where
/// that is matters, not the way.
pub(crate) fn is_passed_through(window: HWND) -> bool {
    const SHELL: &[&str] =
        &["searchhost", "startmenuexperiencehost", "shellexperiencehost", "shellhost", "searchapp", "textinputhost"];
    is_ours(window)
        || is_shell(window)
        || program_of(window).is_some_and(|app| SHELL.contains(&app.to_lowercase().as_str()))
}

/// There, but not shown: a Store app put to sleep, a window of another desktop.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is what this attribute writes, and its size is given.
    let asked =
        unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32) };
    asked.is_ok() && cloaked != 0
}

/// Whether the window's program has no more rights than Navi. One that has does not even say so.
pub(crate) fn can_reach(window: HWND) -> bool {
    // SAFETY: a handle to this very process needs no closing.
    let ours = is_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false);
    // SAFETY: the handle is closed before leaving.
    let theirs = unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_of(window)) else {
            return ours;
        };
        let elevated = is_elevated(process);
        let _ = CloseHandle(process);
        elevated
    };
    ours || theirs == Some(false)
}

fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    // SAFETY: `elevation` is what is asked for, with its size, and the token is closed.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &raw mut token).ok()?;
        let asked = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &raw mut size,
        );
        let _ = CloseHandle(token);
        asked.ok()?;
    }
    Some(elevation.TokenIsElevated != 0)
}

pub(crate) fn own_process() -> u32 {
    // SAFETY: it takes nothing and cannot fail.
    unsafe { GetCurrentProcessId() }
}

pub(crate) fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` is written during the call.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
    process
}

pub(crate) fn is_ours(window: HWND) -> bool {
    process_of(window) == own_process()
}

fn our_windows() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: as in `windows`. What fails leaves the list shorter.
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&raw mut found as isize));
        found.retain(|window| is_ours(*window) && IsWindowVisible(*window).as_bool());
    }
    found
}

fn hide_from_pictures(windows: &[HWND], how: WINDOW_DISPLAY_AFFINITY) {
    for window in windows {
        // SAFETY: it only marks our own windows. On an old Windows 10 it fails and Navi shows: no harm.
        let _ = unsafe { SetWindowDisplayAffinity(*window, how) };
    }
}

pub(crate) fn title(window: HWND) -> String {
    let mut letters = [0; 512];
    // SAFETY: the buffer is written up to its size.
    let count = unsafe { GetWindowTextW(window, &mut letters) };
    String::from_utf16_lossy(&letters[..usize::try_from(count).unwrap_or(0)])
}

fn info(window: HWND) -> WindowInfo {
    let app = program_of(window).unwrap_or_default();
    WindowInfo { id: window.0 as isize, title: title(window), app, process: process_of(window) }
}

pub(crate) fn program_of(window: HWND) -> Option<String> {
    let mut path = [0; 1024];
    let mut size = path.len() as u32;
    // SAFETY: the handle is closed before leaving, and `path` is written up to `size`.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_of(window)).ok()?;
        let asked = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &raw mut size);
        let _ = CloseHandle(process);
        asked.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..size as usize]);
    Some(Path::new(&path).file_stem()?.to_string_lossy().into_owned())
}

fn bring_to_front(window: HWND) -> Result<(), String> {
    // SAFETY: plain orders about windows; what is refused is seen below.
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        for _ in 0..3 {
            if SetForegroundWindow(window).as_bool() {
                std::thread::sleep(Duration::from_millis(80));
            } else {
                // Windows lets only who had the last input do it. A key that does nothing is an input.
                const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
                let _ = send(&[keyboard(NOTHING, KEYBD_EVENT_FLAGS(0)), keyboard(NOTHING, KEYEVENTF_KEYUP)]);
                std::thread::sleep(Duration::from_millis(30));
                let _ = SetForegroundWindow(window);
                std::thread::sleep(Duration::from_millis(80));
            }
            if GetForegroundWindow() == window {
                return Ok(());
            }
        }
    }
    Err("Windows did not let that window come to the front".to_owned())
}

/// Is the window `wanted` (or something of its program, like a menu) what is at this place?
fn belongs_to(x: i32, y: i32, wanted: HWND) -> bool {
    // SAFETY: plain questions about windows.
    let there = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    there == wanted || process_of(there) == process_of(wanted)
}

fn shell_name(item: &IShellItem, kind: SIGDN) -> windows::core::Result<String> {
    // SAFETY: the text is ours to read once and to free.
    unsafe {
        let text = item.GetDisplayName(kind)?;
        let name = text.to_string();
        CoTaskMemFree(Some(text.0 as *const c_void));
        Ok(name?)
    }
}

/// The key, and whether this keyboard needs Shift for it.
fn code(key: Key) -> Result<(VIRTUAL_KEY, bool), String> {
    let code = match key {
        Key::Ctrl => VK_CONTROL,
        Key::Alt => VK_MENU,
        Key::Shift => VK_SHIFT,
        Key::Win => VK_LWIN,
        Key::Enter => VK_RETURN,
        Key::Escape => VK_ESCAPE,
        Key::Tab => VK_TAB,
        Key::Space => VK_SPACE,
        Key::Backspace => VK_BACK,
        Key::Delete => VK_DELETE,
        Key::Insert => VK_INSERT,
        Key::Home => VK_HOME,
        Key::End => VK_END,
        Key::PageUp => VK_PRIOR,
        Key::PageDown => VK_NEXT,
        Key::Up => VK_UP,
        Key::Down => VK_DOWN,
        Key::Left => VK_LEFT,
        Key::Right => VK_RIGHT,
        Key::Function(number) => VIRTUAL_KEY(VK_F1.0 + u16::from(number) - 1),
        Key::Letter(letter) => {
            let missing = || format!("this keyboard has no “{letter}” key");
            let unit = u16::try_from(u32::from(letter)).map_err(|_| missing())?;
            // SAFETY: it only looks a letter up in the keyboard's layout.
            let found = unsafe { VkKeyScanW(unit) };
            // -1 is none; 2 and 4 in the high byte would need Ctrl or Alt.
            if found == -1 || (found >> 8) & 6 != 0 {
                return Err(missing());
            }
            return Ok((VIRTUAL_KEY((found & 0xFF) as u16), (found >> 8) & 1 != 0));
        }
    };
    Ok((code, false))
}

/// Down in order, up in the other.
fn press_all(codes: &[VIRTUAL_KEY]) -> Result<(), String> {
    let down = codes.iter().map(|code| keyboard(*code, KEYBD_EVENT_FLAGS(0)));
    let up = codes.iter().rev().map(|code| keyboard(*code, KEYEVENTF_KEYUP));
    let events: Vec<INPUT> = down.chain(up).collect();
    send(&events)?;
    std::thread::sleep(Duration::from_millis(20));
    Ok(())
}

fn keyboard(code: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let extended =
        [VK_DELETE, VK_INSERT, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_LWIN];
    let flags = if extended.contains(&code) { flags | KEYEVENTF_EXTENDEDKEY } else { flags };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: code, dwFlags: flags, ..Default::default() } },
    }
}

fn character(unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wScan: unit, dwFlags: flags | KEYEVENTF_UNICODE, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    let mi = MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() };
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
}

fn send(events: &[INPUT]) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    // SAFETY: the events live through the call, and the size is theirs.
    let sent = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
    if sent as usize == events.len() {
        Ok(())
    } else {
        // A window of an administrator's program takes nothing from one that is not.
        Err("Windows blocked it: that window may belong to a program running as administrator".to_owned())
    }
}
