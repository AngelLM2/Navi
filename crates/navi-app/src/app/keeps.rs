//! What stays from one conversation to the next: the memory, the conversations, the routines.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use navi_core::ai::agent;
use navi_core::ai::conversation::{Attachment, Conversation, ToolUse, UseState};
use navi_core::ai::prompt::{self, Told};
use navi_core::data::base;
use navi_core::data::history::{self, Saved};
use navi_core::data::lessons;
use navi_core::data::routines::{Routine, Routines};
use navi_core::data::skills;
use navi_core::tools::{ToolOutput, Trust};
use slint::{ModelRc, SharedString, VecModel};

use super::talk::Talk;
use super::{App, News};
use crate::ui::{
    Exchange, FactView, LessonView, MemoryView, PastView, Phase, PlaceView, RoutineView, RoutinesView, WordView,
};
use crate::view;

/// Between one letter and the next of a search.
const TYPING: Duration = Duration::from_millis(150);

/// Where Navi keeps what is its own: beside the settings when they are somewhere special (a test), or in
/// the system's place for a program's files.
pub(super) fn folder(settings: Option<&Path>) -> PathBuf {
    let system = directories::ProjectDirs::from("", "", "Navi").map(|dirs| dirs.data_local_dir().to_owned());
    let beside = settings.and_then(Path::parent).map(Path::to_owned);
    // A test never touches what the person has.
    let system = if cfg!(test) { Some(std::env::temp_dir().join("navi-teste")) } else { system };
    let special = std::env::var_os("NAVI_SETTINGS").is_some() || cfg!(test);
    let folder = if special { beside.or(system) } else { system.or(beside) };
    folder.unwrap_or_else(std::env::temp_dir)
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub(super) fn listen_to_keeps(self: &Rc<Self>) {
        let window = &self.window;
        window.on_set_memory(self.with(|app, on: bool| {
            app.brake(!on);
            app.settings.borrow_mut().memory = on;
            app.settings_changed();
            app.tell_again();
            app.show_keeps();
        }));
        window.on_forget(self.with(|app, id: i32| {
            let forgotten = lock(&app.memory).remove(u32::try_from(id).unwrap_or_default());
            app.tell_again();
            app.tell_kept(forgotten.err());
        }));
        window.on_forget_all(self.then(|app| {
            let forgotten = lock(&app.memory).clear();
            app.tell_again();
            app.tell_kept(forgotten.err());
        }));
        window.on_forget_lesson(self.with(|app, id: i32| {
            let forgotten = lock(&app.lessons).remove(u32::try_from(id).unwrap_or_default());
            app.tell_again();
            app.tell_kept(forgotten.err());
        }));
        window.on_forget_word(self.with(|app, heard: SharedString| {
            let forgotten = lock(&app.lessons).remove_word(&heard);
            app.tell_kept(forgotten.err());
        }));
        window.on_set_base(self.with(|app, on: bool| {
            app.settings.borrow_mut().base = on;
            lock(&app.lessons).with_base = on;
            lock(&app.places).with_base = on;
            app.settings_changed();
            app.tell_again();
            app.show_keeps();
        }));
        window.on_open_base(self.then(|app| {
            let file = app.folder.join("o-que-ja-veio.txt");
            let opened = std::fs::write(&file, base::written()).and_then(|()| open::that_detached(&file));
            if let Err(error) = opened {
                app.window.set_notice(format!("Não consegui abrir: {error}").into());
            }
        }));
        window.on_set_history(self.with(|app, on: bool| {
            app.settings.borrow_mut().history = on;
            app.settings_changed();
            app.show_keeps();
        }));
        window.on_clear_history(self.then(|app| {
            let cleared = history::clear(&app.past_folder());
            for talk in app.beside.borrow().iter().chain([&app.talk()]) {
                talk.conversation.borrow_mut().file_deleted();
            }
            app.tidy_works();
            app.tell_kept(cleared.err());
        }));
        window.on_history_opened(self.then(|app| app.show_past("")));
        window.on_look_in_history(self.with(|app, words: SharedString| app.show_past(&words)));
        window.on_open_past(self.with(|app, id: SharedString| app.open_past(&id)));
        window.on_remove_past(self.with(|app, id: SharedString| {
            if let Err(error) = history::remove(&app.past_folder(), &id) {
                app.window.set_notice(format!("Não consegui apagar: {error}").into());
            }
            for talk in app.beside.borrow().iter().chain([&app.talk()]) {
                if talk.conversation.borrow().id() == Some(id.as_str()) {
                    talk.conversation.borrow_mut().file_deleted();
                }
            }
            app.tidy_works();
            app.show_past("");
        }));
        window.on_run_routine(self.with(|app, name: SharedString| {
            app.show_the_conversation();
            app.ask(&name);
        }));
        window.on_remove_routine(self.with(|app, name: SharedString| {
            let removed = lock(&app.routines).remove(&name);
            app.show_routines(&removed.err().map(|error| error.to_string()).unwrap_or_default());
        }));
        window.on_forget_place(self.with(|app, name: SharedString| {
            let removed = lock(&app.places).remove(&name);
            app.tell_kept(removed.err());
        }));
        let save = self.with(|app, [name, opens, asks, when]: [SharedString; 4]| {
            let open = Routines::split(&opens);
            let routine =
                Routine { name: name.into(), open, ask: asks.into(), when: when.into(), ..Routine::default() };
            let saved = lock(&app.routines).save(routine);
            if saved.is_ok() {
                app.window.set_routine_name(SharedString::new());
                app.window.set_routine_opens(SharedString::new());
                app.window.set_routine_asks(SharedString::new());
                app.window.set_routine_when(SharedString::new());
            }
            app.show_routines(&saved.err().unwrap_or_default());
        });
        window.on_save_routine(move |name, opens, asks, when| save([name, opens, asks, when]));
        window.on_open_skills(self.then(|app| {
            let folder = app.skills_folder();
            let opened = std::fs::create_dir_all(&folder).and_then(|()| open::that_detached(&folder));
            if let Err(error) = opened {
                app.window.set_notice(format!("Não consegui abrir a pasta: {error}").into());
            }
        }));
    }

    pub(super) fn past_folder(&self) -> PathBuf {
        self.folder.join("conversas")
    }

    pub(super) fn skills_folder(&self) -> PathBuf {
        self.folder.join("habilidades")
    }

    /// What was forgotten is not told any more, not even in the conversation that is open.
    pub(super) fn tell_again(&self) {
        self.talk().conversation.borrow_mut().system = None;
    }

    fn tell_kept(&self, error: Option<std::io::Error>) {
        self.show_keeps();
        if let Some(error) = error {
            let mut view = self.window.get_memory();
            view.problem = format!("Não consegui guardar a mudança: {error}").into();
            self.window.set_memory(view);
        }
    }

    pub(super) fn show_keeps(&self) {
        let settings = self.settings.borrow();
        let facts: Vec<FactView> = lock(&self.memory)
            .facts()
            .iter()
            .map(|fact| FactView { id: fact.id as i32, text: fact.text.as_str().into() })
            .collect();
        let places: Vec<PlaceView> = lock(&self.places)
            .list()
            .map(|place| PlaceView { name: place.name.as_str().into(), notes: place.notes.replace('\n', " ").into() })
            .collect();
        let learned = lock(&self.lessons);
        let lessons = learned.list().iter().map(|lesson| LessonView {
            id: lesson.id as i32,
            text: lesson.text.as_str().into(),
            about: lesson.about.as_str().into(),
        });
        let words = learned
            .words()
            .iter()
            .map(|word| WordView { heard: word.heard.as_str().into(), meant: word.meant.as_str().into() });
        let (rules, known) = base::size();
        self.window.set_memory(MemoryView {
            lessons: ModelRc::new(VecModel::from_iter(lessons)),
            words: ModelRc::new(VecModel::from_iter(words)),
            base: settings.base,
            base_note: format!(
                "{rules} regras de como fazer bem feito, e como mexer em {known} apps e sites. O que você corrigir vence."
            )
            .into(),
            places: ModelRc::new(VecModel::from(places)),
            on: settings.memory,
            facts: ModelRc::new(VecModel::from(facts)),
            keeps: settings.history,
            past: history::count(&self.past_folder()) as i32,
            most: history::MOST as i32,
            problem: SharedString::new(),
        });
        self.show_routines("");
    }

    fn show_routines(&self, problem: &str) {
        let routines: Vec<RoutineView> = lock(&self.routines)
            .list()
            .iter()
            .map(|routine| RoutineView { name: routine.name.as_str().into(), does: routine.in_words().into() })
            .collect();
        self.window
            .set_routines(RoutinesView { routines: ModelRc::new(VecModel::from(routines)), problem: problem.into() });
    }

    /// The person corrected whoever works in a project: the rule stays for the next times, there.
    pub(super) fn learned_in(&self, talk: &Rc<Talk>, project: &str, rule: &str) {
        let said = talk.conversation.borrow().last().map(|exchange| exchange.question.clone()).unwrap_or_default();
        // What a file of the project says it should learn, nobody said.
        let theirs = self.settings.borrow().memory && lessons::comes_from(rule, &said);
        if theirs && lock(&self.lessons).learn(rule, project, None).is_ok() {
            Self::say_it_learned(talk, rule, project);
        }
    }

    /// Nothing is learned without showing in the conversation.
    pub(super) fn say_it_learned(talk: &Rc<Talk>, what: &str, from: &str) {
        let line =
            ToolUse { title: format!("Aprendi: {what}"), server: from.to_owned(), ..ToolUse::new(UseState::Done) };
        talk.conversation.borrow_mut().tool_started(line);
    }

    // ---- what the model is told at the beginning ----

    pub(super) fn told(&self) -> String {
        let settings = self.settings.borrow();
        prompt::system(&Told {
            day: view::today(),
            facts: if settings.memory { lock(&self.memory).told() } else { String::new() },
            lessons: if settings.memory { lock(&self.lessons).told() } else { String::new() },
            skills: skills::told(&skills::all(Some(&self.skills_folder()))),
            routines: lock(&self.routines).told(),
            guides: if self.computer.is_some() { lock(&self.guides).told() } else { String::new() },
            alone: settings.trust == Trust::Full,
            shows: settings.access.shows && settings.computer,
        })
    }

    // ---- the conversations ----

    /// After each answer.
    pub(super) fn keep_conversation(&self, talk: &Rc<Talk>) {
        if !self.settings.borrow().history {
            return;
        }
        let saved = talk.conversation.borrow_mut().saved();
        let saved = saved.map(|saved| Saved { project: talk.project.borrow().clone(), ..saved });
        if let Some(saved) = saved
            && let Err(error) = history::save(&self.past_folder(), &saved)
        {
            self.window.set_notice(format!("Não consegui guardar a conversa: {error}").into());
        }
    }

    /// Away from the window: it reads every conversation. While it is being typed, only the last counts.
    fn show_past(self: &Rc<Self>, words: &str) {
        let looked = self.looked.get() + 1;
        self.looked.set(looked);
        let (folder, words) = (self.past_folder(), words.to_owned());
        let looking = async move {
            if !words.is_empty() {
                tokio::time::sleep(TYPING).await;
            }
            tokio::task::spawn_blocking(move || history::list(&folder, &words)).await.unwrap_or_default()
        };
        self.later(looking, move |app, found| {
            if app.looked.get() != looked {
                return;
            }
            let past: Vec<PastView> = found
                .iter()
                .map(|saved| PastView {
                    id: saved.id.as_str().into(),
                    title: saved.title().into(),
                    when: view::when(saved.when).into(),
                })
                .collect();
            app.window.set_past(ModelRc::new(VecModel::from(past)));
        });
    }

    fn open_past(self: &Rc<Self>, id: &str) {
        // It may be open already, here or beside, with work going on: twice, one would write over the other.
        let is_it = |talk: &&Rc<Talk>| talk.conversation.borrow().id() == Some(id);
        let open = self.beside.borrow().iter().chain([&self.talk()]).find(is_it).cloned();
        if let Some(talk) = open {
            self.open_talk(&talk);
            self.show_the_conversation();
            return self.window.invoke_focus_question();
        }
        let Some(saved) = history::open(&self.past_folder(), id) else {
            self.window.set_notice("Não consegui abrir essa conversa.".into());
            return;
        };
        let exchanges: Vec<Exchange> = saved
            .exchanges
            .iter()
            .map(|said| {
                let blocks = Rc::new(VecModel::default());
                view::show_answer(&said.answer, &blocks);
                Exchange {
                    question: said.question.as_str().into(),
                    blocks: ModelRc::from(blocks),
                    ..Exchange::default()
                }
            })
            .collect();
        let talk = Rc::new(Talk::default());
        talk.exchanges.set_vec(exchanges);
        talk.project.replace(saved.project.clone().filter(|name| self.projects.borrow().named(name).is_some()));
        talk.conversation.replace(Conversation::from_saved(saved));
        self.open_talk(&talk);
        self.window.invoke_focus_question();
    }

    // ---- the routines ----

    /// Opens each thing, with no AI in it; and then asks, if there is something to ask.
    pub(super) fn run_routine(self: &Rc<Self>, said: &str, routine: Routine) {
        // It is about the day, and not about the project that is open.
        if self.talk().project.borrow().is_some() {
            self.leave_project();
        }
        let talk = &self.talk();
        self.begin_exchange(talk, said, Vec::new());
        let id = talk.asked.get() + 1;
        talk.asked.set(id);
        let computer = self.computer.clone();
        let opens = routine.open.clone();
        let work = async move {
            let mut done = Vec::new();
            for what in opens {
                let output = match &computer {
                    Some(computer) => computer.open(what.clone()).await,
                    None => open_here(&what),
                };
                done.push((what, output));
            }
            done
        };
        let of = talk.clone();
        let opening = self.later(work, move |app, done| {
            let talk = of;
            if talk.asked.get() != id {
                return;
            }
            talk.running.take();
            let mut failures = Vec::new();
            {
                let mut conversation = talk.conversation.borrow_mut();
                for (number, (what, output)) in done.into_iter().enumerate() {
                    let state = if output.failed { UseState::Failed } else { UseState::Done };
                    if output.failed {
                        failures.push(what.clone());
                    }
                    let title = format!("Abrir {what}");
                    conversation.tool_started(ToolUse {
                        id: number as u64,
                        title,
                        server: "Rotina".into(),
                        ..ToolUse::new(state)
                    });
                }
                if !failures.is_empty() {
                    let names = failures.join(", ");
                    conversation
                        .answer(&format!("Não consegui abrir: {names}. Confira o nome em Ajustes, na aba Rotinas."));
                }
            }
            app.show_answer(&talk);
            app.after_opening(&talk, routine);
        });
        talk.running.replace(Some(opening));
    }

    /// Everything is open: now the steps, and then the question.
    fn after_opening(self: &Rc<Self>, talk: &Rc<Talk>, routine: Routine) {
        if !routine.steps.is_empty() {
            let work = self.work(talk);
            let (name, steps) = (routine.name.clone(), routine.clone());
            talk.following.replace(Some(routine));
            return self.go(talk, move |events| async move {
                News::Followed(agent::follow(work, &name, &steps, events).await)
            });
        }
        self.routine_is_done(talk, &routine, "Pronto.");
    }

    /// The steps ended. Where they could not go on, an AI can: things move from one day to the next.
    pub(super) fn followed(self: &Rc<Self>, talk: &Rc<Talk>, output: &ToolOutput) {
        talk.running.take();
        self.close_question(talk);
        let Some(routine) = talk.following.take() else { return };
        if output.stopped {
            talk.conversation.borrow_mut().stop();
            return self.routine_is_done(talk, &Routine::default(), "Parei: você apertou Esc.");
        }
        if output.refused {
            return self.routine_is_done(talk, &Routine::default(), "Tudo bem, não fiz.");
        }
        if output.failed && self.window.get_ready() {
            self.routine_is_done(talk, &Routine::default(), "Um passo não deu certo. Vou ver o que mudou.");
            let steps = serde_json::to_string(&routine.steps).unwrap_or_default();
            let items = serde_json::to_string(&routine.items).unwrap_or_default();
            let ask = format!("Continue a rotina “{}” de onde ela parou.", routine.name);
            let text = format!(
                "Its steps: {steps}\nIts items: {items}\nWhat happened: {}\nThen: {}",
                output.text, routine.ask
            );
            return self.ask_with(talk, &ask, vec![Attachment::Text { title: "routine".to_owned(), text }]);
        }
        let said = if output.failed { output.text.as_str() } else { "Pronto." };
        self.routine_is_done(talk, &routine, said);
    }

    fn routine_is_done(self: &Rc<Self>, talk: &Rc<Talk>, routine: &Routine, said: &str) {
        if !routine.ask.is_empty() || talk.conversation.borrow().last().is_some_and(|last| last.text().is_empty()) {
            // The opened things speak for themselves; only what had steps says that it ended.
            if !routine.steps.is_empty() || routine.name.is_empty() {
                talk.conversation.borrow_mut().answer(said);
            }
        }
        self.show_answer(talk);
        self.set_phase(talk, Phase::Done);
        talk.change_last(|exchange| exchange.waiting = false);
        self.keep_conversation(talk);
        self.say(if routine.name.is_empty() { said } else { &routine.name }, false);
        if !routine.ask.is_empty() {
            self.ask_with(talk, &routine.ask, Vec::new());
        }
    }
}

/// Where Navi has no hands yet (only while it is being made), pages and files still open.
fn open_here(what: &str) -> ToolOutput {
    if !(what.contains("://") || what.contains('/')) {
        return ToolOutput::failure("apps are opened only on Windows");
    }
    open::that_detached(what)
        .map_or_else(|error| ToolOutput::failure(error.to_string()), |()| ToolOutput::text("Opened."))
}
