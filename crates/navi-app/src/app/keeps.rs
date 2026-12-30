//! What stays from one conversation to the next: the memory, the conversations, the routines.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use navi_core::ai::conversation::{Conversation, ToolUse, UseState};
use navi_core::ai::prompt::{self, Told};
use navi_core::data::history;
use navi_core::data::routines::{Routine, Routines};
use navi_core::data::skills;
use navi_core::tools::ToolOutput;
use slint::{ModelRc, SharedString, VecModel};

use super::App;
use crate::ui::{Exchange, FactView, MemoryView, PastView, Phase, RoutineView, RoutinesView};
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
        window.on_set_history(self.with(|app, on: bool| {
            app.settings.borrow_mut().history = on;
            app.settings_changed();
            app.show_keeps();
        }));
        window.on_clear_history(self.then(|app| {
            let cleared = history::clear(&app.past_folder());
            app.conversation.borrow_mut().file_deleted();
            app.tell_kept(cleared.err());
        }));
        window.on_history_opened(self.then(|app| app.show_past("")));
        window.on_look_in_history(self.with(|app, words: SharedString| app.show_past(&words)));
        window.on_open_past(self.with(|app, id: SharedString| app.open_past(&id)));
        window.on_remove_past(self.with(|app, id: SharedString| {
            if let Err(error) = history::remove(&app.past_folder(), &id) {
                app.window.set_notice(format!("Não consegui apagar: {error}").into());
            }
            if app.conversation.borrow().id() == Some(id.as_str()) {
                app.conversation.borrow_mut().file_deleted();
            }
            app.show_past("");
        }));
        window.on_run_routine(self.with(|app, name: SharedString| {
            app.window.set_in_settings(false);
            app.ask(&name);
        }));
        window.on_remove_routine(self.with(|app, name: SharedString| {
            let removed = lock(&app.routines).remove(&name);
            app.show_routines(&removed.err().map(|error| error.to_string()).unwrap_or_default());
        }));
        let save = self.with(|app, (name, opens, asks): (SharedString, SharedString, SharedString)| {
            let open = Routines::split(&opens);
            let saved = lock(&app.routines).save(Routine { name: name.into(), open, ask: asks.into() });
            if saved.is_ok() {
                app.window.set_routine_name(SharedString::new());
                app.window.set_routine_opens(SharedString::new());
                app.window.set_routine_asks(SharedString::new());
            }
            app.show_routines(&saved.err().unwrap_or_default());
        });
        window.on_save_routine(move |name, opens, asks| save((name, opens, asks)));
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
    fn tell_again(&self) {
        self.conversation.borrow_mut().system = None;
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
        self.window.set_memory(MemoryView {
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
            .map(|routine| {
                let opens =
                    if routine.open.is_empty() { String::new() } else { format!("Abre {}. ", routine.open.join(", ")) };
                let asks =
                    if routine.ask.is_empty() { String::new() } else { format!("Pergunta “{}”.", routine.ask) };
                RoutineView { name: routine.name.as_str().into(), does: format!("{opens}{asks}").trim().into() }
            })
            .collect();
        self.window
            .set_routines(RoutinesView { routines: ModelRc::new(VecModel::from(routines)), problem: problem.into() });
    }

    // ---- what the model is told at the beginning ----

    pub(super) fn told(&self) -> String {
        let settings = self.settings.borrow();
        prompt::system(&Told {
            day: view::today(),
            facts: if settings.memory { lock(&self.memory).told() } else { String::new() },
            skills: skills::told(&skills::all(Some(&self.skills_folder()))),
            routines: lock(&self.routines).told(),
        })
    }

    // ---- the conversations ----

    /// After each answer.
    pub(super) fn keep_conversation(&self) {
        if !self.settings.borrow().history {
            return;
        }
        let saved = self.conversation.borrow_mut().saved();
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
        let Some(saved) = history::open(&self.past_folder(), id) else {
            self.window.set_notice("Não consegui abrir essa conversa.".into());
            return;
        };
        self.new_conversation();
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
        self.exchanges.set_vec(exchanges);
        self.conversation.replace(Conversation::from_saved(saved));
        self.window.set_in_history(false);
        self.window.invoke_follow();
        self.window.invoke_focus_question();
    }

    // ---- the routines ----

    /// Opens each thing, with no AI in it; and then asks, if there is something to ask.
    pub(super) fn run_routine(self: &Rc<Self>, said: &str, routine: Routine) {
        self.begin_exchange(said, Vec::new());
        let id = self.asked.get() + 1;
        self.asked.set(id);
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
        let opening = self.later(work, move |app, done| {
            if app.asked.get() != id {
                return;
            }
            app.running.take();
            let mut failures = Vec::new();
            {
                let mut conversation = app.conversation.borrow_mut();
                for (number, (what, output)) in done.into_iter().enumerate() {
                    let state = if output.failed { UseState::Failed } else { UseState::Done };
                    if output.failed {
                        failures.push(what.clone());
                    }
                    let title = format!("Abrir {what}");
                    conversation.tool_started(ToolUse { id: number as u64, title, server: "Rotina".into(), state });
                }
                if !failures.is_empty() {
                    let names = failures.join(", ");
                    conversation
                        .answer(&format!("Não consegui abrir: {names}. Confira o nome em Ajustes, na aba Rotinas."));
                }
            }
            app.show_answer();
            app.window.set_phase(Phase::Done);
            app.change_last(|exchange| exchange.waiting = false);
            app.keep_conversation();
            if !routine.ask.is_empty() {
                app.ask_with(&routine.ask, Vec::new());
            }
        });
        self.running.replace(Some(opening));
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
