//! Reading aloud as the person sees it: the bar with its buttons, the marks over the page, and what they say
//! to it. What reads is in `navi_computer::reading`; no AI has to be there for any of this.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use navi_computer::Size;
use navi_computer::reading::{Area, Manner, News, Now, Reader, Step, VoiceInfo, What};
use navi_core::data::settings::Access;
use navi_core::data::store::plain;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tokio::sync::mpsc::UnboundedReceiver;

use super::aside::Aside;
use super::{App, Failure};
use crate::hotkey::Which;
use crate::ui::{AccessView, MarkView, MarkWindow, ReaderWindow};
use crate::{desktop, view};

/// Between the bar and the end of the screen.
const FROM_THE_FOOT: f32 = 22.0;
/// The bar says that it got to the end, and goes away.
const THE_END: Duration = Duration::from_millis(1800);
/// After it is held, the bar is the person's for this long; and for this long after it last moved.
const HELD: Duration = Duration::from_secs(5);
const STOPPED_MOVING: Duration = Duration::from_millis(400);
/// In the language of the voice that was chosen: another one would say it if it were not.
const SAMPLES: [(&str, &str); 3] = [
    ("pt", "Oi! Eu sou o Navi, e é assim que eu leio para você."),
    ("en", "Hi! I am Navi, and this is how I read to you."),
    ("es", "¡Hola! Soy Navi, y es así como leo para usted."),
];

pub(super) struct Aloud {
    pub reader: Option<Reader>,
    pub(super) bar: Aside<ReaderWindow>,
    pub(super) marks: Aside<MarkWindow>,
    pub(super) lines: Rc<VecModel<MarkView>>,
    voices: RefCell<Vec<VoiceInfo>>,
    /// Where it is, while it reads.
    now: RefCell<Option<Now>>,
    /// Where the person dragged the bar to: it stays there while Navi is open.
    dragged: Cell<Option<Area>>,
    moving: Timer,
    /// It was reading when the person began to speak, and waits for what they say.
    hushed: Cell<bool>,
    ending: Timer,
    problem: RefCell<String>,
}

impl Aloud {
    pub(super) fn new(reader: Option<Reader>) -> Result<Self, slint::PlatformError> {
        Ok(Self {
            reader,
            bar: Aside::new(ReaderWindow::new, false)?,
            marks: Aside::new(MarkWindow::new, true)?,
            lines: Rc::default(),
            voices: RefCell::default(),
            now: RefCell::default(),
            dragged: Cell::default(),
            moving: Timer::default(),
            hushed: Cell::default(),
            ending: Timer::default(),
            problem: RefCell::default(),
        })
    }

    pub(super) fn step(&self, step: Step) {
        if let Some(reader) = &self.reader {
            reader.step(step);
        }
    }

    #[cfg(test)]
    pub(super) fn is_hushed(&self) -> bool {
        self.hushed.get()
    }

    pub(super) fn is_reading(&self) -> bool {
        self.now.borrow().is_some()
    }
}

/// What can be asked of it in a few words, without an AI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    Read,
    Step(Step),
    Zoom(Size),
}

/// “Lê para mim”, “mais devagar”, “aumenta isso”: only when every word is about that. “Lê o e-mail da Ana” is
/// for an AI, and so is anything that is not here.
pub(super) fn order(said: &str, reading: bool) -> Option<Order> {
    const AROUND: &[&str] = &[
        "navi", "pode", "pra", "para", "mim", "isso", "isto", "esse", "essa", "este", "esta", "aqui", "ai", "a", "o",
        "as", "os", "de", "da", "do", "na", "no", "em", "por", "favor", "um", "uma", "pouco", "agora", "que", "ta",
        "eu", "me", "voz", "alta", "comigo", "junto", "tudo", "vai", "e", "so", "ja", "ei", "oi",
    ];
    const PLACES: &[&str] = &["pagina", "janela", "tela", "texto", "site", "artigo", "documento", "materia", "noticia"];
    // The words that say what is wanted, and those that may go with them. The first that fits is it.
    type Asks = (&'static [&'static str], &'static [&'static str]);
    const SPEAKING: &[(Asks, Step)] = &[
        ((&["mais rapido", "mais depressa", "acelera"], &["le", "leia", "ler", "fala", "leitura"]), Step::Faster),
        ((&["mais devagar", "mais lento", "desacelera"], &["le", "leia", "ler", "fala", "leitura"]), Step::Slower),
        ((&["pausa", "pausar", "pause", "espera"], &["leitura", "ler"]), Step::Pause),
        ((&["continua", "continuar", "continue", "segue"], &["leitura", "lendo", "ler", "le"]), Step::GoOn),
        ((&["volta", "repete", "repetir", "de novo", "outra vez"], &["frase", "leitura", "ler", "le"]), Step::Back),
        ((&["pula", "pular", "proximo", "proxima", "avanca"], &["paragrafo", "parte", "leitura"]), Step::Skip),
        ((&["para", "pare", "parar", "chega", "silencio"], &["leitura", "ler", "lendo"]), Step::Stop),
    ];
    let said = plain(said);
    let fits = |asks: &[&str], with: &[&str]| {
        asks.iter().any(|ask| {
            let Some(rest) = without(&said, ask) else { return false };
            rest.split_whitespace().all(|word| AROUND.contains(&word) || with.contains(&word))
        })
    };
    if reading && let Some((_, step)) = SPEAKING.iter().find(|((asks, with), _)| fits(asks, with)) {
        return Some(Order::Step(*step));
    }
    // “Para de ler”, with nothing being read, is not to begin.
    let begins = said.split_whitespace().find(|word| !["navi", "ei", "oi", "pode"].contains(word));
    let is_an_end = begins.is_some_and(|word| ["para", "pare", "parar", "chega"].contains(&word));
    if !is_an_end && fits(&["le", "leia", "ler", "leitura"], PLACES) {
        return Some(Order::Read);
    }
    // “Diminui o texto” may be about what was written, and “maior” about anything: those are for an AI.
    let sizes: [(&[&str], Size); 3] = [
        (
            &["tamanho normal", "volta ao normal", "voltar ao normal", "tira o zoom", "tirar o zoom", "sem zoom"],
            Size::Normal,
        ),
        (&["aumenta", "aumentar", "da zoom", "dar zoom", "da um zoom", "mais zoom", "zoom"], Size::Larger),
        (&["diminui", "diminuir", "menos zoom"], Size::Smaller),
    ];
    const SHOWN: &[&str] = &[
        "pagina", "janela", "tela", "letra", "letras", "tamanho", "fonte", "zoom", "mais", "bem", "ao", "volta",
        "voltar",
    ];
    sizes.iter().find(|(asks, _)| fits(asks, SHOWN)).map(|(_, size)| Order::Zoom(*size))
}

/// In a project, “aumenta a fonte” and “leia o texto” are about what is made there. Aloud is what is for the
/// person, or what they see.
fn is_of_the_project(order: Order, said: &str) -> bool {
    const ALOUD: &[&str] = &["mim", "alta", "comigo", "tela", "janela"];
    match order {
        Order::Read => !plain(said).split_whitespace().any(|word| ALOUD.contains(&word)),
        Order::Step(_) => false,
        Order::Zoom(_) => true,
    }
}

/// On the edge of two screens, it is where its middle is.
fn middle_of(area: &Area) -> [i32; 2] {
    [i32::midpoint(area.left, area.right), i32::midpoint(area.top, area.bottom)]
}

/// What is left of what was said without these words, if they are there.
fn without(said: &str, words: &str) -> Option<String> {
    let (said, words) = (format!(" {said} "), format!(" {words} "));
    said.contains(&words).then(|| said.replacen(&words, " ", 1))
}

impl App {
    pub(super) fn listen_to_aloud(self: &Rc<Self>, news: UnboundedReceiver<News>) -> Result<(), Failure> {
        let step = |step: Step| self.then(move |app| app.aloud.step(step));
        let bar = &self.aloud.bar.window;
        bar.on_toggle(step(Step::Toggle));
        bar.on_back(step(Step::Back));
        bar.on_skip(step(Step::Skip));
        bar.on_slower(step(Step::Slower));
        bar.on_faster(step(Step::Faster));
        bar.on_stop(step(Step::Stop));
        bar.on_drag(self.then(|app| {
            app.aloud.moving.start(TimerMode::SingleShot, HELD, || {});
            app.aloud.bar.is_held();
            app.aloud.bar.window.window().with_winit_window(|window| window.drag_window());
        }));
        self.aloud.bar.on_moved(self.with(|app, to: [i32; 2]| app.bar_moved(to)));
        let place = self.then(|app| app.place_the_bar());
        bar.on_fit(move |_, _| place());
        self.aloud.marks.window.set_lines(ModelRc::from(self.aloud.lines.clone()));

        let window = &self.window;
        window.on_read_window(self.then(|app| app.read_window()));
        window.on_read_answer(self.with(|app, index: i32| app.read_answer(index)));
        window.on_hear_voice(self.then(|app| {
            let chosen = app.settings.borrow().access.voice.clone();
            let voices = app.aloud.voices.borrow();
            let language = voices.iter().find(|voice| voice.id == chosen).map(|voice| voice.language.as_str());
            let sample = SAMPLES.iter().find(|(of, _)| language.is_some_and(|language| language.starts_with(of)));
            app.read(What::Text(sample.unwrap_or(&SAMPLES[0]).1.to_owned()));
        }));
        window.on_pick_reading_voice(self.with(|app, index: i32| {
            // The first is none in particular.
            let at = usize::try_from(index).ok().and_then(|index| index.checked_sub(1));
            let id = at.and_then(|at| app.aloud.voices.borrow().get(at).map(|voice| voice.id.clone()));
            app.change_access(|access| access.voice = id.unwrap_or_default());
            // It may have been that there was no voice.
            app.window.set_notice(SharedString::new());
        }));
        window.on_change_reading_speed(self.with(|app, faster: bool| {
            let speed = navi_computer::reading::next_speed(app.settings.borrow().access.speed as f32 / 100.0, faster);
            app.change_access(|access| access.speed = (speed * 100.0).round() as u32);
        }));
        window.on_pick_tone(self.with(|app, index: i32| {
            let tone = usize::try_from(index).ok().and_then(|index| Access::TONES.get(index)).copied();
            app.change_access(|access| access.tone = tone.unwrap_or(Access::TONES[0]).to_owned());
        }));
        window.on_set_captions(self.with(|app, on: bool| app.change_access(|access| access.captions = on)));
        window.on_pick_own_size(self.with(|app, index: i32| {
            let size = usize::try_from(index).ok().and_then(|index| Access::SIZES.get(index)).copied();
            app.change_access(|access| access.size = size.unwrap_or_default());
        }));
        window.on_set_contrast(self.with(|app, on: bool| {
            app.change_access(|access| access.contrast = on);
            app.wear();
        }));
        window.on_set_shows(self.with(|app, on: bool| {
            app.brake(on);
            app.change_access(|access| access.shows = on);
            app.tell_again();
        }));
        window.on_save_reading_hotkey(self.with(|app, keys: SharedString| app.save_reading_hotkey(&keys)));
        window.on_zoom_window(self.with(|app, step: i32| {
            app.zoom(match step {
                1.. => Size::Larger,
                0 => Size::Normal,
                _ => Size::Smaller,
            });
        }));
        window.on_add_voices(self.then(|app| {
            if let Err(error) = open::that_detached("ms-settings:speech") {
                app.window.set_notice(format!("Não consegui abrir as configurações do Windows: {error}").into());
            }
        }));

        let app = Rc::downgrade(self);
        let mut news = news;
        slint::spawn_local(async move {
            while let Some(news) = news.recv().await {
                let Some(app) = app.upgrade() else { return };
                app.reading_told(news);
            }
        })?;
        self.settle_manner();
        self.take_the_reading_hotkey();
        self.show_access();
        Ok(())
    }

    fn change_access(self: &Rc<Self>, change: impl FnOnce(&mut Access)) {
        change(&mut self.settings.borrow_mut().access);
        self.settings_changed();
        self.settle_manner();
        self.settle_size();
        self.show_access();
    }

    /// What is chosen, in what uses it.
    pub(super) fn settle_manner(&self) {
        let access = self.settings.borrow().access.clone();
        if let Some(computer) = &self.computer {
            computer.only_shows(access.shows);
        }
        if let Some(reader) = &self.aloud.reader {
            let speed = access.speed as f32 / 100.0;
            reader.set_manner(Manner { voice: access.voice.clone(), speed, glides: desktop::motion() });
        }
        let tone = match access.tone.as_str() {
            "green" => (0x3D, 0xDC, 0x84),
            "blue" => (0x3F, 0xA9, 0xFF),
            "pink" => (0xFF, 0x6F, 0xB5),
            _ => (0xFF, 0xD2, 0x1F),
        };
        self.aloud.marks.window.set_tone(slint::Color::from_rgb_u8(tone.0, tone.1, tone.2));
        let caption = self.caption(self.aloud.now.borrow().as_ref());
        self.aloud.bar.window.set_caption(caption);
    }

    fn save_reading_hotkey(self: &Rc<Self>, keys: &str) {
        let keys = keys.trim();
        let taken = if keys.is_empty() {
            self.hotkeys.borrow_mut().let_go(Which::Read);
            Ok(())
        } else {
            self.hotkeys.borrow_mut().take(Which::Read, keys)
        };
        self.aloud.problem.replace(taken.as_ref().err().cloned().unwrap_or_default());
        if taken.is_ok() {
            self.change_access(|access| access.hotkey = keys.to_owned());
        }
        self.show_access();
    }

    fn take_the_reading_hotkey(&self) {
        let keys = self.settings.borrow().access.hotkey.clone();
        if self.aloud.reader.is_some() && !keys.is_empty() {
            // Taken by another program, it is said where it is chosen: Navi is still called by its own.
            let taken = self.hotkeys.borrow_mut().take(Which::Read, &keys);
            self.aloud.problem.replace(taken.err().unwrap_or_default());
        }
    }

    /// A step larger or smaller, or as Windows is.
    pub(super) fn change_own_size(self: &Rc<Self>, to: Size) {
        self.change_access(|access| {
            let of_windows = (desktop::text_size() * 100.0).round() as u32;
            let now = if access.size == 0 { of_windows } else { access.size };
            let sizes = Access::SIZES[1..].iter().copied();
            access.size = match to {
                Size::Normal => 0,
                Size::Larger => sizes.clone().find(|size| *size > now).unwrap_or(access.size),
                Size::Smaller => sizes.rev().find(|size| *size < now).unwrap_or(access.size),
            };
        });
    }

    // ---- reading ----

    /// The hotkey: it begins, and then it pauses and goes on.
    pub(super) fn read_or_pause(self: &Rc<Self>) {
        if self.aloud.is_reading() {
            self.aloud.step(Step::Toggle);
        } else {
            self.read_window();
        }
    }

    pub(super) fn read_window(self: &Rc<Self>) {
        let Some(computer) = self.computer.clone() else { return };
        let context = async move { computer.context().await };
        self.later(context, |app, context| match context {
            Some(context) => app.read(What::Window { window: context.window.id, from: None }),
            None => app.tell_the_person("Não há uma janela aberta para eu ler."),
        });
    }

    fn read(self: &Rc<Self>, what: What) {
        let Some(reader) = &self.aloud.reader else { return };
        self.later(reader.read(what, None), |app, begun| {
            if let Err(why) = begun {
                app.tell_the_person(&view::sentence(&why));
            }
        });
    }

    /// One of the answers, as it would be said.
    fn read_answer(self: &Rc<Self>, index: i32) {
        let talk = self.talk();
        let text = usize::try_from(index)
            .ok()
            .and_then(|index| talk.conversation.borrow().exchanges().get(index).map(|exchange| exchange.text()));
        if let Some(text) = text {
            self.read(What::Text(view::read_aloud(&text)));
        }
    }

    /// Asked in a few words, by the voice or the keyboard. False if it was for an AI.
    pub(super) fn does_at_once(self: &Rc<Self>, asked: &str) -> bool {
        let Some(order) = order(asked, self.aloud.is_reading()).filter(|_| self.aloud.reader.is_some()) else {
            return false;
        };
        if self.talk().project.borrow().is_some() && is_of_the_project(order, asked) {
            return false;
        }
        let was_hushed = self.aloud.hushed.replace(false);
        match order {
            Order::Read => self.read_window(),
            Order::Step(step) => self.aloud.step(step),
            Order::Zoom(size) => {
                self.zoom(size);
                // To see what came of it.
                self.step_out_of_the_way();
            }
        }
        // It only waited to hear this.
        if was_hushed && !matches!(order, Order::Read | Order::Step(Step::Pause | Step::Stop)) {
            self.aloud.step(Step::GoOn);
        }
        true
    }

    /// The person speaks, or is about to: two voices at once are none.
    pub(super) fn hush_the_reading(&self) {
        let reads = self.aloud.now.borrow().as_ref().is_some_and(|now| !now.paused);
        if reads && !self.aloud.hushed.replace(true) {
            self.aloud.step(Step::Pause);
        }
    }

    /// What they said is for an AI: they go on listening when they want to.
    pub(super) fn stay_hushed(&self) {
        self.aloud.hushed.set(false);
    }

    /// What they said was not about the reading, nor for an AI: it goes on.
    pub(super) fn read_on(&self) {
        if self.aloud.hushed.replace(false) {
            self.aloud.step(Step::GoOn);
        }
    }

    /// Larger or smaller, in the window the person is in.
    fn zoom(self: &Rc<Self>, to: Size) {
        let Some(computer) = self.computer.clone() else { return };
        self.later(async move { computer.zoom(to, false, None).await }, |app, output| {
            if output.failed {
                app.tell_the_person("Não consegui mudar o tamanho aqui.");
            }
        });
    }

    // ---- what is seen of it ----

    pub(super) fn reading_told(self: &Rc<Self>, news: News) {
        match news {
            News::Began { on_screen } => {
                self.aloud.ending.stop();
                self.window.set_notice(SharedString::new());
                self.aloud.now.replace(Some(Now::default()));
                self.aloud.bar.window.set_look(self.window.get_look());
                self.hotkeys.borrow_mut().take_the_music_keys(true);
                // Its own window would be over what it reads.
                if on_screen {
                    self.step_out_of_the_way();
                }
            }
            News::At(now) => self.reading_is_at(now),
            News::Over { whole } => self.reading_ended(whole),
            News::Failed(why) => {
                self.reading_ended(false);
                self.tell_the_person(&view::sentence(&why));
            }
        }
    }

    fn reading_is_at(self: &Rc<Self>, now: Now) {
        // Whoever is by the computer now may not be who asked.
        if !now.paused && desktop::is_locked() {
            self.aloud.step(Step::Pause);
        }
        // While an AI works, Esc is the brake of it all, and one it presses itself has to get where it goes.
        self.hotkeys.borrow_mut().take_the_escape(!now.paused && !self.is_at_work());
        let bar = &self.aloud.bar.window;
        bar.set_paused(now.paused);
        bar.set_speed(view::speed(now.speed).into());
        bar.set_caption(self.caption(Some(&now)));
        // Chosen by the buttons, it is how it reads from now on.
        let hundredths = (now.speed * 100.0).round() as u32;
        if self.settings.borrow().access.speed != hundredths {
            self.settings.borrow_mut().access.speed = hundredths;
            self.settings_changed();
            self.show_access();
        }
        self.mark(&now);
        // Paused, they may be about to speak to it.
        if now.paused {
            self.come_out_again();
        } else {
            self.give_way_to(&now.lines);
        }
        self.aloud.now.replace(Some(now));
        self.place_the_bar();
        self.aloud.bar.show();
        bar.set_seen(true);
    }

    /// In large letters: when the person wants that, or when what is read is nowhere to be seen.
    fn caption(&self, now: Option<&Now>) -> SharedString {
        let Some(now) = now else { return SharedString::new() };
        let is_nowhere = now.view.is_none();
        if self.settings.borrow().access.captions || is_nowhere {
            now.sentence.as_str().into()
        } else {
            SharedString::new()
        }
    }

    fn mark(&self, now: &Now) {
        let marks = &self.aloud.marks;
        let Some(over) = now.view.filter(|_| !now.lines.is_empty()) else {
            return marks.hide();
        };
        marks.place([over.left, over.top], [over.width(), over.height()]);
        marks.show();
        let scale = self.screen_at(Some(middle_of(&over))).map_or(1.0, |screen| screen.scale);
        let mark = |area: &Area| MarkView {
            x: (area.left - over.left) as f32 / scale,
            y: (area.top - over.top) as f32 / scale,
            width: area.width() as f32 / scale,
            height: area.height() as f32 / scale,
        };
        let lines: Vec<MarkView> = now.lines.iter().map(mark).collect();
        // The same sentence, the same lines: only the word is drawn again.
        if self.aloud.lines.iter().ne(lines.iter().cloned()) {
            self.aloud.lines.set_vec(lines);
        }
        marks.window.set_has_word(now.word.is_some());
        if let Some(word) = &now.word {
            marks.window.set_word(mark(word));
        }
    }

    fn reading_ended(self: &Rc<Self>, whole: bool) {
        self.aloud.now.take();
        self.aloud.hushed.set(false);
        self.hotkeys.borrow_mut().take_the_music_keys(false);
        self.hotkeys.borrow_mut().take_the_escape(false);
        self.aloud.marks.hide();
        self.aloud.lines.set_vec(Vec::new());
        self.come_out_again();
        let goes = self.then(|app| {
            app.aloud.bar.window.set_seen(false);
            app.aloud.bar.hide();
        });
        if whole {
            self.aloud.bar.window.set_paused(true);
            self.aloud.bar.window.set_caption("Fim.".into());
            self.aloud.ending.start(TimerMode::SingleShot, THE_END, goes);
        } else {
            goes();
        }
    }

    /// While it is dragged, and only then, where it goes is where it stays.
    fn bar_moved(&self, [left, top]: [i32; 2]) {
        if self.aloud.moving.running() {
            let size = self.aloud.bar.window.window().size();
            let (right, bottom) = (left + size.width as i32, top + size.height as i32);
            self.aloud.dragged.set(Some(Area { left, top, right, bottom }));
            self.aloud.moving.start(TimerMode::SingleShot, STOPPED_MOVING, || {});
        }
    }

    /// At the foot of the screen where it reads, in the middle.
    fn place_the_bar(&self) {
        if self.aloud.moving.running() {
            return;
        }
        let bar = &self.aloud.bar;
        let reads_at = self.aloud.now.borrow().as_ref().and_then(|now| now.view);
        let dragged = self.aloud.dragged.get();
        let Some(screen) = self.screen_at(dragged.or(reads_at).as_ref().map(middle_of)) else { return };
        let (wide, high) = (bar.window.get_wanted_width(), bar.window.get_wanted_height());
        let [wide, high, foot] = [wide, high, FROM_THE_FOOT].map(|side| (side * screen.scale).round() as i32);
        let bottom = screen.top + screen.height;
        let corner = match dragged {
            // Where the person dragged it to, it stays, with its foot where it was, and whole on the screen.
            Some(Area { left, bottom: floor, .. }) => {
                [left.min(screen.right - wide).max(screen.left), (floor - high).min(bottom - high).max(screen.top)]
            }
            None => [i32::midpoint(screen.left, screen.right) - wide / 2, bottom - high - foot],
        };
        bar.place(corner, [wide, high]);
    }

    // ---- the page of the settings ----

    /// The voices are asked for when somebody is going to choose one.
    pub(super) fn load_reading_voices(self: &Rc<Self>) {
        let Some(reader) = &self.aloud.reader else { return };
        self.later(reader.voices(), |app, voices| {
            app.aloud.voices.replace(voices);
            app.show_access();
        });
    }

    pub(super) fn show_access(&self) {
        let settings = self.settings.borrow();
        let access = &settings.access;
        let voices = self.aloud.voices.borrow();
        let names = voices.iter().map(|voice| view::voice(&voice.name, &voice.language));
        let names = std::iter::once("Automática, pela língua do texto".to_owned()).chain(names);
        let index = |at: Option<usize>| at.unwrap_or(0) as i32;
        self.window.set_access(AccessView {
            reads: self.aloud.reader.is_some(),
            voices: ModelRc::new(VecModel::from_iter(names.map(SharedString::from))),
            voice: index(voices.iter().position(|voice| voice.id == access.voice).map(|at| at + 1)),
            no_voice: !voices.is_empty() && !voices.iter().any(|voice| voice.language.starts_with("pt")),
            speed: view::speed(access.speed as f32 / 100.0).into(),
            tone: index(Access::TONES.iter().position(|tone| *tone == access.tone)),
            captions: access.captions,
            hotkey: access.hotkey.as_str().into(),
            problem: self.aloud.problem.borrow().as_str().into(),
            size: index(Access::SIZES.iter().position(|size| *size == access.size)),
            contrast: access.contrast,
            shows: access.shows,
            uses_computer: settings.computer,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_words_are_enough_and_the_rest_is_for_an_ai() {
        for said in ["lê isso pra mim", "Lê para mim.", "leia esta página em voz alta", "Navi, pode ler a tela?", "lê"]
        {
            assert_eq!(order(said, false), Some(Order::Read), "{said}");
        }
        for said in [
            "lê o e-mail da Ana",
            "leia o terceiro parágrafo",
            "traduz e lê para mim",
            "o que está escrito aqui?",
            "aumenta o volume",
            "volta para a conversa",
            "mais rápido",
            "para",
            "",
            "abre a página da loja",
            "qual é o maior planeta?",
            "para de ler",
            "para a leitura",
            "diminui o texto",
            "maior",
            "menor",
            "aumenta o artigo",
            "escreve um texto maior sobre isso",
        ] {
            assert_eq!(order(said, false), None, "{said}");
        }
        for (said, size) in [
            ("aumenta isso", Size::Larger),
            ("aumenta a letra", Size::Larger),
            ("dá um zoom aqui", Size::Larger),
            ("aumenta mais um pouco", Size::Larger),
            ("diminui um pouco", Size::Smaller),
            ("volta ao tamanho normal", Size::Normal),
            ("volta ao normal", Size::Normal),
            ("tira o zoom", Size::Normal),
        ] {
            assert_eq!(order(said, false), Some(Order::Zoom(size)), "{said}");
        }
    }

    #[test]
    fn in_a_project_what_is_made_there_is_for_its_ai() {
        for said in ["leia o texto", "lê isso", "lê o documento", "aumenta a fonte", "diminui a letra"] {
            let order = order(said, false).expect("an order");
            assert!(is_of_the_project(order, said), "{said}");
        }
        for said in ["lê para mim", "lê o texto em voz alta", "Lê comigo.", "lê a tela"] {
            let order = order(said, false).expect("an order");
            assert!(!is_of_the_project(order, said), "{said}");
        }
        let slower = order("mais devagar", true).expect("an order");
        assert!(!is_of_the_project(slower, "mais devagar"), "it is about the voice that speaks now");
    }

    #[test]
    fn while_it_reads_it_is_told_how() {
        for (said, step) in [
            ("mais devagar", Step::Slower),
            ("lê mais rápido, por favor", Step::Faster),
            ("pausa", Step::Pause),
            ("continua", Step::GoOn),
            ("volta", Step::Back),
            ("repete isso", Step::Back),
            ("pula essa parte", Step::Skip),
            ("para de ler", Step::Stop),
            ("pode parar", Step::Stop),
        ] {
            assert_eq!(order(said, true), Some(Order::Step(step)), "{said}");
        }
        assert_eq!(order("o que é coreto?", true), None, "a question about it is for an AI");
        assert_eq!(order("volta ao normal", true), Some(Order::Zoom(Size::Normal)));
        assert_eq!(order("aumenta isso", true), Some(Order::Zoom(Size::Larger)));
    }
}
