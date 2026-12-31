//! The teacher: it watches somebody do a task once, by the names of what they press, and then takes somebody
//! else through it, one thing at a time. It needs no AI, and nothing of it leaves this computer.
//!
//! No key is listened to, but for Enter, the space, Tab and a few that do something by themselves (Ctrl+S). What is
//! written is read from its box, and never from one that is only the person's.
#![cfg_attr(not(windows), allow(dead_code, reason = "only Windows has somebody to watch"))]

mod record;
mod teach;
#[cfg(windows)]
mod windows;

use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use navi_core::data::guides::{self, Guide, Stage, Thing};
use navi_core::data::store::plain;

use crate::reading::Area;

/// Between one look at the mouse and the next. A click takes longer than this.
const WATCHING: Duration = Duration::from_millis(12);
const TEACHING: Duration = Duration::from_millis(35);
/// With nothing to do, what it holds of the system leaves the memory.
const IDLE: Duration = Duration::from_secs(20);

/// Where somebody is: the window in front, but for Navi's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Spot {
    pub window: isize,
    pub app: String,
    /// Of the page it shows, if it shows one.
    pub address: String,
    pub title: String,
}

impl Spot {
    /// `https://loja.com`, without what comes after.
    fn site(&self) -> String {
        guides::site_of(&self.address)
    }

    /// Is it the same place, for who learns? A page is the same in any browser.
    fn is_where(&self, stage: &Stage) -> bool {
        if !stage.site.is_empty() {
            return guides::is_same_site(&self.address, &stage.site);
        }
        let is_the_app = self.app.eq_ignore_ascii_case(&stage.app) || (is_browser(&self.app) && is_browser(&stage.app));
        self.address.is_empty() && is_the_app
    }
}

/// By its file, or by what people call it.
fn is_browser(app: &str) -> bool {
    const BROWSERS: &[&str] = &[
        "chrome",
        "google chrome",
        "msedge",
        "edge",
        "microsoft edge",
        "firefox",
        "mozilla firefox",
        "brave",
        "opera",
        "opera gx",
        "vivaldi",
        "chromium",
    ];
    BROWSERS.contains(&plain(app).as_str())
}

/// What the person did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Did {
    Mouse {
        x: i32,
        y: i32,
        /// With the other button.
        other: bool,
    },
    Keys {
        /// "enter", "space", "tab", "ctrl+s".
        keys: String,
        /// For Enter and the space: they may press something.
        on: On,
    },
    /// Some other key. Not which: it is all that is known of a password.
    Typed,
    /// Something in the Start menu or in the taskbar, with the keys: it leads somewhere else.
    Passed,
}

/// What had the keyboard at that moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum On {
    /// Nothing, or nobody can say what.
    #[default]
    Nothing,
    /// Something to press.
    Thing(Thing),
    /// A box, with what was in it.
    Box(Field),
}

/// What is at a point of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum At {
    /// Navi's own: it is no part of a task.
    Ours,
    /// The taskbar, the Start menu, the tabs of a browser: they go through it to get somewhere, and where that
    /// is matters, not the way.
    Passage,
    Thing {
        thing: Thing,
        /// One writes in it.
        writes: bool,
        /// What is in it by then; nothing when that is only the person's.
        text: Option<String>,
        /// When all this was read. A program that takes its time says it after they began to write.
        read: Instant,
        /// Of the browser itself, around the page.
        around: bool,
    },
}

/// The box that has the keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Field {
    /// The same for as long as it is the same box.
    pub id: String,
    pub thing: Thing,
    /// What is written in it; nothing when that is only the person's.
    pub text: Option<String>,
    /// Enter makes another line in it.
    pub long: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    Here(Area),
    /// It is there, and does not answer yet: something else has to be done before.
    Off(Area),
    /// It is there, and not in sight.
    Hidden,
    Gone,
}

/// What a system has to have for this.
pub(crate) trait Eyes {
    fn spot(&mut self) -> Option<Spot>;
    /// Since the last time, in the order it was done, and when: a program that takes its time makes this late.
    fn did(&mut self) -> Vec<(Instant, Did)>;
    /// What was there when it was pressed, or is there now.
    fn at(&mut self, x: i32, y: i32) -> At;
    fn field(&mut self) -> Option<Field>;
    fn find(&mut self, thing: &Thing) -> Found;
    /// What is written in the one that was found last; nothing when that is only the person's.
    fn written(&mut self) -> Option<String>;
    /// What is by now in a box they were in a moment ago, or chosen in a list; nothing if it is gone, or only the
    /// person's.
    fn written_in(&mut self, thing: &Thing) -> Option<String>;
    /// When this point was pressed, was something else over the one that was found last?
    fn is_covered(&mut self, x: i32, y: i32) -> bool;
    /// The program in front has more rights than Navi: nothing done in it can be seen.
    fn is_closed(&mut self) -> bool;
    /// Brings it to sight. False if the program does not do that.
    fn bring(&mut self, thing: &Thing) -> bool;
}

/// What the person tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// While it watches: it looks away, and back.
    Pause,
    /// While it watches: the last step was a mistake.
    Undo,
    /// It was all; or, while it teaches, no more of it.
    Finish,
    Next,
    Back,
    /// While it teaches: brings what is out of sight, again.
    Bring,
}

/// How the one who learns is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// It is there: do it.
    Show,
    /// It is there, and does not answer yet.
    Off,
    /// Something may still be loading.
    Looking,
    /// It is in another window, or not open yet.
    Elsewhere,
    /// It is further up or down, and can be brought to sight.
    Hidden,
    /// The same, and only they can get there.
    Away,
    /// They pressed something else.
    Missed,
    /// It was looked for, and is not there.
    Lost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    /// From 0.
    pub step: usize,
    pub of: usize,
    pub state: State,
    /// Where it is on the screen.
    pub area: Option<Area>,
    /// The site they really are in, as the browser says it: “loja.com”.
    pub place: String,
    /// The window where the lesson was, to come back to; 0 if it was nowhere yet.
    pub window: isize,
    /// It is still that window, with something else in it: another tab.
    pub is_tab: bool,
    /// Nothing changed since what they pressed last: a page that is still coming may lose a press.
    pub is_stuck: bool,
}

/// Why what is being recorded may not be whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Windows does not let anybody see what is done in that program.
    Closed,
    /// A lesson has no more steps than these.
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// While it watches: what there is so far.
    Watching { steps: Vec<Stage>, paused: bool, trouble: Option<Trouble> },
    /// It was all.
    Watched(Vec<Stage>),
    /// While it teaches.
    At(Now),
    /// They did what was shown. What comes next is said when it is there.
    Done,
    /// Taught to the end, or stopped before it, in this step.
    Taught { whole: bool, step: usize },
    /// For the person.
    Failed(String),
}

enum Order {
    Watch,
    Teach(Guide, usize),
    Move(Move),
}

/// In a thread of its own, one thing at a time.
#[derive(Clone)]
pub struct Teacher {
    orders: mpsc::Sender<Order>,
}

impl Teacher {
    /// Nothing on a system without it. `tell` is called from its thread.
    pub fn new(tell: impl Fn(News) + Send + 'static) -> Option<Self> {
        #[cfg(windows)]
        return Some(Self::with(windows::WindowsEyes::new, tell));
        #[cfg(not(windows))]
        {
            let _ = tell;
            None
        }
    }

    pub(crate) fn with<E: Eyes>(
        eyes: impl Fn() -> Result<E, String> + Send + 'static,
        tell: impl Fn(News) + Send + 'static,
    ) -> Self {
        let (orders, inbox) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(order) = inbox.recv() {
                if matches!(order, Order::Move(_)) {
                    continue;
                }
                match eyes() {
                    Ok(eyes) => attend(&inbox, order, eyes, &tell),
                    Err(why) => tell(News::Failed(why)),
                }
            }
        });
        Self { orders }
    }

    /// Watches what the person does from now on, in place of anything else it was doing.
    pub fn watch(&self) {
        // Without its thread there is nobody to watch, and nothing comes of it.
        let _ = self.orders.send(Order::Watch);
    }

    /// From this step on.
    pub fn teach(&self, guide: Guide, from: usize) {
        let _ = self.orders.send(Order::Teach(guide, from));
    }

    pub fn step(&self, step: Move) {
        let _ = self.orders.send(Order::Move(step));
    }
}

enum Doing {
    Nothing,
    Watching(Box<record::Recording>),
    Teaching(Box<teach::Teaching>),
}

fn attend(inbox: &mpsc::Receiver<Order>, first: Order, mut eyes: impl Eyes, tell: &impl Fn(News)) {
    let mut first = Some(first);
    let mut doing = Doing::Nothing;
    loop {
        let wait = match &doing {
            Doing::Nothing => IDLE,
            Doing::Watching(_) => WATCHING,
            Doing::Teaching(_) => TEACHING,
        };
        let order = first.take().map_or_else(|| inbox.recv_timeout(wait), Ok);
        let now = Instant::now();
        match order {
            Ok(Order::Watch) => {
                // What was pressed until now was to ask for this.
                eyes.did();
                doing = Doing::Watching(Box::new(record::Recording::new(now)));
                tell(News::Watching { steps: Vec::new(), paused: false, trouble: None });
            }
            Ok(Order::Teach(guide, from)) => {
                eyes.did();
                doing = Doing::Teaching(Box::new(teach::Teaching::new(guide, from, now)));
            }
            Ok(Order::Move(step)) => match &mut doing {
                Doing::Nothing => {}
                Doing::Watching(recording) => {
                    if step == Move::Finish {
                        tell(News::Watched(recording.finish(&mut eyes)));
                        doing = Doing::Nothing;
                    } else {
                        recording.step(step, &mut eyes);
                    }
                }
                Doing::Teaching(teaching) => teaching.step(step, now),
            },
            Err(RecvTimeoutError::Timeout) if matches!(doing, Doing::Nothing) => return,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let (news, is_over) = match &mut doing {
            Doing::Nothing => continue,
            Doing::Watching(recording) => (recording.tick(&mut eyes, now), false),
            Doing::Teaching(teaching) => (teaching.tick(&mut eyes, now), teaching.is_over()),
        };
        if let Some(news) = news {
            tell(news);
        }
        if is_over {
            doing = Doing::Nothing;
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::collections::HashMap;

    use super::*;

    /// Somebody at a computer: what is in front of them, and what they do.
    #[derive(Default)]
    pub struct FakeEyes {
        pub spot: Spot,
        /// Set by who makes the time go by.
        pub now: Option<Instant>,
        pub did: Vec<Did>,
        /// Done some time ago, and told only now.
        pub done: Vec<(Instant, Did)>,
        /// What they do while the box says what is in it.
        pub meanwhile: Vec<Did>,
        /// How long it takes to say what was pressed.
        pub slow: Duration,
        /// By the name of the thing, where it is; the height is always 20.
        pub there: HashMap<String, (i32, i32)>,
        pub kinds: HashMap<String, &'static str>,
        pub hidden: Vec<String>,
        /// There, and not to be pressed yet.
        pub off: Vec<String>,
        /// Something is over all of it.
        pub is_covered: bool,
        /// What has the keyboard, when it is no box.
        pub focus: Option<Thing>,
        pub is_closed: bool,
        /// A program that does not scroll for others.
        pub is_still: bool,
        /// Of the browser, and not of the page.
        pub around: Vec<String>,
        pub field: Option<Field>,
        /// What is in the boxes that nobody is in.
        pub texts: HashMap<String, String>,
        pub brought: usize,
        found: String,
    }

    impl Did {
        pub fn keys(keys: &str) -> Self {
            Self::Keys { keys: keys.into(), on: On::Nothing }
        }
    }

    impl FakeEyes {
        pub fn at_page(address: &str) -> Self {
            let spot = Spot { window: 1, app: "chrome".into(), address: address.into(), title: String::new() };
            Self { spot, ..Self::default() }
        }

        pub fn put(&mut self, kind: &'static str, name: &str, x: i32, y: i32) {
            self.there.insert(name.into(), (x, y));
            self.kinds.insert(name.into(), kind);
        }

        pub fn click(&mut self, name: &str) {
            let (x, y) = self.there[name];
            self.did.push(Did::Mouse { x: x + 5, y: y + 5, other: false });
        }

        /// With nothing to write, they only get there.
        pub fn writes(&mut self, name: &str, text: &str) {
            self.did.extend((!text.is_empty()).then_some(Did::Typed));
            let thing = Thing::new("Edit", name);
            self.field = Some(Field { id: name.into(), thing, text: Some(text.into()), long: false });
        }

        pub fn thing(&self, name: &str) -> Thing {
            Thing::new(self.kinds.get(name).copied().unwrap_or("Button"), name)
        }
    }

    impl Eyes for FakeEyes {
        fn spot(&mut self) -> Option<Spot> {
            Some(self.spot.clone())
        }
        fn did(&mut self) -> Vec<(Instant, Did)> {
            let mut did = std::mem::take(&mut self.did);
            for one in &mut did {
                if let Did::Keys { keys, on: on @ On::Nothing } = one
                    && matches!(keys.as_str(), "enter" | "space")
                {
                    let in_box = self.field.clone().map(On::Box);
                    *on = self.focus.clone().map(On::Thing).or(in_box).unwrap_or_default();
                }
            }
            let now = self.now.unwrap_or_else(Instant::now);
            std::mem::take(&mut self.done).into_iter().chain(did.into_iter().map(|did| (now, did))).collect()
        }
        fn at(&mut self, x: i32, y: i32) -> At {
            let is_there = |(_, (left, top)): &(&String, &(i32, i32))| {
                (*left..left + 80).contains(&x) && (*top..top + 20).contains(&y)
            };
            let read = self.now.unwrap_or_else(Instant::now) + self.slow;
            match self.there.iter().find(is_there).map(|(name, _)| name.clone()) {
                Some(name) if name == "Navi" => At::Ours,
                Some(name) if name == "Iniciar" => At::Passage,
                Some(name) => {
                    let thing = self.thing(&name);
                    let text = self.texts.get(&name).cloned();
                    At::Thing { writes: thing.kind == "Edit", thing, text, read, around: self.around.contains(&name) }
                }
                None => At::Thing { thing: Thing::default(), writes: false, text: None, read, around: false },
            }
        }
        fn field(&mut self) -> Option<Field> {
            self.did.append(&mut self.meanwhile);
            self.field.clone()
        }
        fn written(&mut self) -> Option<String> {
            self.texts.get(&self.found).cloned()
        }
        fn written_in(&mut self, thing: &Thing) -> Option<String> {
            self.texts.get(&thing.name).cloned()
        }
        fn find(&mut self, thing: &Thing) -> Found {
            self.found.clone_from(&thing.name);
            if self.hidden.contains(&thing.name) {
                return Found::Hidden;
            }
            let is_off = self.off.contains(&thing.name);
            self.there.get(&thing.name).map_or(Found::Gone, |&(left, top)| {
                let area = Area { left, top, right: left + 80, bottom: top + 20 };
                if is_off { Found::Off(area) } else { Found::Here(area) }
            })
        }
        fn is_covered(&mut self, _: i32, _: i32) -> bool {
            self.is_covered
        }
        fn is_closed(&mut self) -> bool {
            self.is_closed
        }
        fn bring(&mut self, thing: &Thing) -> bool {
            if self.is_still {
                return false;
            }
            self.brought += 1;
            self.hidden.retain(|name| *name != thing.name);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_the_same_place_in_any_browser() {
        let spot = |app: &str, address: &str| Spot {
            window: 1,
            app: app.into(),
            address: address.into(),
            title: String::new(),
        };
        let stage = Stage { app: "chrome".into(), site: "https://www.loja.com".into(), ..Stage::default() };
        assert!(spot("firefox", "http://loja.com/pedidos?x=1").is_where(&stage));
        assert!(!spot("chrome", "https://outra.com").is_where(&stage) && !spot("chrome", "").is_where(&stage));
        let excel = Stage { app: "EXCEL".into(), ..Stage::default() };
        assert!(spot("excel", "").is_where(&excel) && !spot("winword", "").is_where(&excel));
        assert_eq!(spot("chrome", "https://loja.com/a/b?c").site(), "https://loja.com");
        assert_eq!(
            (spot("chrome", "chrome://settings").site(), spot("chrome", "").site()),
            (String::new(), String::new())
        );
        // One browser is as good as another, and only a browser.
        let tab = Stage { app: "chrome".into(), ..Stage::default() };
        assert!(spot("msedge", "").is_where(&tab) && !spot("excel", "").is_where(&tab));
    }

    #[test]
    fn it_watches_and_then_teaches_from_its_thread() {
        let (tell, told) = mpsc::channel();
        let teacher = Teacher::with(
            || {
                let mut eyes = fake::FakeEyes::at_page("https://loja.com");
                eyes.put("Button", "Exportar", 10, 10);
                Ok(eyes)
            },
            move |news| drop(tell.send(news)),
        );
        let next = || told.recv_timeout(Duration::from_secs(5)).expect("news");
        teacher.step(Move::Next);
        teacher.watch();
        assert_eq!(next(), News::Watching { steps: Vec::new(), paused: false, trouble: None });
        teacher.step(Move::Finish);
        assert_eq!(next(), News::Watched(Vec::new()));
        let thing = Thing::new("Button", "Exportar");
        let act = navi_core::data::guides::Act::Press { thing, how: Default::default(), any: false };
        let step = Stage { app: "chrome".into(), site: "https://loja.com".into(), act, ..Stage::default() };
        teacher.teach(Guide { name: "X".into(), steps: vec![step], ..Guide::default() }, 0);
        assert!(matches!(next(), News::At(Now { step: 0, of: 1, state: State::Show, area: Some(_), .. })));
        teacher.step(Move::Finish);
        assert_eq!(next(), News::Taught { whole: false, step: 0 });
    }
}
