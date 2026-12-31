//! What depends on the system: where the window goes, its frame, whether things move.

use slint::winit_030::winit::window::Window;

/// The top of the screen the person is on, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub height: i32,
    pub scale: f32,
}

#[cfg(not(windows))]
mod system {
    use slint::winit_030::winit::monitor::MonitorHandle;

    use super::{Place, Window};

    pub fn undress(_window: &Window) {}

    pub fn place(window: &Window) -> Option<Place> {
        place_of(&window.current_monitor()?)
    }

    pub fn place_at(window: &Window, point: Option<[i32; 2]>) -> Option<Place> {
        let holds = |monitor: &MonitorHandle| {
            let (at, size) = (monitor.position(), monitor.size());
            point.is_some_and(|[x, y]| {
                (at.x..at.x + size.width as i32).contains(&x) && (at.y..at.y + size.height as i32).contains(&y)
            })
        };
        place_of(&window.available_monitors().find(holds).or_else(|| window.current_monitor())?)
    }

    fn place_of(monitor: &MonitorHandle) -> Option<Place> {
        let scale = monitor.scale_factor() as f32;
        let menu = (40.0 * scale) as i32;
        Some(Place {
            left: monitor.position().x,
            right: monitor.position().x + monitor.size().width as i32,
            top: monitor.position().y + menu,
            height: monitor.size().height as i32 - menu,
            scale,
        })
    }

    pub fn motion() -> bool {
        true
    }

    pub fn in_taskbar(_window: &Window, _shown: bool) {}

    pub fn show_quietly(window: &Window, shown: bool) {
        window.set_visible(shown);
    }

    pub type Front = Option<()>;

    pub fn front() -> Front {
        None
    }

    pub fn give_front(_front: Front) {}

    pub fn is_locked() -> bool {
        false
    }

    /// Nothing: it cannot, here.
    pub fn starts_with_system() -> Option<bool> {
        None
    }

    pub fn start_with_system(_on: bool) -> Result<(), String> {
        Err("só no Windows".to_owned())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::mem::size_of_val;

    use slint::winit_030::winit::platform::windows::WindowExtWindows;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE,
        DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenInputDesktop,
    };
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetForegroundWindow, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_SHOWNOACTIVATE,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow, ShowWindow, SystemParametersInfoW,
    };
    use windows::core::{BOOL, PCWSTR, w};

    use super::{Place, Window};

    fn handle(window: &Window) -> Option<HWND> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    fn set<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
        // SAFETY: `value` lives through the call, and its size is the one given.
        // Windows 10 has neither of them, and nothing to take off.
        let _ = unsafe {
            DwmSetWindowAttribute(window, attribute, std::ptr::from_ref(value).cast(), size_of_val(value) as u32)
        };
    }

    /// Without the corners and the edge Windows 11 gives: Navi draws its own, rounder.
    pub fn undress(window: &Window) {
        if let Some(window) = handle(window) {
            set(window, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_DONOTROUND);
            set(window, DWMWA_BORDER_COLOR, &DWMWA_COLOR_NONE);
        }
    }

    /// The monitor the pointer is on, without the taskbar.
    pub fn place(window: &Window) -> Option<Place> {
        place_at(window, None)
    }

    /// The monitor this point is on, or the nearest; without a point, the pointer's.
    pub fn place_at(_window: &Window, point: Option<[i32; 2]>) -> Option<Place> {
        let mut at = POINT::default();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: every pointer is to a local that outlives its call, and `cbSize` is set as asked.
        unsafe {
            match point {
                Some([x, y]) => at = POINT { x, y },
                None => GetCursorPos(&mut at).ok()?,
            }
            let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut info).ok().ok()?;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).ok()?;
        }
        let area = info.rcWork;
        Some(Place {
            left: area.left,
            right: area.right,
            top: area.top,
            height: area.bottom - area.top,
            scale: dpi as f32 / 96.0,
        })
    }

    pub fn in_taskbar(window: &Window, shown: bool) {
        window.set_skip_taskbar(!shown);
    }

    /// Without giving it the keyboard, which the usual way of showing a window does.
    pub fn show_quietly(window: &Window, shown: bool) {
        if let Some(window) = handle(window) {
            // SAFETY: it is a window of this program, in its own thread.
            let _ = unsafe { ShowWindow(window, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }
    }

    pub type Front = Option<HWND>;

    /// The window that has the keyboard.
    pub fn front() -> Front {
        // SAFETY: it takes nothing, and the handle is only given back to the system.
        let window = unsafe { GetForegroundWindow() };
        (!window.is_invalid()).then_some(window)
    }

    /// The first time, a window can only be shown in the way that gives it the keyboard.
    pub fn give_front(front: Front) {
        if let Some(window) = front {
            // SAFETY: a window that is gone by now is refused by the system. Then nothing changes.
            let _ = unsafe { SetForegroundWindow(window) };
        }
    }

    const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const NAME: PCWSTR = w!("Navi");

    /// Among the programs that Windows opens for this person.
    pub fn starts_with_system() -> Option<bool> {
        // SAFETY: only asks whether the value is there; no buffer is given.
        let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) };
        Some(found.is_ok())
    }

    pub fn start_with_system(on: bool) -> Result<(), String> {
        let done = if on {
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            let command = format!("\"{}\" {}", program.display(), crate::QUIETLY);
            let wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
            // SAFETY: `wide` ends in a zero and lives through the call; its size is given in bytes.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    NAME,
                    REG_SZ.0,
                    Some(wide.as_ptr().cast()),
                    (wide.len() * size_of::<u16>()) as u32,
                )
            }
        } else {
            // SAFETY: names that end in a zero, and live as long as the program.
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
        };
        done.ok().map_err(|error| error.message())
    }

    /// Nobody can be told from anybody else: the computer is locked, or asks for a password.
    pub fn is_locked() -> bool {
        // Programs may not open the desktop that has the keyboard then.
        // SAFETY: it only asks for a handle, which is closed right below and goes nowhere else.
        match unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) } {
            Ok(desktop) => {
                // SAFETY: the handle that was just opened. There is nothing to do if it does not close.
                let _ = unsafe { CloseDesktop(desktop) };
                false
            }
            Err(_) => true,
        }
    }

    /// Windows' "Animation effects".
    pub fn motion() -> bool {
        let mut on = BOOL(1);
        // SAFETY: this query writes one BOOL, and `on` is one.
        let asked = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut on).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        asked.is_err() || on.as_bool()
    }
}

pub use system::{
    front, give_front, in_taskbar, is_locked, motion, place, place_at, show_quietly, start_with_system,
    starts_with_system, undress,
};
