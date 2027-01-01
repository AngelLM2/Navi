//! Navi running: what each thing the person does leads to. All of it lives in the window's thread; what
//! takes time is elsewhere, and comes back through [`App::later`].

mod aloud;
mod aside;
mod guard;
mod guide;
mod keeps;
mod minds;
mod paste;
mod pet;
mod plans;
mod preferences;
mod projects;
mod speech;
mod talk;
#[cfg(test)]
mod tests;
mod tools;
mod update;
mod wake;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use navi_browser::Pages;
use navi_computer::guard::Guard;
use navi_computer::guide::Teacher;
use navi_computer::reading::{Reader, Step};
use navi_computer::{Computer, Context, Size};
use navi_core::ai::agent::{self, Decision, Event, Report, Work};
use navi_core::ai::chat::{Abilities, ChatError, Ending};
use navi_core::ai::conversation::{Attachment, Part, TODAY, ToolUse, UseState};
use navi_core::code::job::Done;
use navi_core::code::projects::Projects;
use navi_core::data::guides::Guides;
use navi_core::data::lessons::Lessons;
use navi_core::data::memory::Memory;
use navi_core::data::places::Places;
use navi_core::data::routines::Routines;
use navi_core::data::settings::{Rest, Settings};
use navi_core::theme::Rice;
use navi_core::tools::ToolOutput;
use navi_core::tools::internet::Internet;
use slint::platform::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, Global, Model, ModelRc, PhysicalSize, SharedString, Timer, VecModel};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use talk::{Talk, Thread};

use crate::ear::Transcriber;
use crate::hotkey::{Hotkeys, Press, Which};
use crate::ui::{AppWindow, ChipView, Phase, Remedy, Speech, Theme, TrayIcon};
use crate::{desktop, view};

const WIDTH: f32 = 680.0;
const TALLEST: f32 = 640.0;
/// Between the window and the edges of the screen.
const GAP: f32 = 12.0;
/// A browser window narrower than this is of no use.
const NARROWEST: f32 = 480.0;
/// The hotkey held for longer than this is to speak, not to open or close.
const HOLD: Duration = Duration::from_millis(300);
/// The window does not wait longer than this to know where the person was.
/// Closing it twice within this is meant.
const INSISTS: Duration = Duration::from_secs(10);
/// What the one before takes to close, at most.
const HANDS_OVER: Duration = Duration::from_secs(30);
const CONTEXT_WAIT: Duration = Duration::from_millis(250);
const CLOSING: Duration = Duration::from_secs(4);

type Failure = Box<dyn std::error::Error>;

enum News {
    Event(Event),
    End(Result<Report, ChatError>),
    /// The steps of a routine are done, or stopped.
    Followed(ToolOutput),
    /// The work in a project ended.
    Worked(Box<Result<Done, ChatError>>),
}

struct App {
    window: AppWindow,
    runtime: Runtime,
    settings: RefCell<Settings>,
    /// Where the settings are saved; nothing when the file has an error (it is not written over).
    path: Option<PathBuf>,
    save_later: Timer,
    /// The key of the provider in use.
    key: RefCell<Option<String>>,
    hotkeys: RefCell<Hotkeys>,
    /// The conversation in the window.
    here: RefCell<Rc<Talk>>,
    /// Others, where work goes on by itself, or ended and was not seen yet.
    beside: RefCell<Vec<Rc<Talk>>>,
    projects: RefCell<Projects>,
    /// To ask for work in a project, from any conversation.
    wanted: mpsc::UnboundedSender<projects::Wanted>,
    models: RefCell<Vec<String>>,
    models_note: RefCell<String>,
    models_asked: Cell<u64>,
    /// What the model in use can take.
    abilities: Cell<Abilities>,
    /// The provider refused the key: until there is another, nobody answers.
    key_refused: Cell<bool>,
    problem: RefCell<String>,
    servers: RefCell<BTreeMap<String, tools::ServerStatus>>,
    tools_problem: RefCell<String>,
    computer: Option<Arc<Computer>>,
    internet: Arc<Internet>,
    pages: Arc<Pages>,
    /// Where the memory, the conversations, the routines and the skills are.
    folder: PathBuf,
    memory: Arc<Mutex<Memory>>,
    routines: Arc<Mutex<Routines>>,
    /// Only its button in the taskbar is left of the window.
    away: Cell<bool>,
    /// When the person wanted to close it in the middle of some work.
    closing: Cell<Option<Instant>>,
    /// It is leaving.
    gone: Cell<bool>,
    updates: update::Updates,
    /// At the side of the screen, beside the browser.
    aside: Cell<bool>,
    /// Which search in the old conversations is the current one.
    looked: Cell<u64>,
    /// Where the person was when they called Navi, and what of it goes with the question.
    context: RefCell<Option<Context>>,
    chosen: Cell<[bool; 2]>,
    voice: speech::Voice,
    wake: wake::Wake,
    aloud: aloud::Aloud,
    /// The AI may make Navi's own window larger, for who does not see it well.
    own_size: mpsc::UnboundedSender<Size>,
    /// By the clock, which shows whether the microphone is open; there is none in the tests.
    tray: RefCell<Option<slint::Weak<TrayIcon>>>,
    corner: pet::Corner,
    minds: minds::Minds,
    places: Arc<Mutex<Places>>,
    lessons: Arc<Mutex<Lessons>>,
    /// Tasks that somebody did once, for others to be taken through.
    guides: Arc<Mutex<Guides>>,
    lesson: guide::Lesson,
    guarding: guard::Guarding,
    /// An AI may begin one, by its name.
    teach: mpsc::UnboundedSender<String>,
}

/// Opens Navi and stays until the person leaves it.
pub fn run() -> Result<(), Failure> {
    let path = std::env::var_os("NAVI_SETTINGS").map(PathBuf::from).or_else(Settings::default_path);
    let is_quiet = std::env::args().any(|word| word == crate::QUIETLY);
    let given = std::env::args_os().skip(1).map(PathBuf::from).find(|path| guide::is_a_guide(path));
    let after_another = std::env::args().any(|word| word == crate::UPDATED);
    let Some(only) = the_only_one(path.as_ref(), after_another)? else {
        if !is_quiet {
            guide::hand_over(&keeps::folder(path.as_deref()), given.as_deref());
        }
        return Ok(());
    };

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(desktop::dress)
        .select()?;
    view::use_code_font();

    let (settings, path, notice) = match path.as_deref().map(Settings::load) {
        Some(Ok(settings)) => (settings, path, String::new()),
        Some(Err(error)) => (Settings::default(), None, format!("Usando os ajustes de fábrica: {error}")),
        None => (Settings::default(), None, "Não achei onde guardar os ajustes.".to_owned()),
    };

    let (called, mut calls) = mpsc::unbounded_channel();
    let hotkeys = Hotkeys::new(move |which, press| {
        // It fails only when Navi is closing.
        let _ = called.send((which, press));
    });
    // What it does is mostly to wait for others: a thread for each core of the computer would only take memory.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let app = App::new(settings, path, hotkeys, runtime, Computer::new())?;
    let troubles = [
        keeps::lock(&app.memory).trouble.take(),
        keeps::lock(&app.routines).trouble.take(),
        keeps::lock(&app.lessons).trouble.take(),
        keeps::lock(&app.guides).trouble.take(),
        app.projects.borrow_mut().trouble.take(),
    ];
    let notices: Vec<String> =
        [Some(notice).filter(|notice| !notice.is_empty())].into_iter().chain(troubles).flatten().collect();
    app.window.set_notice(notices.join("\n").into());
    let keys = app.settings.borrow().hotkey.clone();
    if let Err(problem) = app.hotkeys.borrow_mut().take(Which::Navi, &keys) {
        app.window.set_notice(problem.into());
    }

    let tray = TrayIcon::new()?;
    tray.on_open(app.then(App::show));
    tray.on_new_conversation(app.then(|app| {
        app.new_conversation();
        app.show();
    }));
    tray.set_reads(app.aloud.reader.is_some());
    tray.on_read_window(app.then(App::read_or_pause));
    tray.on_open_guides(app.then(App::open_guides));
    tray.on_quit(app.then(App::quit));
    tray.show()?;
    app.tray.replace(Some(tray.as_weak()));

    let pressed = app.with(|app, (which, press): (Which, Press)| match (which, press) {
        (Which::Navi, press) => app.pressed(press),
        (Which::Read, Press::Down) => app.read_or_pause(),
        (Which::Toggle, Press::Down) => app.aloud.step(Step::Toggle),
        (Which::Back, Press::Down) => app.aloud.step(Step::Back),
        (Which::Skip, Press::Down) => app.aloud.step(Step::Skip),
        (Which::Stop, Press::Down) => app.aloud.step(Step::Stop),
        (Which::Next, Press::Down) => app.goes_on_in_the_lesson(true),
        (Which::Before, Press::Down) => app.goes_on_in_the_lesson(false),
        (_, Press::Up) => {}
    });
    slint::spawn_local(async move {
        while let Some(press) = calls.recv().await {
            pressed(press);
        }
    })?;

    app.connect_servers();
    app.meet_the_provider();
    app.look_at_plans(false);
    app.watch();
    app.settle_ears();
    app.pick_up_works();
    if app.rests() == Rest::Pet {
        app.make_pet();
    }
    let quietly = is_quiet && app.window.get_ready();
    match app.rests() {
        _ if given.is_some() => given.iter().for_each(|path| app.receive(path)),
        rest if quietly && rest != Rest::Window => {
            if rest == Rest::Pet {
                app.show_pet();
            }
            if app.is_in_the_taskbar() {
                app.go_to_the_taskbar();
            }
            app.rest_the_memory();
        }
        _ => app.show(),
    }
    app.look_after_updates();
    let ended = slint::run_event_loop_until_quit();
    app.wake.close();
    app.voice.close();
    let pages = app.pages.clone();
    // A browser that does not close in time is left to the person.
    let _ = app.runtime.block_on(async move { tokio::time::timeout(CLOSING, pages.close()).await });
    // Whoever comes next waits for this.
    drop(only);
    app.updates.begin_the_next();
    Ok(ended?)
}

/// A second Navi would fight for the same hotkey: it leaves at once. The lock goes away with the process.
/// `after_another`: the one before is still closing, and this one takes its place.
fn the_only_one(settings: Option<&PathBuf>, after_another: bool) -> Result<Option<File>, Failure> {
    let folder = settings.and_then(|path| path.parent()).map_or_else(std::env::temp_dir, PathBuf::from);
    std::fs::create_dir_all(&folder)?;
    let lock = File::create(folder.join("navi.lock"))?;
    let until = Instant::now() + if after_another { HANDS_OVER } else { Duration::ZERO };
    let mut locked = lock.try_lock();
    while matches!(locked, Err(std::fs::TryLockError::WouldBlock)) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(200));
        locked = lock.try_lock();
    }
    match locked {
        Ok(()) => Ok(Some(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

impl App {
    fn new(
        settings: Settings,
        path: Option<PathBuf>,
        hotkeys: Hotkeys,
        runtime: Runtime,
        computer: Option<Computer>,
    ) -> Result<Rc<Self>, Failure> {
        let folder = keeps::folder(path.as_deref());
        let internet = Arc::new(Internet::default());
        navi_core::ai::program::tidy(&folder.join("equipe"));
        let minds = minds::Minds::new(&folder);
        let (wanted, hears_wanted) = mpsc::unbounded_channel();
        let mut places = Places::open(Some(folder.join("lugares.json")));
        places.with_base = settings.base;
        let lessons = Lessons::open(Some(folder.join("licoes.json")), settings.base);
        let (tell, news) = mpsc::unbounded_channel();
        // It fails only when Navi is closing.
        let reader = Reader::new(move |news| drop(tell.send(news)));
        let (tell, watched) = mpsc::unbounded_channel();
        let teacher = computer.as_ref().and_then(|_| Teacher::new(move |news| drop(tell.send(news))));
        let (teach, begun) = mpsc::unbounded_channel();
        let (tell, dangers) = mpsc::unbounded_channel();
        let guard = computer.as_ref().and_then(|_| Guard::new(move |news| drop(tell.send(news))));
        let pointed = computer.as_ref().and_then(Computer::pointed);
        let (own_size, sizes) = mpsc::unbounded_channel();
        let app = Rc::new(Self {
            updates: update::Updates::new(&folder),
            window: AppWindow::new()?,
            runtime,
            settings: RefCell::new(settings),
            voice: speech::Voice::new(&folder),
            wake: wake::Wake::new(&folder),
            aloud: aloud::Aloud::new(reader)?,
            own_size,
            tray: RefCell::default(),
            path,
            save_later: Timer::default(),
            key: RefCell::default(),
            hotkeys: RefCell::new(hotkeys),
            here: RefCell::default(),
            beside: RefCell::default(),
            projects: RefCell::new(Projects::open(Some(folder.join("projetos.json")))),
            wanted,
            models: RefCell::default(),
            models_note: RefCell::default(),
            models_asked: Cell::default(),
            abilities: Cell::default(),
            key_refused: Cell::default(),
            problem: RefCell::default(),
            servers: RefCell::default(),
            tools_problem: RefCell::default(),
            computer: computer.map(|computer| Arc::new(computer.knowing(internet.clone()))),
            pages: Arc::new(Pages::new(folder.join("navegador"), internet.clone())),
            internet,
            memory: Arc::new(Mutex::new(Memory::open(Some(folder.join("memoria.json"))))),
            routines: Arc::new(Mutex::new(Routines::open(Some(folder.join("rotinas.json"))))),
            guides: Arc::new(Mutex::new(Guides::open(Some(folder.join("aulas.json"))))),
            lesson: guide::Lesson::new(teacher)?,
            guarding: guard::Guarding::new(guard),
            teach,
            folder,
            away: Cell::default(),
            closing: Cell::default(),
            gone: Cell::default(),
            aside: Cell::default(),
            looked: Cell::default(),
            context: RefCell::default(),
            chosen: Cell::default(),
            corner: pet::Corner::new()?,
            minds,
            places: Arc::new(Mutex::new(places)),
            lessons: Arc::new(Mutex::new(lessons)),
        });
        let window = &app.window;
        window.set_exchanges(ModelRc::from(app.talk().exchanges.clone()));
        app.wear();
        // Each window has its own.
        let motion = desktop::motion();
        Theme::get(window).set_motion(motion);
        Theme::get(&app.corner.window).set_motion(motion);
        Theme::get(&app.aloud.bar.window).set_motion(motion);
        Theme::get(&app.lesson.bar.window).set_motion(motion);

        window.on_ask(app.with(|app, question: SharedString| app.ask(&question)));
        window.on_ask_harder(app.with(|app, question: SharedString| {
            app.talk().conversation.borrow_mut().strong = true;
            app.ask(&question);
        }));
        window.on_stop(app.then(App::stop));
        window.on_retry(app.then(App::retry));
        window.on_new_conversation(app.then(App::new_conversation));
        window.on_hide_window(app.then(App::hide));
        // Alt+F4, or its button in the taskbar.
        let close = app.then(App::close);
        window.window().on_close_requested(move || {
            close();
            slint::CloseRequestResponse::KeepWindowShown
        });
        window.on_drag_window(app.then(|app| {
            app.corner.dragged.set(true);
            app.window.window().with_winit_window(|window| window.drag_window());
        }));
        window.on_fit(app.with(App::fit));
        window.on_copy(app.with(|app, text: SharedString| app.copy(&text)));
        window.on_open_link(app.with(|_, link: SharedString| open_link(&link)));
        window.on_allow(app.then(|app| app.decide(Decision::Once)));
        window.on_allow_always(app.then(|app| app.decide(Decision::Always)));
        window.on_refuse(app.then(|app| app.decide(Decision::No)));
        window.on_toggle_chip(app.with(App::toggle_chip));
        app.listen_to_preferences();
        app.listen_to_tools();
        app.listen_to_speech();
        app.listen_to_wake();
        app.listen_to_keeps();
        app.listen_to_minds();
        app.listen_to_projects();
        app.hear_what_is_wanted(hears_wanted);
        app.listen_to_pet()?;
        app.listen_to_aloud(news)?;
        app.listen_to_guides(watched, begun)?;
        app.listen_to_guard(dangers)?;
        app.listen_to_updates();
        app.listen_to_sizes(sizes);
        if let Some(pointed) = pointed {
            app.listen_to_pointing(pointed);
        }

        app.load_key();
        app.show_settings();
        app.show_tools();
        app.show_voice();
        app.show_keeps();
        app.show_projects();
        Ok(app)
    }

    /// A callback that does `what`, as long as Navi is open.
    fn then(self: &Rc<Self>, what: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let app = Rc::downgrade(self);
        move || {
            if let Some(app) = app.upgrade() {
                what(&app);
            }
        }
    }

    fn with<T>(self: &Rc<Self>, what: impl Fn(&Rc<Self>, T) + 'static) -> impl Fn(T) + 'static {
        let app = Rc::downgrade(self);
        move |value| {
            if let Some(app) = app.upgrade() {
                what(&app, value);
            }
        }
    }

    /// Does `work` away from the window, and `then` here with what came of it. Aborted, `then` is not
    /// called.
    fn later<T: Send + 'static>(
        self: &Rc<Self>,
        work: impl Future<Output = T> + Send + 'static,
        then: impl FnOnce(&Rc<Self>, T) + 'static,
    ) -> AbortHandle {
        let task = self.runtime.spawn(work);
        let abort = task.abort_handle();
        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            if let Ok(value) = task.await
                && let Some(app) = app.upgrade()
            {
                then(&app, value);
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
        abort
    }

    // ---- the window ----

    /// Notes where the person is, and then comes to the front.
    fn show(self: &Rc<Self>) {
        let Some(computer) = self.computer.clone().filter(|_| !self.is_in_front()) else {
            return self.come_to_front();
        };
        // Asked for before Navi's window takes the front.
        let context = computer.context();
        let noted = async move { tokio::time::timeout(CONTEXT_WAIT, context).await.ok().flatten() };
        self.later(noted, |app, context| {
            app.context.replace(context);
            app.chosen.set([false; 2]);
            app.show_chips();
            app.come_to_front();
        });
    }

    fn come_to_front(self: &Rc<Self>) {
        self.touched();
        // They may have gone to put a voice in Windows, and come back.
        if self.window.get_in_settings() {
            self.load_reading_voices();
        }
        if !self.is_in_sight() && !self.window.get_occupied() && self.is_for_the_guides() {
            self.show_guides();
            self.window.set_in_guides(true);
        }
        if self.window.show().is_err() {
            return;
        }
        self.away.set(false);
        self.hide_pet();
        // The browser was closed: the middle is free again.
        if self.aside.get() && !self.pages.is_open() {
            self.aside.set(false);
        }
        let app = self.clone();
        // The system's window comes a moment after it is asked for.
        let settled = slint::spawn_local(async move {
            if let Ok(window) = app.window.window().winit_window().await {
                app.settle_size();
                window.set_minimized(false);
                desktop::in_taskbar(&window, app.is_in_the_taskbar());
                // As a window of its own, it is where the person left it.
                if app.rests() != Rest::Window || !app.corner.dragged.get() {
                    app.corner.dragged.set(false);
                    app.settle(&window);
                }
                window.focus_window();
                app.window.invoke_focus_question();
            }
        });
        debug_assert!(settled.is_ok(), "there is an event loop");
    }

    /// The window follows what is in it. Coming out of a character at the foot of the screen, it grows
    /// upwards.
    fn fit(self: &Rc<Self>, height: f32) {
        let high = (height * self.window.window().scale_factor()).round() as i32;
        self.window.window().with_winit_window(|window| {
            if let Some(floor) = self.corner.floor.get().filter(|_| !self.corner.dragged.get() && !self.aside.get())
                && let Ok(at) = window.outer_position()
            {
                window.set_outer_position(winit::dpi::PhysicalPosition::new(at.x, floor - high));
            }
        });
        self.resize(height);
    }

    /// In the screen's pixels: the system does not know of the size the person chose for its texts.
    fn resize(&self, height: f32) {
        let window = self.window.window();
        let [wide, high] = [WIDTH, height].map(|side| (side * window.scale_factor()).round() as u32);
        window.set_size(PhysicalSize::new(wide, high));
    }

    /// How much larger than the rest of the screen its own window is: what the person chose, or as the texts
    /// of Windows are; as far as the screen goes.
    fn larger(&self, place: &desktop::Place) -> f32 {
        let wanted = match self.settings.borrow().access.size {
            0 => desktop::text_size(),
            size => size as f32 / 100.0,
        };
        let fits = (place.right - place.left) as f32 / place.scale / (WIDTH + 2.0 * GAP);
        wanted.min(fits).max(1.0)
    }

    /// A screen in the measure of its own window.
    fn in_its_size(&self, place: desktop::Place) -> desktop::Place {
        desktop::Place { scale: place.scale * self.larger(&place), ..place }
    }

    /// The screen this point is on, or the pointer. Its own window may not have been made yet.
    fn screen_at(&self, point: Option<[i32; 2]>) -> Option<desktop::Place> {
        let by = |window: &slint::Window| window.with_winit_window(|window| desktop::place_at(window, point)).flatten();
        desktop::screen_at(point).or_else(|| by(self.window.window())).or_else(|| by(self.corner.window.window()))
    }

    /// Everything in its window grows together, as a page does in a browser.
    fn settle_size(&self) {
        let Some(place) = self.screen_at(None) else { return };
        self.corner.window.set_larger(self.larger(&place));
        let window = self.window.window();
        let Some(system) = window.with_winit_window(|window| window.scale_factor() as f32) else { return };
        let wanted = system * self.larger(&place);
        if (window.scale_factor() - wanted).abs() < 0.001 {
            return;
        }
        // The limits of before are of the size of before.
        let wide = (WIDTH * wanted).round() as u32;
        window.with_winit_window(|window| {
            window.set_min_inner_size(Some(winit::dpi::PhysicalSize::new(wide, 1)));
            window.set_max_inner_size(Some(winit::dpi::PhysicalSize::new(wide, 20_000)));
        });
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: wanted });
        // Larger, it could go out of the screen from where it is.
        if self.corner.dragged.get() {
            self.bring_inside();
        } else {
            window.with_winit_window(|window| self.settle(window));
        }
    }

    /// Where the person dragged it to, or as near as it is whole on the screen.
    fn bring_inside(&self) {
        let scale = self.window.window().scale_factor();
        let size = || [WIDTH, self.window.get_wanted_height()].map(|side| (side * scale).round() as i32);
        self.window.window().with_winit_window(|window| {
            let Ok(at) = window.outer_position() else { return };
            let [wide, high] = size();
            let Some(place) = desktop::place_at(window, Some([at.x + wide / 2, at.y + high / 2])) else { return };
            // Larger, less of it fits: what does not is scrolled to.
            self.window.set_room((place.height as f32 / scale - 2.0 * GAP).min(TALLEST));
            let [wide, high] = size();
            let left = at.x.min(place.right - wide).max(place.left);
            let top = at.y.min(place.top + place.height - high).max(place.top);
            window.set_outer_position(winit::dpi::PhysicalPosition::new(left, top));
        });
        self.resize(self.window.get_wanted_height());
    }

    fn listen_to_sizes(self: &Rc<Self>, mut sizes: mpsc::UnboundedReceiver<Size>) {
        // On another screen the system tells its measure again, without the size that was chosen.
        let settle: Rc<dyn Fn()> = Rc::new(self.then(|app| app.settle_size()));
        // And when its limits change, Slint gives the window a size in the system's measure, not in this one.
        let resize: Rc<dyn Fn()> = Rc::new(self.then(|app| app.resize(app.window.get_wanted_height())));
        let back: Rc<dyn Fn()> = Rc::new(self.then(App::is_back_from_the_taskbar));
        let gone: Rc<dyn Fn()> = Rc::new(self.then(App::was_put_away));
        let dropped = self.with(|app, path: PathBuf| app.dropped(&path));
        self.window.window().on_winit_window_event(move |window, event| {
            let again = match event {
                winit::event::WindowEvent::DroppedFile(path) => {
                    dropped(path.clone());
                    None
                }
                winit::event::WindowEvent::ScaleFactorChanged { .. } => Some(settle.clone()),
                winit::event::WindowEvent::Focused(true) => Some(back.clone()),
                // Put away, it is moved out of the screen, or loses the keyboard: which of them is told varies.
                winit::event::WindowEvent::Moved(_)
                | winit::event::WindowEvent::Resized(_)
                | winit::event::WindowEvent::Focused(false)
                    if window.with_winit_window(|window| window.is_minimized()) == Some(Some(true)) =>
                {
                    Some(gone.clone())
                }
                winit::event::WindowEvent::Resized(size) => {
                    let is_other = (size.width as f32 - WIDTH * window.scale_factor()).abs() > 1.5;
                    // Put away, it has no size.
                    (size.width > 0 && is_other).then(|| resize.clone())
                }
                _ => None,
            };
            if let Some(again) = again {
                Timer::single_shot(Duration::ZERO, move || again());
            }
            EventResult::Propagate
        });
        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            while let Some(to) = sizes.recv().await {
                let Some(app) = app.upgrade() else { return };
                app.change_own_size(to);
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    /// Onto its window, or onto the character. For now it knows what to do only with a lesson.
    fn dropped(self: &Rc<Self>, path: &Path) {
        if guide::is_a_guide(path) {
            self.receive(path);
        }
    }

    /// Where the character was; or at the top of the screen the person is on, in its scale; or at its
    /// side, leaving room for the browser it is using.
    fn settle(&self, window: &winit::window::Window) {
        desktop::undress(window);
        if let Some(place) = desktop::place(window).map(|place| self.in_its_size(place)) {
            let from_pet = if self.aside.get() { None } else { self.beside_the_pet() };
            let room = (place.height as f32 / place.scale - 2.0 * GAP).min(TALLEST);
            self.window.set_room(from_pet.map_or(room, |opening| opening.room));
            self.corner.floor.set(from_pet.and_then(|opening| opening.floor));
            let (left, top) = if let Some(pet::Opening { left, top, floor, .. }) = from_pet {
                let tall = (self.window.get_wanted_height() * place.scale).round() as i32;
                (left, floor.map_or(top, |floor| floor - tall))
            } else {
                let left = if self.aside.get() {
                    place.right - ((WIDTH + GAP) * place.scale) as i32
                } else {
                    i32::midpoint(place.left, place.right) - (WIDTH * place.scale / 2.0) as i32
                };
                (left, place.top + (GAP * place.scale) as i32)
            };
            window.set_outer_position(winit::dpi::PhysicalPosition::new(left, top));
        }
        self.resize(self.window.get_wanted_height());
    }

    /// Where a browser window fits beside Navi's, in the measures browsers take; nothing on a screen
    /// too small for both.
    fn beside_the_browser(&self) -> Option<[i32; 4]> {
        let place = self.window.window().with_winit_window(desktop::place).flatten()?;
        let width = (place.right - place.left) as f32 / place.scale - WIDTH * self.larger(&place) - 3.0 * GAP;
        let height = place.height as f32 / place.scale - 2.0 * GAP;
        let (left, top) = (place.left as f32 / place.scale + GAP, place.top as f32 / place.scale + GAP);
        (width >= NARROWEST).then(|| [left, top, width, height].map(|side| side as i32))
    }

    /// Goes to the side while it uses the browser, and back to the middle after.
    fn step_aside(&self, aside: bool) {
        if self.aside.replace(aside) != aside {
            self.window.window().with_winit_window(|window| self.settle(window));
        }
    }

    /// Out of the way: into what the person chose for it to be.
    fn hide(self: &Rc<Self>) {
        self.give_up_learning();
        self.corner.dragged.set(self.corner.dragged.get() && self.rests() == Rest::Window);
        if self.rests() == Rest::Window {
            self.window.window().with_winit_window(|window| window.set_minimized(true));
            return;
        }
        if self.is_in_the_taskbar() {
            self.go_to_the_taskbar();
        } else {
            // It stays if it cannot hide.
            let _ = self.window.hide();
        }
        if self.rests() == Rest::Pet {
            self.show_pet();
        }
        self.rest_the_memory();
    }

    /// Is the window there to be seen?
    fn is_in_sight(&self) -> bool {
        self.window.window().is_visible() && !self.away.get()
    }

    fn is_in_the_taskbar(&self) -> bool {
        self.rests() == Rest::Window || self.settings.borrow().pet.taskbar
    }

    /// Only its button stays, and a click on it brings the window back.
    fn go_to_the_taskbar(self: &Rc<Self>) {
        let window = self.window.window();
        if window.is_visible() {
            if window.with_winit_window(desktop::into_taskbar).is_some() {
                self.away.set(true);
            } else {
                let _ = self.window.hide();
            }
            return;
        }
        // It was never seen, and the system only makes a window that is shown: nobody loses the keyboard for it.
        let front = desktop::front();
        if desktop::quietly(|| self.window.show()).is_err() {
            return;
        }
        let app = self.clone();
        let settled = slint::spawn_local(async move {
            if let Ok(window) = app.window.window().winit_window().await {
                desktop::into_taskbar(&window);
                app.away.set(true);
                desktop::give_front(front);
            }
        });
        debug_assert!(settled.is_ok(), "there is an event loop");
    }

    /// Windows put it away by itself: a click on its button in the taskbar while it was open.
    fn was_put_away(self: &Rc<Self>) {
        let is_away = self.window.window().with_winit_window(|window| window.is_minimized() == Some(true));
        if is_away != Some(true) || self.away.replace(true) {
            return;
        }
        if self.rests() == Rest::Pet {
            self.show_pet();
        }
        self.rest_the_memory();
    }

    /// Somebody clicked on its button in the taskbar.
    fn is_back_from_the_taskbar(self: &Rc<Self>) {
        let is_open = self.window.window().with_winit_window(|window| window.is_minimized() == Some(false));
        if self.away.get() && is_open == Some(true) {
            self.come_to_front();
        }
    }

    /// A while after nobody uses it, what it does not need goes back to the system.
    fn rest_the_memory(self: &Rc<Self>) {
        let rest = self.then(|app| {
            if !app.is_in_sight() && !app.is_at_work() {
                desktop::give_memory_back();
            }
        });
        self.updates.resting.start(slint::TimerMode::SingleShot, Duration::from_secs(20), rest);
    }

    /// The person is done with it. In the middle of some work, it asks once.
    fn close(self: &Rc<Self>) {
        let has_insisted = self.closing.get().is_some_and(|when| when.elapsed() < INSISTS);
        if !(self.is_at_work() || self.lesson.is_on()) || has_insisted {
            return self.quit();
        }
        self.closing.set(Some(Instant::now()));
        self.window.set_notice("Ainda estou trabalhando. Feche de novo para parar tudo e sair.".into());
        self.say("Ainda estou trabalhando. Feche de novo para parar tudo e sair.", false);
    }

    fn is_in_front(&self) -> bool {
        let window = self.window.window();
        self.is_in_sight() && window.with_winit_window(|window| window.has_focus()).unwrap_or(false)
    }

    /// The hotkey. A tap calls Navi or sends it away; held, it listens until it is let go. The character
    /// listens by itself, without its window.
    fn pressed(self: &Rc<Self>, press: Press) {
        self.touched();
        let by_itself = self.rests() == Rest::Pet && self.can_speak();
        match press {
            Press::Down => {
                // While Navi is doing things, its key is the brake; to a question, it is for answering. Work in a
                // project takes long and is not in the way: there, the key only shows and hides.
                let here = self.talk();
                self.stop_where(|talk| {
                    let in_sight = Rc::ptr_eq(talk, &here) && talk.project.borrow().is_none();
                    if in_sight { is_doing_things(talk) } else { uses_the_screen(talk) }
                });
                let was_in_front = self.is_in_front();
                self.voice.began_in_front.set(was_in_front);
                if !was_in_front && !by_itself {
                    self.show();
                }
                if self.can_speak() {
                    self.voice.hold.start(slint::TimerMode::SingleShot, HOLD, self.then(App::listen));
                }
            }
            Press::Up => {
                let tapped = self.voice.hold.running() || !self.can_speak();
                self.voice.hold.stop();
                if self.window.get_speech() == Speech::Listening {
                    self.stop_listening();
                } else if tapped && self.voice.began_in_front.get() {
                    self.hide();
                } else if tapped && by_itself {
                    self.show();
                }
            }
        }
    }

    fn quit(self: &Rc<Self>) {
        self.stop_all();
        self.aloud.step(Step::Stop);
        if self.save_later.running() {
            self.save_now();
        }
        self.gone.set(true);
        // It fails only when the loop is over already. Of a test, it is the loop of all of it.
        #[cfg(not(test))]
        let _ = slint::quit_event_loop();
    }

    fn wear(&self) {
        let settings = self.settings.borrow();
        let look =
            if settings.access.contrast { view::high_contrast() } else { view::look(Rice::find(&settings.rice)) };
        self.window.set_look(look.clone());
        self.corner.window.set_look(look);
    }

    fn copy(&self, text: &str) {
        if let Err(error) = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
            self.window.set_notice(format!("Não consegui copiar: {error}").into());
        }
    }

    // ---- what goes with the question ----

    fn show_chips(&self) {
        let context = self.context.borrow();
        let [selection, picture] = self.chosen.get();
        let mut chips = Vec::new();
        if let Some(text) = context.as_ref().and_then(|context| context.selection.as_ref()) {
            let label = format!("Seleção ({} letras)", text.chars().count()).into();
            chips.push(ChipView { label, on: selection, is_picture: false });
        }
        let name = |context: &Context| {
            let window = &context.window;
            let name = if window.title.trim().is_empty() { &window.app } else { &window.title };
            Some(name.clone()).filter(|name| !name.is_empty())
        };
        if let Some(title) = context.as_ref().and_then(name) {
            // To a model that sees no pictures goes what is written in it.
            let what = if self.abilities.get().pictures { "Janela" } else { "Texto da janela" };
            let label = format!("{what}: {title}").into();
            chips.push(ChipView { label, on: picture, is_picture: true });
        }
        self.window.set_chips(ModelRc::new(VecModel::from(chips)));
    }

    fn toggle_chip(self: &Rc<Self>, index: i32) {
        let has_selection = self.context.borrow().as_ref().is_some_and(|context| context.selection.is_some());
        let mut chosen = self.chosen.get();
        let which = if has_selection && index == 0 { 0 } else { 1 };
        chosen[which] = !chosen[which];
        self.chosen.set(chosen);
        self.show_chips();
    }

    // ---- the conversation ----

    /// Asks, with what the person chose to send along. A picture is taken only now.
    fn ask(self: &Rc<Self>, question: &str) {
        let talk = self.talk();
        if question.trim().is_empty() || talk.is_running() {
            return;
        }
        self.touched();
        self.window.set_question(SharedString::new());
        if !self.settings.borrow().started {
            self.settings.borrow_mut().started = true;
            self.settings_changed();
        }
        let routine = keeps::lock(&self.routines).called(question).cloned();
        if let Some(routine) = routine {
            return self.run_routine(question.trim(), routine);
        }
        if self.does_at_once(question) || self.takes_as_a_lesson(question) {
            return;
        }
        self.internet.heard(question);
        self.learn_from_the_voice(question);
        let [selection, picture] = self.chosen.replace([false; 2]);
        let mut attachments = Vec::new();
        if let Some(context) = self.context.borrow().as_ref()
            && let Some(text) = context.selection.clone().filter(|_| selection)
        {
            attachments.push(Attachment::Text { title: "selected_text".to_owned(), text });
        }
        self.show_chips();
        let Some(computer) = self.computer.clone().filter(|_| picture) else {
            return self.ask_with(&talk, question.trim(), attachments);
        };
        self.set_phase(&talk, Phase::Waiting);
        let question = question.trim().to_owned();
        let sees = self.abilities.get().pictures && talk.project.borrow().is_none();
        let look = async move { if sees { computer.picture().await } else { computer.reading().await } };
        let of = talk.clone();
        let looking = self.later(look, move |app, seen| {
            let talk = of;
            talk.running.take();
            if !sees && !seen.failed {
                attachments.push(Attachment::Text { title: "window_text".to_owned(), text: seen.text });
                app.ask_with(&talk, &question, attachments);
            } else if let Some(picture) = seen.pictures.into_iter().next() {
                attachments.push(Attachment::Picture { title: seen.text, picture });
                app.ask_with(&talk, &question, attachments);
            } else {
                app.set_phase(&talk, Phase::Rest);
                app.window.set_question(question.into());
                app.window.set_notice(format!("Não consegui ver a janela: {}", seen.text).into());
            }
        });
        talk.running.replace(Some(looking));
    }

    fn begin_exchange(self: &Rc<Self>, talk: &Rc<Talk>, question: &str, attachments: Vec<Attachment>) {
        talk.conversation.borrow_mut().ask(question, attachments);
        talk.show_question(question);
        self.set_phase(talk, Phase::Waiting);
        if self.is_here(talk) {
            self.window.set_notice(SharedString::new());
            self.corner.tucked.set(false);
            self.say_nothing();
            self.window.invoke_follow();
        }
    }

    fn ask_with(self: &Rc<Self>, talk: &Rc<Talk>, question: &str, mut attachments: Vec<Attachment>) {
        if talk.project.borrow().is_some() {
            return self.work_in_project(talk, question, attachments);
        }
        let today = view::today();
        if talk.day.replace(today.clone()) != today && talk.conversation.borrow().system.is_some() {
            attachments.push(Attachment::Text { title: TODAY.to_owned(), text: today });
        }
        self.begin_exchange(talk, question, attachments);
        let work = self.work(talk);
        self.go(talk, move |events| async move { News::End(agent::answer(work, events).await) });
    }

    /// All that the one who answers gets.
    fn work(self: &Rc<Self>, talk: &Rc<Talk>) -> Work {
        let toolbox = self.toolbox(talk);
        if let Some(computer) = &self.computer {
            computer.begin();
        }
        self.pages.place(self.beside_the_browser());
        let who = self.answering();
        let mut conversation = talk.conversation.borrow_mut();
        let target = self.target();
        let model = target.strong.as_ref().filter(|_| conversation.strong).unwrap_or(&target.model).clone();
        let model = if target.plan.is_some() { who.to_owned() } else { model };
        let before = conversation.exchanges().len().saturating_sub(1);
        let thread = talk.thread.borrow();
        let thread = thread.as_ref().filter(|thread| thread.who == who && thread.heard == before && before > 0);
        let settings = self.settings.borrow();
        Work {
            system: conversation.system.get_or_insert_with(|| self.told()).clone(),
            messages: conversation.messages(&model),
            toolbox,
            granted: settings.allowed.union(&conversation.granted).cloned().collect(),
            trust: settings.trust,
            strong: conversation.strong,
            tainted: conversation.tainted,
            places: if settings.memory { self.places.clone() } else { Arc::default() },
            lessons: if settings.memory { self.lessons.clone() } else { Arc::default() },
            thread: thread.map(|thread| thread.id.clone()),
            target,
        }
    }

    /// Does `what` away from the window, and shows in this conversation what comes of it, until its end.
    fn go<W>(self: &Rc<Self>, talk: &Rc<Talk>, what: impl FnOnce(mpsc::UnboundedSender<Event>) -> W + Send + 'static)
    where
        W: Future<Output = News> + Send + 'static,
    {
        let id = talk.asked.get() + 1;
        talk.asked.set(id);
        self.hotkeys.borrow_mut().take_the_escape(false);
        let (sender, mut news) = mpsc::unbounded_channel();
        let task = self.runtime.spawn(async move {
            let (events, mut happened) = mpsc::unbounded_channel();
            let doing = what(events);
            tokio::pin!(doing);
            // Nobody listens any more only when Navi is closing.
            let ending = loop {
                tokio::select! {
                    biased;
                    Some(event) = happened.recv() => drop(sender.send(News::Event(event))),
                    ending = &mut doing => break ending,
                }
            };
            while let Ok(event) = happened.try_recv() {
                drop(sender.send(News::Event(event)));
            }
            drop(sender.send(ending));
        });
        talk.running.replace(Some(task.abort_handle()));

        let app = Rc::downgrade(self);
        let talk = talk.clone();
        let listening = slint::spawn_local(async move {
            while let Some(first) = news.recv().await {
                let Some(app) = app.upgrade().filter(|_| talk.asked.get() == id) else { return };
                // All that has come by now, drawn once.
                let mut next = Some(first);
                while let Some(item) = next {
                    match item {
                        News::Event(event) => app.happened(&talk, event),
                        News::End(ending) => {
                            app.show_answer(&talk);
                            app.end(&talk, ending);
                            return;
                        }
                        News::Followed(output) => {
                            app.show_answer(&talk);
                            app.followed(&talk, &output);
                            return;
                        }
                        News::Worked(ending) => {
                            app.show_answer(&talk);
                            app.worked(&talk, *ending);
                            return;
                        }
                    }
                    next = news.try_recv().ok();
                }
                app.show_answer(&talk);
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    fn happened(self: &Rc<Self>, talk: &Rc<Talk>, event: Event) {
        let mut conversation = talk.conversation.borrow_mut();
        // The balloon is for the conversation in the window; the others only call when they need someone.
        let here = self.is_here(talk);
        match event {
            Event::Piece(piece) => conversation.answer(&piece),
            Event::ToolStarted(tool) => {
                let runs = tool.state == UseState::Running;
                let browses = tool.server == navi_browser::SERVER && runs;
                let acts = tool.server == navi_computer::SERVER && runs;
                if runs && here {
                    self.say(&tool.title, true);
                }
                conversation.tool_started(tool);
                drop(conversation);
                if acts {
                    self.get_out_of_the_way();
                } else if browses && self.beside_the_browser().is_some() {
                    self.step_aside(true);
                }
            }
            Event::ToolDoing(id, what) => {
                if here {
                    self.say(&what, true);
                }
                conversation.tool_doing(id, what);
            }
            Event::Said { who, text } => {
                if here {
                    self.say(&format!("{who}: {text}"), true);
                }
                conversation.said(who, text);
            }
            Event::ToolEnded(id, how) => conversation.tool_ended(id, how),
            Event::Handed { why, model } => conversation.handed(why, &model),
            Event::Outside => conversation.tainted = true,
            Event::Changed(changes) => conversation.changed(changes),
            Event::Learned(rule) => {
                let project = talk.project.borrow().clone().unwrap_or_default();
                drop(conversation);
                self.learned_in(talk, &project, &rule);
            }
            Event::Question(question) => {
                drop(conversation);
                self.show_question(talk, question);
            }
        }
    }

    fn show_answer(&self, talk: &Rc<Talk>) {
        let conversation = talk.conversation.borrow();
        let Some(exchange) = conversation.last() else { return };
        view::show_answer(&exchange.answer, &talk.answer.borrow());
        if talk.phase.get() == Phase::Waiting && talk.answer.borrow().row_count() > 0 {
            self.set_phase(talk, Phase::Writing);
            talk.change_last(|exchange| exchange.waiting = false);
        }
    }

    fn end(self: &Rc<Self>, talk: &Rc<Talk>, ending: Result<Report, ChatError>) {
        talk.running.take();
        self.close_question(talk);
        self.touched();
        let limit = ending.as_ref().is_err_and(ChatError::is_over);
        // Another AI takes the question over, if the person said it may.
        if limit && self.is_over(talk, self.answering()) {
            return;
        }
        let nothing = talk.answer.borrow().row_count() == 0;
        let (problem, remedy, note) = match ending {
            Ok(Report { ending: Ending::Whole, .. }) if nothing => {
                ("Veio uma resposta vazia.".to_owned(), Remedy::Retry, "")
            }
            Ok(report) => {
                let who = self.answering();
                keeps::lock(&self.minds.usage).add(who, report.tokens);
                let heard = talk.conversation.borrow().exchanges().len();
                talk.thread.replace(report.thread.map(|id| Thread { who, id, heard }));
                let mut conversation = talk.conversation.borrow_mut();
                conversation.finish(report.work, &report.model);
                conversation.found = report.found;
                conversation.strong = report.strong;
                conversation.tainted |= report.tainted;
                (String::new(), Remedy::None, view::note(report.ending))
            }
            Err(error) if limit && !self.window.get_other().is_empty() => (error.to_string(), Remedy::Other, ""),
            Err(error) => (error.to_string(), view::remedy(&error), ""),
        };
        self.is_answered(talk, &problem, remedy, note);
    }

    /// The end of an answer, whatever it was: how it is shown, said and kept.
    fn is_answered(self: &Rc<Self>, talk: &Rc<Talk>, problem: &str, remedy: Remedy, note: &str) {
        if let Some(learned) = self.voice.learned.take() {
            Self::say_it_learned(talk, &learned, "Voz");
        }
        talk.conversation.borrow_mut().stop();
        self.show_answer(talk);
        self.set_phase(talk, if problem.is_empty() { Phase::Done } else { Phase::Failed });
        let text = talk.conversation.borrow().last().map(|exchange| exchange.text()).unwrap_or_default();
        let said = if problem.is_empty() { &text } else { problem };
        match talk.project.borrow().as_deref().filter(|_| !self.is_here(talk)) {
            Some(project) => self.say(&format!("{project}: {said}"), false),
            None => self.say(said, false),
        }
        talk.change_last(|exchange| {
            exchange.waiting = false;
            exchange.problem = problem.into();
            exchange.remedy = remedy;
            exchange.note = note.into();
        });
        talk.unseen.set(!self.is_here(talk));
        self.keep_conversation(talk);
        // It may have kept something.
        self.show_keeps();
        self.show_works();
        self.show_minds();
        self.plan_was_used();
    }

    fn stop(self: &Rc<Self>) {
        self.stop_talk(&self.talk());
    }

    /// Stops all that goes on, here and beside, where `which` is so.
    fn stop_where(self: &Rc<Self>, which: impl Fn(&Rc<Talk>) -> bool) {
        let mut talks = self.beside.borrow().clone();
        talks.push(self.talk());
        for talk in talks.iter().filter(|talk| talk.is_running() && which(talk)) {
            self.stop_talk(talk);
        }
        self.show_works();
    }

    fn stop_talk(self: &Rc<Self>, talk: &Rc<Talk>) {
        let was_answering =
            talk.phase.get() == Phase::Writing || talk.exchanges.iter().last().is_some_and(|e| e.waiting);
        talk.following.take();
        if self.abandon(talk) {
            self.set_phase(talk, Phase::Rest);
            self.say("Parei.", false);
            talk.conversation.borrow_mut().stop();
            self.show_answer(talk);
            if was_answering {
                talk.change_last(|exchange| {
                    exchange.waiting = false;
                    exchange.note = "Parei aqui.".into();
                });
                self.keep_conversation(talk);
            }
            self.show_what_was_done(talk);
        }
    }

    fn abandon(&self, talk: &Rc<Talk>) -> bool {
        self.close_question(talk);
        talk.abandon()
    }

    fn retry(self: &Rc<Self>) {
        let talk = self.talk();
        if !talk.is_running() {
            self.retry_after(&talk, None);
        }
    }

    /// `more` goes with the question this time.
    fn retry_after(self: &Rc<Self>, talk: &Rc<Talk>, more: Option<Attachment>) {
        let last = talk.conversation.borrow_mut().take_last();
        if let Some((question, mut attachments, taken)) = last {
            if taken {
                talk.exchanges.remove(talk.exchanges.row_count() - 1);
            } else {
                // What it changed stays in sight, with the way back.
                talk.change_last(|exchange| exchange.remedy = Remedy::None);
            }
            attachments.extend(more);
            self.ask_with(talk, &question, attachments);
        }
    }

    /// Work in a project goes on beside the new one; anything else is left as it is.
    fn new_conversation(self: &Rc<Self>) {
        let talk = self.talk();
        if talk.project.borrow().is_none() && self.abandon(&talk) {
            talk.following.take();
            talk.conversation.borrow_mut().stop();
            // What had come of an answer is kept with the rest.
            self.keep_conversation(&talk);
        }
        self.pages.begin();
        self.step_aside(false);
        let new = Rc::new(Talk::default());
        // The next one is about the same project, until the person leaves it.
        new.project.replace(talk.project.borrow().clone());
        self.open_talk(&new);
    }
}

/// Between one tool and the next too: the model is only thinking of what to do then.
fn is_doing_things(talk: &Talk) -> bool {
    talk.question.borrow().is_none() && has_used(talk, |_| true)
}

/// It clicks and types where the person sees it.
fn uses_the_screen(talk: &Talk) -> bool {
    has_used(talk, |tool| [navi_browser::SERVER, navi_computer::SERVER].contains(&tool.server.as_str()))
}

fn has_used(talk: &Talk, which: impl Fn(&ToolUse) -> bool) -> bool {
    let ran =
        |part: &Part| matches!(part, Part::Tool(tool) if tool.id > 0 && tool.state != UseState::Refused && which(tool));
    talk.is_running() && talk.conversation.borrow().last().is_some_and(|exchange| exchange.answer.iter().any(ran))
}

/// Only pages: an answer may bring a link to a file or to a program's own address.
fn open_link(link: &str) {
    let is_page = ["https://", "http://"].iter().any(|start| link.to_ascii_lowercase().starts_with(start));
    if is_page {
        // Without a browser there is nothing to open it with.
        let _ = open::that_detached(link);
    }
}
