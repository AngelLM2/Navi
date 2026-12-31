//! Small windows that show something beside what the person is doing: the keyboard never goes to them.

use std::cell::{Cell, RefCell};
use std::ops::Deref;
use std::rc::Rc;
use std::time::Duration;

use navi_computer::reading::Area;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, PhysicalSize, Timer, TimerMode};

use crate::desktop;

/// Between a bar and the end of the screen.
const FROM_THE_FOOT: f32 = 22.0;
/// After it is held, the bar is the person's for this long; and for this long after it last moved.
const HELD: Duration = Duration::from_secs(5);
const STOPPED_MOVING: Duration = Duration::from_millis(400);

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

/// One that stays at the foot of the screen, in the middle, until the person drags it somewhere else.
pub(super) struct Bar<W> {
    aside: Aside<W>,
    /// Where they dragged it to: it stays there while Navi is open.
    dragged: Cell<Option<Area>>,
    moving: Timer,
}

impl<W> Deref for Bar<W> {
    type Target = Aside<W>;

    fn deref(&self) -> &Self::Target {
        &self.aside
    }
}

/// On the edge of two screens, it is where its middle is.
pub(super) fn middle_of(area: &Area) -> [i32; 2] {
    [i32::midpoint(area.left, area.right), i32::midpoint(area.top, area.bottom)]
}

impl<W: ComponentHandle + 'static> Bar<W> {
    pub(super) fn new(window: impl FnOnce() -> Result<W, slint::PlatformError>) -> Result<Self, slint::PlatformError> {
        Ok(Self { aside: Aside::new(window, false)?, dragged: Cell::default(), moving: Timer::default() })
    }

    /// The person took it by the mouse.
    pub(super) fn drag(&self) {
        self.moving.start(TimerMode::SingleShot, HELD, || {});
        self.aside.is_held();
        self.aside.window.window().with_winit_window(|window| window.drag_window());
    }

    /// While it is dragged, and only then, where it goes is where it stays.
    pub(super) fn moved(&self, [left, top]: [i32; 2]) {
        if self.moving.running() {
            let size = self.aside.window.window().size();
            let (right, bottom) = (left + size.width as i32, top + size.height as i32);
            self.dragged.set(Some(Area { left, top, right, bottom }));
            self.moving.start(TimerMode::SingleShot, STOPPED_MOVING, || {});
        }
    }

    /// On the screen where `near` is. `free`: what it may not be over; then it goes to the top.
    pub(super) fn settle(
        &self,
        screen_at: impl Fn(Option<[i32; 2]>) -> Option<desktop::Place>,
        near: Option<Area>,
        free: Option<Area>,
        [wide, high]: [f32; 2],
    ) {
        if self.moving.running() {
            return;
        }
        let dragged = self.dragged.get();
        let Some(screen) = screen_at(dragged.or(near).as_ref().map(middle_of)) else { return };
        let [wide, high, foot] = [wide, high, FROM_THE_FOOT].map(|side| (side * screen.scale).round() as i32);
        self.aside.place(corner_of(dragged, free, [wide, high], foot, screen), [wide, high]);
    }
}

fn corner_of(
    dragged: Option<Area>,
    free: Option<Area>,
    [wide, high]: [i32; 2],
    foot: i32,
    screen: desktop::Place,
) -> [i32; 2] {
    let bottom = screen.top + screen.height;
    let corner = match dragged {
        // Where the person dragged it to, it stays, with its foot where it was, and whole on the screen.
        Some(Area { left, bottom: floor, .. }) => {
            [left.min(screen.right - wide).max(screen.left), (floor - high).min(bottom - high).max(screen.top)]
        }
        None => [i32::midpoint(screen.left, screen.right) - wide / 2, bottom - high - foot],
    };
    let [left, top] = corner;
    let is_over =
        free.is_some_and(|free| Area { left, top, right: left + wide, bottom: top + high }.inside(&free).is_some());
    if is_over {
        [left, if top > screen.top + screen.height / 2 { screen.top + foot } else { bottom - high - foot }]
    } else {
        corner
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_never_over_what_they_have_to_press() {
        let screen = desktop::Place { left: 0, right: 1440, top: 0, height: 860, scale: 1.0 };
        let at = |dragged, free| corner_of(dragged, free, [456, 76], 22, screen);
        assert_eq!(at(None, None), [492, 762], "at the foot");
        let button = |top| Some(Area { left: 600, top, right: 700, bottom: top + 30 });
        assert_eq!(at(None, button(300)), [492, 762]);
        assert_eq!(at(None, button(780)), [492, 22], "it goes to the top");
        let dragged = Some(Area { left: 500, top: 20, right: 956, bottom: 96 });
        assert_eq!((at(dragged, button(780)), at(dragged, button(40))), ([500, 20], [500, 762]));
        let out = Some(Area { left: 1300, top: -90, right: 1756, bottom: -14 });
        assert_eq!(at(out, None), [984, 0], "whole on the screen");
    }
}
