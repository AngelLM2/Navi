//! What depends on the system: where the window goes, its frame, whether things move.

use std::cell::Cell;

use slint::winit_030::winit::window::{Window, WindowAttributes};

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// The windows that are made meanwhile do not take the keyboard from who has it.
pub fn quietly<T>(make: impl FnOnce() -> T) -> T {
    QUIET.set(true);
    let made = make();
    QUIET.set(false);
    made
}

/// How each window of Navi's begins: out of the taskbar, and quiet if it is to be.
pub fn dress(attributes: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    let attributes =
        slint::winit_030::winit::platform::windows::WindowAttributesExtWindows::with_skip_taskbar(attributes, true);
    if QUIET.get() { attributes.with_active(false) } else { attributes }
}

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

    use std::time::Duration;

    use super::{Place, Window};

    pub fn undress(_window: &Window) {}

    pub fn place(window: &Window) -> Option<Place> {
        place_of(&window.current_monitor()?)
    }

    /// Here a window is needed to know of the screens.
    pub fn screen_at(_point: Option<[i32; 2]>) -> Option<Place> {
        None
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

    pub fn into_taskbar(window: &Window) {
        window.set_minimized(true);
    }

    /// Nobody is ever away, here: what waits for that waits for the person.
    pub fn away_for() -> Duration {
        Duration::ZERO
    }

    pub fn is_watching() -> bool {
        false
    }

    pub fn give_memory_back() {}

    pub fn show_quietly(window: &Window, shown: bool) {
        window.set_visible(shown);
    }

    pub fn leave_the_keyboard(window: &Window, through: bool) {
        // Here it is only for trying it out.
        let _ = window.set_cursor_hittest(!through);
    }

    pub fn text_size() -> f32 {
        1.0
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

    pub fn opens_guides(_on: bool) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::mem::size_of_val;
    use std::time::Duration;

    use slint::winit_030::winit::platform::windows::WindowExtWindows;
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWINDOWATTRIBUTE,
        DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW,
        RegSetKeyValueW,
    };
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, OpenInputDesktop,
    };
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::Shell::{
        QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
        SHChangeNotify, SHQueryUserNotificationState,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, SPI_GETCLIENTAREAANIMATION, SW_HIDE,
        SW_SHOWMINNOACTIVE, SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetForegroundWindow,
        SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, WS_EX_NOACTIVATE,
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

    pub fn place_at(_window: &Window, point: Option<[i32; 2]>) -> Option<Place> {
        screen_at(point)
    }

    /// The monitor this point is on, or the nearest; without a point, the pointer's.
    pub fn screen_at(point: Option<[i32; 2]>) -> Option<Place> {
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

    /// Only its button is left of it, and the keyboard stays with who has it.
    pub fn into_taskbar(window: &Window) {
        window.set_skip_taskbar(false);
        if let Some(window) = handle(window) {
            // SAFETY: it is a window of this program, in its own thread.
            let _ = unsafe { ShowWindow(window, SW_SHOWMINNOACTIVE) };
        }
    }

    /// For how long nobody has touched the keyboard or the mouse.
    pub fn away_for() -> Duration {
        let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: it writes one of these, whose size is given. Both clocks go around together.
        let gone =
            unsafe { GetLastInputInfo(&raw mut last).as_bool().then(|| GetTickCount().wrapping_sub(last.dwTime)) };
        Duration::from_millis(gone.unwrap_or_default().into())
    }

    /// A film, a game or a presentation has the whole screen: nothing should come over it.
    pub fn is_watching() -> bool {
        // SAFETY: it only asks.
        let state = unsafe { SHQueryUserNotificationState() };
        state.is_ok_and(|state| [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&state))
    }

    /// What is not being used now goes back to Windows, for other programs. What is needed again comes back by itself.
    pub fn give_memory_back() {
        // SAFETY: of this very process, whose handle needs no closing; these two values ask for just that.
        let _ = unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
    }

    /// Without giving it the keyboard, which the usual way of showing a window does.
    pub fn show_quietly(window: &Window, shown: bool) {
        if let Some(window) = handle(window) {
            // SAFETY: it is a window of this program, in its own thread.
            let _ = unsafe { ShowWindow(window, if shown { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
        }
    }

    /// A click in it does not take the keyboard from the window the person is in; or, if they go `through`
    /// it, clicks are not for it at all.
    pub fn leave_the_keyboard(window: &Window, through: bool) {
        // First: it writes the whole style again.
        let _ = window.set_cursor_hittest(!through);
        let Some(window) = handle(window) else { return };
        // SAFETY: it is a window of this program, in its own thread, and only one more trait is added to it.
        unsafe {
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
        }
    }

    /// How much larger the person made the texts of Windows (Settings > Accessibility > Text size).
    pub fn text_size() -> f32 {
        let (mut hundredths, mut size) = (100_u32, size_of::<u32>() as u32);
        // SAFETY: the number and its size are written during the call. Where nobody chose, nothing is there.
        let asked = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Accessibility"),
                w!("TextScaleFactor"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut hundredths).cast()),
                Some(&raw mut size),
            )
        };
        if asked.is_ok() { hundredths.clamp(100, 225) as f32 / 100.0 } else { 1.0 }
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
        if on {
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            return write_down(RUN, NAME, &format!("\"{}\" {}", program.display(), crate::QUIETLY));
        }
        // SAFETY: names that end in a zero, and live as long as the program.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }.ok().map_err(|error| error.message())
    }

    /// Of the person, and not of everybody who uses this computer.
    fn write_down(key: PCWSTR, name: PCWSTR, text: &str) -> Result<(), String> {
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: `wide` ends in a zero and lives through the call; its size is given in bytes.
        let done = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_SZ.0,
                Some(wide.as_ptr().cast()),
                (wide.len() * size_of::<u16>()) as u32,
            )
        };
        done.ok().map_err(|error| error.message())
    }

    fn written(key: PCWSTR, name: PCWSTR) -> Option<String> {
        let mut text = [0_u16; 1024];
        let mut size = size_of_val(&text) as u32;
        // SAFETY: it writes no more than `size` bytes, which is what `text` has.
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                RRF_RT_REG_SZ,
                None,
                Some(text.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        let length = (size as usize / size_of::<u16>()).saturating_sub(1);
        found.is_ok().then(|| String::from_utf16_lossy(text.get(..length).unwrap_or_default()))
    }

    /// The files of lessons open with this Navi, wherever it is now; or with nothing, as before it.
    pub fn opens_guides(on: bool) -> Result<(), String> {
        const FILES: PCWSTR = w!(r"Software\Classes\.aula");
        const KIND: PCWSTR = w!(r"Software\Classes\Navi.Aula");
        const ICON: PCWSTR = w!(r"Software\Classes\Navi.Aula\DefaultIcon");
        const OPENS: PCWSTR = w!(r"Software\Classes\Navi.Aula\shell\open\command");
        const ITSELF: PCWSTR = PCWSTR::null();
        let before = written(OPENS, ITSELF);
        if on {
            let program = std::env::current_exe().map_err(|error| error.to_string())?;
            let opens = format!("\"{}\" \"%1\"", program.display());
            if before.as_ref() == Some(&opens) && written(FILES, ITSELF).is_some() {
                return Ok(());
            }
            write_down(KIND, ITSELF, "Aula do Navi")?;
            write_down(ICON, ITSELF, &format!("\"{}\",0", program.display()))?;
            write_down(OPENS, ITSELF, &opens)?;
            write_down(FILES, ITSELF, "Navi.Aula")?;
        } else {
            if before.is_none() {
                return Ok(());
            }
            let is_navis = written(FILES, ITSELF).is_some_and(|kind| kind == "Navi.Aula");
            for key in [Some(KIND), is_navis.then_some(FILES)].into_iter().flatten() {
                // SAFETY: a name that ends in a zero, and lives as long as the program. What is under it is Navi's own.
                unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) }.ok().map_err(|error| error.message())?;
            }
        }
        // SAFETY: it only says that this changed, and takes nothing more for it.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        Ok(())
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
    away_for, front, give_front, give_memory_back, in_taskbar, into_taskbar, is_locked, is_watching,
    leave_the_keyboard, motion, opens_guides, place, place_at, screen_at, show_quietly, start_with_system,
    starts_with_system, text_size, undress,
};
