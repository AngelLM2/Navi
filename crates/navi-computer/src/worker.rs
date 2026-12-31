//! One job at a time, with whatever hands there are.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use base64::Engine as _;
use image::RgbaImage;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use navi_core::tools::{Picture, ToolOutput, called};
use serde_json::{Map, Value};
use tokio::sync::mpsc::UnboundedSender;

use crate::keys::Key;
use crate::reading::Area;
use crate::{Button, Context, Element, Focus, Hands, Job, Pointed, Shot, Size, WindowInfo, keys, risk};

/// Larger pictures are made smaller by the providers anyway, and then the places in them move.
const LONGEST_SIDE: u32 = 1568;
const MOST_ELEMENTS: usize = 350;
const MOST_LETTERS: usize = 300;
const LONGEST_SELECTION: usize = 20_000;
/// For the window to follow what was done to it, before it is looked at again.
const SETTLE: u64 = 350;
/// The longest it waits for something to show up.
const LONGEST_WAIT: u32 = 60;
/// Letters typed between one look at the person and the next.
const BITE: usize = 20;
/// Pressing this close to what was shown is pressing it, in pixels.
const AROUND: i32 = 8;
const PASSWORD: &str = "this is a password field: only the person types there. Ask them to";

pub(crate) fn work<H: Hands>(
    inbox: &mpsc::Receiver<Job>,
    hands: Result<H, String>,
    point: UnboundedSender<Option<Pointed>>,
    in_line: Arc<AtomicUsize>,
) {
    let mut desk = hands.map(|hands| Desk::new(hands, point, in_line.clone()));
    while let Ok(job) = inbox.recv() {
        if matches!(job, Job::Context(_) | Job::Zoom { .. }) {
            in_line.fetch_sub(1, Ordering::Relaxed);
        }
        // Whoever asked may have given up: then nobody gets the answer.
        match (job, &mut desk) {
            (Job::Begin, Ok(desk)) => desk.begin(),
            (Job::Begin, Err(_)) => {}
            (Job::Call { name, arguments, answer }, Ok(desk)) => {
                // Stopped while it waited for its turn: it is not done any more.
                if !answer.is_closed() {
                    let output = desk.call(&name, &arguments, &|| answer.is_closed());
                    let _ = answer.send(output);
                }
            }
            (
                Job::Call { answer, .. }
                | Job::Picture(answer)
                | Job::Reading(answer)
                | Job::Open(_, answer)
                | Job::Zoom { answer, .. },
                Err(why),
            ) => {
                let _ = answer.send(ToolOutput::failure(why.clone()));
            }
            (Job::Danger { name, arguments, answer }, Ok(desk)) => {
                let _ = answer.send(desk.danger(&name, &arguments));
            }
            (Job::Danger { answer, .. }, Err(_)) => {
                let _ = answer.send(None);
            }
            (Job::Context(answer), Ok(desk)) => {
                let _ = answer.send(desk.context());
            }
            (Job::Context(answer), Err(_)) => {
                let _ = answer.send(None);
            }
            (Job::Picture(answer), Ok(desk)) => {
                let _ = answer.send(desk.look(false).unwrap_or_else(ToolOutput::failure));
            }
            (Job::Reading(answer), Ok(desk)) => {
                let _ = answer.send(desk.read().unwrap_or_else(ToolOutput::failure));
            }
            (Job::Open(what, answer), Ok(desk)) => {
                let _ = answer.send(desk.open(&what).unwrap_or_else(ToolOutput::failure));
            }
            (Job::Zoom { to, whole_screen, times, answer }, Ok(desk)) => {
                let _ = answer.send(desk.zoom(to, whole_screen, times).unwrap_or_else(ToolOutput::failure));
            }
        }
    }
}

/// From the pixels of the last picture to the screen's.
#[derive(Debug, Clone, Copy)]
struct View {
    left: i32,
    top: i32,
    scale: f64,
    width: u32,
    height: u32,
}

/// What was judged, and may have been shown to the person: only this is done, and only there.
struct Judged {
    name: String,
    arguments: Map<String, Value>,
    window: Option<isize>,
    danger: Option<String>,
}

enum Halt {
    /// It could not be done.
    Why(String),
    /// The person wants it to stop.
    Stopped,
}

impl From<String> for Halt {
    fn from(why: String) -> Self {
        Self::Why(why)
    }
}

impl From<&str> for Halt {
    fn from(why: &str) -> Self {
        Self::Why(why.to_owned())
    }
}

struct Desk<H> {
    hands: H,
    elements: Vec<Element>,
    view: Option<View>,
    /// The window the model knows: it read it, looked at it or went to it.
    known: Option<WindowInfo>,
    judged: Option<Judged>,
    /// The window was read again by Navi itself, and the numbers the model has are of another reading.
    renumbered: bool,
    /// The person pressed Esc since the question was asked.
    stopped: bool,
    point: UnboundedSender<Option<Pointed>>,
    /// How many things the person asked for that wait for this one to end.
    in_line: Arc<AtomicUsize>,
    /// How many steps larger (or smaller) than it was each window is, with what it shows: the way back. A
    /// browser keeps a size for each site.
    resized: HashMap<(isize, String), i32>,
}

enum Target {
    Element(usize),
    Place(i32, i32),
}

fn acts(name: &str) -> bool {
    !matches!(name, "list_windows" | "read_window" | "look_at_screen" | "wait" | "point_at")
}

impl<H: Hands> Desk<H> {
    fn new(hands: H, point: UnboundedSender<Option<Pointed>>, in_line: Arc<AtomicUsize>) -> Self {
        Self {
            hands,
            elements: Vec::new(),
            view: None,
            known: None,
            judged: None,
            renumbered: false,
            stopped: false,
            point,
            in_line,
            resized: HashMap::new(),
        }
    }

    fn begin(&mut self) {
        self.forget();
        self.judged = None;
        self.hands.stopped();
        self.stopped = false;
    }

    /// Another window: what was seen is no longer there.
    fn forget(&mut self) {
        self.elements.clear();
        self.view = None;
        self.known = None;
    }

    /// Called right before each call. What it finds here has to be the same when the call comes: in
    /// between, the person may have been asked, and the world did not wait.
    fn danger(&mut self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        self.stopped |= self.hands.stopped();
        let window = if acts(name) { self.hands.window().ok().map(|window| window.id) } else { None };
        let danger = self.judge(name, arguments);
        self.judged =
            Some(Judged { name: name.to_owned(), arguments: arguments.clone(), window, danger: danger.clone() });
        danger
    }

    /// Judged by what is there now, not by what the model says.
    fn judge(&mut self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        match name {
            "click" => {
                let name = match self.target(arguments).ok()?? {
                    Target::Element(index) => self.hands.name_of(index),
                    Target::Place(x, y) => self.hands.name_at(x, y),
                };
                let why = navi_core::tools::risk::of_press(name.as_deref())?;
                let window = self.hands.window().map(|window| window.title).unwrap_or_default();
                Some(navi_core::tools::risk::in_place(why, &window))
            }
            "press_keys" => risk::of_keys(&keys::parse(text(arguments, "keys").ok()?).ok()?, &self.hands.focus()),
            "type_text" => risk::of_text(text(arguments, "text").ok()?, &self.hands.focus()),
            "open" => navi_core::tools::risk::of_open(text(arguments, "what").ok()?),
            _ => None,
        }
    }

    fn call(&mut self, name: &str, arguments: &Map<String, Value>, given_up: &dyn Fn() -> bool) -> ToolOutput {
        let judged = self.judged.take();
        // An Esc while the person was being asked was about something else: they said yes after it.
        self.hands.stopped();
        if std::mem::take(&mut self.stopped) {
            return stopped();
        }
        let done = match self.check(name, arguments, judged) {
            Ok(()) => self.do_it(name, arguments, given_up),
            Err(why) => Err(Halt::Why(why)),
        };
        match done {
            Ok(output) => {
                if acts(name) {
                    self.hands.wait(SETTLE);
                    // Where it led is known too: a dialog, another window.
                    self.known = self.hands.window().ok();
                }
                output
            }
            Err(Halt::Why(why)) => ToolOutput::failure(why),
            Err(Halt::Stopped) => stopped(),
        }
    }

    /// Is this what was judged, in the window it was judged in, and as harmless as it was?
    fn check(&mut self, name: &str, arguments: &Map<String, Value>, judged: Option<Judged>) -> Result<(), String> {
        if !acts(name) {
            return Ok(());
        }
        let judged = judged.filter(|judged| judged.name == name && judged.arguments == *arguments);
        let judged = judged.ok_or("it was not checked first: try again")?;
        if matches!(name, "open" | "switch_to_window") {
            return Ok(());
        }
        let window = self.hands.window()?;
        if judged.window != Some(window.id) {
            return Err(format!(
                "the person went to another window ({}), so it was not done there. Look before going on",
                window.title
            ));
        }
        match &self.known {
            None => return Err("look before acting: use read_window or look_at_screen".to_owned()),
            // A dialog or a menu of the same program is still the same place.
            Some(known) if known.id != window.id && known.process != window.process => {
                return Err(format!(
                    "the person is in another window now ({}). Look at it, or use switch_to_window",
                    window.title
                ));
            }
            Some(_) => {}
        }
        let now = self.judge(name, arguments);
        if now.is_some() && now != judged.danger {
            return Err("what is there changed in the meantime, so it was not done. Look again".to_owned());
        }
        Ok(())
    }

    /// Between the pieces of something long: may it go on?
    fn go_on(&mut self, window: isize, given_up: &dyn Fn() -> bool) -> Result<(), Halt> {
        if given_up() || self.hands.stopped() {
            return Err(Halt::Stopped);
        }
        if !self.hands.is_there(window) {
            return Err("the person went to another window, so it stopped halfway. Look before going on".into());
        }
        Ok(())
    }

    fn do_it(
        &mut self,
        name: &str,
        arguments: &Map<String, Value>,
        given_up: &dyn Fn() -> bool,
    ) -> Result<ToolOutput, Halt> {
        let done = |text: &str| Ok(ToolOutput::text(text));
        match name {
            "list_windows" => {
                let lines: Vec<String> =
                    self.hands.windows()?.iter().map(|window| format!("- {} ({})", window.title, window.app)).collect();
                done(if lines.is_empty() { "No window is open.".to_owned() } else { lines.join("\n") }.as_str())
            }
            "read_window" => Ok(self.read()?),
            "look_at_screen" => Ok(self.look(flag(arguments, "whole_screen"))?),
            "wait" => {
                let until = text(arguments, "until").ok().map(str::to_lowercase);
                let longest = if until.is_some() { f64::from(LONGEST_WAIT) } else { 10.0 };
                let seconds = arguments.get("seconds").and_then(Value::as_f64);
                let seconds = seconds.unwrap_or(if until.is_some() { 20.0 } else { 1.0 }).clamp(0.1, longest);
                for tenth in 0..(seconds * 10.0).round() as u32 {
                    if given_up() || self.hands.stopped() {
                        return Err(Halt::Stopped);
                    }
                    if self.in_line.load(Ordering::Relaxed) > 0 {
                        return done(
                            "Waited less: the person asked for something else. Wait again if it is still needed.",
                        );
                    }
                    if let Some(until) = until.as_ref().filter(|_| tenth % 5 == 0) {
                        self.renumbered = true;
                        // While something loads it may not be readable for a moment.
                        let elements = self.hands.elements().unwrap_or_default();
                        let has = |text: &String| text.to_lowercase().contains(until);
                        if elements.iter().any(|element| has(&element.name) || has(&element.value)) {
                            self.known = self.hands.window().ok();
                            return done("It is there.");
                        }
                    }
                    self.hands.wait(100);
                }
                if until.is_some() {
                    return Err("it did not show up in that time: look at what is there".into());
                }
                done("Waited.")
            }
            "open" => Ok(self.open(text(arguments, "what")?)?),
            "switch_to_window" => {
                let wanted = text(arguments, "window")?;
                let windows = self.hands.windows()?;
                let names: Vec<String> = windows.iter().map(|w| format!("{} ({})", w.title, w.app)).collect();
                let index = best(wanted, &names).map_err(|why| format!("{why} Open windows: {}", names.join("; ")))?;
                self.hands.switch_to(windows[index].id)?;
                self.forget();
                done(&format!("Now in {}.", names[index]))
            }
            "click" => {
                let button = if arguments.get("button").and_then(Value::as_str) == Some("right") {
                    Button::Right
                } else {
                    Button::Left
                };
                let times = if flag(arguments, "double") { 2 } else { 1 };
                match self.target(arguments)?.ok_or("say which element, or x and y")? {
                    Target::Element(index) => {
                        let element = &self.elements[index];
                        if !element.enabled {
                            return Err("that element is disabled now".into());
                        }
                        if self.hands.name_of(index).is_none_or(|name| name != element.name) {
                            return Err("that element is not what it was: use read_window again".into());
                        }
                        self.hands.press(index, button, times)?;
                    }
                    Target::Place(x, y) => self.hands.click(x, y, button, times)?,
                }
                done("Clicked. Look again to see what changed.")
            }
            "type_text" => {
                let window = self.hands.window()?.id;
                let focus = self.hands.focus();
                if focus.password {
                    return Err(PASSWORD.into());
                }
                self.write(text(arguments, "text")?, window, given_up)?;
                done(&format!("Typed into {}.", place_of(&focus)))
            }
            "press_keys" => {
                let window = self.hands.window()?.id;
                let keys = keys::parse(text(arguments, "keys")?)?;
                let writes = matches!(keys.last(), Some(Key::Letter(_) | Key::Space | Key::Insert));
                if writes && self.hands.focus().password {
                    return Err(PASSWORD.into());
                }
                // These are to go somewhere else.
                let leaves = keys.iter().any(|key| matches!(key, Key::Alt | Key::Win));
                let times = arguments.get("times").and_then(Value::as_u64).unwrap_or(1).clamp(1, 50);
                for time in 0..times {
                    if time > 0 && !leaves {
                        self.go_on(window, given_up)?;
                    }
                    self.hands.keys(&keys)?;
                }
                done("Pressed. Look again to see what changed.")
            }
            "scroll" => {
                let window = self.hands.window()?.id;
                let amount = arguments.get("amount").and_then(Value::as_i64).unwrap_or(5).clamp(1, 30);
                let (right, down) = match text(arguments, "direction")? {
                    "up" => (0, -1),
                    "down" => (0, 1),
                    "left" => (-1, 0),
                    "right" => (1, 0),
                    other => return Err(format!("“{other}” is not a direction").into()),
                };
                let at = match self.target(arguments)? {
                    Some(Target::Place(x, y)) => Some((x, y)),
                    _ => None,
                };
                for notch in 0..amount {
                    if notch > 0 {
                        self.go_on(window, given_up)?;
                    }
                    self.hands.scroll(at, right, down)?;
                }
                done("Scrolled.")
            }
            "point_at" => {
                let target = self.target(arguments)?.ok_or("say which element, or x and y")?;
                let say = text(arguments, "say")?.to_owned();
                let seconds = arguments.get("seconds").and_then(Value::as_f64).unwrap_or(60.0).clamp(5.0, 150.0);
                let how = self.show(&target, &say, seconds, given_up);
                // Whatever came of it, the mark goes away. Without a window to show it, nobody saw it.
                let _ = self.point.send(None);
                done(how?)
            }
            _ => Err("there is no such tool".into()),
        }
    }

    /// Until the person presses there, or something else happens.
    fn show(
        &mut self,
        target: &Target,
        say: &str,
        seconds: f64,
        given_up: &dyn Fn() -> bool,
    ) -> Result<&'static str, Halt> {
        let window = self.hands.window()?.id;
        let mut shown = None;
        // What they pressed until now was about something else.
        self.hands.pressed();
        for tenth in 0..(seconds * 10.0).round() as u32 {
            if given_up() || self.hands.stopped() {
                return Err(Halt::Stopped);
            }
            if self.in_line.load(Ordering::Relaxed) > 0 {
                return Ok("They asked for something else meanwhile, and the mark is gone. Point again if they go on.");
            }
            // The window may be moved, or what is in it.
            if tenth % 5 == 0 {
                let Some(area) = self.where_is(target) else {
                    return if shown.is_none() {
                        Err("it is out of sight: scroll to it and read_window again".into())
                    } else {
                        Ok("It is not there any more: maybe they did it. Look again.")
                    };
                };
                if shown != Some(area) {
                    shown = Some(area);
                    let _ = self.point.send(Some(Pointed { area, say: say.to_owned() }));
                }
            }
            if let (Some(area), Some((x, y))) = (shown, self.hands.pressed())
                && area.holds(x, y, AROUND)
            {
                self.hands.wait(SETTLE);
                return Ok("The person clicked there. Look again before the next step.");
            }
            if tenth % 5 == 4 && !self.hands.is_there(window) && self.hands.window()?.id != window {
                return Ok("Another window is in front now: maybe they did it. Look again.");
            }
            self.hands.wait(100);
        }
        Ok("They have not clicked there yet, and the mark is gone. Ask whether they found it.")
    }

    fn where_is(&mut self, target: &Target) -> Option<Area> {
        match target {
            Target::Element(index) => {
                let name = self.elements.get(*index)?.name.clone();
                self.hands.name_of(*index).filter(|now| *now == name)?;
                self.hands.area_of(*index)
            }
            // A picture does not tell how large the thing is.
            Target::Place(x, y) => Some(Area { left: x - 24, top: y - 24, right: x + 24, bottom: y + 24 }),
        }
    }

    /// The page or the document, when the program does that; or the whole screen.
    fn zoom(&mut self, to: Size, whole_screen: bool, times: Option<u32>) -> Result<ToolOutput, String> {
        let window = self.hands.window()?;
        let way = if whole_screen { Way::Screen } else { way_of(&window.app) };
        let of = (window.id, window.title.clone());
        let steps = self.resized.get(&of).copied().unwrap_or(0);
        if to == Size::Normal {
            // First what was changed here, back by the same steps: the person may like it at 125%, and may have
            // the Magnifier on for themselves.
            if steps != 0 && !whole_screen {
                self.resize(way, steps < 0, steps.unsigned_abs())?;
                self.resized.remove(&of);
            } else if self.hands.magnified() > 1.0 {
                self.hands.magnify(Size::Normal)?;
            } else if way == Way::Keys {
                self.hands.keys(&[Key::Ctrl, Key::Letter('0')])?;
                // A browser does it for the whole site, and what it shows may be another page of it.
                self.resized.retain(|(id, _), _| *id != window.id);
            }
            return Ok(ToolOutput::text("It is back to its normal size."));
        }
        let larger = to == Size::Larger;
        if way == Way::Screen {
            let mut size = 1.0;
            for _ in 0..times.unwrap_or(1).clamp(1, 4) {
                size = self.hands.magnify(to)?;
            }
            return Ok(ToolOutput::text(if size > 1.0 {
                format!(
                    "The whole screen is at {:.0}% now, by the Windows Magnifier, and goes with the mouse. \
                     Win+Esc ends it, or zoom with “normal”.",
                    size * 100.0
                )
            } else {
                "The Magnifier is off: the screen is at its normal size.".to_owned()
            }));
        }
        let count = times.unwrap_or(2).clamp(1, 10);
        self.resize(way, larger, count)?;
        let change = i32::try_from(count).unwrap_or(1) * if larger { 1 } else { -1 };
        self.resized.insert(of, steps + change);
        Ok(ToolOutput::text(format!(
            "What “{}” shows is {} now, by {count} steps. If they want more, ask for more; “normal” goes back.",
            window.title,
            if larger { "larger" } else { "smaller" }
        )))
    }

    fn resize(&mut self, way: Way, larger: bool, times: u32) -> Result<(), String> {
        for _ in 0..times {
            if way == Way::Wheel {
                self.hands.resize(larger)?;
            } else {
                self.hands.keys(&[Key::Ctrl, Key::Letter(if larger { '+' } else { '-' })])?;
            }
            self.hands.wait(60);
        }
        Ok(())
    }

    /// In small bites, each only if the person still wants it and is still there.
    fn write(&mut self, text: &str, window: isize, given_up: &dyn Fn() -> bool) -> Result<(), Halt> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if let Some(odd) = text.chars().find(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
            return Err(format!("the text has a character that cannot be typed (U+{:04X})", u32::from(odd)).into());
        }
        let mut first = true;
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                self.go_on(window, given_up)?;
                // In a chat, Enter alone would send.
                self.hands.keys(&[Key::Shift, Key::Enter])?;
            }
            for (index, words) in line.split('\t').enumerate() {
                if index > 0 {
                    self.go_on(window, given_up)?;
                    self.hands.keys(&[Key::Tab])?;
                }
                let letters: Vec<char> = words.chars().collect();
                for bite in letters.chunks(BITE) {
                    if !std::mem::take(&mut first) {
                        self.go_on(window, given_up)?;
                    }
                    self.hands.write(&bite.iter().collect::<String>())?;
                }
            }
        }
        Ok(())
    }

    fn context(&mut self) -> Option<Context> {
        let window = self.hands.window().ok()?;
        let selection = self.hands.selection().filter(|text| !text.trim().is_empty());
        Some(Context { window, selection: selection.map(|text| text.chars().take(LONGEST_SELECTION).collect()) })
    }

    fn read(&mut self) -> Result<ToolOutput, String> {
        let window = self.hands.window()?;
        self.elements = self.hands.elements()?;
        self.renumbered = false;
        self.known = Some(window.clone());
        let mut said = format!("Window: {} ({})\n", window.title, window.app);
        for (index, element) in self.elements.iter().enumerate().take(MOST_ELEMENTS) {
            let _ = write!(said, "[{index}] {} \"{}\"", element.kind, cut(&element.name));
            if !element.value.is_empty() && element.value != element.name {
                let _ = write!(said, " = \"{}\"", cut(&element.value));
            }
            said.push_str(if element.enabled { "\n" } else { " (disabled)\n" });
        }
        match self.elements.len() {
            0 => said.push_str("Nothing in it can be read this way: use look_at_screen."),
            count if count > MOST_ELEMENTS => {
                let _ = write!(said, "(and {} more: scroll, or use look_at_screen)", count - MOST_ELEMENTS);
            }
            _ => {}
        }
        Ok(ToolOutput { place: Some(window.app), ..ToolOutput::text(said) })
    }

    fn look(&mut self, whole_screen: bool) -> Result<ToolOutput, String> {
        let window = self.hands.window()?;
        let Shot { image, left, top } = self.hands.shot(whole_screen)?;
        let (wide, high) = image.dimensions();
        if wide == 0 || high == 0 {
            return Err("the picture came out empty".to_owned());
        }
        let scale = (f64::from(wide.max(high)) / f64::from(LONGEST_SIDE)).max(1.0);
        let (width, height) = ((f64::from(wide) / scale) as u32, (f64::from(high) / scale) as u32);
        let (width, height) = (width.max(1), height.max(1));
        let small =
            if scale > 1.0 { image::imageops::resize(&image, width, height, FilterType::Triangle) } else { image };
        self.view = Some(View { left, top, scale, width, height });
        self.known = Some(window.clone());
        let what = if whole_screen {
            "The whole screen".to_owned()
        } else {
            format!("Window: {} ({})", window.title, window.app)
        };
        Ok(ToolOutput {
            text: format!("{what}. {width}x{height} pixels."),
            pictures: vec![picture(small)?],
            ..ToolOutput::default()
        })
    }

    fn open(&mut self, what: &str) -> Result<ToolOutput, String> {
        let is_place = what.contains("://") || what.contains(['\\', '/']) || what.contains(':');
        let (name, address) = if is_place {
            (what.to_owned(), what.to_owned())
        } else {
            let mut apps = self.hands.apps()?;
            let names: Vec<String> = apps.iter().map(|(name, _)| name.clone()).collect();
            let index = best(what, &names)?;
            apps.swap_remove(index)
        };
        self.hands.open(&address)?;
        self.forget();
        // Something new takes longer to show than a click.
        self.hands.wait(1200);
        Ok(ToolOutput::text(format!("Opened {name}. It may still be loading: look before going on.")))
    }

    /// By its name it is looked for in the window as it is now.
    fn target(&mut self, arguments: &Map<String, Value>) -> Result<Option<Target>, String> {
        let number = |name: &str| arguments.get(name).and_then(Value::as_f64);
        if let Ok(name) = text(arguments, "name") {
            // The numbers the model has are of the reading before this one, even if all looks the same.
            self.renumbered = true;
            self.elements = self.hands.elements()?;
            let kind = text(arguments, "kind").unwrap_or_default();
            let all: Vec<(&str, &str)> =
                self.elements.iter().map(|element| (element.kind.as_str(), element.name.as_str())).collect();
            let nth = arguments.get("nth").and_then(Value::as_u64).and_then(|nth| usize::try_from(nth).ok());
            return called(&all, name, kind, nth).map(|index| Some(Target::Element(index)));
        }
        if let Some(index) = number("element") {
            if self.renumbered {
                return Err("the numbers changed: use read_window again".to_owned());
            }
            let index = index as usize;
            return if index < self.elements.len() {
                Ok(Some(Target::Element(index)))
            } else {
                Err("there is no such element: use read_window again".to_owned())
            };
        }
        let (Some(x), Some(y)) = (number("x"), number("y")) else { return Ok(None) };
        let view = self.view.ok_or("there is no picture yet: use look_at_screen first")?;
        if x < 0.0 || y < 0.0 || x >= f64::from(view.width) || y >= f64::from(view.height) {
            return Err(format!("that is outside the picture, which has {}x{} pixels", view.width, view.height));
        }
        let place = |at: f64, corner: i32| corner + ((at + 0.5) * view.scale) as i32;
        Ok(Some(Target::Place(place(x, view.left), place(y, view.top))))
    }
}

/// How a program makes what it shows larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Ctrl and the plus key.
    Keys,
    /// Ctrl and the wheel.
    Wheel,
    /// It does not: the whole screen is made larger.
    Screen,
}

fn way_of(app: &str) -> Way {
    const KEYS: &[&str] = &[
        "chrome",
        "msedge",
        "firefox",
        "brave",
        "opera",
        "vivaldi",
        "arc",
        "thorium",
        "librewolf",
        "zen",
        "code",
        "cursor",
        "windsurf",
        "notepad",
        "windowsterminal",
        "discord",
        "slack",
        "ms-teams",
        "teams",
        "whatsapp",
        "whatsapp.root",
        "obsidian",
        "notion",
        "spotify",
        "figma",
        "acrobat",
        "acrord32",
        "sumatrapdf",
    ];
    const WHEEL: &[&str] = &["winword", "excel", "powerpnt", "outlook", "soffice", "soffice.bin", "explorer"];
    let app = app.to_lowercase();
    if KEYS.contains(&app.as_str()) {
        Way::Keys
    } else if WHEEL.contains(&app.as_str()) {
        Way::Wheel
    } else {
        Way::Screen
    }
}

fn stopped() -> ToolOutput {
    ToolOutput { stopped: true, ..ToolOutput::failure("the person stopped it") }
}

fn flag(arguments: &Map<String, Value>, name: &str) -> bool {
    arguments.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("“{name}” is missing"))
}

fn cut(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= MOST_LETTERS { text } else { text.chars().take(MOST_LETTERS).chain(['…']).collect() }
}

fn place_of(focus: &Focus) -> String {
    if focus.name.is_empty() {
        format!("the window {}", cut(&focus.window))
    } else {
        format!("“{}”", cut(&focus.name))
    }
}

fn picture(image: RgbaImage) -> Result<Picture, String> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .into_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 82))
        .map_err(|error| error.to_string())?;
    Ok(Picture { kind: "image/jpeg".to_owned(), base64: base64::engine::general_purpose::STANDARD.encode(bytes) })
}

/// The one of `names` that `wanted` means. Two that fit as well are no answer: opening the wrong one is
/// worse than asking.
fn best(wanted: &str, names: &[String]) -> Result<usize, String> {
    let plain = |text: &str| -> String {
        text.to_lowercase()
            .chars()
            .map(|c| match c {
                'á' | 'à' | 'â' | 'ã' => 'a',
                'é' | 'ê' => 'e',
                'í' => 'i',
                'ó' | 'ô' | 'õ' => 'o',
                'ú' | 'ü' => 'u',
                'ç' => 'c',
                c => c,
            })
            .collect()
    };
    let wanted_plain = plain(wanted.trim());
    if wanted_plain.is_empty() {
        return Err("no name was given".to_owned());
    }
    let wanted_words: Vec<&str> = wanted_plain.split_whitespace().collect();
    let score = |name: &String| {
        let name = plain(name);
        if name == wanted_plain {
            4
        } else if name.starts_with(&wanted_plain) {
            3
        } else if name.contains(&wanted_plain) {
            2
        } else {
            u8::from(wanted_words.iter().all(|word| name.contains(word)))
        }
    };
    let top = names.iter().map(score).max().unwrap_or(0);
    let found: Vec<usize> = (0..names.len()).filter(|index| top > 0 && score(&names[*index]) == top).collect();
    match found.as_slice() {
        [] => Err(format!("Found nothing called “{wanted}”.")),
        [one] => Ok(*one),
        // The shortest name is the thing itself; the others are it with something more.
        several => {
            let mut by_length = several.to_vec();
            by_length.sort_by_key(|index| names[*index].chars().count());
            let options = || several.iter().take(8).map(|index| names[*index].as_str()).collect::<Vec<_>>().join("; ");
            if names[by_length[0]].chars().count() < names[by_length[1]].chars().count() && top >= 3 {
                Ok(by_length[0])
            } else {
                Err(format!("“{wanted}” may be: {}. Say which.", options()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_is_meant_and_asks_when_unsure() {
        let names: Vec<String> = [
            "Bloco de Notas",
            "Calculadora",
            "Word",
            "WordPad",
            "Visual Studio",
            "Visual Studio Code",
            "Olá - Chrome",
            "Oi - Chrome",
        ]
        .map(str::to_owned)
        .into();
        let found = |wanted: &str| best(wanted, &names).ok().map(|index| names[index].as_str());
        assert_eq!(found("bloco de notas"), Some("Bloco de Notas"));
        assert_eq!(found("calc"), Some("Calculadora"));
        assert_eq!(found("word"), Some("Word"));
        assert_eq!(found("visual studio"), Some("Visual Studio"));
        assert_eq!(found("code studio"), Some("Visual Studio Code"));
        assert_eq!(found("ola"), Some("Olá - Chrome"));
        assert_eq!(found("chrome"), None, "there are two");
        assert_eq!(found("photoshop"), None);
        assert_eq!(found(" "), None);
    }
}
