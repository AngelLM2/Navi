//! Small windows that show something beside what the person is doing: the keyboard never goes to them.

use std::cell::Cell;
use std::rc::Rc;

use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, PhysicalSize};

use crate::desktop;

pub(super) struct Aside<W> {
    pub window: W,
    /// The mouse goes through it, to what is under it.
    through: bool,
    state: Rc<State>,
}

#[derive(Default)]
struct State {
    /// The system has it already. Until then it has no place to be.
    made: Cell<bool>,
    shown: Cell<bool>,
    corner: Cell<Option<[i32; 2]>>,
}

impl<W: ComponentHandle + 'static> Aside<W> {
    /// `window`: how it is made. How it will come to the screen is settled there already.
    pub(super) fn new(
        window: impl FnOnce() -> Result<W, slint::PlatformError>,
        through: bool,
    ) -> Result<Self, slint::PlatformError> {
        Ok(Self { window: desktop::quietly(window)?, through, state: Rc::default() })
    }

    /// Its corner on the screen, and how large it is, in the screen's pixels.
    pub(super) fn place(&self, corner: [i32; 2], [wide, high]: [i32; 2]) {
        let side = |pixels: i32| pixels.max(1).unsigned_abs();
        let size = PhysicalSize::new(side(wide), side(high));
        if self.window.window().size() != size {
            self.window.window().set_size(size);
        }
        if self.state.corner.replace(Some(corner)) != Some(corner) {
            self.window.window().with_winit_window(|window| put(window, corner));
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
                if let Some(corner) = state.corner.get() {
                    put(&window, corner);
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

fn put(window: &winit::window::Window, [left, top]: [i32; 2]) {
    window.set_outer_position(winit::dpi::PhysicalPosition::new(left, top));
}
