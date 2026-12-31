//! Watching somebody who knows: each thing they press or write becomes a step, by its name.

use std::time::{Duration, Instant};

use navi_core::data::guides::{self, ADDRESS, Act, MOST_STEPS, Press, Stage, Thing};

use super::{At, Did, Eyes, Field, Move, News, On, Spot, Trouble};

/// How often it looks at where they are and at the box they write in.
const LOOK: Duration = Duration::from_millis(140);
/// It could not look for this long: some program took its time to answer.
const LATE: Duration = Duration::from_millis(600);
/// Two presses of the same thing this close together are one, twice.
const TWICE: Duration = Duration::from_millis(550);
const SAME_PLACE: i32 = 6;
/// After an address is written, a page may go through others before it is the one.
const ARRIVES: Duration = Duration::from_millis(900);
/// What opens this soon after a step came from that step.
const FOLLOWS: Duration = Duration::from_secs(8);
/// A page that comes this soon after a press on the browser itself came from it: a tab, a favorite.
const LEADS: Duration = Duration::from_millis(3500);
/// An address that was written waits this long for the Enter, or for one of its suggestions to be pressed.
const WAITS: Duration = Duration::from_secs(10);
/// What changes in a box this soon, with no key pressed, is the program getting it ready.
const GETS_READY: Duration = Duration::from_millis(800);
/// The keyboard gets to the box that was pressed within this, or it opened something else.
const GETS_THERE: Duration = Duration::from_secs(1);
/// What is written in a box shows in it within this, also in a program that takes its time.
const SHOWS: Duration = Duration::from_millis(1500);
/// Words this long are being read, and not pressed.
const A_TEXT: usize = 60;
/// In the place of the buttons of a password, as banks show them on the screen: “1 ou 7”.
const KEYPAD: &str = "Digite o seu número nos botões da tela. O Navi não anotou quais são";
/// So many digits in a row are a number of theirs.
const A_NUMBER: usize = 3;

/// The box they are in.
struct Writing {
    field: Field,
    spot: Spot,
    /// What it had when they got there.
    before: Option<String>,
    /// They pressed it to get there. If they write nothing, that is the step.
    pressed: bool,
    /// Something was typed while they were in it. Of what is only theirs, it is all there is to know.
    typed: bool,
    since: Instant,
}

/// A box that was pressed, and has not got the keyboard yet.
struct PressedBox {
    thing: Thing,
    spot: Spot,
    /// What was in it when it was read; nothing when that is only the person's.
    text: Option<String>,
    read: Instant,
    /// When something was typed after.
    typed: Option<Instant>,
    since: Instant,
}

impl PressedBox {
    /// What was in it before they wrote.
    fn before(&self) -> Option<String> {
        let is_late = self.typed.is_some_and(|typed| typed < self.read);
        self.text.as_ref().map(|text| if is_late { String::new() } else { text.clone() })
    }
}

/// Something was pressed in a list that was open. Firefox does not say what: the list itself does, after it.
struct Choice {
    list: Thing,
    /// What was chosen in it until then.
    before: String,
    /// Which step it is, if it is one already.
    at: Option<usize>,
    spot: Spot,
    since: Instant,
}

/// Something was typed in a box, and what is in it is still what was there before.
struct Doubt {
    /// Which step it is.
    at: usize,
    thing: Thing,
    before: String,
    pressed: bool,
    since: Instant,
}

pub(super) struct Recording {
    steps: Vec<Stage>,
    writing: Option<Writing>,
    spot: Option<Spot>,
    paused: bool,
    /// Done while it was looking: a program may take its time to say where they are and what is in a box, and what
    /// it says is of before or of after.
    meanwhile: Vec<(Instant, Did)>,
    looked: Option<Instant>,
    /// The last press: when, where and of what.
    last: Option<(Instant, (i32, i32), Thing)>,
    /// When the last step was, or the beginning.
    stepped: Instant,
    /// An address was written: from which page, and since when it has been the one it is now.
    going: Option<(String, Instant)>,
    /// What they wrote where the address is, and have not sent yet.
    asked: Option<(String, Spot, Instant)>,
    /// The browser itself was pressed, around the page: when, what it showed, and whether that is a step for now.
    around: Option<(Instant, Spot, bool)>,
    /// How many of the last steps are only the way to somewhere: another place takes their place.
    ways: usize,
    /// They went by the taskbar or the Start menu: what comes is where they wanted to go.
    passed: bool,
    pressed_box: Option<PressedBox>,
    /// Some key was pressed since the last look, or since they left a box; and they left it with Tab.
    typed: bool,
    tabbed: bool,
    /// A button was pressed twice in a row, and what was there then. If it took them away, the second was a habit.
    again: Option<(Instant, Spot)>,
    doubts: Vec<Doubt>,
    /// The list that was opened last, and what was chosen in it.
    opened: Option<(Thing, String)>,
    choice: Option<Choice>,
    is_closed: bool,
    told: Option<(Vec<Stage>, bool, Option<Trouble>)>,
}

impl Recording {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            steps: Vec::new(),
            writing: None,
            spot: None,
            paused: false,
            meanwhile: Vec::new(),
            looked: None,
            last: None,
            stepped: now,
            going: None,
            asked: None,
            around: None,
            ways: 0,
            passed: false,
            pressed_box: None,
            typed: false,
            tabbed: false,
            again: None,
            doubts: Vec::new(),
            opened: None,
            choice: None,
            is_closed: false,
            told: Some((Vec::new(), false, None)),
        }
    }

    pub(super) fn step(&mut self, step: Move, eyes: &mut impl Eyes) {
        match step {
            Move::Pause => {
                if !self.paused {
                    self.leave_the_box(eyes, false);
                }
                self.paused = !self.paused;
                (self.writing, self.pressed_box, self.last) = (None, None, None);
                (self.opened, self.choice) = (None, None);
            }
            Move::Undo => {
                // What was only begun is the last thing they did.
                if self.writing.take().is_none_or(|writing| !has_written(&writing)) {
                    self.steps.pop();
                }
                // Where they went before that mistake is still where they went.
                self.ways = self.steps.last().is_some_and(is_way).into();
                (self.pressed_box, self.last, self.around, self.again) = (None, None, None, None);
                (self.opened, self.choice) = (None, None);
            }
            _ => {}
        }
    }

    pub(super) fn finish(&mut self, eyes: &mut impl Eyes) -> Vec<Stage> {
        if !self.paused {
            self.leave_the_box(eyes, false);
        }
        self.settle_the_doubts(eyes, None);
        std::mem::take(&mut self.steps)
    }

    pub(super) fn tick(&mut self, eyes: &mut impl Eyes, now: Instant) -> Option<News> {
        let mut did = std::mem::take(&mut self.meanwhile);
        did.extend(eyes.did());
        if self.paused {
            // Where they went meanwhile is not a step.
            self.spot = None;
        } else {
            for (when, did) in did {
                match did {
                    Did::Mouse { x, y, other } => self.pressed(eyes, (x, y), other, when),
                    Did::Keys { keys, on } => self.keys(eyes, &keys, on, when),
                    Did::Typed => self.types(when),
                    Did::Passed => {
                        self.leave_the_box(eyes, false);
                        self.passed = true;
                    }
                }
            }
            if self.looked.is_none_or(|looked| now - looked >= LOOK) {
                let before = self.looked.replace(now);
                self.settle_the_doubts(eyes, Some(now));
                self.settle_the_choice(eyes, now);
                self.look(eyes, now, before);
                self.is_closed = eyes.is_closed();
            }
        }
        let trouble = match () {
            () if self.steps.len() >= MOST_STEPS => Some(Trouble::Full),
            () => self.is_closed.then_some(Trouble::Closed),
        };
        let state = (self.steps.clone(), self.paused, trouble);
        (self.told.as_ref() != Some(&state)).then(|| {
            self.told = Some(state);
            News::Watching { steps: self.steps.clone(), paused: self.paused, trouble }
        })
    }

    fn types(&mut self, when: Instant) {
        self.typed = true;
        if let Some(pressed) = &mut self.pressed_box {
            pressed.typed.get_or_insert(when);
        }
    }

    fn pressed(&mut self, eyes: &mut impl Eyes, (x, y): (i32, i32), other: bool, now: Instant) {
        // Asked first: the press may change what is there.
        let at = eyes.at(x, y);
        let opened = self.opened.take();
        if let (Some((list, before)), Some(spot)) = (opened, self.spot.clone()) {
            self.choice = Some(Choice { list, before, at: None, spot, since: now });
        }
        let (thing, writes, text, read, around) = match at {
            At::Ours => return,
            At::Passage => {
                self.leave_the_box(eyes, false);
                self.passed = true;
                return;
            }
            At::Thing { thing, .. } if is_nothing(&thing) => return self.leave_the_box(eyes, false),
            At::Thing { thing, writes, text, read, around } => (thing, writes, text, read, around),
        };
        let is_again = self.last.as_ref().is_some_and(|(when, (before_x, before_y), last)| {
            now - *when <= TWICE
                && (x - before_x).abs() <= SAME_PLACE
                && (y - before_y).abs() <= SAME_PLACE
                && last.kind == thing.kind
                && last.name == thing.name
        });
        if writes {
            if self.writing.as_ref().is_some_and(|writing| writing.field.thing == thing) {
                return;
            }
            self.leave_the_box(eyes, false);
            self.pressed_box =
                self.place(eyes).map(|spot| PressedBox { thing, spot, text, read, typed: None, since: now });
            return;
        }
        self.leave_the_box(eyes, false);
        let is_button = matches!(thing.kind.as_str(), "Button" | "SplitButton");
        if is_again && !other && !is_button {
            // Files and folders open so. A link does not: twice there is a habit.
            let opens =
                matches!(thing.kind.as_str(), "ListItem" | "DataItem" | "TreeItem" | "Image" | "Text" | "Custom");
            if opens && let Some(Stage { act: Act::Press { how, .. }, .. }) = self.steps.last_mut() {
                *how = Press::Twice;
            }
            self.last = None;
            return;
        }
        let Some(spot) = self.place(eyes) else { return };
        self.last = Some((now, (x, y), thing.clone()));
        let how = if other { Press::Other } else { Press::Once };
        // What a browser suggests under the address is different for each one.
        let has_picked = self.asked.take().is_some_and(|(_, _, when)| now - when <= WAITS);
        // Each one has their own tabs: only where it leads matters.
        let is_a_step = !(around && thing.kind == "TabItem");
        if thing.kind == "ComboBox" {
            self.opened = eyes.written_in(&thing).map(|chosen| (thing.clone(), chosen));
        }
        if is_a_step {
            self.add(&spot, Act::Press { thing, how, any: false }, String::new(), now);
        }
        // “+”, twice, are two; “Entrar”, twice, is one.
        self.again = (is_again && is_a_step).then(|| (now, spot.clone()));
        self.around = (around || has_picked).then_some((now, spot, is_a_step));
        self.hide_the_keypad();
        if let Some(choice) = &mut self.choice
            && choice.since == now
        {
            choice.at = self.steps.len().checked_sub(1);
        }
    }

    /// What was pressed in a list is what it has now.
    fn settle_the_choice(&mut self, eyes: &mut impl Eyes, now: Instant) {
        let Some(choice) = self.choice.take() else { return };
        let chosen = eyes.written_in(&choice.list);
        let Some(chosen) = chosen.filter(|chosen| !chosen.trim().is_empty() && *chosen != choice.before) else {
            self.choice = Some(choice).filter(|choice| now - choice.since < SHOWS);
            return;
        };
        let thing = Thing::new("ListItem", chosen.trim());
        let Some(at) = choice.at else {
            let act = Act::Press { thing, how: Press::Once, any: false };
            return self.add(&choice.spot, act, String::new(), choice.since);
        };
        if let Some(Stage { act: Act::Press { thing: pressed, .. }, .. }) = self.steps.get_mut(at) {
            let is_vague = pressed.name.trim().is_empty() || matches!(pressed.kind.as_str(), "List" | "ListItem");
            if is_vague && !pressed.is_called(&thing.name) {
                *pressed = thing;
            }
        }
    }

    /// The digits of a password, one button after the other.
    fn hide_the_keypad(&mut self) {
        let count = self.steps.iter().rev().take_while(|step| is_a_digit(step)).count();
        let before = self.steps.len() - count;
        let is_known = before.checked_sub(1).is_some_and(|at| self.steps[at].say == KEYPAD);
        if count >= A_NUMBER || (is_known && count > 0) {
            let Stage { app, site, .. } = self.steps[before].clone();
            self.steps.truncate(before);
            if !is_known {
                self.steps.push(Stage { app, site, say: KEYPAD.to_owned(), ..Stage::default() });
            }
        }
    }

    /// Where they were when they did it: it may have taken them somewhere else already.
    fn place(&self, eyes: &mut impl Eyes) -> Option<Spot> {
        let spot = eyes.spot()?;
        Some(self.spot.clone().filter(|before| before.window == spot.window).unwrap_or(spot))
    }

    fn keys(&mut self, eyes: &mut impl Eyes, keys: &str, on: On, now: Instant) {
        match (keys, on) {
            ("tab", _) => return self.goes_on(eyes),
            // What has the keyboard is pressed as well with it, and is told as if it were with the mouse.
            ("enter" | "space", On::Thing(thing)) => {
                self.leave_the_box(eyes, false);
                let Some(spot) = self.place(eyes) else { return };
                self.add(&spot, Act::Press { thing, how: Press::Once, any: false }, String::new(), now);
                return self.hide_the_keypad();
            }
            // In a box it is only a space.
            ("space", _) => return,
            // It is only another line of a text.
            ("enter", On::Box(field)) if field.long => return,
            ("enter", On::Box(field)) => {
                // As it was when they pressed it: by now it may be empty, or gone.
                let Some(spot) = self.place(eyes) else { return };
                self.see_the_box(eyes, Some(field), spot, true, now);
                return self.leave_the_box(eyes, true);
            }
            ("enter", On::Nothing) => {
                if self.writing.as_ref().is_some_and(|writing| writing.field.long) {
                    return;
                }
                if self.writing.is_some() || self.pressed_box.as_ref().is_some_and(|pressed| pressed.typed.is_some()) {
                    return self.leave_the_box(eyes, true);
                }
                // The box of the address may be another one by now.
                if let Some((text, spot, when)) = self.asked.take()
                    && now - when <= WAITS
                {
                    return self.goes_to(text, &spot, now);
                }
            }
            // What comes of it is seen in the box.
            _ if self.writing.is_some() && is_of_a_text(keys) => return,
            _ => {}
        }
        self.leave_the_box(eyes, false);
        let Some(spot) = self.place(eyes) else { return };
        self.add(&spot, Act::Keys { keys: keys.to_owned() }, String::new(), now);
    }

    /// To the next box, with Tab. In a text it only makes a space.
    fn goes_on(&mut self, eyes: &mut impl Eyes) {
        if self.writing.as_ref().is_some_and(|writing| writing.field.long) {
            return;
        }
        if self.pressed_box.as_ref().is_some_and(|pressed| pressed.typed.is_some()) {
            self.leave_the_box(eyes, false);
        }
        let typed = std::mem::take(&mut self.typed);
        if let Some(writing) = &mut self.writing {
            writing.typed |= typed;
        }
        self.tabbed = true;
    }

    /// Where they are now, and what they have written by now.
    fn look(&mut self, eyes: &mut impl Eyes, now: Instant, last: Option<Instant>) {
        let Some(spot) = eyes.spot() else { return };
        let field = eyes.field();
        // What was typed is in the box already. What was pressed may have changed all of it: that comes first, and
        // then it looks again.
        self.meanwhile = eyes.did();
        if self.meanwhile.iter().any(|(_, did)| *did != Did::Typed) {
            return;
        }
        if let Some((when, _)) = std::mem::take(&mut self.meanwhile).first() {
            self.types(*when);
        }
        if let Some((when, from)) = &self.again {
            let has_moved = (&spot.address, &spot.title, spot.window) != (&from.address, &from.title, from.window);
            if has_moved && now - *when <= LEADS {
                self.steps.pop();
            }
            if has_moved || now - *when > LEADS {
                self.again = None;
            }
        }
        // A tab, a favorite, “back”: who learns does not have the same ones. They go to the page by its address.
        if let Some((when, from, is_a_step)) = self.around.clone()
            && (&spot.address, &spot.title) != (&from.address, &from.title)
        {
            self.around = None;
            if now - when <= LEADS && spot.window == from.window {
                if is_a_step {
                    self.steps.pop();
                }
                self.ways = self.steps.last().is_some_and(is_way).into();
                self.going = Some((from.address, now));
            }
        }
        if let Some((from, since)) = self.going.clone() {
            let before = self.spot.as_ref().map(|spot| spot.address.clone()).unwrap_or_default();
            if spot.address != before {
                self.going = Some((from, now));
            } else if spot.address != from && !spot.address.is_empty() && now - since >= ARRIVES {
                self.going = None;
                self.open(&spot, now);
            }
        } else if let Some(before) = &self.spot {
            // They went somewhere else without pressing anything that is a step: by the taskbar, by the keys.
            let is_elsewhere = before.app != spot.app || (before.window != spot.window && before.site() != spot.site());
            let is_known = self.steps.iter().rev().any(|step| spot.is_where(step));
            let is_by_itself = self.passed || now - self.stepped > FOLLOWS;
            if is_elsewhere && !is_known && !self.steps.is_empty() && is_by_itself {
                self.open(&spot, now);
            }
            self.passed &= !is_elsewhere;
        }
        self.spot = Some(spot.clone());

        // Also for what this very look had to wait for.
        let is_late = last.is_some_and(|last| now - last + now.elapsed() >= LATE);
        self.see_the_box(eyes, field, spot, is_late, now);
    }

    /// The box that has the keyboard, and what is in it.
    fn see_the_box(&mut self, eyes: &mut impl Eyes, field: Option<Field>, spot: Spot, is_late: bool, now: Instant) {
        let (typed, tabbed) = (std::mem::take(&mut self.typed), std::mem::take(&mut self.tabbed));
        match (&mut self.writing, field) {
            (Some(writing), Some(field)) if is_same_box(&writing.field, &field) => {
                writing.typed |= typed;
                if !writing.typed && now - writing.since < GETS_READY {
                    writing.before.clone_from(&field.text);
                }
                // Emptied by what was sent: what was there is what they wrote.
                let is_emptied = field.text.as_ref().is_some_and(String::is_empty) && has_written(writing);
                if !is_emptied {
                    writing.field = field;
                }
            }
            (_, field) => {
                // The keyboard gets to the box that was pressed a little after.
                let waiting = self.pressed_box.take();
                self.leave_the_box(eyes, false);
                let is_there = |waiting: &PressedBox| {
                    let is_it = |field: &Field| {
                        is_address(&waiting.thing) && is_address(&field.thing)
                            || waiting.thing.is_called(&field.thing.name)
                    };
                    field.as_ref().is_some_and(is_it)
                };
                let (is_there, is_soon) = match &waiting {
                    Some(waiting) => (is_there(waiting), now - waiting.since < GETS_THERE),
                    None => (false, false),
                };
                if is_soon && !is_there || field.is_none() {
                    self.pressed_box = waiting;
                    return;
                }
                let Some(field) = field else { return };
                let pressed_box = if is_there {
                    waiting
                } else {
                    // It opened something else, and the keyboard went there.
                    self.pressed_box = waiting;
                    self.leave_the_box(eyes, false);
                    None
                };
                // Whoever writes fast has begun by the time it looks.
                let has_begun = match &pressed_box {
                    Some(pressed) => pressed.typed.is_some(),
                    None => typed && (is_late || tabbed),
                };
                let pressed = pressed_box.is_some();
                let before = match pressed_box {
                    Some(pressed) if pressed.text.is_some() => pressed.before(),
                    _ if has_begun => field.text.as_ref().map(|_| String::new()),
                    _ => field.text.clone(),
                };
                self.writing = Some(Writing { before, field, spot, pressed, typed: has_begun, since: now });
            }
        }
    }

    /// What was written in it is a step, if something was.
    fn leave_the_box(&mut self, eyes: &mut impl Eyes, enter: bool) {
        let now = self.looked.unwrap_or(self.stepped).max(self.stepped);
        let typed = std::mem::take(&mut self.typed);
        if let Some(pressed) = self.pressed_box.take() {
            self.leave_unseen(eyes, pressed, enter, now);
        }
        let Some(mut writing) = self.writing.take() else { return };
        writing.typed |= typed;
        // The last letters came after the last look. With Enter, they are known.
        if !enter
            && let Some(field) = eyes.field().filter(|field| is_same_box(field, &writing.field))
            && field.text.as_ref().is_none_or(|text| !text.is_empty())
        {
            writing.field = field;
        }
        let Writing { field, spot, pressed, .. } = &writing;
        let secret = field.text.is_none();
        let has_written = has_written(&writing);
        if is_address(&field.thing) {
            let (text, spot) = (field.text.clone().unwrap_or_default(), spot.clone());
            if enter {
                self.goes_to(text, &spot, now);
            } else if has_written || (self.asked.is_some() && !text.is_empty()) {
                // By itself it leads nowhere.
                self.asked = Some((text, spot, now));
            }
            return;
        }
        // What a browser filled in by itself, only it knows: who learns has to write it.
        if has_written || writing.typed || (enter && secret) {
            let act = Act::Write { thing: field.thing.clone(), text: None, enter, secret };
            let typed = field.text.clone().filter(|_| has_written).unwrap_or_default();
            let before = writing.before.clone().filter(|_| !has_written && !enter);
            let (thing, pressed) = (field.thing.clone(), *pressed);
            self.add(&spot.clone(), act, typed, now);
            self.is_in_doubt(thing, before, pressed);
        } else if enter {
            self.add(&spot.clone(), Act::Keys { keys: "enter".to_owned() }, String::new(), now);
        } else if *pressed {
            let act = Act::Press { thing: field.thing.clone(), how: Press::Once, any: false };
            self.add(&spot.clone(), act, String::new(), now);
        }
    }

    /// A box that was pressed, and that they left before it was seen to have the keyboard: a program that takes its
    /// time to answer. Or one that opened something else, like the days of a month.
    fn leave_unseen(&mut self, eyes: &mut impl Eyes, pressed: PressedBox, enter: bool, now: Instant) {
        let (before, has_written) = (pressed.before(), pressed.typed.is_some());
        let PressedBox { thing, spot, .. } = pressed;
        let secret = before.is_none();
        let text = before
            .as_ref()
            .filter(|_| has_written)
            .and_then(|before| eyes.written_in(&thing).filter(|text| text != before && !text.trim().is_empty()));
        let before = before.filter(|_| has_written && !enter && text.is_none());
        let text = text.unwrap_or_default();
        if is_address(&thing) {
            match (has_written, enter) {
                // Nobody knows what they wrote, and it leads somewhere.
                (true, true) if text.is_empty() => self.going = Some((spot.address, now)),
                (true, true) => self.goes_to(text, &spot, now),
                (true, false) => self.asked = Some((text, spot, now)),
                _ => {}
            }
        } else if has_written || (enter && secret) {
            self.add(&spot, Act::Write { thing: thing.clone(), text: None, enter, secret }, text, now);
            self.is_in_doubt(thing, before, true);
        } else {
            self.add(&spot, Act::Press { thing, how: Press::Once, any: false }, String::new(), now);
        }
    }

    /// The keys may have written nothing, or the program did not say it yet: time tells.
    fn is_in_doubt(&mut self, thing: Thing, before: Option<String>, pressed: bool) {
        if let Some((before, at)) = before.zip(self.steps.len().checked_sub(1)) {
            self.doubts.push(Doubt { at, thing, before, pressed, since: self.stepped });
        }
    }

    /// With no time, they are asked for the last time.
    fn settle_the_doubts(&mut self, eyes: &mut impl Eyes, now: Option<Instant>) {
        let mut removed = 0;
        for mut doubt in std::mem::take(&mut self.doubts) {
            doubt.at -= removed;
            // Undone meanwhile, or taken by another place.
            let is_it = |stage: &&mut Stage| matches!(&stage.act, Act::Write { thing, .. } if *thing == doubt.thing);
            let Some(stage) = self.steps.get_mut(doubt.at).filter(is_it) else { continue };
            match eyes.written_in(&doubt.thing) {
                Some(text) if text != doubt.before && !text.trim().is_empty() => stage.typed = text,
                _ if now.is_some_and(|now| now - doubt.since < SHOWS) => self.doubts.push(doubt),
                // It says that nothing was written: it was only pressed, or passed by.
                Some(_) if doubt.pressed => {
                    stage.act = Act::Press { thing: doubt.thing, how: Press::Once, any: false };
                }
                Some(_) => {
                    self.steps.remove(doubt.at);
                    removed += 1;
                }
                // It is gone, and nobody can tell: whoever teaches looks it over.
                None => {}
            }
        }
    }

    /// “loja.com” is a place to go to; “sapato azul” is something to look for.
    fn goes_to(&mut self, text: String, from: &Spot, now: Instant) {
        let text = text.trim().to_owned();
        if text.contains("://") || (text.contains('.') && !text.contains(' ')) {
            // The button of a new tab, pressed just before, was to go there.
            if self.around.take().is_some_and(|(_, _, is_a_step)| is_a_step) {
                self.steps.pop();
                self.ways = self.steps.last().is_some_and(is_way).into();
            }
            self.going = Some((from.address.clone(), now));
        } else if !text.is_empty() {
            let thing = Thing { kind: ADDRESS.to_owned(), ..Thing::default() };
            self.add(from, Act::Write { thing, text: None, enter: true, secret: false }, text, now);
        }
    }

    fn open(&mut self, spot: &Spot, now: Instant) {
        let what =
            if spot.address.is_empty() { Some(guides::app_in_words(&spot.app)) } else { guides::opens(&spot.address) };
        let Some(what) = what.filter(|what| !what.is_empty()) else { return };
        let stage = Stage { app: spot.app.clone(), site: spot.site(), act: Act::Open { what }, ..Stage::default() };
        // Of what was only to get somewhere, the last place is what matters.
        self.steps.truncate(self.steps.len() - self.ways.min(self.steps.len()));
        self.push(stage, now);
    }

    fn add(&mut self, spot: &Spot, act: Act, typed: String, now: Instant) {
        // They did not wait for the page to settle.
        let has_come = self.going.take().is_some_and(|(from, _)| !spot.address.is_empty() && spot.address != from);
        if self.steps.is_empty() || has_come {
            self.open(spot, now);
        }
        self.push(Stage { app: spot.app.clone(), site: spot.site(), act, typed, ..Stage::default() }, now);
    }

    fn push(&mut self, stage: Stage, now: Instant) {
        self.stepped = now;
        (self.around, self.asked, self.again) = (None, None, None);
        self.ways = is_way(&stage).into();
        if self.steps.len() < MOST_STEPS {
            self.steps.push(stage);
        }
    }
}

/// “7”, or “1 ou 7”: a button of a keyboard on the screen.
fn is_a_digit(stage: &Stage) -> bool {
    let Act::Press { thing, .. } = &stage.act else { return false };
    let words: Vec<&str> = thing.name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let is_digit = |word: &&str| word.len() == 1 && word.chars().all(|c| c.is_ascii_digit());
    words.iter().any(is_digit) && words.iter().all(|word| is_digit(word) || matches!(*word, "ou" | "e" | "or" | "and"))
}

fn is_address(thing: &Thing) -> bool {
    thing.kind == ADDRESS
}

/// While one writes an address, a browser may change the very box.
fn is_same_box(one: &Field, other: &Field) -> bool {
    one.id == other.id || (is_address(&one.thing) && is_address(&other.thing))
}

fn has_written(writing: &Writing) -> bool {
    match &writing.field.text {
        Some(text) => writing.field.text != writing.before && !text.trim().is_empty(),
        None => writing.typed,
    }
}

fn is_way(stage: &Stage) -> bool {
    matches!(stage.act, Act::Open { .. })
}

/// An empty place of a page, a bar that scrolls, a text somebody follows with the mouse.
fn is_nothing(thing: &Thing) -> bool {
    const NEVER: &[&str] = &["", "Document", "Pane", "Window", "TitleBar", "ScrollBar", "Thumb"];
    let is_nameless = thing.name.trim().is_empty();
    match thing.kind.as_str() {
        "Text" => is_nameless || thing.name.chars().count() > A_TEXT,
        "Group" => is_nameless,
        kind => NEVER.contains(&kind),
    }
}

/// Keys that change the text one is in, and nothing else.
fn is_of_a_text(keys: &str) -> bool {
    matches!(keys, "ctrl+a" | "ctrl+c" | "ctrl+v" | "ctrl+x" | "ctrl+z" | "ctrl+y" | "delete")
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakeEyes;
    use super::*;

    struct Desk {
        eyes: FakeEyes,
        recording: Recording,
        now: Instant,
    }

    impl Desk {
        fn new(address: &str) -> Self {
            let now = Instant::now();
            Self { eyes: FakeEyes::at_page(address), recording: Recording::new(now), now }
        }

        fn wait(&mut self, milliseconds: u64) {
            for _ in 0..milliseconds.div_ceil(12) {
                self.now += Duration::from_millis(12);
                self.eyes.now = Some(self.now);
                self.recording.tick(&mut self.eyes, self.now);
            }
        }

        fn click(&mut self, name: &str) {
            self.eyes.click(name);
            self.wait(700);
        }

        fn end(&mut self) -> Vec<String> {
            self.recording.finish(&mut self.eyes).iter().map(Stage::in_words).collect()
        }
    }

    #[test]
    fn what_is_pressed_and_written_becomes_steps() {
        let mut desk = Desk::new("https://loja.com/painel?token=1");
        for (kind, name, y) in [("Hyperlink", "Pedidos", 10), ("Edit", "Buscar", 40), ("Button", "Exportar", 70)] {
            desk.eyes.put(kind, name, 10, y);
        }
        desk.click("Pedidos");
        desk.eyes.writes("Buscar", "");
        desk.click("Buscar");
        desk.eyes.writes("Buscar", "dez");
        desk.wait(300);
        // The last letters and Enter come together.
        desk.eyes.writes("Buscar", "dezembro");
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(20);
        desk.eyes.field = None;
        desk.wait(300);
        desk.click("Exportar");
        assert_eq!(desk.recording.steps[2].typed, "dezembro");
        assert!(
            matches!(&desk.recording.steps[2].act, Act::Write { text: None, .. }),
            "whose text it is, they say after"
        );
        assert_eq!(
            desk.end(),
            [
                "Abra o site loja.com/painel",
                "Clique em “Pedidos”",
                "Escreva em “Buscar” e aperte Enter",
                "Clique em “Exportar”"
            ]
        );
    }

    #[test]
    fn nothing_only_of_the_person_is_seen() {
        let mut desk = Desk::new("https://banco.com");
        desk.eyes.put("Edit", "Senha", 10, 10);
        desk.eyes.put("Button", "Entrar", 10, 40);
        let thing = desk.eyes.thing("Senha");
        desk.eyes.field = Some(Field { id: "s".into(), thing, text: None, long: false });
        desk.click("Senha");
        desk.eyes.did.push(Did::Typed);
        desk.wait(900);
        desk.click("Entrar");
        let steps = desk.recording.finish(&mut desk.eyes);
        assert!(matches!(&steps[1].act, Act::Write { secret: true, text: None, .. }), "{steps:?}");
        assert!(steps[1].typed.is_empty() && steps.len() == 3, "{steps:?}");
    }

    #[test]
    fn twice_and_the_other_button_are_told_apart() {
        let mut desk = Desk::new("");
        desk.eyes.spot.app = "explorer".into();
        desk.eyes.put("ListItem", "Notas", 10, 10);
        desk.eyes.click("Notas");
        desk.wait(120);
        desk.eyes.click("Notas");
        desk.wait(900);
        desk.eyes.did.push(Did::Mouse { x: 15, y: 15, other: true });
        desk.wait(200);
        assert_eq!(
            desk.end(),
            ["Abra: Explorador de Arquivos", "Clique duas vezes em “Notas”", "Clique com o botão direito em “Notas”"]
        );
    }

    #[test]
    fn two_presses_are_as_far_apart_as_they_were() {
        // The program took its time, and both are told at once.
        for (apart, second) in [(200, "Clique duas vezes em “Notas”"), (1500, "Clique em “Notas”")] {
            let mut desk = Desk::new("https://loja.com");
            desk.eyes.put("ListItem", "Notas", 10, 10);
            let press = || Did::Mouse { x: 15, y: 15, other: false };
            desk.eyes.done = vec![(desk.now, press()), (desk.now + Duration::from_millis(apart), press())];
            desk.wait(1800);
            assert_eq!(desk.end()[1], second);
        }
    }

    #[test]
    fn whoever_writes_fast_is_seen_too() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Edit", "Nome", 10, 10);
        desk.eyes.put("Button", "Salvar", 10, 40);
        desk.eyes.texts.insert("Nome".into(), String::new());
        desk.wait(200);
        desk.eyes.click("Nome");
        desk.wait(12);
        // By the time it looks, all is written.
        desk.eyes.writes("Nome", "Bia");
        desk.wait(400);
        desk.click("Salvar");
        assert_eq!(desk.end(), ["Abra o site loja.com", "Escreva em “Nome”", "Clique em “Salvar”"]);
    }

    #[test]
    fn a_slow_program_does_not_change_what_was_done() {
        // Firefox says what is in it long after: all of it is told at once, in its order.
        let mut desk = Desk::new("https://loja.com");
        for (at, name) in ["E-mail", "Senha", "Entrar", "Ano"].iter().enumerate() {
            desk.eyes.put(if *name == "Entrar" { "Button" } else { "Edit" }, name, 10, 10 + 30 * at as i32);
        }
        desk.eyes.texts.insert("E-mail".into(), String::new());
        desk.eyes.texts.insert("Ano".into(), "2026".into());
        desk.wait(200);
        desk.eyes.click("E-mail");
        desk.wait(12);
        desk.eyes.texts.insert("E-mail".into(), "bia@loja.com".into());
        desk.eyes.did.push(Did::Typed);
        // One that is only theirs has no text.
        desk.eyes.click("Senha");
        desk.eyes.did.push(Did::Typed);
        desk.eyes.click("Entrar");
        // Pressed, with only a key that wrote nothing.
        desk.eyes.click("Ano");
        desk.eyes.did.push(Did::Typed);
        desk.eyes.click("Entrar");
        desk.wait(400);
        assert_eq!(desk.recording.steps[1].typed, "bia@loja.com");
        let words = desk.end();
        assert_eq!(
            words[1..],
            [
                "Escreva em “E-mail”",
                "Preencha “Senha”. O Navi não vê o que você escreve aí",
                "Clique em “Entrar”",
                "Clique no campo “Ano”",
                "Clique em “Entrar”"
            ]
        );
    }

    #[test]
    fn what_is_done_while_it_looks_is_not_lost() {
        let mut desk = Desk::new("https://loja.com");
        for (at, (kind, name)) in [("Edit", "E-mail"), ("Hyperlink", "Pagar")].iter().enumerate() {
            desk.eyes.put(kind, name, 10, 10 + 30 * at as i32);
        }
        desk.eyes.texts.insert("E-mail".into(), String::new());
        desk.eyes.writes("E-mail", "");
        desk.click("E-mail");
        // The box says what is in it, and only then come the keys that wrote it.
        desk.eyes.writes("E-mail", "bia");
        desk.eyes.meanwhile = std::mem::take(&mut desk.eyes.did);
        desk.wait(600);
        assert!(desk.eyes.meanwhile.is_empty());
        // It is already in another site when it says where they are: the press was in this one.
        desk.eyes.click("Pagar");
        desk.eyes.meanwhile = std::mem::take(&mut desk.eyes.did);
        desk.eyes.spot.address = "https://banco.com/pagar".into();
        desk.eyes.field = None;
        desk.wait(600);
        assert_eq!(desk.recording.steps[2].site, "https://loja.com");
        assert_eq!(desk.end(), ["Abra o site loja.com", "Escreva em “E-mail”", "Clique em “Pagar”"]);
    }

    #[test]
    fn what_was_there_before_may_be_told_after() {
        // Firefox stopped for some seconds, and says what is in the box with what they wrote in it already.
        for (typed, step) in [(true, "Escreva em “E-mail”"), (false, "Clique no campo “E-mail”")] {
            let mut desk = Desk::new("https://loja.com");
            desk.eyes.put("Edit", "E-mail", 10, 10);
            desk.eyes.put("Button", "Entrar", 10, 40);
            desk.eyes.slow = Duration::from_secs(3);
            desk.eyes.texts.insert("E-mail".into(), "bia".into());
            desk.eyes.writes("E-mail", "bia");
            desk.eyes.did.clear();
            desk.eyes.click("E-mail");
            desk.eyes.did.extend(typed.then_some(Did::Typed));
            desk.wait(700);
            desk.eyes.field = None;
            desk.click("Entrar");
            desk.wait(2000);
            assert_eq!(desk.end()[1..], [step, "Clique em “Entrar”"]);
        }
    }

    #[test]
    fn what_is_chosen_in_a_list_is_what_it_has_after() {
        // What the browser says that was pressed: the choice, another one, or nothing.
        for (kind, name) in [("ListItem", "2025"), ("ListItem", "2026"), ("List", "2026"), ("Pane", "")] {
            let mut desk = Desk::new("https://loja.com");
            desk.eyes.put("ComboBox", "Ano", 10, 10);
            desk.eyes.put(kind, name, 10, 40);
            desk.eyes.put("Button", "Ver", 10, 70);
            desk.eyes.texts.insert("Ano".into(), "2026".into());
            desk.click("Ano");
            desk.eyes.click(name);
            desk.wait(100);
            desk.eyes.texts.insert("Ano".into(), "2025".into());
            desk.wait(600);
            desk.click("Ver");
            assert_eq!(desk.end()[1..], ["Abra a lista “Ano”", "Clique em “2025”", "Clique em “Ver”"], "{kind} {name}");
        }
        // Closed with nothing chosen, there is no choice.
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("ComboBox", "Ano", 10, 10);
        desk.eyes.put("Button", "Ver", 10, 70);
        desk.eyes.texts.insert("Ano".into(), "2026".into());
        desk.click("Ano");
        desk.click("Ver");
        desk.wait(2000);
        assert_eq!(desk.end()[1..], ["Abra a lista “Ano”", "Clique em “Ver”"]);
    }

    #[test]
    fn what_was_written_may_show_late() {
        let new = || {
            let mut desk = Desk::new("https://loja.com");
            for (at, (kind, name)) in [("Edit", "E-mail"), ("Button", "Entrar")].iter().enumerate() {
                desk.eyes.put(kind, name, 10, 10 + 30 * at as i32);
            }
            desk.eyes.texts.insert("E-mail".into(), String::new());
            desk.eyes.writes("E-mail", "");
            desk.click("E-mail");
            // The keys came, and the box says that it is empty.
            desk.eyes.did.push(Did::Typed);
            desk.wait(300);
            desk.eyes.field = None;
            desk.click("Entrar");
            assert_eq!(desk.recording.steps[1].in_words(), "Escreva em “E-mail”");
            desk
        };
        let mut desk = new();
        desk.eyes.texts.insert("E-mail".into(), "bia".into());
        desk.wait(300);
        assert_eq!(desk.recording.steps[1].typed, "bia");
        assert_eq!(desk.end()[1..], ["Escreva em “E-mail”", "Clique em “Entrar”"]);
        // It was only a key that writes nothing.
        let mut desk = new();
        desk.wait(2000);
        assert_eq!(desk.end()[1..], ["Clique no campo “E-mail”", "Clique em “Entrar”"]);
        // It is gone with the page.
        let mut desk = new();
        desk.eyes.texts.clear();
        desk.wait(2000);
        assert_eq!(desk.end()[1..], ["Escreva em “E-mail”", "Clique em “Entrar”"]);
        // More than one, and one of them was only passed by.
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Salvar", 10, 10);
        for name in ["Nome", "Apelido", "Cidade"] {
            desk.eyes.writes(name, "");
            desk.wait(300);
            desk.eyes.did.push(Did::Typed);
            desk.wait(100);
            desk.eyes.texts.insert(name.into(), if name == "Apelido" { "" } else { "Olinda" }.into());
            desk.eyes.did.push(Did::keys("tab"));
        }
        desk.eyes.field = None;
        desk.click("Salvar");
        assert_eq!(desk.recording.steps.len(), 5, "{:?}", desk.recording.steps);
        desk.wait(2000);
        assert_eq!(desk.end()[1..], ["Escreva em “Nome”", "Escreva em “Cidade”", "Clique em “Salvar”"]);
        // Taken back, it does not come again.
        let mut desk = new();
        for _ in 0..2 {
            desk.recording.step(Move::Undo, &mut desk.eyes);
        }
        desk.eyes.texts.insert("E-mail".into(), "bia".into());
        desk.wait(2000);
        assert_eq!(desk.end(), ["Abra o site loja.com"]);
    }

    #[test]
    fn from_box_to_box_with_tab() {
        let new = || {
            let mut desk = Desk::new("https://loja.com");
            desk.eyes.put("Edit", "Nome", 10, 10);
            desk.eyes.texts.insert("Nome".into(), String::new());
            desk.wait(200);
            desk.eyes.click("Nome");
            desk.wait(12);
            desk
        };
        let ends = |mut desk: Desk| {
            let words = desk.end();
            assert_eq!(words[1..], ["Escreva em “Nome”", "Escreva em “Cidade” e aperte Enter"]);
        };
        // With time to look.
        let mut desk = new();
        desk.eyes.writes("Nome", "Bia");
        desk.wait(300);
        desk.eyes.did.push(Did::keys("tab"));
        desk.eyes.writes("Cidade", "S");
        desk.wait(12);
        desk.eyes.writes("Cidade", "São Paulo");
        desk.wait(300);
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(300);
        ends(desk);
        // With none at all, and the page is already another when it looks.
        let mut desk = new();
        desk.eyes.texts.insert("Nome".into(), "Bia".into());
        let city =
            Field { id: "c".into(), thing: Thing::new("Edit", "Cidade"), text: Some("São Paulo".into()), long: false };
        desk.eyes.did.extend([
            Did::Typed,
            Did::keys("tab"),
            Did::Typed,
            Did::Keys { keys: "enter".into(), on: On::Box(city) },
        ]);
        desk.wait(300);
        ends(desk);
        // Only passing by one is no step.
        let mut desk = new();
        desk.eyes.writes("Nome", "Bia");
        desk.wait(300);
        for name in ["Apelido", "Cidade"] {
            desk.eyes.did.push(Did::keys("tab"));
            desk.eyes.writes(name, "");
            desk.wait(300);
        }
        desk.eyes.writes("Cidade", "São Paulo");
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(300);
        ends(desk);
    }

    #[test]
    fn a_password_the_browser_knows_is_still_to_be_written_by_who_learns() {
        let mut desk = Desk::new("https://banco.com");
        let thing = Thing::new("Edit", "Senha");
        desk.eyes.field = Some(Field { id: "s".into(), thing, text: None, long: false });
        desk.wait(300);
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(100);
        assert!(matches!(&desk.recording.steps[1].act, Act::Write { secret: true, enter: true, .. }));
    }

    #[test]
    fn a_box_that_fills_itself_was_not_written_in() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Salvar como", 10, 10);
        desk.eyes.put("Button", "Cancelar", 10, 40);
        desk.click("Salvar como");
        desk.eyes.writes("Nome do arquivo", "");
        desk.wait(150);
        desk.eyes.writes("Nome do arquivo", "*.txt");
        desk.eyes.did.clear();
        desk.wait(1500);
        desk.click("Cancelar");
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Salvar como”", "Clique em “Cancelar”"]);
    }

    #[test]
    fn a_box_that_was_only_pressed_is_a_press() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Edit", "Data", 10, 10);
        desk.eyes.put("Button", "15", 10, 40);
        desk.eyes.writes("Data", "");
        desk.click("Data");
        desk.click("15");
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique no campo “Data”", "Clique em “15”"]);
    }

    #[test]
    fn an_address_is_a_place_and_not_a_text() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Início", 10, 40);
        let bar = |text: &str| {
            let thing = Thing { kind: ADDRESS.into(), ..Thing::default() };
            Some(Field { id: "bar".into(), thing, text: Some(text.into()), long: false })
        };
        desk.click("Início");
        desk.eyes.field = bar("loja.com");
        desk.wait(300);
        desk.eyes.field = bar("correios.com.br");
        desk.wait(200);
        desk.eyes.did.push(Did::keys("enter"));
        desk.eyes.spot.address = "https://correios.com.br/".into();
        desk.wait(300);
        desk.eyes.field = None;
        desk.eyes.spot.address = "https://www.correios.com.br/inicio?id=9".into();
        desk.wait(2000);
        assert_eq!(
            desk.end(),
            ["Abra o site loja.com", "Clique em “Início”", "Abra o site correios.com.br/inicio"],
            "where it ended, without what is in the end of the address"
        );
    }

    #[test]
    fn the_box_of_the_address_changes_while_one_writes() {
        let bar = |id: &str, text: &str| {
            let thing = Thing { kind: ADDRESS.into(), ..Thing::default() };
            Some(Field { id: id.into(), thing, text: Some(text.into()), long: false })
        };
        let new = || {
            let mut desk = Desk::new("https://loja.com");
            desk.eyes.put("Button", "Início", 10, 40);
            desk.eyes.put("ListItem", "Correios - correios.com.br", 10, 70);
            desk.click("Início");
            desk.eyes.field = bar("a", "loja.com");
            desk.wait(300);
            desk.eyes.field = bar("b", "corr");
            desk.eyes.did.push(Did::Typed);
            desk.wait(300);
            // For a moment it has no box at all.
            desk.eyes.field = None;
            desk.wait(200);
            desk
        };
        let ends = |mut desk: Desk| {
            desk.eyes.spot.address = "https://correios.com.br/".into();
            desk.wait(2000);
            assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Início”", "Abra o site correios.com.br"]);
        };
        let mut desk = new();
        desk.eyes.field = bar("c", "correios.com.br");
        desk.wait(200);
        desk.eyes.field = None;
        desk.wait(200);
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(100);
        ends(desk);
        // One of the suggestions, with the mouse.
        let mut desk = new();
        desk.click("Correios - correios.com.br");
        ends(desk);
        // Written, and given up.
        let mut desk = new();
        desk.wait(9000);
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Início”"]);
        // Words, and not an address.
        let mut desk = new();
        desk.eyes.field = bar("c", "sapato azul");
        desk.wait(200);
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(100);
        assert_eq!(desk.recording.steps[2].typed, "sapato azul");
        assert_eq!(desk.end()[2], "Escreva na barra de endereço, no alto da janela, e aperte Enter");
    }

    #[test]
    fn navis_own_buttons_are_no_step_and_mistakes_go_away() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Navi", 200, 200);
        desk.eyes.put("Button", "Errado", 10, 10);
        desk.eyes.put("Button", "Certo", 10, 40);
        desk.click("Navi");
        assert!(desk.recording.steps.is_empty());
        desk.click("Errado");
        desk.recording.step(Move::Undo, &mut desk.eyes);
        desk.recording.step(Move::Pause, &mut desk.eyes);
        desk.click("Errado");
        desk.recording.step(Move::Pause, &mut desk.eyes);
        desk.click("Certo");
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Certo”"]);
    }

    #[test]
    fn another_program_opened_from_the_taskbar_is_a_step() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Copiar", 10, 10);
        desk.click("Copiar");
        desk.wait(9000);
        desk.eyes.spot = Spot { window: 2, app: "EXCEL".into(), ..Spot::default() };
        desk.eyes.put("Button", "Colar", 10, 40);
        desk.wait(400);
        desk.click("Colar");
        desk.eyes.did.push(Did::keys("ctrl+s"));
        desk.wait(100);
        assert_eq!(
            desk.end(),
            ["Abra o site loja.com", "Clique em “Copiar”", "Abra: Excel", "Clique em “Colar”", "Aperte Ctrl+S"]
        );
    }

    #[test]
    fn who_goes_by_the_taskbar_goes_somewhere() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Copiar", 10, 10);
        desk.eyes.put("Button", "Iniciar", 10, 900);
        desk.click("Copiar");
        desk.click("Iniciar");
        desk.eyes.spot = Spot { window: 2, app: "EXCEL".into(), ..Spot::default() };
        desk.wait(400);
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Copiar”", "Abra: Excel"]);
    }

    #[test]
    fn a_favorite_is_told_by_where_it_leads() {
        // They had something of theirs open: it is no part of the lesson.
        let mut desk = Desk::new("https://minha-vida.com/fotos");
        desk.eyes.put("TabItem", "Nova guia", 10, 10);
        desk.eyes.put("Button", "Banco", 10, 40);
        desk.eyes.put("Button", "Extrato", 10, 70);
        desk.eyes.around = vec!["Nova guia".into(), "Banco".into()];
        desk.wait(200);
        desk.eyes.click("Nova guia");
        desk.wait(40);
        desk.eyes.spot.address = String::new();
        desk.wait(1500);
        desk.eyes.click("Banco");
        desk.wait(40);
        desk.eyes.spot.address = "https://banco.com/entrar".into();
        desk.wait(1500);
        desk.click("Extrato");
        assert_eq!(desk.end(), ["Abra o site banco.com/entrar", "Clique em “Extrato”"]);

        // An empty tab after another is only seen by its title, and nobody waits for a page to settle.
        let mut desk = Desk::new("");
        desk.eyes.put("Button", "Nova guia", 10, 10);
        desk.eyes.put("Button", "Extrato", 10, 70);
        desk.eyes.around = vec!["Nova guia".into()];
        desk.click("Nova guia");
        desk.eyes.spot.title = "Nova guia".into();
        desk.wait(300);
        desk.eyes.spot.address = "https://banco.com/".into();
        desk.wait(200);
        desk.click("Extrato");
        desk.wait(3000);
        assert_eq!(desk.end(), ["Abra o site banco.com", "Clique em “Extrato”"]);

        // In Firefox a new tab looks like the empty one before it. What is written there says where they go.
        let mut desk = Desk::new("");
        desk.eyes.put("Button", "Abrir nova aba", 10, 10);
        desk.eyes.around = vec!["Abrir nova aba".into()];
        desk.click("Abrir nova aba");
        let thing = Thing { kind: ADDRESS.into(), ..Thing::default() };
        desk.eyes.field = Some(Field { id: "bar".into(), thing, text: Some("banco.com".into()), long: false });
        desk.eyes.did.extend([Did::Typed, Did::keys("enter")]);
        desk.wait(200);
        desk.eyes.field = None;
        desk.eyes.spot.address = "https://banco.com/".into();
        desk.wait(2000);
        assert_eq!(desk.end(), ["Abra o site banco.com"]);

        // The tab they are in already leads nowhere.
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("TabItem", "Minha loja", 10, 10);
        desk.eyes.put("Button", "Extrato", 10, 70);
        desk.eyes.around = vec!["Minha loja".into()];
        desk.click("Minha loja");
        desk.wait(4000);
        desk.click("Extrato");
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Extrato”"]);

        // And what the browser does without going anywhere is a step like the others.
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Imprimir", 10, 10);
        desk.eyes.around = vec!["Imprimir".into()];
        desk.click("Imprimir");
        desk.wait(5000);
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Imprimir”"]);
    }

    #[test]
    fn a_press_on_nothing_is_no_step() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Text", "Um parágrafo comprido que a pessoa só está seguindo com o mouse enquanto lê", 10, 10);
        desk.click("Um parágrafo comprido que a pessoa só está seguindo com o mouse enquanto lê");
        desk.eyes.did.push(Did::Mouse { x: 700, y: 700, other: false });
        desk.wait(700);
        assert!(desk.recording.steps.is_empty());
    }

    #[test]
    fn a_password_on_the_screen_is_not_noted_down() {
        let mut desk = Desk::new("https://banco.com");
        let buttons = ["Entrar", "1 ou 7", "3 ou 8", "0 ou 5", "2 ou 9", "4 ou 6", "OK"];
        for (at, name) in buttons.iter().enumerate() {
            desk.eyes.put("Button", name, 10, 10 + 30 * at as i32);
        }
        for name in buttons {
            desk.click(name);
        }
        let steps = desk.recording.finish(&mut desk.eyes);
        let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
        assert_eq!(words, ["Abra o site banco.com", "Clique em “Entrar”", KEYPAD, "Clique em “OK”"]);
        assert!(!format!("{steps:?}").contains(" ou "), "{steps:?}");

        // A day of the month is one, and is no number of theirs.
        let mut desk = Desk::new("https://loja.com");
        for (at, name) in ["Data", "5", "Salvar"].iter().enumerate() {
            desk.eyes.put("Button", name, 10, 10 + 30 * at as i32);
            desk.click(name);
        }
        assert_eq!(desk.end()[2], "Clique em “5”");
    }

    #[test]
    fn a_habit_is_no_step_and_two_presses_are_two() {
        let mut desk = Desk::new("https://loja.com");
        for (at, (kind, name)) in [("Hyperlink", "Pedidos"), ("Button", "+"), ("Button", "Entrar")].iter().enumerate() {
            desk.eyes.put(kind, name, 10, 10 + 30 * at as i32);
        }
        let mut twice = |name: &str, goes: Option<&str>| {
            desk.eyes.click(name);
            desk.wait(150);
            desk.eyes.click(name);
            desk.wait(60);
            if let Some(address) = goes {
                desk.eyes.spot.address = address.into();
            }
            desk.wait(900);
        };
        twice("Pedidos", None);
        twice("+", None);
        twice("Entrar", Some("https://loja.com/dentro"));
        let words = desk.end();
        assert_eq!(words[1..], ["Clique em “Pedidos”", "Clique em “+”", "Clique em “+”", "Clique em “Entrar”"]);
    }

    #[test]
    fn with_the_keyboard_it_is_told_as_with_the_mouse() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.focus = Some(Thing::new("Button", "Entrar"));
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(200);
        desk.eyes.focus = Some(Thing::new("CheckBox", "Li e aceito"));
        desk.eyes.did.push(Did::keys("space"));
        desk.wait(200);
        // And in a text it is only a space.
        desk.eyes.focus = None;
        desk.eyes.writes("Nome", "");
        desk.wait(200);
        desk.eyes.writes("Nome", "Bia Souza");
        desk.eyes.did.push(Did::keys("space"));
        desk.wait(400);
        assert_eq!(
            desk.end(),
            ["Abra o site loja.com", "Clique em “Entrar”", "Clique na caixinha “Li e aceito”", "Escreva em “Nome”"]
        );
    }

    #[test]
    fn what_was_undone_takes_nothing_else_with_it() {
        let mut desk = Desk::new("https://loja.com");
        desk.eyes.put("Button", "Copiar", 10, 10);
        desk.eyes.put("Button", "Iniciar", 10, 900);
        desk.click("Copiar");
        for (window, app) in [(2, "WINWORD"), (3, "EXCEL")] {
            desk.eyes.did.push(Did::Passed);
            desk.wait(30);
            desk.eyes.spot = Spot { window, app: app.into(), ..Spot::default() };
            desk.wait(400);
            if window == 2 {
                desk.recording.step(Move::Undo, &mut desk.eyes);
            }
        }
        assert_eq!(desk.end(), ["Abra o site loja.com", "Clique em “Copiar”", "Abra: Excel"]);
    }

    #[test]
    fn a_box_pressed_from_another_one_is_not_lost() {
        let mut desk = Desk::new("https://loja.com");
        for (at, (kind, name)) in [("Edit", "Nome"), ("Edit", "Data"), ("Button", "15")].iter().enumerate() {
            desk.eyes.put(kind, name, 10, 10 + 30 * at as i32);
        }
        desk.eyes.writes("Nome", "");
        desk.click("Nome");
        desk.eyes.writes("Nome", "Bia");
        desk.wait(300);
        // The keyboard stays where it was, and a calendar opens.
        desk.click("Data");
        desk.wait(1500);
        desk.click("15");
        assert_eq!(
            desk.end(),
            ["Abra o site loja.com", "Escreva em “Nome”", "Clique no campo “Data”", "Clique em “15”"]
        );
    }

    #[test]
    fn it_says_when_it_cannot_note_more_down() {
        let mut desk = Desk::new("");
        desk.eyes.spot.app = "setup".into();
        desk.eyes.is_closed = true;
        desk.now += LOOK;
        let news = desk.recording.tick(&mut desk.eyes, desk.now);
        assert!(matches!(news, Some(News::Watching { trouble: Some(Trouble::Closed), .. })));
        desk.eyes.is_closed = false;
        desk.eyes.put("Button", "Mais", 10, 10);
        for _ in 0..MOST_STEPS + 5 {
            desk.click("Mais");
        }
        assert_eq!(desk.recording.steps.len(), MOST_STEPS);
        assert!(matches!(desk.recording.told, Some((_, _, Some(Trouble::Full)))));
    }

    #[test]
    fn a_long_text_is_one_step_with_its_lines() {
        let mut desk = Desk::new("");
        desk.eyes.spot.app = "notepad".into();
        let thing = Thing::new("Document", "Editor de texto");
        let paper =
            |text: &str| Some(Field { id: "p".into(), thing: thing.clone(), text: Some(text.into()), long: true });
        desk.eyes.field = paper("");
        desk.wait(200);
        desk.eyes.field = paper("Oi\r");
        desk.eyes.did.push(Did::Typed);
        desk.eyes.did.push(Did::keys("enter"));
        desk.wait(200);
        desk.eyes.field = paper("Oi\rTudo bem?");
        desk.wait(200);
        desk.eyes.did.push(Did::keys("ctrl+s"));
        desk.wait(50);
        assert_eq!(desk.end(), ["Abra: Bloco de Notas", "Escreva em “Editor de texto”", "Aperte Ctrl+S"]);
    }
}
