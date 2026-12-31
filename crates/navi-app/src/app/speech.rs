//! Speaking to Navi: only while the key is held, or between two clicks on the microphone.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use navi_core::ai::agent::Decision;
use slint::{ModelRc, SharedString, Timer, TimerMode, VecModel};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use super::keeps::lock;
use super::{App, Transcriber};
use crate::ear::{MODELS, Microphone, Said, VoiceModel};
use crate::ui::{Speech, VoiceModelView, VoiceView};

/// As the settings keep them, and as the person reads them.
const LANGUAGES: [(&str, &str); 4] = [("pt", "Português"), ("en", "English"), ("es", "Español"), ("", "Automático")];

pub(super) struct Voice {
    folder: PathBuf,
    transcriber: Arc<Transcriber>,
    microphone: RefCell<Option<Microphone>>,
    /// Which time of speaking is the current one.
    turn: Cell<u64>,
    /// Runs while the hotkey is down and it is not yet known what for.
    pub hold: Timer,
    pub began_in_front: Cell<bool>,
    level: Timer,
    coming: RefCell<Option<(&'static str, AbortHandle)>>,
    progress: Cell<f32>,
    problem: RefCell<String>,
    /// What it wrote in the box and was not sent yet.
    wrote: RefCell<String>,
    /// What was learned from how the person put it right, to be said with the answer.
    pub learned: RefCell<Option<String>>,
}

impl Voice {
    pub(super) fn new(folder: &Path) -> Self {
        Self {
            folder: folder.join("voz"),
            transcriber: Arc::default(),
            microphone: RefCell::default(),
            turn: Cell::default(),
            hold: Timer::default(),
            began_in_front: Cell::default(),
            level: Timer::default(),
            coming: RefCell::default(),
            progress: Cell::default(),
            problem: RefCell::default(),
            wrote: RefCell::default(),
            learned: RefCell::default(),
        }
    }

    /// Before the program ends.
    pub(super) fn close(&self) {
        self.microphone.take();
        self.transcriber.close();
    }
}

impl App {
    pub(super) fn listen_to_speech(self: &Rc<Self>) {
        let window = &self.window;
        window.on_speak(self.then(|app| match app.window.get_speech() {
            Speech::None => app.listen(),
            Speech::Listening => app.stop_listening(),
            Speech::Writing => {}
        }));
        window.on_forget_speech(self.then(|app| app.forget_speech()));
        window.on_download_voice(self.with(|app, id: SharedString| app.download_voice(&id)));
        window.on_cancel_download(self.then(|app| {
            if let Some((_, task)) = app.voice.coming.take() {
                task.abort();
            }
            app.show_voice();
        }));
        window.on_choose_voice(self.with(|app, id: SharedString| app.choose_voice(&id)));
        window.on_remove_voice(self.with(|app, id: SharedString| app.remove_voice(&id)));
        window.on_pick_language(self.with(|app, index: i32| {
            let language =
                usize::try_from(index).ok().and_then(|index| LANGUAGES.get(index)).map_or("", |(code, _)| code);
            app.settings.borrow_mut().voice.language = language.to_owned();
            app.settings_changed();
            app.show_voice();
        }));
        window.on_set_ask_at_once(self.with(|app, on: bool| {
            app.settings.borrow_mut().voice.ask_at_once = on;
            app.settings_changed();
            app.show_voice();
        }));
    }

    /// The chosen model, if it is on this computer.
    pub(super) fn voice_file(&self) -> Option<PathBuf> {
        let model = VoiceModel::find(&self.settings.borrow().voice.model)?;
        model.is_here(&self.voice.folder).then(|| model.path(&self.voice.folder))
    }

    fn language(&self) -> Option<String> {
        Some(self.settings.borrow().voice.language.clone()).filter(|code| !code.is_empty())
    }

    /// The model is loaded before it is needed.
    pub(super) fn prepare_the_voice(&self) {
        if let Some(model) = self.voice_file() {
            self.voice.transcriber.prepare(&model);
        }
    }

    /// The words in a sound; nothing without a model.
    pub(super) fn write_down(
        &self,
        samples: Vec<f32>,
    ) -> Option<impl Future<Output = Result<String, String>> + Send + use<>> {
        let (model, language) = (self.voice_file()?, self.language());
        let transcriber = self.voice.transcriber.clone();
        Some(async move { transcriber.transcribe(&model, samples, language.as_deref()).await })
    }

    /// What somebody asked after calling it by its name, if they did.
    pub(super) fn read_a_call(
        &self,
        said: Said,
    ) -> Option<impl Future<Output = Result<Option<String>, String>> + Send + use<>> {
        let (model, language) = (self.voice_file()?, self.language());
        let transcriber = self.voice.transcriber.clone();
        let call = self.wake.call();
        Some(async move { transcriber.asked(&model, &call, &said, language.as_deref()).await })
    }

    /// Another time of speaking begins: what comes late from the one before does not count.
    pub(super) fn next_turn(&self) -> u64 {
        let turn = self.voice.turn.get() + 1;
        self.voice.turn.set(turn);
        turn
    }

    pub(super) fn is_turn(&self, turn: u64) -> bool {
        self.voice.turn.get() == turn
    }

    pub(super) fn can_speak(&self) -> bool {
        self.window.get_can_speak()
    }

    pub(super) fn listen(self: &Rc<Self>) {
        let Some(model) = self.voice_file() else { return self.show_voice() };
        // While it waits for a yes or a no, that is what is listened to.
        let talk = self.talk();
        let busy = talk.is_running() && talk.question.borrow().is_none();
        if self.window.get_speech() != Speech::None || busy {
            return;
        }
        // A call that was being listened to, or looked into, gives way to the key.
        self.wake.never_mind();
        self.hush_the_reading();
        let turn = self.next_turn();
        self.wake.rest(true);
        self.window.set_level(0.0);
        self.corner.window.set_level(0.0);
        self.corner.window.set_listening(true);
        self.window.set_speech(Speech::Listening);
        // The model loads while the person speaks.
        self.voice.transcriber.prepare(&model);
        let opening = self.runtime.handle().clone();
        let opened = async move { opening.spawn_blocking(Microphone::open).await };
        self.later(opened, move |app, opened| {
            // Let go before it opened: it closes by itself.
            if app.voice.turn.get() != turn || app.window.get_speech() != Speech::Listening {
                return;
            }
            match opened {
                Ok(Ok(microphone)) => {
                    app.voice.microphone.replace(Some(microphone));
                    app.voice.level.start(
                        TimerMode::Repeated,
                        Duration::from_millis(60),
                        app.then(|app| {
                            if let Some(microphone) = app.voice.microphone.borrow().as_ref() {
                                app.window.set_level(microphone.level());
                                app.corner.window.set_level(microphone.level());
                            }
                        }),
                    );
                }
                Ok(Err(error)) => app.speech_failed(&error.to_string()),
                Err(_) => app.speech_failed("O microfone falhou."),
            }
        });
    }

    pub(super) fn stop_listening(self: &Rc<Self>) {
        if self.wake.is_taking() {
            return self.wake.enough();
        }
        self.voice.level.stop();
        self.wake.rest(false);
        self.corner.window.set_listening(false);
        let (Some(microphone), Some(model)) = (self.voice.microphone.take(), self.voice_file()) else {
            // It had not opened yet: nothing was heard.
            self.voice.turn.set(self.voice.turn.get() + 1);
            self.window.set_speech(Speech::None);
            return self.read_on();
        };
        self.window.set_speech(Speech::Writing);
        let turn = self.voice.turn.get();
        let (transcriber, language) = (self.voice.transcriber.clone(), self.language());
        let handle = self.runtime.handle().clone();
        let writing = async move {
            let heard = handle.spawn_blocking(move || microphone.finish()).await;
            match heard {
                Ok(Ok(Some(samples))) => transcriber.transcribe(&model, samples, language.as_deref()).await,
                Ok(Ok(None)) => Ok(String::new()),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("O microfone falhou.".to_owned()),
            }
        };
        self.later(writing, move |app, said| match said {
            _ if app.voice.turn.get() != turn => {}
            Ok(said) if said.is_empty() => app.speech_failed("Não ouvi nada."),
            Ok(said) => {
                app.heard(&said);
                app.read_on();
            }
            Err(why) => app.speech_failed(&why),
        });
    }

    /// The person put right what the voice had written, before sending it.
    pub(super) fn learn_from_the_voice(&self, sent: &str) {
        let wrote = self.voice.wrote.take();
        if wrote.is_empty() || !self.settings.borrow().memory {
            return;
        }
        let learned = lock(&self.lessons).compare(&wrote, sent);
        if !learned.is_empty() {
            let names = learned.iter().map(|word| format!("“{}” é “{}”", word.heard, word.meant));
            self.voice.learned.replace(Some(names.collect::<Vec<_>>().join(", ")));
        }
    }

    pub(super) fn heard(self: &Rc<Self>, said: &str) {
        let at_once = self.settings.borrow().voice.ask_at_once;
        self.take_down(said, at_once);
    }

    /// What was said is an answer to what Navi asked, or a question for it: asked `at_once`, or left to be
    /// read first.
    pub(super) fn take_down(self: &Rc<Self>, said: &str, at_once: bool) {
        let said = &lock(&self.lessons).put_right(said);
        self.window.set_speech(Speech::None);
        self.window.set_notice(SharedString::new());
        if self.talk().question.borrow().is_some() {
            return match Decision::spoken(said) {
                Some(decision) => self.decide(decision),
                None => self.window.set_notice(format!("Ouvi “{said}”. Diga sim ou não.").into()),
            };
        }
        // “Já fiz”, in the middle of a lesson, is not something to be read before it is sent.
        if self.does_at_once(said) || ((at_once || self.lesson.is_on()) && self.takes_as_a_lesson(said)) {
            return;
        }
        self.stay_hushed();
        let asks_now = at_once && self.window.get_ready();
        // To be read before it is sent, it has to be seen.
        if self.is_a_pet_now() && !asks_now {
            self.show();
        }
        // What was already typed stays before it.
        let typed = self.window.get_question();
        let whole = if typed.trim().is_empty() { said.to_owned() } else { format!("{} {said}", typed.trim_end()) };
        self.window.set_question(whole.as_str().into());
        self.window.invoke_focus_question();
        self.voice.wrote.replace(if asks_now { String::new() } else { whole.clone() });
        if asks_now {
            self.show_the_conversation();
            self.ask(&whole);
            self.say(&format!("“{said}”"), true);
        }
    }

    /// What is being said, or written down, is not used.
    pub(super) fn forget_speech(&self) {
        if self.window.get_speech() != Speech::None {
            self.voice.turn.set(self.voice.turn.get() + 1);
            self.close_microphone();
        }
    }

    fn close_microphone(&self) {
        self.voice.level.stop();
        self.wake.never_mind();
        self.wake.rest(false);
        self.corner.window.set_listening(false);
        self.voice.hold.stop();
        self.voice.microphone.take();
        self.window.set_speech(Speech::None);
        self.window.invoke_focus_question();
        self.read_on();
    }

    fn speech_failed(&self, why: &str) {
        self.close_microphone();
        self.window.set_notice(why.into());
        self.say(why, false);
    }

    // ---- the models ----

    fn download_voice(self: &Rc<Self>, id: &str) {
        let Some(model) = VoiceModel::find(id) else { return };
        if self.voice.coming.borrow().is_some() {
            return;
        }
        self.voice.problem.borrow_mut().clear();
        self.voice.progress.set(0.0);
        let folder = self.voice.folder.clone();
        let (tell, mut told) = watch::channel(0.0);
        let coming = async move {
            model
                .download(&folder, |part| {
                    tell.send_replace(part);
                })
                .await
        };
        let task = self.later(coming, move |app, came| {
            app.voice.coming.take();
            match came {
                Ok(()) => app.choose_voice(model.id),
                Err(error) => {
                    app.voice.problem.replace(error.to_string());
                    app.show_voice();
                }
            }
        });
        self.voice.coming.replace(Some((model.id, task)));
        self.show_voice();
        let app = Rc::downgrade(self);
        let watching = slint::spawn_local(async move {
            while told.changed().await.is_ok() {
                let part: f32 = *told.borrow_and_update();
                let Some(app) = app.upgrade() else { return };
                // A new view for each hundredth is plenty.
                if part - app.voice.progress.get() >= 0.01 {
                    app.voice.progress.set(part);
                    app.show_voice();
                }
            }
        });
        debug_assert!(watching.is_ok(), "there is an event loop");
    }

    fn choose_voice(self: &Rc<Self>, id: &str) {
        self.settings.borrow_mut().voice.model = id.to_owned();
        self.settings_changed();
        self.settle_ears();
    }

    fn remove_voice(self: &Rc<Self>, id: &str) {
        let Some(model) = VoiceModel::find(id) else { return };
        let removed = model.remove(&self.voice.folder);
        // Windows keeps a file that is in use.
        self.voice.problem.replace(match removed {
            Ok(()) => String::new(),
            Err(error) => format!("Não consegui apagar agora, tente daqui a alguns minutos: {error}"),
        });
        self.settle_ears();
    }

    pub(super) fn show_voice(&self) {
        self.window.set_can_speak(self.voice_file().is_some());
        self.corner.window.set_hears(self.ears_are_open());
        if let Some(tray) = self.tray.borrow().as_ref().and_then(slint::Weak::upgrade) {
            tray.set_hears(self.ears_are_open());
        }
        let settings = self.settings.borrow();
        let coming = self.voice.coming.borrow().as_ref().map(|(id, _)| *id);
        let models = MODELS.iter().map(|model| VoiceModelView {
            id: model.id.into(),
            name: model.name.into(),
            about: model.about.into(),
            here: model.is_here(&self.voice.folder),
            chosen: settings.voice.model == model.id,
            coming: coming == Some(model.id),
            progress: self.voice.progress.get(),
        });
        self.window.set_voice(VoiceView {
            models: ModelRc::new(VecModel::from_iter(models)),
            languages: ModelRc::new(VecModel::from_iter(LANGUAGES.iter().map(|(_, name)| SharedString::from(*name)))),
            language: LANGUAGES.iter().position(|(code, _)| *code == settings.voice.language).unwrap_or(0) as i32,
            ask_at_once: settings.voice.ask_at_once,
            problem: self.voice.problem.borrow().as_str().into(),
            wake: self.wake_view(),
        });
    }
}
