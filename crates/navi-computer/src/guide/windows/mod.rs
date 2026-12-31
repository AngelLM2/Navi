//! Somebody at a Windows: what they press and what is there.
#![allow(unsafe_code)]

mod hands;
mod looker;
mod under;

use std::sync::mpsc;
use std::time::{Duration, Instant};

use navi_core::data::guides::{ADDRESS, Thing};
use navi_core::data::store::plain;
use uiautomation::UIElement;
use uiautomation::patterns::{UIScrollItemPattern, UIValuePattern};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::EnumChildWindows;

use self::hands::{Hands, Moment};
use self::looker::{Looker, Noticed, Page, Shown};
use self::under::Answer;
use super::{At, Did, Eyes, Field, Found, On, Spot};
use crate::reading::documents_in;
use crate::windows as system;

/// The page in front is asked for its address this often.
const ADDRESS_LASTS: Duration = Duration::from_millis(650);
/// A program that does not say by then what was pressed does not say it.
const ANSWERS: Duration = Duration::from_millis(1500);
/// Of presses that nobody asked about, no more than these are kept.
const KEPT: usize = 20;

pub(super) struct WindowsEyes {
    looker: Looker,
    hands: Hands,
    answers: mpsc::Receiver<Answer>,
    /// What came for a press that was not asked about yet.
    answered: Vec<Answer>,
    /// And the presses themselves.
    presses: Vec<((i32, i32), Moment)>,
    spot: Option<Spot>,
    field: Option<(Vec<i32>, UIElement, Field)>,
    /// What was found last, to be brought to sight.
    found: Option<UIElement>,
    /// The last boxes that were pressed, or had the keyboard.
    boxes: Vec<(Thing, UIElement)>,
    /// Which window has more rights than Navi, and which has not.
    closed: Option<(isize, bool)>,
}

impl WindowsEyes {
    pub(super) fn new() -> Result<Self, String> {
        system::start_here_freely()?;
        let shown = Shown::default();
        let (asks, asked) = mpsc::channel();
        Ok(Self {
            looker: Looker::new(shown.clone())?,
            hands: Hands::watch(asks),
            answers: under::watch(asked, shown),
            answered: Vec::new(),
            presses: Vec::new(),
            spot: None,
            field: None,
            found: None,
            boxes: Vec::new(),
            closed: None,
        })
    }

    fn front(&self) -> isize {
        self.spot.as_ref().map_or(0, |spot| spot.window)
    }

    /// The page's address, if the window shows one. It is asked of the window again when its title changes.
    fn address_of(&self, window: isize, title: &str) -> String {
        if let Some(page) = self.looker.page_of(window)
            && page.title == title
            && page.looked.elapsed() < ADDRESS_LASTS
        {
            return page.address;
        }
        let read = || -> Option<(String, UIElement)> {
            let document = documents_in(self.looker.automation(), window).ok()?.into_iter().next()?;
            // An empty tab has a place, and no address.
            let address = document.get_pattern::<UIValuePattern>().and_then(|pattern| pattern.get_value());
            Some((address.unwrap_or_default(), document))
        };
        let (address, document) = system::has_pages(window).then(read).flatten().unzip();
        let address = address.filter(|address| address.starts_with("http")).unwrap_or_default();
        self.looker.shows(Page {
            window,
            title: title.to_owned(),
            address: address.clone(),
            area: document.as_ref().and_then(looker::area_of),
            document,
            looked: Instant::now(),
        });
        address
    }

    /// What was found to be there at that moment. It may still be on its way.
    fn answer_to(&mut self, when: Instant) -> Option<Noticed> {
        let began = Instant::now();
        loop {
            if let Some(at) = self.answered.iter().position(|answer| answer.moment.when == when) {
                return Some(self.answered.remove(at).noticed);
            }
            let left = ANSWERS.checked_sub(began.elapsed())?;
            self.answered.push(self.answers.recv_timeout(left).ok()?);
        }
    }

    /// The press at this point that nobody asked about yet.
    fn press_at(&mut self, x: i32, y: i32) -> Option<Moment> {
        let at = self.presses.iter().position(|(place, _)| *place == (x, y))?;
        Some(self.presses.remove(at).1)
    }

    /// What is in it may be asked for once more.
    fn remembers(&mut self, thing: &Thing, element: UIElement) {
        self.boxes.retain(|(other, _)| other != thing);
        self.boxes.push((thing.clone(), element));
        let old = self.boxes.len().saturating_sub(4);
        self.boxes.drain(..old);
    }

    /// What had the keyboard when a key was pressed.
    fn on(&mut self, when: Instant) -> On {
        let Some(mut noticed) = self.answer_to(when) else { return On::Nothing };
        // Which one of some it is matters for what is pressed. The box they are in is known by now.
        if noticed.field.is_none() {
            self.looker.place(&mut noticed, self.front());
        }
        match (noticed.field, noticed.at) {
            (Some(field), _) => On::Box(field),
            (None, At::Thing { thing, .. }) if !thing.name.is_empty() => On::Thing(thing),
            _ => On::Nothing,
        }
    }
}

impl Eyes for WindowsEyes {
    fn spot(&mut self) -> Option<Spot> {
        let mut front = system::handle(system::in_front());
        if front.is_invalid() || system::is_passed_through(front) {
            // A notification may stay in front for as long as nobody answers it.
            front = match &self.spot {
                Some(spot) if system::is_open_still(spot.window) => system::handle(spot.window),
                _ => system::the_one_behind(system::is_passed_through)?,
            };
        }
        let title = system::title(front);
        let mut app = system::program_of(front).unwrap_or_default();
        // The frame of a Store app says nothing of whose it is: what is in it does.
        if app.eq_ignore_ascii_case("ApplicationFrameHost") {
            app = in_the_frame(front).unwrap_or_else(|| title.clone());
        }
        let window = front.0 as isize;
        let address = self.address_of(window, &title);
        self.spot = Some(Spot { window, app, address, title });
        self.spot.clone()
    }

    fn did(&mut self) -> Vec<(Instant, Did)> {
        let mut all = Vec::new();
        let done: Vec<(Did, Moment)> = self.hands.did.try_iter().collect();
        for (did, moment) in done {
            let (window, when) = (system::handle(moment.window), moment.when);
            let did = match did {
                Did::Mouse { x, y, .. } => {
                    self.presses.push(((x, y), moment));
                    did
                }
                // What they told Navi is not of the task, and what they told the Start menu leads somewhere.
                _ if system::is_ours(window) => continue,
                Did::Typed if system::is_passed_through(window) => continue,
                _ if system::is_passed_through(window) => Did::Passed,
                Did::Keys { keys, .. } if matches!(keys.as_str(), "enter" | "space") => {
                    let on = self.on(when);
                    Did::Keys { keys, on }
                }
                other => other,
            };
            all.push((when, did));
        }
        // Whoever is not interested in them does not ask.
        let old = self.presses.len().saturating_sub(KEPT);
        self.presses.drain(..old);
        let old = self.answered.len().saturating_sub(KEPT);
        self.answered.drain(..old);
        all
    }

    fn at(&mut self, x: i32, y: i32) -> At {
        let press = self.press_at(x, y);
        let answer = press.as_ref().and_then(|press| self.answer_to(press.when));
        let mut noticed = answer.unwrap_or_else(|| self.looker.look_at(x, y));
        let is_nothing = matches!(noticed.at, At::Thing { .. }) && !looker::is_something(&noticed.at);
        if is_nothing
            && press.is_none_or(|press| press.stays(x, y))
            && let Some(other) = self.looker.by_place(x, y)
        {
            noticed = other;
        }
        self.looker.place(&mut noticed, self.front());
        if let (Some(element), At::Thing { thing, writes, .. }) = (noticed.element, &noticed.at)
            && (*writes || thing.kind == "ComboBox")
        {
            self.remembers(thing, element);
        }
        noticed.at
    }

    fn field(&mut self) -> Option<Field> {
        if system::is_passed_through(system::handle(system::in_front())) {
            return None;
        }
        let element = self.looker.automation().get_focused_element().ok()?;
        let id = element.get_runtime_id().ok()?;
        if let Some((known, element, field)) = &mut self.field
            && *known == id
        {
            // Of what is only theirs, nothing is ever asked.
            if field.text.is_some() {
                field.text = looker::text_if_told(element, &field.thing);
            }
            return Some(field.clone());
        }
        self.field = None;
        let mut noticed = self.looker.focused();
        noticed.field.as_ref()?;
        self.looker.place(&mut noticed, self.front());
        let (element, field) = noticed.element.zip(noticed.field)?;
        self.remembers(&field.thing, element.clone());
        self.field = Some((element.get_runtime_id().ok()?, element, field.clone()));
        Some(field)
    }

    fn find(&mut self, thing: &Thing) -> Found {
        self.spot();
        let front = self.front();
        let found = if thing.kind == ADDRESS {
            self.looker.address_bar(front)
        } else {
            let all = self.looker.all_like(thing, front);
            all.get(thing.nth).or_else(|| all.first()).cloned()
        };
        let Some(element) = found else {
            self.found = None;
            return Found::Gone;
        };
        let place = looker::area_of(&element);
        let is_out = element.is_offscreen().unwrap_or(false);
        let is_off = !element.is_enabled().unwrap_or(true);
        self.found = Some(element);
        // A menu may be larger than its window, but no thing is outside of every one of them.
        match place {
            Some(area) if !is_out && area.width() > 1 && area.height() > 1 => {
                if is_off {
                    Found::Off(area)
                } else {
                    Found::Here(area)
                }
            }
            _ => Found::Hidden,
        }
    }

    fn is_covered(&mut self, x: i32, y: i32) -> bool {
        let Some(noticed) = self.press_at(x, y).and_then(|press| self.answer_to(press.when)) else { return false };
        // Of what has no name, nobody can say that it is something else.
        if !looker::is_something(&noticed.at) {
            return false;
        }
        let (Some(under), Some(found), At::Thing { thing, .. }) = (&noticed.element, &self.found, &noticed.at) else {
            return false;
        };
        let is_named_so = plain(&found.get_name().unwrap_or_default()) == plain(&thing.name);
        !is_named_so && !self.looker.is_inside(under, found) && !self.looker.is_inside(found, under)
    }

    fn is_closed(&mut self) -> bool {
        let window = self.front();
        let is_closed = match self.closed {
            Some((known, is_closed)) if known == window => is_closed,
            _ => window != 0 && !system::can_reach(system::handle(window)),
        };
        self.closed = Some((window, is_closed));
        is_closed
    }

    fn written(&mut self) -> Option<String> {
        let element = self.found.as_ref()?;
        let thing = looker::box_of(element, &looker::kind_of(element)?);
        looker::text_if_told(element, &thing)
    }

    fn written_in(&mut self, thing: &Thing) -> Option<String> {
        let (_, element) = self.boxes.iter().rev().find(|(other, _)| other == thing)?;
        // One that is gone has nothing to say.
        element.get_process_id().ok()?;
        looker::text_if_told(element, thing)
    }

    fn bring(&mut self, _thing: &Thing) -> bool {
        let item = self.found.as_ref().and_then(|element| element.get_pattern::<UIScrollItemPattern>().ok());
        item.is_some_and(|item| item.scroll_into_view().is_ok())
    }
}

/// Whose program this frame shows.
fn in_the_frame(frame: HWND) -> Option<String> {
    let mut parts: Vec<HWND> = Vec::new();
    // SAFETY: `add` gets this very vector back, only during the call. The answer of this one means nothing.
    let _ = unsafe { EnumChildWindows(Some(frame), Some(system::add), LPARAM(&raw mut parts as isize)) };
    let of_the_frame = system::process_of(frame);
    parts.into_iter().find(|part| system::process_of(*part) != of_the_frame).and_then(system::program_of)
}
