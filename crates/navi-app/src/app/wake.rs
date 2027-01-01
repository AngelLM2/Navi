//! “Navi”, said aloud: calling it without the hands, only if the person turned that on. The microphone is open all
//! that time. What it hears is compared, on this computer, with how they say the name, and thrown away.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use navi_computer::reading::Step;
use navi_core::ai::agent::Decision;
use navi_core::data::store::{self, plain};
use navi_core::tools::Trust;
use slint::{ComponentHandle, SharedString, Timer, TimerMode};
use tokio::sync::mpsc;

use super::App;
use crate::desktop;
use crate::ear::{Call, Ear, Ears, Heard, Lesson, Said};
use crate::ui::{Speech, WakeView};

pub(super) struct Wake {
    file: PathBuf,
    call: RefCell<Call>,
    /// The microphone, while it is open for this.
    ears: RefCell<Option<Ears>>,
    lesson: RefCell<Option<Lesson>>,
    /// Which time of teaching it is: what comes late from another one does not count.
    taught: Cell<u64>,
    /// Somebody called, and is asking.
    taking: Cell<bool>,
    level: Timer,
    note: RefCell<String>,
}

impl Wake {
    pub(super) fn new(folder: &Path) -> Self {
        let file = folder.join("voz").join("chamado.json");
        let kept = store::open::<Call>(Some(file.clone()));
        Self {
            file,
            call: RefCell::new(kept.value),
            ears: RefCell::default(),
            lesson: RefCell::default(),
            taught: Cell::default(),
            taking: Cell::default(),
            level: Timer::default(),
            note: RefCell::default(),
        }
    }

    /// Before the program ends.
    pub(super) fn close(&self) {
        self.level.stop();
        self.ears.take();
    }

    fn tell(&self, what: impl FnOnce(&Ears)) {
        if let Some(ears) = self.ears.borrow().as_ref() {
            what(ears);
        }
    }

    pub(super) fn call(&self) -> Call {
        self.call.borrow().clone()
    }

    pub(super) fn is_taking(&self) -> bool {
        self.taking.get()
    }

    /// The person speaks by holding the key: that is not for these ears.
    pub(super) fn rest(&self, on: bool) {
        self.tell(|ears| ears.rest(on));
    }

    /// They finished asking, before the silence.
    pub(super) fn enough(&self) {
        self.tell(Ears::enough);
    }

    /// What is being said is not used.
    pub(super) fn never_mind(&self) {
        self.level.stop();
        if self.taking.replace(false) {
            self.tell(Ears::never_mind);
        }
    }
}

/// “Para”, and nothing more: “traduz para inglês” and “cancela a reunião” are things to do.
fn is_a_stop(said: &str) -> bool {
    const STOPS: [&str; 9] = ["para", "pare", "parar", "chega", "cancela", "cancele", "cancelar", "stop", "silencio"];
    const AROUND: [&str; 13] =
        ["pode", "tudo", "isso", "ai", "agora", "ja", "de", "por", "favor", "com", "navi", "espera", "ta"];
    let said = plain(said);
    let words: Vec<&str> = said.split(' ').collect();
    words.iter().any(|word| STOPS.contains(word))
        && words.iter().all(|word| STOPS.contains(word) || AROUND.contains(word))
}

impl App {
    pub(super) fn listen_to_wake(self: &Rc<Self>) {
        let window = &self.window;
        window.on_set_wake(self.with(|app, on: bool| {
            app.wake.note.replace(String::new());
            if on && !app.wake.call.borrow().is_known() {
                return app.learn_the_name();
            }
            app.wake.lesson.take();
            app.settings.borrow_mut().voice.wake = on;
            app.settings_changed();
            app.settle_ears();
        }));
        window.on_learn_name(self.then(App::learn_the_name));
        window.on_name_it(self.with(|app, called: SharedString| {
            let called: String = called.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect();
            // What is not a word nobody can say.
            if plain(&called).is_empty() {
                return app.show_voice();
            }
            app.settings.borrow_mut().voice.called = called;
            app.settings_changed();
            app.learn_the_name();
        }));
        window.on_cancel_learning(self.then(App::give_up_learning));
    }

    pub(super) fn give_up_learning(self: &Rc<Self>) {
        if self.wake.lesson.take().is_some() {
            self.wake.note.replace(String::new());
            self.settle_ears();
        }
    }

    /// The microphone is open only while it has to be: the person wants it, and there is a model to tell
    /// what they say.
    pub(super) fn settle_ears(self: &Rc<Self>) {
        let teaching = self.wake.lesson.borrow().is_some();
        let waits = self.settings.borrow().voice.wake && self.wake.call.borrow().is_known();
        let wanted = (teaching || waits) && self.voice_file().is_some();
        if !wanted {
            self.wake.never_mind();
            // It may still be opening the microphone: the window does not wait for that.
            if let Some(ears) = self.wake.ears.take() {
                std::thread::spawn(move || {
                    let _closes_here = ears;
                });
            }
        } else if self.wake.ears.borrow().is_none() {
            self.open_ears();
        }
        self.wake.level.stop();
        self.wake.tell(|ears| ears.learn(teaching));
        if teaching && wanted {
            self.follow_the_level();
        }
        self.show_voice();
    }

    fn open_ears(self: &Rc<Self>) {
        let (tell, mut told) = mpsc::unbounded_channel();
        let name = self.wake.call.borrow().name.clone();
        // It fails only when Navi is closing.
        let ears = Ears::open(name, move |ear| drop(tell.send(ear)));
        self.wake.ears.replace(Some(ears));
        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            while let Some(ear) = told.recv().await {
                let Some(app) = app.upgrade() else { return };
                match ear {
                    Ear::Open => app.wake_note(""),
                    Ear::Deaf(why) => app.wake_note(&why.to_string()),
                    Ear::Heard(Heard::Take(take)) => app.took(take),
                    Ear::Heard(Heard::Called(said)) => app.was_called(said),
                    Ear::Heard(Heard::Said(said)) => app.asked_in_a_call(said),
                }
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    fn wake_note(&self, note: &str) {
        self.wake.note.replace(note.to_owned());
        self.show_voice();
    }

    fn follow_the_level(self: &Rc<Self>) {
        let follow = self.then(|app| {
            app.wake.tell(|ears| {
                app.window.set_level(ears.level());
                app.corner.window.set_level(ears.level());
            });
        });
        self.wake.level.start(TimerMode::Repeated, Duration::from_millis(60), follow);
    }

    // ---- teaching it ----

    fn learn_the_name(self: &Rc<Self>) {
        self.wake.note.replace(String::new());
        self.wake.taught.set(self.wake.taught.get() + 1);
        self.wake.lesson.replace(Some(Lesson::of(&self.settings.borrow().voice.called)));
        self.prepare_the_voice();
        self.settle_ears();
    }

    /// A line was said: the voice model says whether it was that one.
    fn took(self: &Rc<Self>, take: Vec<f32>) {
        let Some(writing) = self.write_down(take.clone()).filter(|_| self.wake.lesson.borrow().is_some()) else {
            return;
        };
        self.wake.rest(true);
        let which = self.wake.taught.get();
        self.later(writing, move |app, said| {
            app.wake.rest(false);
            if app.wake.taught.get() == which {
                app.weigh(&take, said);
            }
        });
    }

    fn weigh(self: &Rc<Self>, take: &[f32], said: Result<String, String>) {
        let (heard, learned) = {
            let mut lesson = self.wake.lesson.borrow_mut();
            let Some(lesson) = lesson.as_mut() else { return };
            (said.and_then(|said| lesson.take(take, &said)), lesson.learned().cloned())
        };
        let Some(call) = learned else {
            return self.wake_note(heard.err().as_deref().unwrap_or_default());
        };
        self.wake.lesson.take();
        self.wake.tell(|ears| ears.know(call.name.clone()));
        self.wake.call.replace(call);
        self.settings.borrow_mut().voice.wake = true;
        self.settings_changed();
        self.settle_ears();
        let kept = self.keep_the_call();
        self.wake_note(&match kept {
            Ok(()) => format!("Pronto! Experimente agora: “{}, que horas são?”", self.wake.call.borrow().called()),
            Err(error) => format!("Aprendi, mas só até você fechar o Navi. Não consegui guardar: {error}"),
        });
    }

    fn keep_the_call(&self) -> std::io::Result<()> {
        store::save(&self.wake.file, &*self.wake.call.borrow())
    }

    // ---- being called ----

    /// It sounded like a call. What is just like it shows at once; what is not waits for the voice model.
    fn was_called(self: &Rc<Self>, said: Said) {
        // Someone may be speaking to it already; and with the computer locked, it may be anybody.
        if self.window.get_speech() != Speech::None || desktop::is_locked() {
            return self.wake.tell(Ears::never_mind);
        }
        let Some(asked) = self.read_a_call(said.clone()) else { return self.wake.tell(Ears::never_mind) };
        let turn = self.next_turn();
        self.wake.taking.set(true);
        if said.surely {
            self.show_it_listens();
        }
        self.later(asked, move |app, asked| {
            if !app.wake.is_taking() || !app.is_turn(turn) {
                return;
            }
            if let Ok(Some(_)) = asked {
                app.show_it_listens();
                // Said a little different this time: next time it is known.
                if !said.surely && app.wake.call.borrow_mut().grow(&said.samples).is_ok() {
                    app.wake.tell(|ears| ears.know(app.wake.call.borrow().name.clone()));
                    // Without the file, it is known until Navi closes.
                    let _ = app.keep_the_call();
                }
            } else {
                app.forget_speech();
                app.wake.never_mind();
            }
        });
    }

    /// As when the key is held, and nobody holds it.
    fn show_it_listens(self: &Rc<Self>) {
        if self.window.get_speech() == Speech::Listening {
            return;
        }
        self.touched();
        self.hush_the_reading();
        if !self.is_a_pet_now() && !self.is_in_front() {
            self.show();
        }
        self.window.set_notice(SharedString::new());
        self.corner.window.set_listening(true);
        self.window.set_speech(Speech::Listening);
        self.follow_the_level();
    }

    /// They are quiet: this is all they said.
    fn asked_in_a_call(self: &Rc<Self>, said: Said) {
        if !self.wake.is_taking() {
            return;
        }
        self.wake.taking.set(false);
        self.wake.level.stop();
        self.corner.window.set_listening(false);
        let Some(asked) = self.read_a_call(said) else { return self.forget_speech() };
        if self.window.get_speech() == Speech::Listening {
            self.window.set_speech(Speech::Writing);
        }
        let turn = self.next_turn();
        self.later(asked, move |app, asked| {
            if !app.is_turn(turn) {
                return;
            }
            app.window.set_speech(Speech::None);
            match asked {
                Ok(Some(asked)) if !plain(&asked).is_empty() => app.heard_in_a_call(&asked),
                // Nobody was calling, or they changed their mind.
                Ok(_) => {}
                Err(why) => app.tell_the_person(&why),
            }
            app.read_on();
        });
    }

    /// What was asked with nobody at the keyboard.
    pub(super) fn heard_in_a_call(self: &Rc<Self>, said: &str) {
        let talk = self.talk();
        let asks = talk.question.borrow().is_some();
        // A video, or someone else in the room, could be who says yes. Anybody may say no.
        if asks && Decision::spoken(said).is_some_and(|decision| decision != Decision::No) {
            let keys = self.settings.borrow().hotkey.clone();
            self.tell_the_person(&format!("Para dizer sim, clique no botão, ou segure {keys} e fale."));
        } else if asks {
            self.take_down(said, true);
        } else if is_a_stop(said) {
            self.stop_where(|_| true);
            self.aloud.step(Step::Stop);
        } else if self.does_at_once(said) {
            // It needs no AI, not even one that is free.
        } else if talk.is_running() {
            let called = self.wake.call.borrow().called().to_owned();
            self.tell_the_person(&format!("Ainda estou no outro pedido. Para eu parar, diga “{called}, para”."));
        } else {
            self.take_down(said, true);
        }
    }

    /// Whatever Navi is when nobody uses it, and even if it does not talk: this they asked for.
    pub(super) fn tell_the_person(self: &Rc<Self>, what: &str) {
        self.window.set_notice(what.into());
        let window = self.window.window();
        let is_seen = self.is_in_sight() && !window.is_minimized() && (self.window.get_on_top() || self.is_in_front());
        if self.is_a_pet_now() {
            self.balloon(what, false);
        } else if !is_seen {
            self.come_to_front();
        }
    }

    // ---- how it shows ----

    pub(super) fn wake_view(&self) -> WakeView {
        let settings = self.settings.borrow();
        let can = self.voice_file().is_some();
        let on = settings.voice.wake && self.wake.call.borrow().is_known() && can;
        let line = self.wake.lesson.borrow().as_ref().and_then(Lesson::line);
        let told = self.wake.note.borrow().clone();
        let mut note = match () {
            () if !can => "Primeiro, baixe um modelo de voz aqui em cima.".to_owned(),
            () if !told.is_empty() => told,
            () if line.is_some() => "Fale do seu jeito, como quem chama alguém.".to_owned(),
            () if on => "O microfone está aberto. O Navi só compara o som com a sua gravação, aqui no computador, e \
                         joga fora. Com fone Bluetooth, a música pode perder qualidade."
                .to_owned(),
            () => {
                "Para chamar sem usar as mãos. O microfone fica aberto enquanto isto estiver ligado; nada do que ele \
                   ouve é guardado nem sai do computador."
                    .to_owned()
            }
        };
        if on && line.is_none() && settings.trust == Trust::Full {
            note.push_str(" Como ele não pergunta nada antes de fazer, quem estiver por perto também pode mandar.");
        }
        let (line, at, of) = line.unwrap_or_default();
        WakeView {
            on,
            can,
            known: self.wake.call.borrow().is_known(),
            called: if settings.voice.called.is_empty() {
                "Navi".into()
            } else {
                settings.voice.called.as_str().into()
            },
            line: line.into(),
            step: if of > 0 { format!("{at} de {of}").into() } else { SharedString::new() },
            note: note.into(),
        }
    }

    /// The microphone is open now, and that is never out of sight.
    pub(super) fn ears_are_open(&self) -> bool {
        self.wake.ears.borrow().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_stop_stops() {
        for said in ["para", "Para!", "Pode parar.", "para tudo", "Chega", "cancela isso", "para, por favor"] {
            assert!(is_a_stop(said), "{said}");
        }
        for said in [
            "para amanhã me lembra de pagar",
            "traduz para inglês",
            "liga para Ana",
            "cancela a reunião",
            "abre o Spotify",
            "compara os dois",
            "",
        ] {
            assert!(!is_a_stop(said), "{said}");
        }
    }
}
