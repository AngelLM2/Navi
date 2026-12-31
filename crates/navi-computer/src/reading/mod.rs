//! Reading aloud: a voice says what is written in a window, the window goes down with it, and where it is
//! shows on the screen. It needs no AI, and nothing of it leaves this computer.
#![cfg_attr(not(windows), allow(dead_code, reason = "only Windows has a page and a voice for it"))]

#[cfg(windows)]
mod picture;
mod text;
#[cfg(windows)]
mod voice;
#[cfg(windows)]
mod windows;

use std::ops::Range;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
#[cfg(windows)]
pub(crate) use windows::documents_in;

/// Between one look at the voice and the next.
const TICK: Duration = Duration::from_millis(40);
/// The same, while the page moves.
const GLIDING: Duration = Duration::from_millis(16);
/// How often it asks where the words are when nothing else changed: the person may have moved them.
const LOOK: Duration = Duration::from_millis(220);
/// A page takes a moment to be where it was told to go.
const SETTLES: Duration = Duration::from_millis(900);
/// After the person moves the page themselves, it is theirs for this long.
const THEIRS: Duration = Duration::from_secs(6);
/// Going back this soon after a sentence began is to the one before it.
const JUST_BEGAN: Duration = Duration::from_millis(1600);
/// A paragraph with nothing to say is passed over; so many of them together are the end.
const MOST_EMPTY: usize = 400;

/// With nothing to read, the voice is kept at hand for this long.
const IDLE: Duration = Duration::from_secs(60);
/// In pixels, when the page glides.
const LAST_STEP: i32 = 2;

/// How many times as fast as a person talks.
pub const SPEEDS: [f32; 9] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// A part of the screen, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    #[must_use]
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    #[must_use]
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    #[must_use]
    pub fn middle(&self) -> (i32, i32) {
        (i32::midpoint(self.left, self.right), i32::midpoint(self.top, self.bottom))
    }

    /// Is this point in it, or so many pixels around it?
    #[must_use]
    pub fn holds(&self, x: i32, y: i32, around: i32) -> bool {
        (self.left - around..self.right + around).contains(&x) && (self.top - around..self.bottom + around).contains(&y)
    }

    /// The part of it inside another; nothing if none is.
    #[must_use]
    pub fn inside(&self, other: &Self) -> Option<Self> {
        let both = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (both.width() > 0 && both.height() > 0).then_some(both)
    }
}

/// What to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// What is written in a window: what the person marked in it, if they did; or from these words on; or
    /// from what is in sight.
    Window { window: isize, from: Option<String> },
    /// This, which is in no window.
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Pause,
    GoOn,
    /// One or the other.
    Toggle,
    /// To the beginning of this sentence, or to the one before if it only just began.
    Back,
    /// To the next paragraph.
    Skip,
    Slower,
    Faster,
    Stop,
}

/// How it reads, as the person chose.
#[derive(Debug, Clone, PartialEq)]
pub struct Manner {
    /// One of the system's voices, by its id; empty is one of the language of the text.
    pub voice: String,
    pub speed: f32,
    /// The page glides to where it goes. Off for who does not want things moving on the screen.
    pub glides: bool,
}

impl Default for Manner {
    fn default() -> Self {
        Self { voice: String::new(), speed: 1.0, glides: true }
    }
}

/// A voice of this system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
    /// "pt-BR"; empty if it does not say.
    pub language: String,
}

impl VoiceInfo {
    fn speaks(&self, language: &str) -> bool {
        self.language.split('-').next() == Some(language)
    }
}

/// The language of what is to be said: of the paragraph, if it is long enough to tell, and of the whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Tongue {
    pub own: Option<&'static str>,
    pub whole: Option<&'static str>,
}

impl Tongue {
    /// Which of the voices is for this. The person's is, for its own language; for another one, a voice that
    /// speaks it is better, if there is one.
    fn voice(self, voices: &[&VoiceInfo], wanted: &str) -> Result<usize, String> {
        let theirs = voices.iter().position(|voice| voice.id == wanted);
        let language = self.own.or(self.whole);
        // A few words in no language in particular are Portuguese, as most people here speak.
        for language in [self.own, Some(self.whole.unwrap_or("pt"))].into_iter().flatten() {
            let speaks = |at: &usize| voices[*at].speaks(language);
            if let Some(found) = theirs.filter(speaks).or_else(|| (0..voices.len()).find(speaks)) {
                return Ok(found);
            }
        }
        // They know what they chose; and without a language, any voice will do.
        if let Some(any) = theirs.or(if language.is_none() && !voices.is_empty() { Some(0) } else { None }) {
            return Ok(any);
        }
        Err(match language {
            Some("en") => no_voice("inglês"),
            Some("es") => no_voice("espanhol"),
            _ => "este Windows ainda não tem voz em português. Dá para pôr uma, de graça, em Configurações > Hora e \
                  idioma > Fala > Adicionar vozes"
                .to_owned(),
        })
    }
}

fn no_voice(language: &str) -> String {
    format!(
        "o texto está em {language}, e este Windows não tem voz para essa língua. Peça “traduz e lê para mim”, ou \
         ponha a voz em Configurações > Hora e idioma > Fala > Adicionar vozes"
    )
}

/// What happens while it reads.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// `on_screen`: it is in a window, and not just a text.
    Began {
        on_screen: bool,
    },
    At(Now),
    /// It read everything, or was told to stop.
    Over {
        whole: bool,
    },
    /// For the person.
    Failed(String),
}

/// Where the reading is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Now {
    pub sentence: String,
    /// The part of the screen that shows the text; nothing when it is nowhere, or not in sight.
    pub view: Option<Area>,
    /// Where the sentence is on the screen, a part for each line; none when it is not in sight.
    pub lines: Vec<Area>,
    /// The word being said, there.
    pub word: Option<Area>,
    pub paused: bool,
    pub speed: f32,
}

/// Where some letters are, and what the window can do about it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Place {
    /// Of the screen, a part for each line, even where the window does not show it.
    pub lines: Vec<Area>,
    /// Where the window shows the text.
    pub view: Area,
    /// How far it can still go up, and down.
    pub above: i32,
    pub below: i32,
    /// Another window is over it.
    pub covered: bool,
}

/// What is being read, a paragraph at a time. It begins at the first one that is to be read.
pub(crate) trait Page {
    /// The paragraph it is in.
    fn text(&mut self) -> Result<String, String>;
    /// Some of what comes after it too. A title is too short to tell its language.
    fn sample(&mut self) -> String;
    /// To the next one, or the one before; false if there is none.
    fn go(&mut self, forward: bool) -> Result<bool, String>;
    /// Where these letters of the paragraph are; nothing when that cannot be known.
    fn place(&mut self, letters: &Range<usize>) -> Option<Place>;
    /// Goes so many pixels down in the text, or up. False if the window did not take it.
    fn scroll(&mut self, down: i32) -> bool;
    /// Is what it says of places true already, after it was moved? Some programs tell it late.
    fn is_settled(&mut self) -> bool;
    /// Brings them to sight, however far they are. There may be more than one way: `time` is how many were
    /// tried. False when there is no other.
    fn bring(&mut self, letters: &Range<usize>, time: usize) -> bool;
}

pub(crate) trait Voice {
    /// Says this from now on, in place of what it was saying.
    fn say(&mut self, text: &str, tongue: Tongue, manner: &Manner) -> Result<(), String>;
    /// The letter it is at; nothing when all was said.
    fn at(&mut self) -> Result<Option<usize>, String>;
    fn pause(&mut self, on: bool);
    fn hush(&mut self);
    fn hurry(&mut self, speed: f32);
}

/// What a system has to have for this.
pub(crate) trait Room {
    fn voice(&mut self) -> &mut dyn Voice;
    fn voices(&mut self) -> Vec<VoiceInfo>;
    /// Something is going to be read: the page, if it is in a window.
    fn begin(&mut self, what: &What) -> Result<Option<Box<dyn Page>>, String>;
    /// Did the person press Esc since the last time?
    fn stopped(&mut self) -> bool;
    /// This is being said now: when only a part of the screen is seen, it has to be in it.
    fn follow(&mut self, _word: Area) {}
}

enum Order {
    Read(What, Option<usize>, oneshot::Sender<Result<String, String>>),
    Step(Step),
    Manner(Manner),
    Voices(oneshot::Sender<Vec<VoiceInfo>>),
}

/// Reads aloud, in a thread of its own.
#[derive(Clone)]
pub struct Reader {
    orders: mpsc::Sender<Order>,
}

impl Reader {
    /// Nothing on a system without it. `tell` is called from its thread.
    pub fn new(tell: impl Fn(News) + Send + 'static) -> Option<Self> {
        #[cfg(windows)]
        return Some(Self::with(windows::WindowsRoom::new, tell));
        #[cfg(not(windows))]
        {
            let _ = tell;
            None
        }
    }

    /// The room is made in its thread, where what it holds of the system stays, and only when it is needed.
    pub(crate) fn with<R: Room>(
        room: impl Fn() -> Result<R, String> + Send + 'static,
        tell: impl Fn(News) + Send + 'static,
    ) -> Self {
        let (orders, inbox) = mpsc::channel();
        std::thread::spawn(move || {
            let mut manner = Manner::default();
            while let Ok(order) = inbox.recv() {
                match order {
                    Order::Manner(wanted) => manner = wanted,
                    Order::Step(_) => {}
                    Order::Read(..) | Order::Voices(_) => match room() {
                        Ok(room) => attend(&inbox, order, room, &mut manner, &tell),
                        // It may work the next time.
                        Err(why) => refuse(order, &why),
                    },
                }
            }
        });
        Self { orders }
    }

    /// Begins to read, in place of what it was reading. The answer comes when it does: the first words, or
    /// why it cannot. `paragraphs`: so many of them, and no more.
    pub fn read(&self, what: What, paragraphs: Option<usize>) -> impl Future<Output = Result<String, String>> + use<> {
        let (answer, wait) = oneshot::channel();
        let sent = self.orders.send(Order::Read(what, paragraphs, answer));
        async move {
            let gone = || "a leitura parou de funcionar; feche e abra o Navi".to_owned();
            sent.map_err(|_| gone())?;
            wait.await.map_err(|_| gone())?
        }
    }

    /// Without a reading, nothing happens.
    pub fn step(&self, step: Step) {
        // Without its thread there is nothing to stop.
        let _ = self.orders.send(Order::Step(step));
    }

    pub fn set_manner(&self, manner: Manner) {
        let _ = self.orders.send(Order::Manner(manner));
    }

    /// The voices this system has.
    pub fn voices(&self) -> impl Future<Output = Vec<VoiceInfo>> + use<> {
        let (answer, wait) = oneshot::channel();
        let sent = self.orders.send(Order::Voices(answer));
        async move { if sent.is_ok() { wait.await.unwrap_or_default() } else { Vec::new() } }
    }
}

/// From the first order on, until nobody wants anything for a while: then the voice leaves the memory.
fn attend(inbox: &mpsc::Receiver<Order>, first: Order, mut room: impl Room, manner: &mut Manner, tell: &impl Fn(News)) {
    let mut first = Some(first);
    let mut reading: Option<Reading> = None;
    loop {
        let wait = match &reading {
            Some(reading) if reading.glide != 0 => GLIDING,
            Some(_) => TICK,
            None => IDLE,
        };
        let order = first.take().map_or_else(|| inbox.recv_timeout(wait), Ok);
        let now = Instant::now();
        let mut going = Going::On;
        match order {
            Ok(Order::Read(what, paragraphs, answer)) => {
                let was_reading = reading.take().is_some();
                if was_reading {
                    room.voice().hush();
                }
                // An Esc from before is not about this.
                room.stopped();
                match Reading::begin(&mut room, &what, paragraphs, manner, now) {
                    Ok(begun) => {
                        let on_screen = matches!(what, What::Window { .. });
                        tell(News::Began { on_screen });
                        // Whoever asked may have given up waiting: it is read anyway.
                        let _ = answer.send(Ok(begun.text.clone()));
                        reading = Some(begun);
                    }
                    Err(why) => {
                        if was_reading {
                            tell(News::Over { whole: false });
                        }
                        let _ = answer.send(Err(why));
                    }
                }
            }
            Ok(Order::Step(step)) => {
                if let Some(reading) = &mut reading {
                    going = reading.step(&mut room, step, manner, now);
                }
            }
            Ok(Order::Manner(wanted)) => {
                if let Some(reading) = &mut reading {
                    reading.changed_manner(&mut room, manner, &wanted);
                }
                *manner = wanted;
            }
            Ok(Order::Voices(answer)) => {
                let _ = answer.send(room.voices());
            }
            Err(RecvTimeoutError::Timeout) if reading.is_none() => return,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                room.voice().hush();
                return;
            }
        }
        let Some(open) = &mut reading else { continue };
        if room.stopped() {
            going = Going::Over(false);
        }
        if matches!(going, Going::On) {
            going = open.tick(&mut room, manner, now);
        }
        let end = match going {
            Going::On => {
                if let Some(news) = open.news(manner) {
                    if let Some(word) = news.word {
                        room.follow(word);
                    }
                    tell(News::At(news));
                }
                continue;
            }
            Going::Over(whole) => News::Over { whole },
            Going::Failed(why) => News::Failed(why),
        };
        room.voice().hush();
        reading = None;
        tell(end);
    }
}

fn refuse(order: Order, why: &str) {
    match order {
        Order::Read(_, _, answer) => drop(answer.send(Err(why.to_owned()))),
        Order::Voices(answer) => drop(answer.send(Vec::new())),
        Order::Step(_) | Order::Manner(_) => {}
    }
}

enum Going {
    On,
    Over(bool),
    Failed(String),
}

/// One thing being read.
struct Reading {
    page: Box<dyn Page>,
    text: String,
    sentences: Vec<Range<usize>>,
    /// The sentence being said, and the word.
    at: usize,
    word: Range<usize>,
    /// The voice was given the text from this letter on.
    from: usize,
    began: Instant,
    tongue: Tongue,
    paused: bool,
    /// How many paragraphs are still to be read, if not all.
    left: Option<usize>,
    /// Where the sentence begins, in sight or not.
    first_line: Option<Area>,
    /// How much of the page was above the window.
    above: Option<i32>,
    view: Option<Area>,
    /// What is marked.
    lines: Vec<Area>,
    word_area: Option<Area>,
    looked: Option<Instant>,
    /// Still to be scrolled, a bit at a time.
    glide: i32,
    /// It moved the page a moment ago: until then, things that are elsewhere are not the person's doing.
    ours_until: Option<Instant>,
    theirs_until: Option<Instant>,
    /// Where the line was when the page began to glide. If it is still there after, the page does not move.
    glided_from: Option<i32>,
    is_stuck: bool,
    /// How many ways of bringing the word to sight were tried, in this sentence.
    brought: usize,
    /// The page is on its way to where it was told to go: nothing is known of places until then.
    waits_until: Option<Instant>,
    told: Option<Now>,
}

impl Reading {
    fn begin(
        room: &mut impl Room,
        what: &What,
        paragraphs: Option<usize>,
        manner: &Manner,
        now: Instant,
    ) -> Result<Self, String> {
        let page = match (room.begin(what)?, what) {
            (Some(page), _) => page,
            (None, What::Text(text)) => Box::new(Given::new(text)),
            (None, What::Window { .. }) => return Err("não consigo ler o texto desta janela".to_owned()),
        };
        let mut reading = Self {
            page,
            text: String::new(),
            sentences: Vec::new(),
            at: 0,
            word: 0..0,
            from: 0,
            began: now,
            tongue: Tongue::default(),
            paused: false,
            left: paragraphs,
            first_line: None,
            above: None,
            view: None,
            lines: Vec::new(),
            word_area: None,
            looked: None,
            glide: 0,
            ours_until: None,
            theirs_until: None,
            glided_from: None,
            is_stuck: false,
            brought: 0,
            waits_until: None,
            told: None,
        };
        reading.tongue.whole = text::language(&reading.page.sample());
        reading.load()?;
        if reading.sentences.is_empty() && !reading.go_to_words(true)? {
            return Err("não achei texto para ler aqui".to_owned());
        }
        reading.say(room, manner, 0, now)?;
        Ok(reading)
    }

    fn load(&mut self) -> Result<(), String> {
        self.is_stuck = false;
        self.text = self.page.text()?;
        self.sentences = text::sentences(&self.text);
        self.tongue.own = text::language(&self.text);
        self.tongue.whole = self.tongue.whole.or(self.tongue.own);
        Ok(())
    }

    /// To the next paragraph with something to say, or the one before.
    fn go_to_words(&mut self, forward: bool) -> Result<bool, String> {
        for _ in 0..MOST_EMPTY {
            if !self.page.go(forward)? {
                return Ok(false);
            }
            self.load()?;
            if !self.sentences.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// From this sentence on.
    fn say(&mut self, room: &mut impl Room, manner: &Manner, sentence: usize, now: Instant) -> Result<(), String> {
        self.at = sentence.min(self.sentences.len().saturating_sub(1));
        self.from = self.sentences.get(self.at).map_or(0, |sentence| sentence.start);
        self.word = text::word_at(&self.text, self.from);
        self.goes_to_another(now);
        let rest = text::part(&self.text, &(self.from..self.text.chars().count()));
        room.voice().say(&rest, self.tongue, manner)?;
        if self.paused {
            room.voice().pause(true);
        }
        Ok(())
    }

    fn goes_to_another(&mut self, now: Instant) {
        self.began = now;
        self.looked = None;
        // Other words are elsewhere without anybody moving anything.
        self.first_line = None;
        self.brought = 0;
    }

    fn step(&mut self, room: &mut impl Room, step: Step, manner: &mut Manner, now: Instant) -> Going {
        let done = match step {
            Step::Stop => return Going::Over(false),
            Step::Pause => {
                self.pause(room, true);
                Ok(())
            }
            Step::GoOn => {
                self.pause(room, false);
                Ok(())
            }
            Step::Toggle => {
                self.pause(room, !self.paused);
                Ok(())
            }
            Step::Back => self.back(room, manner, now),
            Step::Skip => match self.go_to_words(true) {
                Ok(true) => self.say(room, manner, 0, now),
                Ok(false) => return Going::Over(true),
                Err(why) => Err(why),
            },
            Step::Slower | Step::Faster => {
                let speed = next_speed(manner.speed, step == Step::Faster);
                manner.speed = speed;
                room.voice().hurry(speed);
                Ok(())
            }
        };
        // Whatever they asked for, they want to see where it is.
        self.theirs_until = None;
        done.map_or_else(Going::Failed, |()| Going::On)
    }

    fn pause(&mut self, room: &mut impl Room, on: bool) {
        if self.paused != on {
            self.paused = on;
            room.voice().pause(on);
        }
    }

    fn back(&mut self, room: &mut impl Room, manner: &Manner, now: Instant) -> Result<(), String> {
        let just_began = now.duration_since(self.began) < JUST_BEGAN;
        if !just_began {
            return self.say(room, manner, self.at, now);
        }
        if self.at > 0 {
            return self.say(room, manner, self.at - 1, now);
        }
        let last = if self.go_to_words(false)? {
            self.sentences.len() - 1
        } else {
            // The beginning: where it was, or the first that has something to say.
            self.load()?;
            if self.sentences.is_empty() && !self.go_to_words(true)? {
                return Err("não achei texto para ler aqui".to_owned());
            }
            0
        };
        self.say(room, manner, last, now)
    }

    fn changed_manner(&mut self, room: &mut impl Room, before: &Manner, wanted: &Manner) {
        if before.speed != wanted.speed {
            room.voice().hurry(wanted.speed);
        }
        if before.voice != wanted.voice {
            // From the sentence it was in. Without the new voice, the old one goes on.
            let _ = self.say(room, wanted, self.at, self.began);
        }
    }

    fn tick(&mut self, room: &mut impl Room, manner: &Manner, now: Instant) -> Going {
        if self.glide != 0 {
            self.go_on_gliding(manner.glides, now);
        } else if self.waits_until.is_some_and(|until| now >= until || self.page.is_settled()) {
            self.waits_until = None;
            self.looked = None;
        }
        if !self.paused {
            match room.voice().at() {
                Err(why) => return Going::Failed(why),
                Ok(Some(letter)) => self.is_at(self.from + letter, now),
                Ok(None) => {
                    if let Some(left) = &mut self.left {
                        *left = left.saturating_sub(1);
                        if *left == 0 {
                            return Going::Over(true);
                        }
                    }
                    match self.go_to_words(true) {
                        Ok(true) => {
                            if let Err(why) = self.say(room, manner, 0, now) {
                                return Going::Failed(why);
                            }
                        }
                        Ok(false) => return Going::Over(true),
                        Err(why) => return Going::Failed(why),
                    }
                }
            }
        }
        if self.is_still() && self.looked.is_none_or(|looked| now.duration_since(looked) >= LOOK) {
            self.look(now);
        }
        Going::On
    }

    fn is_at(&mut self, letter: usize, now: Instant) {
        if self.word.contains(&letter) {
            return;
        }
        self.word = text::word_at(&self.text, letter);
        self.looked = None;
        // The last one that has begun by then.
        let at = self.sentences.iter().rposition(|sentence| sentence.start <= letter).unwrap_or(0);
        if at != self.at {
            self.at = at;
            self.goes_to_another(now);
        }
    }

    /// Where it all is now, and whether the page has to move for it to be seen.
    fn look(&mut self, now: Instant) {
        self.looked = Some(now);
        let before = self.first_line;
        let place = self.sentences.get(self.at).and_then(|sentence| self.page.place(sentence));
        let Some(place) = place else {
            self.lines.clear();
            self.word_area = None;
            self.first_line = None;
            self.above = None;
            self.view = None;
            return;
        };
        let word = self.page.place(&self.word).and_then(|word| word.lines.first().copied());
        self.first_line = place.lines.first().copied();
        // A pixel or two is only rounding. Out of sight, some programs do not say where a line is, and only the
        // page tells that the person is still scrolling.
        let is_far = |now: i32, before: i32| (now - before).abs() > 3;
        let scrolled = self.above.replace(place.above).is_some_and(|above| is_far(place.above, above));
        let went_elsewhere =
            scrolled || before.is_some_and(|before| self.first_line.is_none_or(|first| is_far(first.top, before.top)));
        if went_elsewhere && self.ours_until.is_none_or(|until| now >= until) {
            self.theirs_until = Some(now + THEIRS);
        }
        if self.theirs_until.is_none_or(|until| now >= until) {
            // Without the place of the word, that of the last line of the sentence that shows: if it is at the
            // foot of the window, the word is further down.
            let line = word.or(place.lines.last().copied());
            if let (Some(from), Some(line)) = (self.glided_from.take(), line) {
                self.is_stuck |= (line.top - from).abs() < 3;
            }
            let down = line.filter(|_| !self.is_stuck).and_then(|line| to_scroll(line, &place));
            self.glide = down.unwrap_or(0);
            self.glided_from = line.filter(|_| down.is_some()).map(|line| line.top);
            let in_sight = line.is_some_and(|line| line.inside(&place.view).is_some());
            if self.glide == 0 && !in_sight {
                self.bring(now);
            }
        }
        self.view = (!place.covered).then_some(place.view);
        let seen = |line: &Area| line.inside(&place.view).filter(|_| !place.covered);
        self.lines = place.lines.iter().filter_map(seen).collect();
        self.word_area = word.as_ref().and_then(seen);
    }

    fn bring(&mut self, now: Instant) {
        if self.page.bring(&self.word, self.brought) {
            self.brought += 1;
            self.moves_it(now);
        }
    }

    fn moves_it(&mut self, now: Instant) {
        self.ours_until = Some(now + SETTLES + LOOK);
        self.waits_until = Some(now + SETTLES);
    }

    fn is_still(&self) -> bool {
        self.glide == 0 && self.waits_until.is_none()
    }

    /// Fast at first, and slower as it gets there.
    fn go_on_gliding(&mut self, smoothly: bool, now: Instant) {
        // The last step is a small one: browsers may not tell of it, and the marks would be off by that much.
        let step = match self.glide.abs() {
            0..=LAST_STEP => self.glide,
            left if smoothly => (left / 5).clamp(6.min(left - LAST_STEP), left - LAST_STEP) * self.glide.signum(),
            left => (left - LAST_STEP) * self.glide.signum(),
        };
        self.moves_it(now);
        if self.page.scroll(step) {
            self.glide -= step;
        } else {
            self.glide = 0;
            self.bring(now);
        }
    }

    /// Only when something changed. While the page moves nothing is marked: it would be over other words.
    fn news(&mut self, manner: &Manner) -> Option<Now> {
        let still = self.is_still();
        let now = Now {
            sentence: self.sentences.get(self.at).map(|sentence| text::part(&self.text, sentence)).unwrap_or_default(),
            view: self.view,
            lines: if still { self.lines.clone() } else { Vec::new() },
            word: self.word_area.filter(|_| still),
            paused: self.paused,
            speed: manner.speed,
        };
        if self.told.as_ref() == Some(&now) {
            return None;
        }
        self.told = Some(now.clone());
        Some(now)
    }
}

/// How far the page has to go for this line to be read in peace: not at the very edges, where bars and
/// headers may be over it, and with what comes next in sight. As far as it goes: at its end, that is that.
fn to_scroll(line: Area, place: &Place) -> Option<i32> {
    let part = |percent: i32| place.view.top + place.view.height() * percent / 100;
    let in_peace = line.top >= part(9) && line.bottom <= part(74).max(part(9) + line.height());
    let down = (line.top - part(26)).clamp(-place.above.max(0), place.below.max(0));
    // Less than this is not worth moving what the person is looking at.
    (!in_peace && down.abs() > place.view.height() / 25).then_some(down)
}

/// With the Magnifier on only a part of the screen is `shown`, and it goes where the pointer goes, keeping it a
/// little away from its edges. Where the pointer has to be for this word to be seen, and what comes after it;
/// nothing if it is fine as it is.
fn to_be_seen(word: Area, shown: Area) -> Option<(i32, i32)> {
    let (wide, high) = (shown.width(), shown.height());
    let across = match () {
        () if word.left < shown.left + wide / 12 => Some(word.left),
        () if word.right > shown.right - wide / 5 => Some(word.left + wide * 3 / 4),
        () => None,
    };
    let down = match () {
        () if word.top < shown.top + high / 12 => Some(word.top),
        () if word.bottom > shown.bottom - high / 4 => Some(word.top + high * 7 / 10),
        () => None,
    };
    (across.is_some() || down.is_some()).then(|| {
        let middle = (i32::midpoint(shown.left, shown.right), i32::midpoint(shown.top, shown.bottom));
        (across.unwrap_or(middle.0), down.unwrap_or(middle.1))
    })
}

/// The speed after this one, or before it.
pub fn next_speed(speed: f32, faster: bool) -> f32 {
    let next = if faster {
        SPEEDS.iter().find(|other| **other > speed + 0.01)
    } else {
        SPEEDS.iter().rev().find(|other| **other < speed - 0.01)
    };
    next.copied().unwrap_or(speed)
}

/// A text that is in no window.
struct Given {
    paragraphs: Vec<String>,
    at: usize,
}

impl Given {
    fn new(text: &str) -> Self {
        let paragraphs: Vec<String> =
            text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
        Self { paragraphs, at: 0 }
    }
}

impl Page for Given {
    fn text(&mut self) -> Result<String, String> {
        Ok(self.paragraphs.get(self.at).cloned().unwrap_or_default())
    }

    fn sample(&mut self) -> String {
        self.paragraphs.join(" ")
    }

    fn go(&mut self, forward: bool) -> Result<bool, String> {
        let to = if forward { self.at.checked_add(1) } else { self.at.checked_sub(1) };
        let to = to.filter(|to| *to < self.paragraphs.len());
        self.at = to.unwrap_or(self.at);
        Ok(to.is_some())
    }

    fn place(&mut self, _letters: &Range<usize>) -> Option<Place> {
        None
    }

    fn scroll(&mut self, _down: i32) -> bool {
        false
    }

    fn is_settled(&mut self) -> bool {
        true
    }

    fn bring(&mut self, _letters: &Range<usize>, _time: usize) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;

    /// What the voice was told, and where it is.
    #[derive(Default)]
    struct Mouth {
        said: RefCell<Vec<String>>,
        tongue: Cell<Tongue>,
        at: Cell<Option<usize>>,
        paused: Cell<bool>,
        speed: Cell<f32>,
    }

    struct FakeVoice(Rc<Mouth>);

    impl Voice for FakeVoice {
        fn say(&mut self, text: &str, tongue: Tongue, _manner: &Manner) -> Result<(), String> {
            self.0.said.borrow_mut().push(text.to_owned());
            self.0.tongue.set(tongue);
            self.0.at.set(Some(0));
            Ok(())
        }
        fn at(&mut self) -> Result<Option<usize>, String> {
            Ok(self.0.at.get())
        }
        fn pause(&mut self, on: bool) {
            self.0.paused.set(on);
        }
        fn hush(&mut self) {
            self.0.at.set(None);
        }
        fn hurry(&mut self, speed: f32) {
            self.0.speed.set(speed);
        }
    }

    /// Lines of ten letters, 20 pixels each, a paragraph after the other, in a window 200 pixels high.
    #[derive(Default)]
    struct Paper {
        paragraphs: Vec<&'static str>,
        at: usize,
        top: Rc<Cell<i32>>,
        brought: Rc<Cell<usize>>,
        scrolls: bool,
        /// It says that it scrolls, and stays where it is.
        is_glued: bool,
        /// Of what is out of sight it says nothing, as browsers do.
        hides: bool,
    }

    impl Paper {
        fn lines(text: &str) -> i32 {
            i32::try_from(text.chars().count().div_ceil(10)).expect("a short text")
        }
        fn height(&self) -> i32 {
            self.paragraphs.iter().map(|text| 20 * Self::lines(text)).sum()
        }
    }

    impl Page for Paper {
        fn text(&mut self) -> Result<String, String> {
            Ok(self.paragraphs[self.at].to_owned())
        }
        fn sample(&mut self) -> String {
            self.paragraphs.join(" ")
        }
        fn go(&mut self, forward: bool) -> Result<bool, String> {
            let to = if forward { self.at + 1 } else { self.at.wrapping_sub(1) };
            let is_there = to < self.paragraphs.len();
            self.at = if is_there { to } else { self.at };
            Ok(is_there)
        }
        fn place(&mut self, letters: &Range<usize>) -> Option<Place> {
            let before: i32 = self.paragraphs[..self.at].iter().map(|text| 20 * Self::lines(text)).sum();
            let line = |line: usize| {
                let top = before + 20 * i32::try_from(line).expect("few lines") - self.top.get();
                Area { left: 0, top, right: 100, bottom: top + 20 }
            };
            let is_seen = |line: &Area| !self.hides || (line.bottom > 0 && line.top < 200);
            Some(Place {
                lines: (letters.start / 10..=(letters.end - 1) / 10).map(line).filter(is_seen).collect(),
                view: Area { left: 0, top: 0, right: 100, bottom: 200 },
                above: if self.scrolls { self.top.get() } else { 0 },
                below: if self.scrolls { (self.height() - 200 - self.top.get()).max(0) } else { 0 },
                covered: false,
            })
        }
        fn scroll(&mut self, down: i32) -> bool {
            self.brought.set(self.brought.get() + usize::from(self.is_glued));
            self.top.set(self.top.get() + if self.is_glued { 0 } else { down });
            self.scrolls
        }
        fn is_settled(&mut self) -> bool {
            true
        }
        /// The second way is the one that works.
        fn bring(&mut self, letters: &Range<usize>, time: usize) -> bool {
            self.brought.set(self.brought.get() + 1);
            // A program knows where its own words are, even if it does not say.
            let hides = std::mem::take(&mut self.hides);
            let line = self.place(letters).expect("a place").lines[0];
            self.hides = hides;
            if time == 1 {
                self.top.set(self.top.get() + line.top);
            }
            time < 2
        }
    }

    struct FakeRoom {
        voice: FakeVoice,
        page: Option<Paper>,
    }

    impl Room for FakeRoom {
        fn voice(&mut self) -> &mut dyn Voice {
            &mut self.voice
        }
        fn voices(&mut self) -> Vec<VoiceInfo> {
            Vec::new()
        }
        fn begin(&mut self, _what: &What) -> Result<Option<Box<dyn Page>>, String> {
            Ok(self.page.take().map(|page| Box::new(page) as Box<dyn Page>))
        }
        fn stopped(&mut self) -> bool {
            false
        }
    }

    /// Someone who reads along, with a clock of their own.
    struct Desk {
        room: FakeRoom,
        mouth: Rc<Mouth>,
        top: Rc<Cell<i32>>,
        brought: Rc<Cell<usize>>,
        manner: Manner,
        now: Instant,
        reading: Reading,
    }

    impl Desk {
        fn new(paragraphs: &[&'static str], scrolls: bool) -> Self {
            let (mouth, top, brought) =
                (Rc::<Mouth>::default(), Rc::<Cell<i32>>::default(), Rc::<Cell<usize>>::default());
            let page = Paper {
                paragraphs: paragraphs.into(),
                top: top.clone(),
                brought: brought.clone(),
                scrolls,
                ..Paper::default()
            };
            let mut room = FakeRoom { voice: FakeVoice(mouth.clone()), page: Some(page) };
            let (manner, now) = (Manner::default(), Instant::now());
            let what = What::Window { window: 1, from: None };
            let reading = Reading::begin(&mut room, &what, None, &manner, now).expect("a reading");
            Self { room, mouth, top, brought, manner, now, reading }
        }

        fn wait(&mut self, time: u64) -> Going {
            for _ in 0..time.div_ceil(20) {
                self.now += Duration::from_millis(20);
                let going = self.reading.tick(&mut self.room, &self.manner, self.now);
                if !matches!(going, Going::On) {
                    return going;
                }
            }
            Going::On
        }

        /// The voice gets to this letter of what it was given.
        fn hears(&mut self, letter: usize) -> Now {
            self.mouth.at.set(Some(letter));
            assert!(matches!(self.wait(40), Going::On));
            self.reading.news(&self.manner).unwrap_or_else(|| self.reading.told.clone().expect("it said something"))
        }

        fn step(&mut self, step: Step) -> Going {
            self.reading.step(&mut self.room, step, &mut self.manner, self.now)
        }

        fn last_said(&self) -> String {
            self.mouth.said.borrow().last().cloned().expect("something")
        }
    }

    #[test]
    fn it_marks_the_sentence_and_the_word_being_said() {
        let mut desk = Desk::new(&["Um dois. Três quatro cinco."], true);
        let first = desk.hears(0);
        assert_eq!((first.sentence.as_str(), first.lines.len()), ("Um dois.", 1));
        let later = desk.hears(14);
        assert_eq!(later.sentence, "Três quatro cinco.");
        assert_eq!(later.lines.len(), 3, "it goes through three lines");
        assert_eq!(later.word.map(|word| word.top), Some(20), "“quatro” is in the second");
        assert_eq!(desk.reading.news(&desk.manner), None, "nothing new, nothing told");
    }

    #[test]
    fn it_goes_through_everything_and_ends() {
        let mut desk = Desk::new(&["Primeiro.", " \u{FFFC} ", "Segundo."], true);
        desk.hears(3);
        desk.mouth.at.set(None);
        assert!(matches!(desk.wait(20), Going::On));
        assert_eq!(desk.last_said(), "Segundo.", "what has nothing to say is passed over");
        desk.mouth.at.set(None);
        assert!(matches!(desk.wait(20), Going::Over(true)));
    }

    #[test]
    fn only_so_many_paragraphs_when_asked() {
        let mut room = FakeRoom { voice: FakeVoice(Rc::default()), page: None };
        let what = What::Text("Um.\n\nDois.\nTrês.".to_owned());
        let now = Instant::now();
        let mut reading = Reading::begin(&mut room, &what, Some(2), &Manner::default(), now).expect("a reading");
        room.voice.0.at.set(None);
        assert!(matches!(reading.tick(&mut room, &Manner::default(), now), Going::On));
        room.voice.0.at.set(None);
        assert!(matches!(reading.tick(&mut room, &Manner::default(), now), Going::Over(true)));
        assert_eq!(*room.voice.0.said.borrow(), ["Um.", "Dois."]);
        let nothing = What::Text(" \n".to_owned());
        assert!(Reading::begin(&mut room, &nothing, None, &Manner::default(), now).is_err());
    }

    #[test]
    fn the_page_goes_down_with_the_voice_and_stops_at_its_end() {
        // Thirty lines, of which the window shows ten.
        let text: &'static str = Box::leak("abcd efgh ".repeat(30).into_boxed_str());
        let mut desk = Desk::new(&[text], true);
        desk.hears(0);
        assert_eq!(desk.top.get(), 0);
        desk.hears(50);
        assert_eq!(desk.top.get(), 0, "in the middle of the window nothing moves");
        let moving = desk.hears(95);
        assert!(moving.lines.is_empty(), "nothing is marked while it goes");
        desk.wait(1500);
        assert_eq!(desk.top.get(), 9 * 20 - 52, "the line is in the upper part");
        let still = desk.hears(95);
        assert_eq!(still.word.map(|word| word.top), Some(52));
        assert!(still.lines.iter().all(|line| (0..=200).contains(&line.top) && line.bottom <= 200));
        for letter in (100..300).step_by(10) {
            desk.hears(letter);
            desk.wait(600);
        }
        assert_eq!(desk.top.get(), 400, "as far as it goes");
        assert_eq!(desk.brought.get(), 0);
    }

    #[test]
    fn a_page_that_does_not_move_is_left_alone() {
        let text: &'static str = Box::leak("abcd efgh ".repeat(10).into_boxed_str());
        let mut desk = Desk::new(&[text], true);
        let tried = Rc::<Cell<usize>>::default();
        desk.reading.page = Box::new(Paper {
            paragraphs: vec![text, text, text],
            brought: tried.clone(),
            scrolls: true,
            is_glued: true,
            ..Paper::default()
        });
        desk.hears(95);
        desk.wait(3000);
        let steps = tried.get();
        assert!(steps > 0, "it tried");
        desk.wait(5000);
        assert_eq!(tried.get(), steps, "and does not insist");
        assert_eq!(desk.hears(95).word.map(|word| word.top), Some(180), "what is there is marked all the same");
    }

    #[test]
    fn so_is_one_that_says_nothing_of_what_is_out_of_sight() {
        let text: &'static str = Box::leak("abcd efgh ".repeat(60).into_boxed_str());
        let mut desk = Desk::new(&[text], true);
        let (top, brought) = (Rc::<Cell<i32>>::default(), Rc::<Cell<usize>>::default());
        desk.reading.page = Box::new(Paper {
            paragraphs: vec![text],
            top: top.clone(),
            brought: brought.clone(),
            scrolls: true,
            hides: true,
            ..Paper::default()
        });
        desk.hears(20);
        desk.wait(1500);
        top.set(700);
        desk.wait(4000);
        assert_eq!((top.get(), brought.get()), (700, 0), "it is not pulled back");
        // Not even when they go on scrolling for longer than it waits.
        for turn in 1..=20 {
            top.set(700 + 10 * turn);
            desk.wait(500);
            assert_eq!((top.get(), brought.get()), (700 + 10 * turn, 0), "in the {turn}th turn");
        }
        desk.wait(8000);
        assert!(brought.get() > 0 && top.get() < 100, "and then it shows where it is: {}", top.get());
    }

    #[test]
    fn a_page_the_person_moved_is_theirs_for_a_while() {
        let text: &'static str = Box::leak("abcd efgh ".repeat(60).into_boxed_str());
        let mut desk = Desk::new(&[text], true);
        desk.hears(20);
        desk.wait(1200);
        desk.top.set(600);
        desk.wait(2000);
        assert_eq!(desk.top.get(), 600, "it does not pull them back");
        desk.wait(6000);
        assert!(desk.top.get() < 40, "until they had time to look: {}", desk.top.get());
        desk.top.set(600);
        desk.wait(400);
        assert_eq!(desk.top.get(), 600);
        desk.step(Step::Back);
        desk.wait(1200);
        assert!(desk.top.get() < 40, "asked for something, it shows where it is");
    }

    #[test]
    fn what_does_not_scroll_is_brought_in_another_way() {
        let text: &'static str = Box::leak(format!("{}Fim.", "abcd. ".repeat(80)).into_boxed_str());
        let mut desk = Desk::new(&[text], false);
        desk.hears(0);
        assert_eq!(desk.brought.get(), 0);
        desk.hears(300);
        desk.wait(3000);
        assert_eq!(desk.brought.get(), 2, "the second one did it, and nothing more is tried");
        assert_eq!(desk.top.get(), 600);
        assert_eq!(desk.hears(300).word.map(|word| word.top), Some(0), "and it is marked");
    }

    #[test]
    fn the_person_goes_back_skips_and_pauses() {
        let mut desk = Desk::new(&["Um dois três. Quatro cinco.", "Outro parágrafo. E mais."], true);
        desk.hears(14);
        desk.wait(2000);
        desk.step(Step::Back);
        assert_eq!(desk.last_said(), "Quatro cinco.", "the beginning of this one");
        desk.step(Step::Back);
        assert_eq!(desk.last_said(), "Um dois três. Quatro cinco.", "and right after, the one before");
        desk.step(Step::Back);
        assert_eq!(desk.last_said(), "Um dois três. Quatro cinco.", "there is nothing before the first");
        desk.step(Step::Skip);
        assert_eq!(desk.last_said(), "Outro parágrafo. E mais.");
        desk.step(Step::Back);
        assert_eq!(desk.last_said(), "Quatro cinco.", "back into the paragraph before");

        desk.step(Step::Toggle);
        assert!(desk.mouth.paused.get());
        desk.mouth.at.set(None);
        assert!(matches!(desk.wait(200), Going::On), "paused, it waits");
        assert!(desk.reading.news(&desk.manner).is_some_and(|now| now.paused));
        desk.step(Step::GoOn);
        assert!(!desk.mouth.paused.get());
        desk.step(Step::Skip);
        assert!(matches!(desk.step(Step::Skip), Going::Over(true)), "there is no other");
        assert!(matches!(desk.step(Step::Stop), Going::Over(false)));
    }

    #[test]
    fn magnified_the_word_is_always_in_the_part_that_shows() {
        // As the Magnifier does it: the pointer is kept a tenth away from the edges.
        let follow = |shown: Area, (x, y): (i32, i32)| {
            let (wide, high) = (shown.width(), shown.height());
            let along = |at: i32, from: i32, long: i32, whole: i32| {
                let from = if at < from + long / 10 { at - long / 10 } else { from.max(at + long / 10 - long) };
                from.clamp(0, whole - long)
            };
            let (left, top) = (along(x, shown.left, wide, 1440), along(y, shown.top, high, 900));
            Area { left, top, right: left + wide, bottom: top + high }
        };
        let mut shown = Area { left: 0, top: 0, right: 480, bottom: 300 };
        let mut moves = 0;
        for line in 0..22 {
            for word in 0..16 {
                let (left, top) = (60 + word * 80, 100 + line * 32);
                let word = Area { left, top, right: left + 70, bottom: top + 24 };
                if let Some(point) = to_be_seen(word, shown) {
                    shown = follow(shown, point);
                    moves += 1;
                }
                assert_eq!(word.inside(&shown), Some(word), "{word:?} is not in {shown:?}");
            }
        }
        assert!(moves < 22 * 8, "it does not shake at every word: {moves}");
    }

    #[test]
    fn faster_and_slower_have_an_end() {
        let mut desk = Desk::new(&["Um dois três."], true);
        for _ in 0..20 {
            desk.step(Step::Faster);
        }
        assert_eq!((desk.manner.speed, desk.mouth.speed.get()), (3.0, 3.0));
        for _ in 0..20 {
            desk.step(Step::Slower);
        }
        assert_eq!(desk.manner.speed, 0.5);
        desk.step(Step::Faster);
        assert_eq!(desk.manner.speed, 0.75);
        assert_eq!(next_speed(1.1, true), 1.25, "from between two of them too");
    }

    #[test]
    fn the_voice_is_one_that_speaks_the_language() {
        let voice = |id: &str, language: &str| VoiceInfo { id: id.into(), name: id.into(), language: language.into() };
        let (maria, daniel, zira) = (voice("maria", "pt-BR"), voice("daniel", "pt-BR"), voice("zira", "en-US"));
        let of = |own, whole| Tongue { own, whole };
        let all = [&zira, &maria, &daniel];
        assert_eq!(of(Some("pt"), Some("pt")).voice(&all, ""), Ok(1));
        assert_eq!(of(Some("pt"), Some("pt")).voice(&all, "daniel"), Ok(2), "the one they chose");
        assert_eq!(of(Some("en"), Some("pt")).voice(&all, "daniel"), Ok(0), "for its own language");
        assert_eq!(of(None, None).voice(&all, ""), Ok(1), "a title says little of its language");
        assert_eq!(of(Some("en"), Some("pt")).voice(&[&maria], ""), Ok(0), "a quote in the middle of a text");
        assert!(of(Some("en"), Some("en")).voice(&[&maria], "").is_err_and(|why| why.contains("inglês")));
        assert_eq!(of(Some("en"), Some("en")).voice(&[&maria], "maria"), Ok(0), "they know what they chose");
        assert!(of(Some("pt"), Some("pt")).voice(&[&zira], "").is_err_and(|why| why.contains("português")));
        assert_eq!(of(None, None).voice(&[&zira], ""), Ok(0));
        assert!(of(None, None).voice(&[], "").is_err());
    }

    #[test]
    fn a_title_is_in_the_language_of_what_comes_after_it() {
        let after = "Depois de dois anos na rua de trás, a feira voltou, e quem chega cedo encontra o pão quente.";
        let desk = Desk::new(&["A feira de sábado voltou", after], true);
        assert_eq!(desk.last_said(), "A feira de sábado voltou");
        assert_eq!(desk.mouth.tongue.get(), Tongue { own: None, whole: Some("pt") });
    }

    #[test]
    fn it_answers_from_its_thread_and_says_when_it_ends() {
        let (tell, told) = mpsc::channel();
        let room = || Ok(FakeRoom { voice: FakeVoice(Rc::default()), page: None });
        let reader = Reader::with(room, move |news| drop(tell.send(news)));
        let what = What::Text("Olá. Tudo bem?".to_owned());
        let words = futures::executor::block_on(reader.read(what, None));
        assert_eq!(words.as_deref(), Ok("Olá. Tudo bem?"));
        let next = || told.recv_timeout(Duration::from_secs(5)).expect("news");
        assert_eq!(next(), News::Began { on_screen: false });
        assert!(matches!(next(), News::At(now) if now.sentence == "Olá." && now.lines.is_empty()));
        // What cannot be read ends what was.
        let failed = futures::executor::block_on(reader.read(What::Window { window: 1, from: None }, None));
        assert!(failed.is_err());
        assert_eq!(next(), News::Over { whole: false });
        reader.step(Step::Stop);
        assert!(told.recv_timeout(Duration::from_millis(200)).is_err(), "there was nothing to stop");
    }
}
