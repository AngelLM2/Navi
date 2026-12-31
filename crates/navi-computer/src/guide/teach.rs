//! Taking somebody through a lesson: it shows one thing, waits until it is done, and goes on. It never does it
//! for them.

use std::time::{Duration, Instant};

use navi_core::data::guides::{self, ADDRESS, Act, Guide, Press, Stage, Thing};
use navi_core::data::store::plain;

use super::{At, Did, Eyes, Field, Found, Move, News, Now, On, Spot, State, is_browser};
use crate::reading::Area;

/// How often it looks for the thing: the window may move, and what is in it.
const LOOK: Duration = Duration::from_millis(260);
/// What was done takes a moment to show.
const SETTLES: Duration = Duration::from_millis(380);
/// Who stops writing for this long may have written it all, by how fast they write. Then what comes next is
/// shown; and if they go on writing, it comes back to the box.
const RESTS: (Duration, Duration) = (Duration::from_millis(2300), Duration::from_secs(9));
/// After one letter nobody knows how fast they write.
const FIRST_LETTER: Duration = Duration::from_secs(5);
/// Two presses are one, twice.
const TWICE: Duration = Duration::from_millis(900);
/// A second press this soon, in the same place, is a habit and not another press.
const HABIT: Duration = Duration::from_millis(550);
const SAME_PLACE: i32 = 6;
/// After this, one that came meanwhile and is of a step ahead says that this one is behind.
const NOT_NEEDED: Duration = Duration::from_millis(1300);
/// One that was there all the time says it only after this: the page may be slow, and not past this step.
const PATIENCE: Duration = Duration::from_millis(4500);
/// Signing in may take as many steps as this.
const AHEAD: usize = 6;
/// The one that was just pressed is still there, and so is one with its name: it is the page that did not change
/// yet, for this long.
const OLD: Duration = Duration::from_millis(2500);
/// After this, they are told that it is somewhere else, or that it was not found.
const ELSEWHERE: Duration = Duration::from_millis(2600);
const LOST: Duration = Duration::from_secs(9);
/// What was sent with Enter takes its button away within this.
const SENT: Duration = Duration::from_secs(10);
/// A press that something else seemed to take was a good one if the page changes within this.
const TAKES: Duration = Duration::from_secs(5);
/// For how long it says that it was not there that they had to press.
const MISSED: Duration = Duration::from_millis(2600);
/// Pressing this close to the thing is pressing it, in pixels.
const AROUND: i32 = 8;

/// The box they have to write in.
#[derive(Debug, Clone)]
struct Box {
    id: String,
    before: Option<String>,
    text: Option<String>,
    /// When they last wrote in it.
    wrote: Option<Instant>,
    letters: usize,
    /// The longest they took from one letter to the next.
    slowest: Duration,
    /// It was taken for finished, and was not.
    returns: u32,
}

impl Box {
    fn new(field: Field, before: Option<String>, now: Instant) -> Self {
        let wrote = (field.text != before).then_some(now);
        Self {
            id: field.id,
            before,
            text: field.text,
            wrote,
            letters: wrote.is_some().into(),
            slowest: Duration::ZERO,
            returns: 0,
        }
    }

    fn has_text(&self) -> bool {
        self.wrote.is_some() || self.text.as_ref().is_some_and(|text| !text.is_empty())
    }

    /// Of what is only theirs, all it knows is that somebody is typing.
    fn see(&mut self, text: Option<String>, typed: bool, now: Instant) {
        let is_typed = if text.is_none() { typed } else { text != self.text && text != self.before };
        if is_typed {
            if let Some(last) = self.wrote {
                self.slowest = self.slowest.max(now - last);
            }
            self.wrote = Some(now);
            self.letters += 1;
        }
        // Emptied by what was sent, what was there is what they wrote.
        if text.as_ref().is_none_or(|text| !text.is_empty()) {
            self.text = text;
        }
    }

    fn rests(&self, wanted: Option<&str>, now: Instant) -> bool {
        let Some(wrote) = self.wrote else { return false };
        let patience = match wanted {
            // It is known when it is whole, and until then it is not.
            Some(wanted) if self.text.as_ref().is_some_and(|text| plain(text) == plain(wanted)) => SETTLES * 2,
            Some(_) => return false,
            None if self.letters < 2 => FIRST_LETTER,
            None => (self.slowest * 3).clamp(RESTS.0, RESTS.1),
        };
        now - wrote >= patience * (1 + self.returns)
    }
}

/// One is done, or some at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Done {
    steps: usize,
    settles: Duration,
    /// They may not have finished with the box.
    maybe: bool,
}

impl Done {
    const ONE: Self = Self { steps: 1, settles: SETTLES, maybe: false };
}

/// What was pressed while there was something to write; whether one writes in it; and, if with the mouse, when and
/// where.
type Pressed = (Thing, bool, Option<(Instant, (i32, i32))>);

/// They pressed where the mark was, and something else seemed to be over it. Right after a page opens, a browser may
/// still be telling of the one before.
struct Taken {
    when: Instant,
    /// What the page was then: its address and its title.
    page: (String, String),
    /// The next thing was there already.
    next: bool,
}

/// What a press was, for the step they are in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Judged {
    Done,
    /// Something else.
    Missed,
    /// Nothing that is known, or the first of two.
    Nothing,
}

pub(super) struct Teaching {
    guide: Guide,
    at: usize,
    since: Instant,
    settles: Option<Instant>,
    looked: Option<Instant>,
    /// How long the last look took: a page with thousands of things is not looked at all the time.
    took: Duration,
    /// Where the thing is.
    area: Option<Area>,
    state: State,
    /// When it was last seen, in this step.
    seen: Option<Instant>,
    /// Bringing it to sight was tried, and whether the program does that.
    brought: Option<bool>,
    missed: Option<Instant>,
    taken: Option<Taken>,
    /// The first of two presses.
    pressed: Option<Instant>,
    writing: Option<Box>,
    /// What was in the box when it was found, before they got to it.
    before: Option<String>,
    /// They chose to be in this step: it is not passed over by itself.
    by_hand: bool,
    /// Where they were when they were sent to a page, and since when they are in its site.
    from: Option<(isize, String)>,
    arrived: Option<Instant>,
    /// Which of the next ones were there already when this one was not.
    ahead: Option<Vec<usize>>,
    /// The one that was passed over. If it comes after all, it was only late.
    passed: Option<usize>,
    /// The box of the step before, that may not be finished.
    rest: Option<(usize, Box)>,
    /// What was pressed last, and what the page was then: its address and its title.
    just: Option<(Thing, (String, String))>,
    /// The step that was done by pressing a link; and the one that they were already taken back to.
    link: Option<usize>,
    again: Option<usize>,
    /// Enter was pressed in the box before: it may have sent all of it.
    sent: Option<Instant>,
    /// Where and when a press finished a step.
    finished: Option<(Instant, (i32, i32))>,
    /// What they did while the step before was settling: they may know the way.
    early: Vec<(Instant, Did)>,
    /// Some key was pressed since the last look; and since they got to this step.
    typed: bool,
    has_typed: bool,
    page: (String, String),
    /// The window in front, and the last one where a step was.
    front: isize,
    home: isize,
    told: Option<Now>,
    over: Option<bool>,
    ended: bool,
}

/// What can be found by its name.
fn thing_of(stage: &Stage) -> Option<&Thing> {
    match &stage.act {
        Act::Press { thing, any: false, .. } | Act::Write { thing, .. }
            if !thing.name.trim().is_empty() || thing.kind == ADDRESS =>
        {
            Some(thing)
        }
        _ => None,
    }
}

fn is_it(thing: &Thing, other: &Thing) -> bool {
    thing.is_called(&other.name) && thing.is_like(&other.kind)
}

impl Teaching {
    pub(super) fn new(guide: Guide, from: usize, now: Instant) -> Self {
        let at = from.min(guide.steps.len());
        Self {
            over: (at == guide.steps.len()).then_some(true),
            guide,
            at,
            since: now,
            settles: None,
            looked: None,
            took: Duration::ZERO,
            area: None,
            state: State::Looking,
            seen: None,
            brought: None,
            missed: None,
            taken: None,
            pressed: None,
            writing: None,
            before: None,
            by_hand: false,
            from: None,
            arrived: None,
            ahead: None,
            passed: None,
            rest: None,
            just: None,
            link: None,
            again: None,
            sent: None,
            finished: None,
            early: Vec::new(),
            typed: false,
            has_typed: false,
            page: Default::default(),
            front: 0,
            home: 0,
            told: None,
            ended: false,
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.ended
    }

    pub(super) fn step(&mut self, step: Move, now: Instant) {
        self.link = None;
        match step {
            Move::Next => {
                self.just = None;
                self.go(self.at + 1, SETTLES, now);
            }
            Move::Back => {
                self.just = None;
                self.go(self.at.saturating_sub(1), Duration::ZERO, now);
                self.by_hand = true;
            }
            Move::Finish => self.over = Some(false),
            Move::Bring => (self.brought, self.looked) = (None, None),
            Move::Pause | Move::Undo => {}
        }
    }

    fn go(&mut self, to: usize, settles: Duration, now: Instant) {
        if to >= self.guide.steps.len() {
            self.over = Some(true);
            return;
        }
        self.at = to;
        self.since = now;
        self.settles = Some(now + settles);
        self.looked = None;
        self.area = None;
        self.state = State::Looking;
        (self.seen, self.brought, self.by_hand) = (None, None, false);
        (self.missed, self.taken, self.pressed, self.writing, self.before) = (None, None, None, None, None);
        (self.from, self.arrived, self.ahead, self.passed, self.rest) = (None, None, None, None, None);
        self.early.clear();
        self.has_typed = false;
    }

    pub(super) fn tick(&mut self, eyes: &mut impl Eyes, now: Instant) -> Option<News> {
        let mut did = eyes.did();
        if let Some(whole) = self.over {
            self.ended = true;
            return Some(News::Taught { whole, step: self.at });
        }
        // Who presses twice what is pressed once did it once.
        did.retain(|(when, one)| {
            let Did::Mouse { x, y, .. } = one else { return true };
            !self.finished.is_some_and(|(before, (before_x, before_y))| {
                *when - before <= HABIT && (x - before_x).abs() <= SAME_PLACE && (y - before_y).abs() <= SAME_PLACE
            })
        });
        self.typed |= did.iter().any(|(_, did)| *did == Did::Typed);
        self.has_typed |= self.typed;
        if self.settles.is_some_and(|until| now < until) {
            self.early.extend(did);
            return None;
        }
        let early = std::mem::take(&mut self.early);
        let looks = self.looked.is_none_or(|looked| now - looked >= LOOK.max(self.took * 3));
        let typed = looks && std::mem::take(&mut self.typed);
        if looks && self.goes_on_writing(eyes, typed, now) {
            return None;
        }
        let stage = self.guide.steps[self.at].clone();
        let done = self.is_done(eyes, &stage, &early, true, (looks, typed), now);
        let done = done.or_else(|| self.is_done(eyes, &stage, &did, false, (looks && early.is_empty(), typed), now));
        if let Some(done) = done {
            self.is_finished(done, now);
            // The end is told in its own way.
            return self.over.is_none().then_some(News::Done);
        }
        if looks {
            self.looked = Some(now);
            let began = Instant::now();
            self.look(eyes, &stage, now);
            self.took = began.elapsed();
        }
        self.tell(now)
    }

    fn tell(&mut self, now: Instant) -> Option<News> {
        let has_missed = self.missed.is_some_and(|when| now - when < MISSED);
        let state = if self.state == State::Show && has_missed { State::Missed } else { self.state };
        // Nothing is said while it may only be loading, or while what comes is on its way.
        let was_told = self.told.as_ref().is_some_and(|told| told.step == self.at);
        if state == State::Looking && was_told && self.seen.is_some() {
            return None;
        }
        let is_known = state != State::Looking || now - self.since > NOT_NEEDED || self.told.is_none();
        let place = guides::address_in_words(&guides::site_of(&self.page.0));
        let of = self.guide.steps.len();
        let is_tab = self.home != 0 && self.home == self.front;
        let is_stuck = state == State::Lost && self.just.is_some();
        let told = Now { step: self.at, of, state, area: self.area, place, window: self.home, is_tab, is_stuck };
        (is_known && self.told.as_ref() != Some(&told)).then(|| {
            self.told = Some(told.clone());
            News::At(told)
        })
    }

    fn is_finished(&mut self, done: Done, now: Instant) {
        let last = self.at + done.steps - 1;
        if let Some(Act::Press { thing, any: false, .. }) = self.guide.steps.get(last).map(|stage| &stage.act) {
            self.just = Some((thing.clone(), self.page.clone()));
            self.link = (thing.kind == "Hyperlink").then_some(last);
        }
        let rest = self.writing.take().filter(|_| done.maybe).map(|writing| (self.at, writing));
        self.go(self.at + done.steps, done.settles, now);
        self.rest = rest;
    }

    // ---- was it done? ----

    fn is_done(
        &mut self,
        eyes: &mut impl Eyes,
        stage: &Stage,
        did: &[(Instant, Did)],
        is_early: bool,
        (looks, typed): (bool, bool),
        now: Instant,
    ) -> Option<Done> {
        match &stage.act {
            Act::Say => None,
            Act::Open { what } => (looks && self.is_open(eyes, what, now)).then_some(Done::ONE),
            Act::Keys { keys } => {
                let has = did.iter().any(|(_, did)| matches!(did, Did::Keys { keys: other, .. } if other == keys));
                (has && eyes.spot().is_some_and(|spot| spot.is_where(stage))).then_some(Done::ONE)
            }
            Act::Press { thing, how, any } => {
                for (when, one) in did {
                    let judged = match one {
                        Did::Keys { keys, on } if !any && *how != Press::Other => self.judge_key(thing, keys, on),
                        Did::Mouse { x, y, other } => self.judge(eyes, stage, (*x, *y), *other, *when),
                        _ => Judged::Nothing,
                    };
                    match judged {
                        Judged::Done => {
                            if let Did::Mouse { x, y, .. } = one {
                                self.finished = Some((*when, (*x, *y)));
                            }
                            return Some(Done::ONE);
                        }
                        // While the page was changing, what they pressed was of the step before.
                        Judged::Missed if !is_early => self.missed = Some(now),
                        _ => {}
                    }
                }
                None
            }
            Act::Write { thing, text, enter, .. } => {
                self.is_written(eyes, (thing, text.as_deref(), *enter), did, (looks, typed), now)
            }
        }
    }

    /// With the keyboard: on the thing itself; or in the box before it, which sends what is written.
    fn judge_key(&self, thing: &Thing, keys: &str, on: &On) -> Judged {
        let is_on_it = matches!(on, On::Thing(other) if is_it(thing, other));
        let is_in_a_box = matches!(on, On::Nothing | On::Box(Field { long: false, .. }));
        let sends = keys == "enter" && is_in_a_box && self.rest.is_some();
        if is_on_it || sends { Judged::Done } else { Judged::Nothing }
    }

    fn judge(
        &mut self,
        eyes: &mut impl Eyes,
        stage: &Stage,
        (x, y): (i32, i32),
        is_other: bool,
        when: Instant,
    ) -> Judged {
        let Act::Press { thing, how, any } = &stage.act else { return Judged::Nothing };
        let is_button = is_other == (*how == Press::Other);
        // What they press may be gone by the time this is asked: they pressed where the mark was.
        let shown = self.told.as_ref().filter(|told| told.step == self.at).and_then(|told| told.area);
        let marks: Vec<Area> = [self.area, shown].into_iter().flatten().collect();
        let fits = if !any && marks.iter().any(|area| area.holds(x, y, AROUND)) {
            // A question may be over it, or it may not answer yet.
            let is_taken = self.state == State::Off || eyes.is_covered(x, y);
            if is_taken && is_button {
                let next = eyes.spot().is_some_and(|spot| self.finds(eyes, self.at + 1, &spot));
                self.taken = Some(Taken { when, page: self.page.clone(), next });
            }
            !is_taken
        } else {
            let At::Thing { thing: pressed, .. } = eyes.at(x, y) else { return Judged::Nothing };
            let is_nameless = pressed.name.trim().is_empty();
            let fits = match any {
                true => pressed.kind == thing.kind,
                // One that nobody could name.
                false if thing.name.trim().is_empty() => is_nameless,
                // With a mark on one, another with its name will not do.
                false => is_it(thing, &pressed) && (marks.is_empty() || pressed.nth == thing.nth),
            };
            if !fits && (is_nameless || thing.name.trim().is_empty() && !any) {
                return Judged::Nothing;
            }
            fits
        };
        if !is_button || !fits {
            return Judged::Missed;
        }
        if *how == Press::Twice && !self.pressed.is_some_and(|first| when - first <= TWICE) {
            self.pressed = Some(when);
            return Judged::Nothing;
        }
        Judged::Done
    }

    fn is_written(
        &mut self,
        eyes: &mut impl Eyes,
        (thing, wanted, enter): (&Thing, Option<&str>, bool),
        did: &[(Instant, Did)],
        (looks, typed): (bool, bool),
        now: Instant,
    ) -> Option<Done> {
        let is_the_box = |field: &Field| {
            let is_address = thing.kind == ADDRESS && field.thing.kind == ADDRESS;
            is_address || thing.name.trim().is_empty() || thing.is_called(&field.thing.name)
        };
        // Enter in a box. In a long text it is only another line.
        let entered = did.iter().find_map(|(_, one)| match one {
            Did::Keys { keys, on: on @ (On::Nothing | On::Box(Field { long: false, .. })) } if keys == "enter" => {
                Some(on)
            }
            _ => None,
        });
        let has_enter = entered.is_some();
        // What they pressed meanwhile, with the mouse or with the keys; and where.
        let mut presses: Vec<Pressed> = Vec::new();
        for (when, one) in did {
            match one {
                Did::Mouse { x, y, other: false } => {
                    if let At::Thing { thing, writes, .. } = eyes.at(*x, *y) {
                        presses.push((thing, writes, Some((*when, (*x, *y)))));
                    }
                }
                Did::Keys { on: On::Thing(thing), .. } => presses.push((thing.clone(), false, None)),
                _ => {}
            }
        }
        if !looks && !has_enter && presses.is_empty() {
            return None;
        }
        // What it sent may have emptied the box, or taken it away: what was in it then is what they wrote.
        let sent = match entered {
            Some(On::Box(field)) if is_the_box(field) => Some(field.clone()),
            _ => None,
        };
        let has_sent = sent.as_ref().is_some_and(|field| field.text.as_ref().is_none_or(|text| !text.is_empty()));
        let field = sent.or_else(|| eyes.field()).filter(is_the_box);
        let mut has_left = false;
        match (&mut self.writing, field) {
            (Some(writing), Some(field)) if writing.id == field.id => writing.see(field.text, typed, now),
            (writing, field) => {
                has_left = writing.as_ref().is_some_and(Box::has_text);
                if !has_left && let Some(field) = field {
                    // Whoever writes fast has begun by the time it looks.
                    let before = self.before.clone().filter(|_| field.text.is_some()).or_else(|| field.text.clone());
                    *writing = Some(Box::new(field, before, now));
                }
            }
        }
        // A browser may have filled it by itself.
        let is_filled = self.before.as_ref().is_some_and(|text| !text.is_empty());
        let has_text = is_filled || has_sent || self.writing.as_ref().is_some_and(Box::has_text);
        for (pressed, writes, place) in presses {
            if thing.is_called(&pressed.name) || pressed.name.trim().is_empty() {
                continue;
            }
            if !has_text {
                self.missed = Some(now);
                continue;
            }
            // They know what comes next; or have another way to send it, like the glass beside the box.
            let steps = self.leads_to(&pressed).or((enter && !writes).then_some(1));
            if let Some(steps) = steps {
                self.finished = place.or(self.finished);
                return Some(Done { steps, ..Done::ONE });
            }
        }
        // What they wrote may not show in the box yet.
        if has_enter && (has_text || self.has_typed && self.writing.is_some()) {
            self.sent = Some(now);
            return Some(Done::ONE);
        }
        if enter {
            return None;
        }
        if has_left {
            return Some(Done { settles: Duration::ZERO, ..Done::ONE });
        }
        let rests = self.writing.as_ref().is_some_and(|writing| writing.rests(wanted, now));
        rests.then_some(Done { settles: Duration::ZERO, maybe: true, ..Done::ONE })
    }

    /// How many steps are done if this was pressed: the one of now, the boxes after it, and the one that is it.
    fn leads_to(&self, pressed: &Thing) -> Option<usize> {
        for (count, stage) in self.guide.steps[self.at + 1..].iter().take(AHEAD).enumerate() {
            match &stage.act {
                Act::Press { thing, any: false, how: Press::Once } if is_it(thing, pressed) => return Some(count + 2),
                // Into the next box: that one is still to be written.
                Act::Write { thing, .. } if is_it(thing, pressed) => return Some(count + 1),
                Act::Write { .. } | Act::Say => {}
                _ => return None,
            }
        }
        None
    }

    /// They only stopped to think: back to the box.
    fn goes_on_writing(&mut self, eyes: &mut impl Eyes, typed: bool, now: Instant) -> bool {
        let Some((step, mut writing)) = self.rest.take() else { return false };
        let Some(field) = eyes.field().filter(|field| field.id == writing.id) else { return false };
        let letters = writing.letters;
        writing.see(field.text, typed, now);
        if writing.letters == letters {
            self.rest = Some((step, writing));
            return false;
        }
        writing.returns += 1;
        self.go(step, Duration::ZERO, now);
        self.writing = Some(writing);
        true
    }

    /// Is this open, and in front?
    fn is_open(&mut self, eyes: &mut impl Eyes, what: &str, now: Instant) -> bool {
        let Some(spot) = eyes.spot() else { return false };
        let from = self.from.get_or_insert_with(|| (spot.window, spot.address.clone()));
        let has_changed = (from.0, &from.1) != (spot.window, &spot.address);
        if self.by_hand && !has_changed {
            return false;
        }
        if !what.contains("://") {
            let app = guides::app_in_words(&spot.app);
            // Any browser will do in the place of another.
            let is_one = is_browser(&spot.app) && is_browser(what);
            return spot.address.is_empty() && (plain(&app) == plain(what) || is_one);
        }
        if !guides::is_same_site(&spot.address, what) {
            self.arrived = None;
            return false;
        }
        let path = |address: &str| guides::address_in_words(address).to_lowercase();
        let (there, wanted) = (path(&spot.address), path(what));
        let arrived = *self.arrived.get_or_insert(now);
        // Every page is inside the first one of its site, which says nothing.
        let is_the_page = there == wanted || (wanted.contains('/') && there.starts_with(&wanted));
        // They went there, and the site took them to another page, like the one after signing in.
        let was_taken = has_changed && now - arrived > ELSEWHERE;
        is_the_page || was_taken || self.finds_ahead(eyes, &spot).is_some()
    }

    // ---- where is it? ----

    fn look(&mut self, eyes: &mut impl Eyes, stage: &Stage, now: Instant) {
        let spot = eyes.spot().unwrap_or_default();
        self.front = spot.window;
        let page = (spot.address.clone(), spot.title.clone());
        if self.just.as_ref().is_some_and(|(_, then)| *then != page) {
            self.just = None;
        }
        self.page = page;
        if self.taken.as_ref().is_some_and(|taken| now - taken.when > TAKES) {
            self.taken = None;
        }
        if let Some(taken) = &self.taken
            && (taken.page != self.page || (!taken.next && self.finds(eyes, self.at + 1, &spot)))
        {
            // It got there after all.
            return self.go(self.at + 1, Duration::ZERO, now);
        }
        let is_where = spot.is_where(stage);
        if is_where && !matches!(stage.act, Act::Open { .. }) {
            self.home = spot.window;
        }
        let Some(thing) = thing_of(stage) else {
            let is_late = now - self.since > ELSEWHERE;
            let is_anywhere = matches!(stage.act, Act::Open { .. } | Act::Say);
            let state = if is_anywhere || is_where || !is_late { State::Show } else { State::Elsewhere };
            return self.is_now(state, None);
        };
        // Even if it is out of sight: it was not there at all.
        if let Some(before) = self.passed
            && self.look_for(eyes, before, &spot) != Found::Gone
        {
            return self.go(before, Duration::ZERO, now);
        }
        // The same name in another place is not it.
        let found = if is_where { eyes.find(thing) } else { Found::Gone };
        if matches!(found, Found::Here(_) | Found::Off(_)) && self.is_old(thing) && now - self.since < OLD {
            return self.is_now(State::Looking, None);
        }
        match found {
            Found::Here(area) => {
                self.seen = Some(now);
                if self.before.is_none() && matches!(stage.act, Act::Write { secret: false, .. }) {
                    self.before = eyes.written();
                }
                self.is_now(State::Show, Some(area));
            }
            Found::Off(area) => {
                self.seen = Some(now);
                self.is_now(State::Off, Some(area));
            }
            Found::Hidden => {
                self.seen = Some(now);
                if self.brought.is_none() {
                    let brings = eyes.bring(thing);
                    self.brought = Some(brings);
                    if brings {
                        return;
                    }
                }
                self.is_now(if self.brought == Some(true) { State::Hidden } else { State::Away }, None);
            }
            Found::Gone => self.is_gone(eyes, stage, &spot, now),
        }
    }

    fn is_gone(&mut self, eyes: &mut impl Eyes, stage: &Stage, spot: &Spot, now: Instant) {
        // The one that sends was not needed: Enter did it, and took the page away.
        let was_sent = self.sent.is_some_and(|sent| now - sent < SENT) && matches!(stage.act, Act::Press { .. });
        let waited = now - self.seen.unwrap_or(self.since);
        if was_sent && self.seen.is_some() && waited >= SETTLES {
            self.sent = None;
            return self.go(self.at + 1, Duration::ZERO, now);
        }
        if let Some(next) = self.is_behind(eyes, spot, waited) {
            let from = self.passed.unwrap_or(self.at);
            self.go(next, Duration::ZERO, now);
            self.passed = Some(from);
            return;
        }
        if waited >= LOST
            && let Some(link) = self.link_that_was_lost(eyes, spot)
        {
            self.again = Some(link);
            return self.go(link, Duration::ZERO, now);
        }
        let state = match () {
            () if waited < ELSEWHERE => State::Looking,
            () if !spot.is_where(stage) => State::Elsewhere,
            () if waited < LOST => State::Looking,
            () => State::Lost,
        };
        self.is_now(state, None);
    }

    /// Pressed while the page was changing, a link goes away with the page it was in, and nothing comes of it. If it
    /// is here too, it can be pressed once more: that does no harm, as it could with a button.
    fn link_that_was_lost(&self, eyes: &mut impl Eyes, spot: &Spot) -> Option<usize> {
        let link = self.link.filter(|link| link + 1 == self.at && self.again != Some(*link) && self.just.is_none())?;
        self.finds(eyes, link, spot).then_some(link)
    }

    fn is_now(&mut self, state: State, area: Option<Area>) {
        self.state = state;
        self.area = area;
    }

    /// Is it the one that was just pressed, in a page that is still the same?
    fn is_old(&self, thing: &Thing) -> bool {
        self.just.as_ref().is_some_and(|(just, _)| is_it(just, thing) && just.nth == thing.nth)
    }

    /// Where is the thing of this step?
    fn look_for(&self, eyes: &mut impl Eyes, at: usize, spot: &Spot) -> Found {
        let Some(stage) = self.guide.steps.get(at) else { return Found::Gone };
        let thing = thing_of(stage).filter(|thing| spot.is_where(stage) && !self.is_old(thing));
        thing.map_or(Found::Gone, |thing| eyes.find(thing))
    }

    /// Is it there, to be seen?
    fn finds(&self, eyes: &mut impl Eyes, at: usize, spot: &Spot) -> bool {
        matches!(self.look_for(eyes, at, spot), Found::Here(_) | Found::Off(_))
    }

    /// One of the next things, if it is there already.
    fn finds_ahead(&self, eyes: &mut impl Eyes, spot: &Spot) -> Option<usize> {
        let after = self.at + 1;
        (after..self.guide.steps.len().min(after + AHEAD)).find(|&at| self.finds(eyes, at, spot))
    }

    /// This one is not needed here, like signing in where one is signed in; or was done and not seen. The one to
    /// go on with, then.
    fn is_behind(&mut self, eyes: &mut impl Eyes, spot: &Spot, waited: Duration) -> Option<usize> {
        if self.by_hand {
            return None;
        }
        let after = self.at + 1;
        let there: Vec<usize> =
            (after..self.guide.steps.len().min(after + AHEAD)).filter(|&at| self.finds(eyes, at, spot)).collect();
        let at_first = self.ahead.get_or_insert_with(|| there.clone());
        let has_come = there.iter().find(|at| !at_first.contains(at)).filter(|_| waited >= NOT_NEEDED);
        // It was shown, and went away: it was done.
        let patience = if self.seen.is_some() { NOT_NEEDED } else { PATIENCE };
        has_come.or_else(|| there.first().filter(|_| waited >= patience)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakeEyes;
    use super::*;

    const SHOP: &str = "https://loja.com";

    fn stage(act: Act) -> Stage {
        Stage { app: "chrome".into(), site: SHOP.into(), act, ..Stage::default() }
    }

    fn press(name: &str) -> Stage {
        stage(Act::Press { thing: Thing::new("Button", name), how: Press::Once, any: false })
    }

    fn write(name: &str, enter: bool) -> Stage {
        stage(Act::Write { thing: Thing::new("Edit", name), text: None, enter, secret: false })
    }

    fn open(what: &str) -> Stage {
        stage(Act::Open { what: what.into() })
    }

    struct Desk {
        eyes: FakeEyes,
        teaching: Teaching,
        now: Instant,
        told: Vec<News>,
    }

    impl Desk {
        fn new(steps: Vec<Stage>) -> Self {
            let now = Instant::now();
            let guide = Guide { name: "X".into(), steps, ..Guide::default() };
            Self { eyes: FakeEyes::at_page(SHOP), teaching: Teaching::new(guide, 0, now), now, told: Vec::new() }
        }

        /// With these in the page, one under the other.
        fn with(mut self, things: &[(&'static str, &str)]) -> Self {
            for (at, (kind, name)) in things.iter().enumerate() {
                self.eyes.put(kind, name, 10, 10 + 30 * at as i32);
            }
            self
        }

        fn wait(&mut self, milliseconds: u64) -> &mut Self {
            for _ in 0..milliseconds.div_ceil(35) {
                self.now += Duration::from_millis(35);
                self.eyes.now = Some(self.now);
                self.told.extend(self.teaching.tick(&mut self.eyes, self.now));
            }
            self
        }

        fn click(&mut self, name: &str) -> &mut Self {
            self.eyes.click(name);
            self.wait(900)
        }

        fn keys(&mut self, keys: &str) -> &mut Self {
            self.eyes.did.push(Did::keys(keys));
            self.wait(900)
        }

        /// The last thing told: the step, and how it is.
        fn is(&self) -> (usize, State) {
            let at = |news: &News| if let News::At(now) = news { Some((now.step, now.state)) } else { None };
            self.told.iter().rev().find_map(at).unwrap_or_else(|| panic!("{:?}", self.told))
        }

        fn is_over(&self) -> bool {
            matches!(self.told.last(), Some(News::Taught { whole: true, .. })) && self.teaching.is_over()
        }
    }

    #[test]
    fn it_shows_one_thing_at_a_time_and_waits() {
        let mut desk = Desk::new(vec![press("Pedidos"), press("Exportar")]);
        desk.eyes.put("Button", "Pedidos", 10, 10);
        desk.eyes.put("Button", "Outra", 200, 10);
        desk.wait(5000);
        assert_eq!((desk.is(), desk.told.len()), ((0, State::Show), 1), "however long they take");
        desk.click("Outra");
        assert_eq!(desk.is(), (0, State::Missed), "no harm done");
        desk.wait(3000);
        assert_eq!(desk.is(), (0, State::Show));
        // The page takes a while to come.
        desk.click("Pedidos");
        desk.wait(1500);
        assert_eq!(desk.is(), (1, State::Looking));
        desk.eyes.put("Button", "Exportar", 10, 40);
        desk.wait(400);
        assert_eq!(desk.is(), (1, State::Show));
        // The window moved: the mark goes with it.
        desk.eyes.put("Button", "Exportar", 60, 90);
        desk.wait(400);
        assert!(matches!(desk.told.last(), Some(News::At(Now { area: Some(Area { left: 60, .. }), .. }))));
        desk.click("Exportar");
        assert!(desk.is_over());
    }

    #[test]
    fn what_is_already_done_is_passed_over() {
        let steps = vec![open("https://www.loja.com/painel"), press("Entrar"), press("Pedidos")];
        let mut desk = Desk::new(steps);
        desk.eyes.spot.address = "https://loja.com/inicio".into();
        // They are signed in: there is no “Entrar”.
        desk.eyes.put("Button", "Pedidos", 10, 10);
        desk.wait(6000);
        assert_eq!(desk.is(), (2, State::Show), "{:?}", desk.told);
        // They want to see one again: it stays there.
        desk.teaching.step(Move::Back, desk.now);
        desk.wait(12_000);
        assert_eq!(desk.is(), (1, State::Lost));
        desk.teaching.step(Move::Next, desk.now);
        desk.wait(800);
        assert_eq!(desk.is(), (2, State::Show));

        // Signing in may take many steps, as with the account of the government.
        let steps =
            [write("CPF", false), press("Continuar"), write("Senha", false), press("Entrar"), press("Autorizar")];
        let mut desk = Desk::new(steps.into_iter().chain([press("Consultar")]).collect());
        desk.eyes.put("Button", "Consultar", 10, 10);
        desk.wait(6000);
        assert_eq!(desk.is(), (5, State::Show));
    }

    #[test]
    fn a_page_is_the_one_only_if_it_is() {
        // Another service of the same site was open: that is not going to this one.
        let mut desk = Desk::new(vec![open("https://www.loja.com/inss/pedir"), press("Pedir")]);
        desk.eyes.spot.address = "https://www.loja.com/receita".into();
        desk.wait(9000);
        assert_eq!(desk.is(), (0, State::Show));
        // They went, and the site took them to sign in first.
        desk.eyes.spot.address = "https://conta.loja.com/entrar".into();
        desk.wait(4000);
        assert_eq!(desk.is().0, 1);

        // Any browser will do.
        let tab = Stage { site: String::new(), ..open("Chrome") };
        let mut desk = Desk::new(vec![tab, press("Pedidos")]);
        desk.wait(600);
        assert_eq!(desk.is(), (0, State::Show));
        desk.eyes.spot = Spot { window: 2, app: "firefox".into(), ..Spot::default() };
        desk.wait(1000);
        assert_eq!(desk.teaching.at, 1);
    }

    #[test]
    fn the_same_name_in_another_place_is_not_it() {
        // The file says it is the bank; the browser says where they are.
        let mut desk = Desk::new(vec![press("Entrar")]).with(&[("Button", "Entrar")]);
        desk.eyes.spot.address = "https://loja.com.golpe.xyz/entrar".into();
        desk.wait(4000);
        assert_eq!(desk.is(), (0, State::Elsewhere));
        assert!(
            matches!(desk.told.last(), Some(News::At(Now { area: None, place, .. })) if place == "loja.com.golpe.xyz")
        );
        desk.eyes.spot.address = SHOP.into();
        desk.wait(400);
        assert_eq!(desk.is(), (0, State::Show));
        // To the way back, another tab is not another window.
        for (window, is_tab) in [(1, true), (5, false)] {
            desk.eyes.spot = Spot { window, ..FakeEyes::at_page("https://mensagens.com").spot };
            desk.wait(4000);
            let Some(News::At(now)) = desk.told.last() else { panic!("nothing") };
            assert_eq!((now.state, now.window, now.is_tab), (State::Elsewhere, 1, is_tab));
        }

        let mut desk = Desk::new(vec![stage(Act::Keys { keys: "ctrl+s".into() })]);
        desk.eyes.spot = Spot { app: "winword".into(), ..Spot::default() };
        desk.wait(400).keys("ctrl+s");
        assert!(!desk.is_over(), "that was saved in another program");
    }

    #[test]
    fn only_the_marked_one_will_do() {
        let mut desk = Desk::new(vec![press("R$ 20"), press("Pagar")]);
        desk = desk.with(&[("Button", "R$ 20"), ("Button", "R$ 100"), ("Button", "Pagar")]);
        desk.wait(400).click("R$ 100");
        assert_eq!(desk.is(), (0, State::Missed));
        // Something is over it, like a question about cookies.
        desk.wait(3000);
        desk.eyes.is_covered = true;
        desk.click("R$ 20");
        assert_eq!(desk.is(), (0, State::Missed));
        desk.eyes.is_covered = false;
        desk.click("R$ 20");
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn one_that_does_not_answer_yet_is_not_done_by_pressing_it() {
        let mut desk =
            Desk::new(vec![press("Continuar"), press("Fim")]).with(&[("Button", "Continuar"), ("Button", "Fim")]);
        desk.eyes.off.push("Continuar".into());
        desk.wait(400);
        assert_eq!(desk.is(), (0, State::Off));
        desk.click("Continuar");
        assert_eq!(desk.is(), (0, State::Off));
        // They filled what was missing.
        desk.eyes.off.clear();
        desk.wait(3000).click("Continuar");
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn a_press_seen_late_is_a_press() {
        let mut desk = Desk::new(vec![press("Cancelar"), press("Fim")]);
        desk.eyes.put("Button", "Cancelar", 10, 40);
        desk.wait(400);
        // The window closed with it, and it was looked for once more before the press was told.
        desk.eyes.there.remove("Cancelar");
        desk.wait(300);
        desk.eyes.put("Edit", "Texto", 10, 40);
        desk.eyes.put("Button", "Fim", 200, 40);
        desk.eyes.did.push(Did::Mouse { x: 20, y: 50, other: false });
        desk.wait(700);
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn a_habit_is_not_another_press_and_whoever_knows_the_way_is_not_held() {
        // “Próximo”, in one page after the other.
        let mut desk = Desk::new(vec![press("Próximo"), press("Próximo"), press("Fim")]).with(&[("Button", "Próximo")]);
        desk.wait(400);
        desk.eyes.click("Próximo");
        desk.wait(140);
        desk.eyes.click("Próximo");
        desk.wait(1800);
        assert_eq!(desk.teaching.at, 1, "the second one was of the same press");
        assert_ne!(desk.is(), (1, State::Show), "the page is still the one before");
        desk.eyes.spot.address = "https://loja.com/2".into();
        desk.wait(400);
        assert_eq!(desk.is(), (1, State::Show));

        // They press the next one before it is shown.
        let mut desk = Desk::new(vec![press("Um"), press("Dois"), press("Três")]);
        desk = desk.with(&[("Button", "Um"), ("Button", "Dois"), ("Button", "Três")]);
        desk.wait(400);
        desk.eyes.click("Um");
        desk.wait(100);
        desk.eyes.click("Dois");
        desk.wait(1200);
        assert_eq!(desk.is(), (2, State::Show));
    }

    #[test]
    fn a_slow_page_is_waited_for() {
        // “Início” is in every page of the site.
        let steps = || vec![press("Baixar"), press("Início")];
        let mut desk = Desk::new(steps()).with(&[("Button", "Início")]);
        desk.wait(3500);
        assert_eq!(desk.is(), (0, State::Looking), "it says nothing of this one");
        desk.eyes.put("Button", "Baixar", 10, 40);
        desk.wait(400);
        assert_eq!(desk.is(), (0, State::Show));

        // Slower than anybody waits: it goes on, and comes back when the page does.
        let mut desk = Desk::new(steps()).with(&[("Button", "Início")]);
        desk.wait(6000);
        assert_eq!(desk.is(), (1, State::Show));
        desk.eyes.put("Button", "Baixar", 10, 40);
        desk.wait(700);
        assert_eq!(desk.is(), (0, State::Show));
        desk.click("Baixar");
        assert_eq!(desk.is(), (1, State::Show));
        desk.wait(2000);
        assert_eq!(desk.is(), (1, State::Show), "that one is behind for good");
        // It comes further down, or the browser says so until something moves.
        let mut desk = Desk::new(steps()).with(&[("Button", "Início")]);
        desk.wait(6000);
        desk.eyes.put("Button", "Baixar", 10, 40);
        desk.eyes.hidden.push("Baixar".into());
        desk.wait(900);
        assert_eq!((desk.is(), desk.eyes.brought), ((0, State::Show), 1));

        // The “Continuar” of the page that did not go away yet is not the one after the next.
        let mut desk = Desk::new(vec![press("Continuar"), write("Endereço", false), press("Continuar")]);
        desk = desk.with(&[("Button", "Continuar")]);
        desk.wait(400).click("Continuar");
        desk.wait(8000);
        assert_eq!(desk.is().0, 1);
        // However long they were in this step, what vanished now is only being looked for.
        let mut desk = Desk::new(vec![press("Baixar")]).with(&[("Button", "Baixar"), ("Button", "Ajuda")]);
        desk.wait(20_000).click("Ajuda");
        desk.eyes.there.remove("Baixar");
        desk.wait(1000);
        assert_ne!(desk.is(), (0, State::Lost));
    }

    #[test]
    fn it_is_done_with_the_keyboard_too() {
        let steps = vec![press("Aceitar"), write("Senha", false), press("Entrar"), press("Fim")];
        let mut desk = Desk::new(steps).with(&[("Button", "Aceitar"), ("Button", "Entrar"), ("Edit", "Senha")]);
        desk.wait(400).keys("enter");
        assert_eq!(desk.is(), (0, State::Show), "that was somewhere else");
        desk.eyes.focus = Some(Thing::new("Button", "Aceitar"));
        desk.keys("space");
        assert_eq!(desk.is(), (1, State::Show));
        // Enter in the box sends it all, and the button goes away with the page.
        desk.eyes.focus = None;
        desk.eyes.writes("Senha", "segredo");
        desk.wait(600).keys("enter");
        desk.eyes.there.clear();
        desk.eyes.field = None;
        desk.eyes.put("Button", "Fim", 10, 10);
        desk.wait(2000);
        assert_eq!(desk.is(), (3, State::Show));
        desk.eyes.focus = Some(Thing::new("Button", "Fim"));
        desk.keys("enter");
        assert!(desk.is_over(), "also the last one");

        // With a finger, or in any other way.
        let mut desk =
            Desk::new(vec![press("Aceitar"), press("Início")]).with(&[("Button", "Aceitar"), ("Button", "Início")]);
        desk.wait(400);
        desk.eyes.there.remove("Aceitar");
        desk.wait(2000);
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn what_is_out_of_sight_is_brought() {
        let mut desk = Desk::new(vec![press("Rodapé")]).with(&[("Button", "Rodapé")]);
        desk.eyes.hidden.push("Rodapé".into());
        desk.wait(700);
        assert_eq!((desk.is(), desk.eyes.brought), ((0, State::Show), 1));
        let mut desk = Desk::new(vec![press("Rodapé")]).with(&[("Button", "Rodapé")]);
        desk.eyes.hidden.push("Rodapé".into());
        desk.eyes.is_still = true;
        desk.wait(700);
        assert_eq!(desk.is(), (0, State::Away), "only they can");
    }

    #[test]
    fn nobody_is_hurried_while_they_write() {
        let boxes = [("Edit", "Nome"), ("Button", "Salvar")];
        let mut desk = Desk::new(vec![write("Nome", false), press("Salvar")]).with(&boxes);
        desk.wait(400);
        desk.eyes.writes("Nome", "");
        // One finger, and a look at the keyboard between one letter and the next.
        for text in ["B", "Be", "Bea", "Beat"] {
            desk.eyes.writes("Nome", text);
            desk.wait(2800);
            assert_eq!(desk.is(), (0, State::Show), "they are still writing");
        }
        // They stop to look for a paper. What comes next is shown, and it comes back when they do.
        desk.wait(9000);
        assert_eq!(desk.is(), (1, State::Show));
        desk.eyes.writes("Nome", "Beatr");
        desk.wait(400);
        assert_eq!(desk.is(), (0, State::Show));
        desk.eyes.writes("Nome", "Beatriz");
        desk.wait(400);
        // And whoever knows what comes next goes on with it.
        desk.click("Salvar");
        assert!(desk.is_over());
    }

    #[test]
    fn whoever_writes_fast_goes_on_at_once() {
        let boxes = [("Edit", "Nome"), ("Edit", "Cidade"), ("Button", "Salvar"), ("Button", "Ajuda")];
        let steps = || vec![write("Nome", false), write("Cidade", false), press("Salvar"), press("Fim")];
        let mut desk = Desk::new(steps()).with(&boxes);
        desk.eyes.texts.insert("Nome".into(), String::new());
        desk.wait(400).click("Ajuda");
        assert_eq!(desk.is(), (0, State::Missed), "there is nothing written yet");
        desk.eyes.writes("Nome", "Bia");
        desk.wait(300);
        desk.eyes.click("Cidade");
        desk.wait(40);
        desk.eyes.writes("Cidade", "Recife");
        desk.wait(700);
        assert_eq!(desk.is(), (1, State::Show));
        desk.eyes.click("Salvar");
        desk.eyes.field = None;
        desk.wait(600);
        assert_eq!(desk.teaching.at, 3, "it is not asked for again");

        // The browser filled it all, and they go straight to the button.
        let mut desk = Desk::new(steps()).with(&boxes);
        for name in ["Nome", "Cidade"] {
            desk.eyes.texts.insert(name.into(), "já está".into());
        }
        desk.wait(400).click("Salvar");
        assert_eq!(desk.teaching.at, 3);
    }

    #[test]
    fn a_press_that_changed_the_page_was_a_good_one() {
        // The browser still tells of the page before, and says that something is over the button.
        let new = || {
            let steps = vec![press("Pedidos"), write("Buscar", true)];
            let mut desk = Desk::new(steps).with(&[("Button", "Pedidos")]);
            desk.wait(400);
            desk.eyes.is_covered = true;
            desk.eyes.click("Pedidos");
            desk.wait(100);
            assert_eq!(desk.is(), (0, State::Missed));
            desk
        };
        let mut desk = new();
        desk.eyes.spot.address = "https://loja.com/pedidos".into();
        desk.wait(2000);
        assert_eq!(desk.is(), (1, State::Looking));
        // A page that changes without another address.
        let mut desk = new();
        desk.eyes.put("Edit", "Buscar", 10, 40);
        desk.wait(900);
        assert_eq!(desk.is(), (1, State::Show));
        // There was a question over it, and it only went away.
        let mut desk = new();
        desk.eyes.is_covered = false;
        desk.wait(6000);
        desk.eyes.spot.address = "https://loja.com/ajuda".into();
        desk.wait(900);
        assert_eq!(desk.is(), (0, State::Show));
    }

    #[test]
    fn a_press_may_be_lost() {
        let stuck =
            |desk: &Desk| matches!(desk.told.last(), Some(News::At(Now { state: State::Lost, is_stuck: true, .. })));
        for (title, is_stuck) in [("", true), ("Pedidos", false)] {
            let mut desk = Desk::new(vec![press("Pedidos"), write("Buscar", true)]).with(&[("Button", "Pedidos")]);
            desk.wait(400).click("Pedidos");
            desk.eyes.spot.title = title.into();
            desk.wait(12_000);
            assert_eq!((desk.is(), stuck(&desk)), ((1, State::Lost), is_stuck), "{title}");
        }
    }

    #[test]
    fn a_link_pressed_while_the_page_changes_is_asked_for_again() {
        for (kind, comes_back) in [("Hyperlink", true), ("Button", false)] {
            let orders = Act::Press { thing: Thing::new(kind, "Pedidos"), how: Press::Once, any: false };
            let mut desk = Desk::new(vec![stage(orders), write("Buscar", false)]).with(&[(kind, "Pedidos")]);
            desk.wait(600).click("Pedidos").wait(300);
            // What came was the page of the step before, late: it has the link too, and not the box.
            desk.eyes.spot.title = "Painel".into();
            desk.wait(6000);
            assert_eq!(desk.is(), (1, State::Looking));
            desk.wait(5000);
            assert_eq!(desk.is(), if comes_back { (0, State::Show) } else { (1, State::Lost) }, "{kind}");
            if !comes_back {
                continue;
            }
            desk.click("Pedidos").wait(300);
            desk.eyes.spot.title = "Pedidos".into();
            // Once is enough: if it is not there now, it is somewhere else.
            desk.wait(11000);
            assert_eq!(desk.is(), (1, State::Lost));
            desk.eyes.put("Edit", "Buscar", 10, 90);
            desk.wait(600);
            assert_eq!(desk.is(), (1, State::Show));
        }
    }

    #[test]
    fn it_says_at_once_that_it_was_done() {
        let mut desk = Desk::new(vec![press("Entrar"), press("Pedidos")]);
        desk.eyes.put("Button", "Entrar", 10, 10);
        desk.wait(400);
        desk.eyes.click("Entrar");
        // The page takes the mark's place with something else long before the next one is there.
        desk.wait(35);
        assert_eq!(desk.told.last(), Some(&News::Done));
        desk.eyes.there.clear();
        desk.eyes.put("Button", "Pedidos", 10, 40);
        desk.click("Pedidos");
        assert!(desk.is_over() && desk.told.iter().filter(|news| **news == News::Done).count() == 1);
    }

    #[test]
    fn enter_is_not_always_the_end() {
        // In a long text it is another line.
        let mut desk = Desk::new(vec![write("Mensagem", false), press("Enviar")]);
        desk.eyes.put("Edit", "Mensagem", 10, 10);
        desk.wait(100);
        let line = |text: &str| {
            let thing = Thing::new("Edit", "Mensagem");
            Some(Field { id: "m".into(), thing, text: Some(text.into()), long: true })
        };
        desk.eyes.field = line("");
        desk.wait(300);
        desk.eyes.field = line("Oi, Ana");
        desk.wait(300).keys("enter");
        assert_eq!(desk.is().0, 0);
        // On the button, with Tab, it is the button that is pressed.
        let mut desk = Desk::new(vec![write("E-mail", false), press("Entrar"), press("Pedidos")]);
        desk.eyes.put("Edit", "E-mail", 10, 10);
        desk.eyes.put("Button", "Entrar", 10, 40);
        desk.eyes.put("Button", "Pedidos", 10, 70);
        desk.wait(100);
        desk.eyes.writes("E-mail", "bia");
        desk.wait(300);
        desk.eyes.field = None;
        desk.eyes.focus = Some(Thing::new("Button", "Entrar"));
        desk.eyes.did.push(Did::keys("tab"));
        desk.keys("enter");
        assert_eq!(desk.is(), (2, State::Show));
    }

    #[test]
    fn a_password_the_browser_filled_in_is_sent_with_enter() {
        let secret = Act::Write { thing: Thing::new("Edit", "Senha"), text: None, enter: true, secret: true };
        let mut desk = Desk::new(vec![stage(secret), press("Pedidos")]);
        desk.eyes.put("Edit", "Senha", 10, 10);
        desk.eyes.put("Button", "Pedidos", 10, 40);
        let thing = Thing::new("Edit", "Senha");
        desk.eyes.field = Some(Field { id: "s".into(), thing, text: None, long: false });
        desk.wait(600).keys("enter");
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn writing_ends_with_enter_when_that_sends_it() {
        let steps = || vec![write("Buscar", true), press("Abrir")];
        let boxes = [("Edit", "Buscar"), ("Button", "Abrir"), ("Button", "Lupa")];
        let mut desk = Desk::new(steps()).with(&boxes);
        desk.wait(400);
        desk.eyes.writes("Buscar", "");
        desk.wait(400).keys("enter");
        assert_eq!(desk.is(), (0, State::Show), "there is nothing written yet");
        desk.eyes.writes("Buscar", "dezembro");
        desk.wait(9000);
        assert_eq!(desk.is(), (0, State::Show), "it was not sent");
        desk.keys("enter");
        assert_eq!(desk.is(), (1, State::Show));
        // Or in their own way.
        let mut desk = Desk::new(steps()).with(&boxes);
        desk.wait(400);
        desk.eyes.writes("Buscar", "dezembro");
        desk.wait(400).click("Lupa");
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn a_text_that_is_always_the_same_is_waited_for_whole() {
        let act =
            Act::Write {
                thing: Thing::new("Edit", "Mês"), text: Some("Dezembro".into()), enter: false, secret: false
            };
        let mut desk = Desk::new(vec![stage(act), press("Fim")]).with(&[("Edit", "Mês"), ("Button", "Fim")]);
        desk.wait(400);
        desk.eyes.writes("Mês", "dez");
        desk.wait(12_000);
        assert_eq!(desk.is(), (0, State::Show));
        desk.eyes.writes("Mês", "dezembro");
        desk.wait(1500);
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn a_password_is_waited_for_and_not_seen() {
        let secret = stage(Act::Write { thing: Thing::new("Edit", "Senha"), text: None, enter: false, secret: true });
        let mut desk = Desk::new(vec![secret, press("Entrar")]).with(&[("Edit", "Senha"), ("Button", "Entrar")]);
        desk.eyes.field = Some(Field { id: "s".into(), thing: Thing::new("Edit", "Senha"), text: None, long: false });
        desk.wait(9000);
        assert_eq!(desk.is(), (0, State::Show));
        for _ in 0..4 {
            desk.eyes.did.push(Did::Typed);
            desk.wait(900);
            assert_eq!(desk.is(), (0, State::Show), "they are still writing");
        }
        desk.wait(3000);
        assert_eq!(desk.is(), (1, State::Show));
    }

    #[test]
    fn keys_twice_any_and_what_is_only_said() {
        let twice = stage(Act::Press { thing: Thing::new("ListItem", "Notas"), how: Press::Twice, any: false });
        let any = stage(Act::Press { thing: Thing::new("ListItem", "Dezembro"), how: Press::Once, any: true });
        let said = Stage { say: "Agora respire".into(), ..stage(Act::Say) };
        let mut desk = Desk::new(vec![twice, any, said, stage(Act::Keys { keys: "ctrl+s".into() })]);
        desk.eyes.put("ListItem", "Notas", 10, 10);
        desk.eyes.put("ListItem", "Março", 10, 70);
        desk.eyes.put("Button", "Fechar", 10, 100);
        desk.wait(300).click("Notas");
        assert_eq!(desk.is(), (0, State::Show), "once is not enough");
        desk.eyes.click("Notas");
        desk.wait(100).click("Notas");
        assert_eq!(desk.is(), (1, State::Show));
        desk.wait(12_000);
        assert_eq!(desk.is(), (1, State::Show), "the one who taught had another, and nobody looks for it");
        desk.click("Fechar");
        assert_eq!(desk.is(), (1, State::Missed), "that is no choice");
        desk.click("Março");
        assert_eq!(desk.is(), (2, State::Show), "each one chooses theirs");
        desk.wait(9000);
        assert_eq!(desk.is(), (2, State::Show), "they read it at their pace");
        desk.teaching.step(Move::Next, desk.now);
        desk.wait(800).keys("ctrl+s");
        assert!(desk.is_over());
    }

    #[test]
    fn a_step_without_a_name_is_told_and_not_guessed() {
        let mut desk = Desk::new(vec![press(""), press("Fim")]).with(&[("Button", "Fim")]);
        desk.wait(4000);
        assert_eq!(desk.is(), (0, State::Show));
        assert!(matches!(desk.told.last(), Some(News::At(Now { area: None, .. }))));
        desk.click("Fim");
        assert_eq!(desk.is(), (0, State::Show), "that one has a name, and it is another");
        desk.eyes.did.push(Did::Mouse { x: 500, y: 500, other: false });
        desk.wait(900);
        assert_eq!(desk.is(), (1, State::Show));
        desk.teaching.step(Move::Finish, desk.now);
        desk.wait(40);
        assert_eq!(desk.told.last(), Some(&News::Taught { whole: false, step: 1 }));
    }
}
