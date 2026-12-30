//! What depends on the system: where the window goes, its corners and edge, whether things move.

use slint::winit_030::winit::window::Window;

/// The top of the screen the person is on, in physical pixels.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub center: i32,
    pub top: i32,
    pub height: i32,
    pub scale: f32,
}

#[cfg(not(windows))]
mod system {
    use super::{Place, Window};

    pub fn dress(_window: &Window, _edge: slint::Color) {}

    pub fn place(window: &Window) -> Option<Place> {
        let monitor = window.current_monitor()?;
        let scale = monitor.scale_factor() as f32;
        let menu = (40.0 * scale) as i32;
        Some(Place {
            center: monitor.position().x + monitor.size().width as i32 / 2,
            top: monitor.position().y + menu,
            height: monitor.size().height as i32 - menu,
            scale,
        })
    }

    pub fn motion() -> bool {
        true
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::mem::size_of_val;

    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{COLORREF, HWND, POINT};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use windows::core::BOOL;

    use super::{Place, Window};

    fn handle(window: &Window) -> Option<HWND> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        }
    }

    fn set<T>(window: HWND, attribute: DWMWINDOWATTRIBUTE, value: &T) {
        // SAFETY: `value` lives through the call, and its size is the one given.
        // Windows 10 has neither of them: the window is square there, and that is fine.
        let _ = unsafe {
            DwmSetWindowAttribute(window, attribute, std::ptr::from_ref(value).cast(), size_of_val(value) as u32)
        };
    }

    /// Windows 11's round corners (and with them its shadow), and an edge in the rice's color.
    pub fn dress(window: &Window, edge: slint::Color) {
        if let Some(window) = handle(window) {
            let edge = COLORREF(u32::from_le_bytes([edge.red(), edge.green(), edge.blue(), 0]));
            set(window, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND);
            set(window, DWMWA_BORDER_COLOR, &edge);
        }
    }

    /// The monitor the pointer is on, without the taskbar.
    pub fn place(_window: &Window) -> Option<Place> {
        let mut pointer = POINT::default();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: every pointer is to a local that outlives its call, and `cbSize` is set as asked.
        unsafe {
            GetCursorPos(&mut pointer).ok()?;
            let monitor = MonitorFromPoint(pointer, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut info).ok().ok()?;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same).ok()?;
        }
        let area = info.rcWork;
        Some(Place {
            center: i32::midpoint(area.left, area.right),
            top: area.top,
            height: area.bottom - area.top,
            scale: dpi as f32 / 96.0,
        })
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

pub use system::{dress, motion, place};
