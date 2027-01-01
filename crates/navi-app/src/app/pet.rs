//! Navi when nobody is using it: the character in its corner. It sleeps, says what it is doing, and
//! becomes the window again when it is called.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use navi_computer::Pointed;
use navi_computer::reading::Area;
use navi_core::data::schedule::Moment;
use navi_core::data::settings::{Pet, Rest};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, LogicalSize, SharedString, Timer, TimerMode};
use tokio::sync::mpsc::UnboundedReceiver;

use super::aside::Aside;
use super::keeps::lock;
use super::{App, Failure, GAP, TALLEST, WIDTH};
use crate::ui::{Mood, PetView, PetWindow, PointWindow, Speech};
use crate::{desktop, view};

/// Between the character and the edges of the screen, when nobody has moved it.
const FROM_THE_EDGE: f32 = 26.0;
/// How often it sees whether it was forgotten, and whether a routine is due.
const LOOK: Duration = Duration::from_secs(5);
const STOPPED_MOVING: Duration = Duration::from_millis(400);
/// An answer stays in the balloon this long, and longer the longer it is.
const READING: Duration = Duration::from_secs(9);
const LONGEST_BALLOON: usize = 200;
/// From its corner to what it shows, and back.
const FLIGHT: Duration = Duration::from_millis(520);

pub(super) struct Corner {
    pub window: PetWindow,
    /// The system has the window already. From then on it is shown and hidden without the keyboard ever
    /// going to it: Navi may be typing somewhere at that very moment.
    made: Cell<bool>,
    shown: Cell<bool>,
    /// The last time the person did something here.
    used: Cell<Instant>,
    looking: Timer,
    balloon: Timer,
    moving: Timer,
    /// It got out of the way by itself in this answer.
    pub tucked: Cell<bool>,
    /// The window was dragged: it stays where it was left.
    pub dragged: Cell<bool>,
    /// The window's lower edge, in the screen's pixels, when it grows upwards.
    pub floor: Cell<Option<i32>>,
    said: RefCell<String>,
    /// Where it went to show something, away from its corner; and how it gets there and back.
    visiting: Cell<Option<[i32; 2]>>,
    flying: Timer,
    /// What it shows now, or is on its way to.
    showing: RefCell<Option<(Area, SharedString)>>,
    /// It came out only for that.
    came_out: Cell<bool>,
    /// It was over what is read aloud, and waits in the corner of the screen until that ends.
    gave_way: Cell<bool>,
    /// How it is when it is not showing anything.
    mood: Cell<Mood>,
    pub ring: Aside<PointWindow>,
}

impl Corner {
    pub fn new() -> Result<Self, slint::PlatformError> {
        Ok(Self {
            window: PetWindow::new()?,
            made: Cell::default(),
            shown: Cell::default(),
            used: Cell::new(Instant::now()),
            looking: Timer::default(),
            balloon: Timer::default(),
            moving: Timer::default(),
            tucked: Cell::default(),
            dragged: Cell::default(),
            floor: Cell::default(),
            said: RefCell::default(),
            visiting: Cell::default(),
            flying: Timer::default(),
            showing: RefCell::default(),
            came_out: Cell::default(),
            gave_way: Cell::default(),
            mood: Cell::default(),
            ring: Aside::new(PointWindow::new, true)?,
        })
    }
}

/// Where the window goes, in the screen's pixels, and how tall it may be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Opening {
    pub left: i32,
    /// Its upper edge stays here...
    pub top: i32,
    /// ...or its lower edge here, and it grows upwards.
    pub floor: Option<i32>,
    /// In the window's own measure.
    pub room: f32,
}

/// Close to the face, and whole on the screen however tall it gets.
fn opening(face: [i32; 2], size: [i32; 2], screen: desktop::Place) -> Opening {
    let room = (screen.height as f32 / screen.scale - 2.0 * GAP).min(TALLEST);
    let [gap, wide, tall] = [GAP, WIDTH, room].map(|side| (side * screen.scale) as i32);
    let at_left = face[0] + size[0] / 2 < i32::midpoint(screen.left, screen.right);
    let left = if at_left { face[0] } else { face[0] + size[0] - wide };
    let left = left.clamp(screen.left + gap, (screen.right - wide - gap).max(screen.left + gap));
    let (first, last) = (screen.top + gap, screen.top + screen.height - gap);
    if face[1] + size[1] / 2 < screen.top + screen.height / 2 {
        Opening { left, top: face[1].min(last - tall).max(first), floor: None, room }
    } else {
        let floor = (face[1] + size[1]).max(first + tall).min(last);
        Opening { left, top: floor - tall, floor: Some(floor), room }
    }
}

fn is_over([left, top]: [i32; 2], [wide, high]: [i32; 2], lines: &[Area]) -> bool {
    let face = Area { left, top, right: left + wide, bottom: top + high };
    lines.iter().any(|line| line.inside(&face).is_some())
}

/// Where the character stands to show something: beside it, without covering it, whole on the screen with
/// its balloon. `window`: how wide and tall it is with the balloon, and what is left around the face.
fn beside(shown: Area, size: [i32; 2], window: [i32; 3], screen: desktop::Place) -> [i32; 2] {
    let [wide, high, margin] = window;
    let gap = (10.0 * screen.scale) as i32;
    let (middle, bottom) = (i32::midpoint(screen.left, screen.right), screen.top + screen.height);
    // At its side, as high as it can be with the balloon still on the screen.
    let (highest, lowest) = (screen.top + high - size[1] - margin, bottom - size[1] - margin);
    let level = (i32::midpoint(shown.top, shown.bottom) - size[1] / 2).min(lowest).max(highest);
    // The balloon goes to the side with more room, and grows upwards.
    let around = |[x, y]: [i32; 2]| {
        let at_left = x + size[0] / 2 < middle;
        let left = if at_left { x - margin } else { x + size[0] + margin - wide };
        let floor = y + size[1] + margin;
        Area { left, top: floor - high, right: left + wide, bottom: floor }
    };
    let under = shown.bottom + gap + high - size[1] - margin;
    let places = [
        [shown.right + gap, level],
        [shown.left - gap - size[0], level],
        [shown.left, under],
        [shown.right - size[0], under],
        [shown.left, shown.top - gap - size[1]],
        [shown.right - size[0], shown.top - gap - size[1]],
    ];
    let fits = |place: &[i32; 2]| {
        let all = around(*place);
        let on_screen =
            all.left >= screen.left && all.right <= screen.right && all.top >= screen.top && all.bottom <= bottom;
        on_screen && all.inside(&shown).is_none()
    };
    // Something as large as the screen is shown from its corner.
    places.into_iter().find(fits).unwrap_or([screen.right - size[0] - gap, bottom - size[1] - gap])
}

/// The beginning of an answer, for a balloon.
fn in_short(text: &str) -> String {
    let text = view::spoken(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= LONGEST_BALLOON {
        return text;
    }
    let cut: String = text.chars().take(LONGEST_BALLOON).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(before, _)| before);
    format!("{}…", cut.trim_end_matches([',', '.', ';', ':']))
}

impl App {
    pub(super) fn listen_to_pet(self: &Rc<Self>) -> Result<(), Failure> {
        let pet = &self.corner.window;
        pet.on_open(self.then(App::show));
        pet.on_open_settings(self.then(|app| {
            app.show_the_conversation();
            app.window.set_settings_tab(-1);
            app.window.set_in_settings(true);
            app.show();
        }));
        pet.on_drag(self.then(|app| {
            app.touched();
            app.corner.moving.start(TimerMode::SingleShot, Duration::from_secs(60), || {});
            app.corner.window.window().with_winit_window(|window| window.drag_window());
        }));
        let fit = self.then(|app| app.place_pet());
        pet.on_fit(move |_, _| fit());
        let moved = self.with(|app, to: winit::dpi::PhysicalPosition<i32>| app.pet_moved([to.x, to.y]));
        let dropped = self.with(|app, path: PathBuf| app.dropped(&path));
        pet.window().on_winit_window_event(move |_, event| {
            match event {
                winit::event::WindowEvent::Moved(to) => moved(*to),
                winit::event::WindowEvent::DroppedFile(path) => dropped(path.clone()),
                _ => {}
            }
            EventResult::Propagate
        });

        let window = &self.window;
        window.on_mood_changed(self.with(|app, mood| {
            app.corner.mood.set(mood);
            if app.corner.visiting.get().is_none() {
                app.corner.window.set_mood(mood);
            }
        }));
        window.on_tuck(self.then(App::hide));
        window.on_pick_rest(self.with(|app, index: i32| {
            let rest = usize::try_from(index).ok().and_then(|index| Rest::ALL.get(index)).copied();
            app.change_pet(|pet| pet.rest = rest.unwrap_or_default());
        }));
        window.on_set_on_top(self.with(|app, on: bool| app.change_pet(|pet| pet.on_top = on)));
        window.on_pick_size(self.with(|app, index: i32| {
            let size = usize::try_from(index).ok().and_then(|index| Pet::SIZES.get(index)).copied();
            app.change_pet(|pet| pet.size = size.unwrap_or(pet.size));
        }));
        window.on_pick_sleeps(self.with(|app, index: i32| {
            let after = usize::try_from(index).ok().and_then(|index| Pet::SLEEPS.get(index)).copied();
            app.change_pet(|pet| pet.sleeps_after = after.unwrap_or(pet.sleeps_after));
        }));
        window.on_set_talks(self.with(|app, on: bool| app.change_pet(|pet| pet.talks = on)));
        window.on_set_on_taskbar(self.with(|app, on: bool| app.change_pet(|pet| pet.taskbar = on)));
        window.on_set_starts(self.with(|app, on: bool| {
            if let Err(why) = desktop::start_with_system(on) {
                app.window.set_notice(format!("Não consegui mudar isso no Windows: {why}").into());
            }
            app.show_pet_settings();
        }));
        self.show_pet_settings();
        Ok(())
    }

    /// Once there is an event loop.
    pub(super) fn watch(self: &Rc<Self>) {
        self.corner.looking.start(TimerMode::Repeated, LOOK, self.then(App::look_around));
    }

    fn change_pet(self: &Rc<Self>, change: impl FnOnce(&mut Pet)) {
        change(&mut self.settings.borrow_mut().pet);
        self.settings_changed();
        self.show_pet_settings();
        // The window is open, and goes to the taskbar or leaves it at once.
        self.window.window().with_winit_window(|window| desktop::in_taskbar(window, self.is_in_the_taskbar()));
    }

    pub(super) fn rests(&self) -> Rest {
        self.settings.borrow().pet.rest
    }

    pub(super) fn show_pet_settings(&self) {
        let settings = self.settings.borrow();
        let chosen = &settings.pet;
        let index = |at: Option<usize>| at.unwrap_or(0) as i32;
        let starts = desktop::starts_with_system();
        self.window.set_pet(PetView {
            rest: index(Rest::ALL.iter().position(|rest| *rest == chosen.rest)),
            on_top: chosen.on_top,
            size: index(Pet::SIZES.iter().position(|size| *size >= chosen.size).or(Some(Pet::SIZES.len() - 1))),
            sleeps: index(Pet::SLEEPS.iter().position(|after| *after == chosen.sleeps_after)),
            talks: chosen.talks,
            starts: starts == Some(true),
            can_start: starts.is_some(),
            on_taskbar: chosen.taskbar,
        });
        self.window.set_on_top(chosen.on_top);
        let pet = &self.corner.window;
        pet.set_on_top(chosen.on_top);
        pet.set_size(chosen.size.clamp(40, 240) as f32);
        pet.set_alone(settings.trust == navi_core::tools::Trust::Full);
        if !chosen.talks {
            pet.set_balloon(SharedString::new());
        }
        // The system shows a window again when it changes what it is.
        if self.corner.made.get() && !self.corner.shown.get() {
            let again = self.corner.window.as_weak();
            Timer::single_shot(Duration::from_millis(60), move || {
                if let Some(pet) = again.upgrade().filter(|pet| !pet.get_seen()) {
                    pet.window().with_winit_window(|window| desktop::show_quietly(window, false));
                }
            });
        }
    }

    /// The person is here: it wakes, and stays awake for a while.
    pub(super) fn touched(&self) {
        self.corner.used.set(Instant::now());
        self.corner.window.set_asleep(false);
    }

    pub(super) fn is_a_pet_now(&self) -> bool {
        self.corner.shown.get()
    }

    // ---- its place ----

    /// Comes out in its corner, without taking the keyboard from anyone.
    pub(super) fn show_pet(self: &Rc<Self>) {
        self.corner.shown.set(true);
        self.corner.window.set_look(self.window.get_look());
        self.make_pet();
        self.show_or_hide_pet();
    }

    pub(super) fn hide_pet(&self) {
        self.corner.shown.set(false);
        self.show_or_hide_pet();
        self.say_nothing();
    }

    fn show_or_hide_pet(&self) {
        let shown = self.corner.shown.get();
        if shown {
            self.place_pet();
        }
        self.corner.window.set_seen(shown);
        self.corner.window.window().with_winit_window(|window| desktop::show_quietly(window, shown));
    }

    /// Once. When Navi opens, if it is to be used: then nobody is typing yet.
    pub(super) fn make_pet(self: &Rc<Self>) {
        if self.corner.made.get() {
            return;
        }
        let front = desktop::front();
        let pet = &self.corner.window;
        pet.set_look(self.window.get_look());
        if pet.show().is_err() {
            return;
        }
        self.corner.made.set(true);
        let app = self.clone();
        let settled = slint::spawn_local(async move {
            if let Ok(window) = app.corner.window.window().winit_window().await {
                desktop::undress(&window);
                desktop::in_taskbar(&window, false);
                app.show_or_hide_pet();
                desktop::give_front(front);
            }
        });
        debug_assert!(settled.is_ok(), "there is an event loop");
    }

    /// Where the face is, and the screen it is on. Everything in the screen's pixels.
    fn face(&self) -> Option<([i32; 2], [i32; 2], desktop::Place)> {
        self.corner.visiting.get().map_or_else(|| self.home(), |there| self.face_at(Some(there)))
    }

    /// The same, when it is not showing anything anywhere: where the person left it, or the corner.
    fn home(&self) -> Option<([i32; 2], [i32; 2], desktop::Place)> {
        self.face_at(self.settings.borrow().pet.place.filter(|_| !self.corner.gave_way.get()))
    }

    fn face_at(&self, left_at: Option<[i32; 2]>) -> Option<([i32; 2], [i32; 2], desktop::Place)> {
        let screen =
            self.corner.window.window().with_winit_window(|window| desktop::place_at(window, left_at)).flatten()?;
        let wide = self.corner.window.get_size();
        let size = [wide * screen.scale, wide * 66.0 / 96.0 * screen.scale].map(|side| side.round() as i32);
        let edge = (FROM_THE_EDGE * screen.scale) as i32;
        let bottom = screen.top + screen.height;
        let place = left_at.unwrap_or([screen.right - size[0] - edge, bottom - size[1] - edge]);
        // A screen that was taken away leaves nobody outside.
        let place = [
            place[0].clamp(screen.left, (screen.right - size[0]).max(screen.left)),
            place[1].clamp(screen.top, (bottom - size[1]).max(screen.top)),
        ];
        Some((place, size, screen))
    }

    /// The window around the face changes with the balloon; the face stays where it is.
    fn place_pet(&self) {
        let pet = &self.corner.window;
        let Some((face, size, screen)) = self.face() else { return };
        let at_left = face[0] + size[0] / 2 < i32::midpoint(screen.left, screen.right);
        pet.set_at_left(at_left);
        let (wide, high) = (pet.get_wanted_width(), pet.get_wanted_height());
        let margin = (pet.get_margin() * screen.scale).round() as i32;
        let left =
            if at_left { face[0] - margin } else { face[0] + size[0] + margin - (wide * screen.scale).round() as i32 };
        let top = face[1] + size[1] + margin - (high * screen.scale).round() as i32;
        pet.window().with_winit_window(|window| {
            window.set_outer_position(winit::dpi::PhysicalPosition::new(left, top));
        });
        pet.window().set_size(LogicalSize::new(wide, high));
    }

    /// While it is dragged, and only then, where it goes is where it stays.
    fn pet_moved(self: &Rc<Self>, to: [i32; 2]) {
        if !self.corner.moving.running() {
            return;
        }
        let pet = &self.corner.window;
        let Some((_, size, screen)) = self.face() else { return };
        self.corner.gave_way.set(false);
        let margin = (pet.get_margin() * screen.scale).round() as i32;
        let (wide, high) = (pet.get_wanted_width() * screen.scale, pet.get_wanted_height() * screen.scale);
        let left = if pet.get_at_left() { to[0] + margin } else { to[0] + wide.round() as i32 - margin - size[0] };
        self.settings.borrow_mut().pet.place = Some([left, to[1] + high.round() as i32 - margin - size[1]]);
        let settled = self.then(|app| {
            app.place_pet();
            app.settings_changed();
        });
        self.corner.moving.start(TimerMode::SingleShot, STOPPED_MOVING, settled);
    }

    /// Where the window opens, to come out of the character.
    pub(super) fn beside_the_pet(&self) -> Option<Opening> {
        if self.rests() != Rest::Pet {
            return None;
        }
        let (face, size, screen) = self.home()?;
        Some(opening(face, size, self.in_its_size(screen)))
    }

    // ---- what it says ----

    /// `lasts`: until something else is said, or for as long as it takes to read.
    pub(super) fn say(&self, text: &str, lasts: bool) {
        if self.settings.borrow().pet.talks {
            self.balloon(text, lasts);
        }
    }

    pub(super) fn balloon(&self, text: &str, lasts: bool) {
        // Nothing takes the place of a warning.
        if !self.guarding.is_warning() {
            self.puts(text, lasts);
        }
    }

    pub(super) fn balloon_of_the_guard(&self, text: &str) {
        self.puts(text, true);
    }

    /// As it was before it had something serious to say.
    pub(super) fn calm_down(&self) {
        if self.corner.visiting.get().is_none() {
            self.corner.window.set_mood(self.corner.mood.get());
        }
    }

    fn puts(&self, text: &str, lasts: bool) {
        let text = in_short(text);
        self.corner.window.set_balloon(text.as_str().into());
        self.corner.said.replace(text.clone());
        if lasts {
            self.corner.balloon.stop();
        } else {
            let pet = self.corner.window.as_weak();
            let time = READING + Duration::from_millis(45) * text.chars().count() as u32;
            self.corner.balloon.start(TimerMode::SingleShot, time, move || {
                if let Some(pet) = pet.upgrade() {
                    pet.set_balloon(SharedString::new());
                }
            });
        }
    }

    pub(super) fn say_nothing(&self) {
        self.corner.balloon.stop();
        self.corner.window.set_balloon(SharedString::new());
    }

    /// These lines are being said: if it is over them, it goes to the corner.
    pub(super) fn give_way_to(self: &Rc<Self>, lines: &[Area]) {
        let corner = &self.corner;
        if corner.visiting.get().is_some() || corner.gave_way.get() || !corner.shown.get() {
            return;
        }
        let Some((from, size, _)) = self.face() else { return };
        if is_over(from, size, lines) {
            corner.gave_way.set(true);
            self.go_home(from);
        }
    }

    pub(super) fn take_its_place_again(self: &Rc<Self>) {
        let from = self.face();
        if self.corner.gave_way.replace(false)
            && self.corner.visiting.get().is_none()
            && let Some((from, _, _)) = from
        {
            self.go_home(from);
        }
    }

    fn go_home(self: &Rc<Self>, from: [i32; 2]) {
        let home = self.home().map_or(from, |(home, _, _)| home);
        self.fly(from, home, |app| {
            app.corner.visiting.set(None);
            app.corner.window.set_mood(app.corner.mood.get());
            app.place_pet();
        });
    }

    /// While it does things in the person's windows, its own is not over them.
    pub(super) fn get_out_of_the_way(self: &Rc<Self>) {
        if self.rests() == Rest::Pet && !self.corner.tucked.replace(true) {
            self.step_out_of_the_way();
        }
    }

    /// What is under its window is what matters now.
    pub(super) fn step_out_of_the_way(self: &Rc<Self>) {
        if self.is_in_sight() {
            self.hide();
        }
    }

    // ---- showing where to click ----

    pub(super) fn listen_to_pointing(self: &Rc<Self>, mut pointed: UnboundedReceiver<Option<Pointed>>) {
        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            while let Some(pointed) = pointed.recv().await {
                let Some(app) = app.upgrade() else { return };
                match pointed {
                    Some(Pointed { area, say }) => app.show_there(area, &say),
                    None => app.come_back(),
                }
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    /// A ring around it, and the character beside, with what to do in its balloon.
    pub(super) fn show_there(self: &Rc<Self>, area: Area, say: &str) {
        self.touched();
        let ring = &self.corner.ring;
        let point = [i32::midpoint(area.left, area.right), i32::midpoint(area.top, area.bottom)];
        let screen = self.screen_at(Some(point));
        if let Some(screen) = screen {
            let around = (ring.window.get_margin() * screen.scale).round() as i32;
            let size = [area.width() + 2 * around, area.height() + 2 * around];
            ring.place([area.left - around, area.top - around], size);
        }
        ring.window.set_motion(desktop::motion());
        ring.window.set_seen(true);
        ring.show();

        self.step_out_of_the_way();
        if !self.is_a_pet_now() {
            self.corner.came_out.set(true);
            self.show_pet();
        }
        let before = self.corner.showing.replace(Some((area, say.into())));
        // The page went up or down under it: it goes along, still saying the same.
        let is_same = before.is_some_and(|(_, before)| before == say) && self.corner.visiting.get().is_some();
        self.go_there(area, say, is_same);
    }

    fn go_there(self: &Rc<Self>, area: Area, say: &str, is_same: bool) {
        // It cannot say two things. In a lesson, the bar says that one.
        if !self.lesson.is_on() {
            self.warning_is_over();
        }
        let point = [i32::midpoint(area.left, area.right), i32::midpoint(area.top, area.bottom)];
        let (face, screen) = (self.face(), self.screen_at(Some(point)));
        let (Some((face, _, _)), Some(screen)) = (face, screen) else {
            // The system gives it a window only a moment after it comes out for the first time.
            let again = self.then(|app| {
                let showing = app.corner.showing.borrow().clone();
                if let Some((area, say)) = showing {
                    app.go_there(area, &say, false);
                }
            });
            return Timer::single_shot(Duration::from_millis(80), again);
        };
        let pet = &self.corner.window;
        self.corner.balloon.stop();
        pet.set_mood(Mood::Curious);
        // How large it is with the balloon has to be known before it goes; it is seen when it gets there.
        pet.set_balloon(say.into());
        let (wide, high) = (pet.get_wanted_width(), pet.get_wanted_height());
        let window = [wide, high, pet.get_margin()].map(|side| (side * screen.scale).round() as i32);
        // As large as it is there, which may not be the screen it comes from.
        let size = [1.0, 66.0 / 96.0].map(|part| (pet.get_size() * part * screen.scale).round() as i32);
        let to = beside(area, size, window, screen);
        if !is_same {
            pet.set_balloon(SharedString::new());
        }
        let say = SharedString::from(say);
        self.fly(face, to, move |app| app.corner.window.set_balloon(say.clone()));
    }

    /// They did it: the mark goes at once, since something else may already be in that place.
    pub(super) fn has_done_it(&self) {
        self.corner.ring.window.set_seen(false);
        self.corner.ring.hide();
        // On its way there, it says nothing yet.
        if self.corner.showing.borrow().is_some() && !self.corner.flying.running() {
            self.corner.window.set_mood(Mood::Happy);
            self.corner.window.set_balloon("Isso!".into());
        }
    }

    pub(super) fn come_back(self: &Rc<Self>) {
        self.corner.ring.window.set_seen(false);
        self.corner.ring.hide();
        if self.corner.showing.take().is_none() {
            return;
        }
        self.corner.window.set_balloon(SharedString::new());
        let Some(from) = self.corner.visiting.get() else {
            // It had not even left.
            self.corner.flying.stop();
            self.corner.window.set_mood(self.corner.mood.get());
            if self.corner.came_out.replace(false) {
                self.hide_pet();
            }
            return;
        };
        self.corner.window.set_mood(Mood::Happy);
        let home = self.home().map_or(from, |(home, _, _)| home);
        self.fly(from, home, |app| {
            app.corner.visiting.set(None);
            app.corner.window.set_mood(app.corner.mood.get());
            app.place_pet();
            if app.corner.came_out.replace(false) {
                app.hide_pet();
            }
        });
    }

    /// Fast in the middle, and slower where it gets. Without movement, it is there at once.
    fn fly(self: &Rc<Self>, from: [i32; 2], to: [i32; 2], then: impl Fn(&Rc<Self>) + 'static) {
        let began = Instant::now();
        let time = if desktop::motion() && from != to { FLIGHT } else { Duration::ZERO };
        let step = self.then(move |app| {
            let part = (began.elapsed().as_secs_f32() / time.as_secs_f32().max(0.001)).min(1.0);
            let part = part * part * (3.0 - 2.0 * part);
            let between = |from: i32, to: i32| from + ((to - from) as f32 * part).round() as i32;
            app.corner.visiting.set(Some([between(from[0], to[0]), between(from[1], to[1])]));
            app.place_pet();
            if part >= 1.0 {
                app.corner.flying.stop();
                then(app);
            }
        });
        self.corner.flying.start(TimerMode::Repeated, Duration::from_millis(16), step);
    }

    // ---- being forgotten, and what is due ----

    fn look_around(self: &Rc<Self>) {
        self.run_what_is_due();
        // A test never touches what the person has.
        let folders = directories::UserDirs::new().filter(|_| !cfg!(test));
        self.look_for_arrivals(folders.and_then(|folders| folders.download_dir().map(PathBuf::from)));
        let after = Duration::from_secs(60 * u64::from(self.settings.borrow().pet.sleeps_after));
        let is_busy = self.is_at_work() || self.lesson.is_on();
        let forgotten = !after.is_zero() && self.corner.used.get().elapsed() >= after && !is_busy;
        if self.is_a_pet_now() {
            return self.corner.window.set_asleep(forgotten);
        }
        let window = &self.window;
        let left_alone = self.is_in_sight()
            && !self.is_in_front()
            && window.get_question().is_empty()
            && !window.get_in_settings()
            && window.get_speech() == Speech::None
            && window.get_ready();
        if forgotten && left_alone && self.rests() == Rest::Pet {
            self.hide();
            self.corner.used.set(Instant::now().checked_sub(after).unwrap_or_else(Instant::now));
            self.corner.window.set_asleep(true);
        }
    }

    /// As if nobody had touched it for so long.
    #[cfg(test)]
    pub(super) fn forget_for(self: &Rc<Self>, time: Duration) {
        self.corner.used.set(Instant::now().checked_sub(time).expect("the computer is on for longer"));
        self.look_around();
    }

    fn run_what_is_due(self: &Rc<Self>) {
        let speaking = self.window.get_speech() != Speech::None;
        // What the person is writing now is not taken from under them.
        let writing = self.is_in_front() && !self.window.get_question().is_empty();
        // Nor is a screen that somebody is learning on, or teaching from.
        if self.talk().is_running() || speaking || writing || self.lesson.is_on() {
            return;
        }
        let now = jiff::ZonedDateTime::now();
        let moment = Moment {
            day: now.weekday().to_monday_zero_offset() as usize,
            minute: i64::from(now.hour()) * 60 + i64::from(now.minute()),
            absolute: now.timestamp().as_second().div_euclid(60),
        };
        let Some(routine) = lock(&self.routines).due(moment) else { return };
        // What was being talked about is not mixed with it, unless the person is right there, or would lose it.
        if !self.is_in_front() && self.settings.borrow().history {
            self.leave_project();
            self.new_conversation();
        }
        let name = routine.name.clone();
        self.say(&format!("Hora da rotina “{name}”."), false);
        self.run_routine(&name, routine);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_fits_a_balloon() {
        assert_eq!(in_short("**Pronto**: salvei em `a.csv`."), "Pronto: salvei em a.csv.");
        let long = in_short(&"palavra, ".repeat(60));
        assert!(long.chars().count() <= LONGEST_BALLOON + 1 && long.ends_with("palavra…"), "{long}");
    }

    #[test]
    fn it_knows_when_it_is_over_what_is_read() {
        let line = |left, top| Area { left, top, right: left + 400, bottom: top + 24 };
        let over = |lines: &[Area]| is_over([300, 500], [96, 66], lines);
        assert!(over(&[line(100, 460), line(100, 490)]), "the second line goes under it");
        assert!(!over(&[line(100, 460), line(100, 570), line(400, 510)]) && !over(&[]));
    }

    #[test]
    fn it_stands_beside_what_it_shows_and_covers_nothing_of_it() {
        for screen in [
            desktop::Place { left: 0, right: 1440, top: 0, height: 852, scale: 1.0 },
            desktop::Place { left: -2560, right: 0, top: -200, height: 1400, scale: 1.5 },
        ] {
            let scale = |side: f32| (side * screen.scale) as i32;
            let (size, window) = ([scale(92.0), scale(63.0)], [scale(376.0), scale(110.0), scale(8.0)]);
            for (wide, high) in [(80, 28), (24, 24), (900, 40), (300, 300)] {
                for across in 0..=12 {
                    for down in 0..=12 {
                        let left = screen.left + (screen.right - screen.left - wide) * across / 12;
                        let top = screen.top + (screen.height - high) * down / 12;
                        let shown = Area { left, top, right: left + wide, bottom: top + high };
                        let face = beside(shown, size, window, screen);
                        let face =
                            Area { left: face[0], top: face[1], right: face[0] + size[0], bottom: face[1] + size[1] };
                        assert!(face.inside(&shown).is_none(), "{face:?} is over {shown:?} on {screen:?}");
                        let on_screen = face.left >= screen.left
                            && face.right <= screen.right
                            && face.top >= screen.top
                            && face.bottom <= screen.top + screen.height;
                        assert!(on_screen, "{face:?} for {shown:?} on {screen:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_window_is_whole_wherever_the_character_was_left() {
        for (screen, size) in [
            (desktop::Place { left: 0, right: 1440, top: 0, height: 852, scale: 1.0 }, [92, 63]),
            (desktop::Place { left: -2560, right: 0, top: -200, height: 1400, scale: 1.5 }, [138, 95]),
            // One where the tallest window does not fit.
            (desktop::Place { left: 0, right: 1024, top: 0, height: 560, scale: 1.0 }, [92, 63]),
        ] {
            let bottom = screen.top + screen.height;
            for part in 0..=20 {
                let across = screen.left + (screen.right - screen.left - size[0]) * part / 20;
                for down in 0..=20 {
                    let face = [across, screen.top + (screen.height - size[1]) * down / 20];
                    let Opening { left, top, floor, room } = opening(face, size, screen);
                    let tall = (room * screen.scale) as i32;
                    let (first, last) = floor.map_or((top, top + tall), |floor| (floor - tall, floor));
                    let wide = (WIDTH * screen.scale) as i32;
                    let whole =
                        first >= screen.top && last <= bottom && left >= screen.left && left + wide <= screen.right;
                    assert!(whole, "{face:?} on {screen:?}: {left}, {first} to {last}");
                }
            }
        }
        let screen = desktop::Place { left: 0, right: 1440, top: 0, height: 852, scale: 1.0 };
        let corner = opening([1322, 763], [92, 63], screen);
        assert_eq!((corner.left, corner.floor), (734, Some(826)), "in its corner, it comes out of the face");
    }
}
