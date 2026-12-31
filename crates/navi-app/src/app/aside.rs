//! Small windows that show something beside what the person is doing: the keyboard never goes to them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, PhysicalSize, Timer};

use crate::desktop;

pub(super) struct Aside<W> {
    pub window: W,
    /// The mouse goes through it, to what is under it.
    through: bool,
    state: Rc<State>,
}

/// Told where its corner went.
type Moved = Box<dyn Fn([i32; 2])>;

#[derive(Default)]
struct State {
    /// The system has it already. Until then it has no place to be.
    made: Cell<bool>,
    shown: Cell<bool>,
    /// Its corner on the screen, and how large it is, in the screen's pixels.
    place: Cell<Option<([i32; 2], [i32; 2])>>,
    moved: RefCell<Option<Moved>>,
}

impl<W: ComponentHandle + 'static> Aside<W> {
    /// `window`: how it is made. How it will come to the screen is settled there already.
    pub(super) fn new(
        window: impl FnOnce() -> Result<W, slint::PlatformError>,
        through: bool,
    ) -> Result<Self, slint::PlatformError> {
        let window = desktop::quietly(window)?;
        let state = Rc::<State>::default();
        let (weak, of) = (window.as_weak(), state.clone());
        window.window().on_winit_window_event(move |_, event| {
            match event {
                // The system makes it larger or smaller when it goes to another screen: it was right already.
                winit::event::WindowEvent::ScaleFactorChanged { .. } => {
                    let (weak, of) = (weak.clone(), of.clone());
                    Timer::single_shot(Duration::ZERO, move || {
                        if let (Some(window), Some((corner, size))) = (weak.upgrade(), of.place.get()) {
                            put(window.window(), corner, size);
                        }
                    });
                }
                winit::event::WindowEvent::Moved(to) => {
                    if let Some(moved) = of.moved.borrow().as_ref() {
                        moved([to.x, to.y]);
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
        Ok(Self { window, through, state })
    }

    pub(super) fn on_moved(&self, moved: impl Fn([i32; 2]) + 'static) {
        self.state.moved.replace(Some(Box::new(moved)));
    }

    /// The person has it by the mouse: it is not put back where it was, not even on another screen.
    pub(super) fn is_held(&self) {
        self.state.place.set(None);
    }

    pub(super) fn place(&self, corner: [i32; 2], size: [i32; 2]) {
        if self.state.place.replace(Some((corner, size))) != Some((corner, size)) {
            put(self.window.window(), corner, size);
        }
    }

    pub(super) fn show(&self) {
        if self.state.shown.replace(true) {
            return;
        }
        if self.state.made.get() {
            self.window.window().with_winit_window(|window| desktop::show_quietly(window, true));
            return;
        }
        // Without it, what it would show is not seen, and the rest goes on.
        if self.window.show().is_err() {
            return;
        }
        let (weak, state, through) = (self.window.as_weak(), self.state.clone(), self.through);
        let settled = slint::spawn_local(async move {
            let Some(shown) = weak.upgrade() else { return };
            if let Ok(window) = shown.window().winit_window().await {
                desktop::undress(&window);
                desktop::in_taskbar(&window, false);
                desktop::leave_the_keyboard(&window, through);
                state.made.set(true);
                if let Some((corner, size)) = state.place.get() {
                    put(shown.window(), corner, size);
                }
                desktop::show_quietly(&window, state.shown.get());
            }
        });
        debug_assert!(settled.is_ok(), "there is an event loop");
    }

    pub(super) fn hide(&self) {
        if self.state.shown.replace(false) && self.state.made.get() {
            self.window.window().with_winit_window(|window| desktop::show_quietly(window, false));
        }
    }

    #[cfg(test)]
    pub(super) fn is_shown(&self) -> bool {
        self.state.shown.get()
    }
}

/// First where it goes, and then how large it is there.
fn put(window: &slint::Window, [left, top]: [i32; 2], size: [i32; 2]) {
    window.with_winit_window(|window| {
        window.set_outer_position(winit::dpi::PhysicalPosition::new(left, top));
    });
    let [wide, high] = size.map(|side| side.max(1).unsigned_abs());
    window.set_size(PhysicalSize::new(wide, high));
}
