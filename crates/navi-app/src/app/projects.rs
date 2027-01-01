//! Working in the person's projects: which is open, who does the work and who reads it, what changed and the
//! way back.

use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use navi_core::ai::chat::ChatError;
use navi_core::ai::conversation::Attachment;
use navi_core::ai::program::Program;
use navi_core::code::job::{self, Done, End, Order};
use navi_core::code::snapshot::Changes;
use navi_core::code::worker::Worker;
use navi_core::data::history;
use navi_core::data::settings::Code;
use navi_core::tools::{Permission, ToolInfo, ToolOutput, ToolSource, kits};
use serde_json::{Map, Value, json};
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tokio::sync::mpsc;

use super::keeps::lock;
use super::talk::Talk;
use super::{App, News};
use crate::ui::{Phase, ProjectView, ProjectsView, Remedy};
use crate::view;

/// A program that was just ended may still be writing its last file.
const LAST_WORDS: Duration = Duration::from_millis(400);
const CHOOSES: &str = "Automático";
const NOBODY: &str = "Ninguém";

/// What the one that answers may ask to be done in a project.
pub(super) struct Wanted {
    project: String,
    task: String,
}

/// The way from a conversation about anything to the work in a project: it goes on by itself, beside.
struct Workshop {
    names: Vec<String>,
    wanted: mpsc::UnboundedSender<Wanted>,
}

impl ToolSource for Workshop {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![ToolInfo {
            title: "Trabalhar num projeto".to_owned(),
            permission: Permission::Ask,
            kits: &[kits::PROJECTS],
            judged: true,
            ..ToolInfo::new(
                "Projetos",
                "work_on_project",
                "Has an AI that can work with files do something in one of the person's projects: change a site, fix a program, write in a folder. \
                 It begins at once and goes on by itself, beside this conversation: do not wait for it. The person sees the plan, what changes, and may undo it. \
                 Give it all it needs, in the person's words: it does not see this conversation.",
                json!({
                    "type": "object",
                    "properties": {
                        "project": {"type": "string", "enum": self.names},
                        "task": {"type": "string"},
                    },
                    "required": ["project", "task"],
                    "additionalProperties": false,
                }),
            )
        }]
    }

    fn label(&self, _name: &str, arguments: &Map<String, Value>) -> Option<String> {
        Some(format!("Trabalhar em {}", arguments.get("project")?.as_str()?))
    }

    fn call(&self, _name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let text = |name: &str| arguments.get(name).and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let wanted = Wanted { project: text("project"), task: text("task") };
        let known = self.names.contains(&wanted.project) && !wanted.task.is_empty();
        let begun = known && self.wanted.send(wanted).is_ok();
        Box::pin(async move {
            if begun {
                ToolOutput::text(
                    "It began, beside this conversation. Tell the person in one short line that they will be called when it needs them or ends.",
                )
            } else {
                ToolOutput::failure(format!("“project” is one of: {}", self.names.join(", ")))
            }
        })
    }
}

impl App {
    pub(super) fn listen_to_projects(self: &Rc<Self>) {
        let window = &self.window;
        window.on_projects_opened(self.then(|app| {
            app.look_at_plans(false);
            app.show_projects();
        }));
        window.on_add_project(self.then(App::choose_folder));
        window.on_open_project(self.with(|app, name: SharedString| {
            app.go_to_project(Some(name.into()));
            app.window.set_in_projects(false);
            app.window.invoke_focus_question();
        }));
        window.on_leave_project(self.then(App::leave_project));
        window.on_remove_project(self.with(|app, name: SharedString| {
            if app.talk().project.borrow().as_deref() == Some(name.as_str()) {
                app.leave_project();
                app.window.set_in_projects(true);
            }
            let removed = app.projects.borrow_mut().remove(&name);
            app.show_projects();
            app.tell_of_projects(removed.err());
        }));
        window.on_show_project_folder(self.with(|app, name: SharedString| {
            let folder = app.projects.borrow().named(&name).map(|project| project.folder.clone());
            if let Some(Err(error)) = folder.map(open::that_detached) {
                app.tell_of_projects(Some(format!("Não consegui abrir a pasta: {error}")));
            }
        }));
        let save = self.with(|app, (name, check): (SharedString, SharedString)| {
            let saved = app.projects.borrow_mut().change(&name, |project| check.trim().clone_into(&mut project.check));
            app.tell_of_projects(saved.err());
        });
        window.on_save_check(move |name, check| save((name, check)));
        window.on_pick_maker(self.with(|app, index: i32| {
            app.settings.borrow_mut().code.maker = app.nth_of_those_on(index - 1).unwrap_or_default();
            app.settings_changed();
            app.show_projects();
        }));
        window.on_pick_reviewer(self.with(|app, index: i32| {
            let reviewer = if index == 1 { Some(Code::NOBODY.to_owned()) } else { app.nth_of_those_on(index - 2) };
            app.settings.borrow_mut().code.reviewer = reviewer.unwrap_or_default();
            app.settings_changed();
            app.show_projects();
        }));
        window.on_set_plan_first(self.with(|app, on: bool| {
            app.settings.borrow_mut().code.plan_first = on;
            app.settings_changed();
            app.show_projects();
        }));
        window.on_open_work(self.with(|app, index: i32| app.open_work(index)));
        let put = self.with(|app, (at, back): ([i32; 3], bool)| app.put(at, back));
        let put = Rc::new(put);
        let again = put.clone();
        window.on_put_back(move |exchange, part, file| put(([exchange, part, file], true)));
        window.on_put_again(move |exchange, part, file| again(([exchange, part, file], false)));
        let app = Rc::downgrade(self);
        window.on_changed_lines(move |exchange, part, file| {
            let lines = app.upgrade().and_then(|app| {
                let [exchange, part, file] = [exchange, part, file].map(|at| usize::try_from(at).ok());
                let talk = app.talk();
                let mut conversation = talk.conversation.borrow_mut();
                Some(conversation.changes_at(exchange?, part?)?.lines(file?))
            });
            view::lines(&lines.unwrap_or_default())
        });
        self.keep_the_old_folder();
    }

    /// Listens to what the one that answers wants done in a project.
    pub(super) fn hear_what_is_wanted(self: &Rc<Self>, mut wanted: mpsc::UnboundedReceiver<Wanted>) {
        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            while let Some(Wanted { project, task }) = wanted.recv().await {
                let Some(app) = app.upgrade() else { return };
                let talk = Rc::new(Talk::default());
                talk.project.replace(Some(project));
                app.beside.borrow_mut().push(talk.clone());
                app.work_in_project(&talk, &task, Vec::new());
                app.show_works();
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    pub(super) fn projects_tool(&self) -> Option<Arc<dyn ToolSource>> {
        let names: Vec<String> = self.projects.borrow().list().iter().map(|project| project.name.clone()).collect();
        let can = !names.is_empty() && self.who_works().is_some();
        can.then(|| Arc::new(Workshop { names, wanted: self.wanted.clone() }) as Arc<dyn ToolSource>)
    }

    /// Before there were projects, there was one folder for all.
    fn keep_the_old_folder(&self) {
        let old = self.settings.borrow_mut().work_folder.take();
        if let Some(folder) = old {
            // If it is not there any more, there is nothing to keep.
            let _ = self.projects.borrow_mut().add(&folder, history::now());
        }
    }

    // ---- which one is open ----

    fn choose_folder(self: &Rc<Self>) {
        let dialog = rfd::AsyncFileDialog::new().set_title("Escolha a pasta do projeto");
        // In front of Navi's own window, which stays over the others.
        let dialog =
            self.window.window().with_winit_window(|window| dialog.clone().set_parent(window)).unwrap_or(dialog);
        let app = Rc::downgrade(self);
        let choosing = slint::spawn_local(async move {
            let chosen = dialog.pick_folder().await;
            if let (Some(app), Some(folder)) = (app.upgrade(), chosen) {
                app.add_project(folder.path());
            }
        });
        debug_assert!(choosing.is_ok(), "there is an event loop");
    }

    pub(super) fn add_project(self: &Rc<Self>, folder: &Path) {
        let added = self.projects.borrow_mut().add(folder, history::now());
        match added {
            Ok(project) => {
                self.go_to_project(Some(project.name));
                // It stays on the page: there is how it is checked, and who works in it.
                self.window.set_in_projects(true);
                self.show_projects();
            }
            Err(why) => self.tell_of_projects(Some(why)),
        }
    }

    /// The conversation is about this project from here on; one that had begun about something else is left
    /// for another.
    fn go_to_project(self: &Rc<Self>, name: Option<String>) {
        let talk = self.talk();
        if *talk.project.borrow() == name {
            return;
        }
        if let Some(name) = &name {
            let touched = self.projects.borrow_mut().change(name, |project| project.used = history::now());
            self.tell_of_projects(touched.err());
        }
        if talk.conversation.borrow().is_empty() && !talk.is_running() {
            talk.project.replace(name);
        } else {
            let new = Rc::new(Talk::default());
            new.project.replace(name);
            self.open_talk(&new);
        }
        self.show_project();
    }

    pub(super) fn leave_project(self: &Rc<Self>) {
        self.go_to_project(None);
    }

    // ---- who does it ----

    /// Those that are on, the ones made to work with files first.
    fn hands(&self) -> Vec<String> {
        let mut on: Vec<String> = self.on().into_iter().filter(|id| self.can_answer(id)).collect();
        on.sort_by_key(|id| !Program::ALL.iter().any(|program| program.id() == id));
        on
    }

    fn nth_of_those_on(&self, index: i32) -> Option<String> {
        usize::try_from(index).ok().and_then(|index| self.hands().get(index).cloned())
    }

    /// The one the person chose, or one that can.
    pub(super) fn who_works(&self) -> Option<String> {
        let chosen = self.settings.borrow().code.maker.clone();
        let hands = self.hands();
        let fresh = |id: &&String| !self.is_spent(id);
        let answers = self.answering();
        let is_program = Program::ALL.iter().any(|program| program.id() == answers);
        hands
            .iter()
            .find(|id| **id == chosen && fresh(id))
            .or_else(|| hands.iter().find(|id| is_program && *id == answers && fresh(id)))
            .or_else(|| hands.iter().find(fresh))
            .or(hands.first())
            .cloned()
    }

    /// Another pair of eyes: the one the person chose, or another that is on.
    fn who_reads(&self, maker: &str) -> Option<String> {
        let chosen = self.settings.borrow().code.reviewer.clone();
        if chosen == Code::NOBODY {
            return None;
        }
        let hands = self.hands();
        let fresh = |id: &&String| !self.is_spent(id);
        let chosen = hands.iter().find(|id| **id == chosen && fresh(id));
        chosen.or_else(|| hands.iter().find(|id| *id != maker && fresh(id))).cloned()
    }

    /// `kept`: the one of this conversation, which remembers it.
    fn worker(&self, id: &str, kept: Option<Worker>) -> Option<Worker> {
        if let Some(kept) = kept.filter(|kept| kept.id == id) {
            return Some(kept);
        }
        let mut member = self.member(id)?;
        let target = &mut member.target;
        let settings = self.settings.borrow();
        let picked = settings.models.get(&target.provider).is_some_and(|model| !model.is_empty());
        // The strong one works, and the light one goes on when it cannot.
        if target.plan.is_none()
            && !picked
            && let Some(pair) = settings.pair(target.provider, &[]).filter(|pair| pair.light != pair.strong)
        {
            target.model = pair.light;
            target.strong = Some(pair.strong);
        }
        Some(Worker::new(member))
    }

    // ---- the work ----

    pub(super) fn work_in_project(self: &Rc<Self>, talk: &Rc<Talk>, question: &str, attachments: Vec<Attachment>) {
        let name = talk.project.borrow().clone().unwrap_or_default();
        let project = self.projects.borrow().named(&name).cloned();
        let makes = self.who_works();
        let maker = makes.as_deref().and_then(|id| self.worker(id, talk.maker.take()));
        let until_now = talk.conversation.borrow().transcript();
        self.begin_exchange(talk, question, Vec::new());
        talk.at_work.replace(makes.clone().unwrap_or_default());
        let (Some(project), Some(maker)) = (project, maker) else {
            let why = "Nenhuma IA ligada pode trabalhar aqui. Ligue uma nos ajustes.";
            return self.is_answered(talk, why, Remedy::Settings, "");
        };
        if !project.folder.is_dir() {
            let why = format!("A pasta {} não está mais lá.", project.folder.display());
            return self.is_answered(talk, &why, Remedy::None, "");
        }
        let reviewer = self.who_reads(&maker.id).and_then(|id| self.worker(&id, talk.reviewer.take()));
        let mut task = question.to_owned();
        for attachment in attachments {
            if let Attachment::Text { title, text } = attachment {
                task = format!("<{title}>\n{text}\n</{title}>\n\n{task}");
            }
        }
        let meanwhile = talk.meanwhile.take();
        if !meanwhile.is_empty() {
            task = format!("(Since your last work: {meanwhile})\n\n{task}");
        }
        let store = job::new_store(&self.folder.join("trabalhos"));
        talk.store.replace(store.clone());
        // One that was stopped may still be seeing what it had changed.
        talk.before.take();
        // Two in the same folder would write over each other.
        let same = |other: &Rc<Talk>| other.is_running() && *other.project.borrow() == *talk.project.borrow();
        let here = self.talk();
        let busy = self.beside.borrow().iter().chain([&here]).any(|other| !Rc::ptr_eq(other, talk) && same(other));
        let own_name = project.folder.file_name().map(Path::new).unwrap_or(Path::new("projeto"));
        let id = store.file_name().unwrap_or_default();
        let copy = busy.then(|| self.folder.join("copias").join(id).join(own_name));
        let settings = self.settings.borrow();
        let order = Order {
            project,
            task,
            until_now,
            maker,
            reviewer,
            plan_first: settings.code.plan_first,
            trust: settings.trust,
            granted: settings.allowed.union(&talk.conversation.borrow().granted).cloned().collect(),
            lessons: if settings.memory { lock(&self.lessons).told_in(&name) } else { String::new() },
            searches: settings.internet,
            tools: if settings.internet { vec![self.internet.clone()] } else { Vec::new() },
            store,
            copy,
            before: talk.before.borrow().clone(),
        };
        drop(settings);
        self.go(talk, move |events| async move { News::Worked(Box::new(job::run(order, events).await)) });
        self.show_works();
    }

    pub(super) fn worked(self: &Rc<Self>, talk: &Rc<Talk>, ending: Result<Done, ChatError>) {
        talk.running.take();
        self.close_question(talk);
        self.touched();
        let (problem, remedy, note) = match ending {
            Ok(done) => {
                for (id, tokens) in done.tokens {
                    lock(&self.minds.usage).add(&id, tokens);
                }
                if let Some(over) = &done.over {
                    self.note_over(over);
                }
                talk.maker.replace(Some(done.maker));
                talk.reviewer.replace(done.reviewer);
                let note = if done.end == End::NotWanted { "Nada mudou. Diga o que quer diferente." } else { "" };
                (String::new(), Remedy::None, note)
            }
            Err(error) => {
                let who = talk.at_work.borrow().clone();
                let over = error.is_over();
                if over && self.is_over(talk, &who) {
                    return;
                }
                let other = over && !self.window.get_other().is_empty();
                (error.to_string(), if other { Remedy::Other } else { view::remedy(&error) }, "")
            }
        };
        self.is_answered(talk, &problem, remedy, note);
    }

    /// The work was stopped halfway: what it had changed is shown, and can be put back.
    pub(super) fn show_what_was_done(self: &Rc<Self>, talk: &Rc<Talk>) {
        if talk.project.borrow().is_none() {
            return;
        }
        let (before, store) = (talk.before.borrow().clone(), talk.store.borrow().clone());
        // By the time it is known, the person may have asked for something else.
        let Some(exchange) = talk.exchanges.row_count().checked_sub(1) else { return };
        let looking = async move {
            tokio::time::sleep(LAST_WORDS).await;
            tokio::task::spawn_blocking(move || job::finish(&before, &store)).await.ok()
        };
        let talk = talk.clone();
        self.later(looking, move |app, found| match found {
            // It may have been told just before it was stopped.
            Some(Ok(Some(changes))) if talk.conversation.borrow().stores().iter().all(|it| it != changes.store()) => {
                talk.conversation.borrow_mut().changed_in(exchange, changes);
                talk.draw(exchange);
                app.keep_conversation(&talk);
            }
            Some(Err(why)) => app.window.set_notice(why.into()),
            _ => {}
        });
    }

    /// Everything that goes on, here and beside, ends: Navi is closing.
    pub(super) fn stop_all(self: &Rc<Self>) {
        self.stop();
        for talk in self.beside.take().into_iter().chain([self.talk()]) {
            if talk.abandon() {
                talk.conversation.borrow_mut().stop();
                self.keep_conversation(&talk);
            }
            // There is no time to see what it had changed: that is for when Navi opens again.
            lock(&talk.before.borrow()).take();
        }
    }

    /// Navi was closed in the middle of some work, or the computer was: what that changed is here to be
    /// seen, and undone.
    pub(super) fn pick_up_works(self: &Rc<Self>) {
        let works = self.folder.join("trabalhos");
        let looking = async move { tokio::task::spawn_blocking(move || job::left_behind(&works)).await };
        self.later(looking, |app, left| {
            for changes in left.unwrap_or_default() {
                app.pick_up(changes);
            }
            app.tidy_works();
        });
    }

    fn pick_up(self: &Rc<Self>, changes: Changes) {
        let talk = Rc::new(Talk::default());
        let name = {
            let projects = self.projects.borrow();
            let mut all = projects.list().into_iter();
            all.find(|project| project.folder == changes.folder).map(|project| project.name.clone())
        };
        let place = name.clone().unwrap_or_else(|| changes.folder.display().to_string());
        talk.project.replace(name);
        let question = format!("O trabalho em {place} que parou no meio");
        {
            let mut conversation = talk.conversation.borrow_mut();
            conversation.ask(&question, Vec::new());
            conversation
                .answer("O Navi fechou antes do fim. Isto é o que está diferente desde que o trabalho começou:");
            conversation.changed(changes);
        }
        talk.show_question(&question);
        talk.change_last(|exchange| exchange.waiting = false);
        talk.phase.set(Phase::Done);
        self.show_answer(&talk);
        self.keep_conversation(&talk);
        self.beside.borrow_mut().push(talk);
        self.show_works();
        self.say(&format!("{question}: dá para ver e desfazer."), false);
    }

    /// What was kept of works that are in no conversation any more goes away.
    pub(super) fn tidy_works(self: &Rc<Self>) {
        let [works, copies] = ["trabalhos", "copias"].map(|name| self.folder.join(name));
        let past = self.past_folder();
        let mut known = BTreeSet::new();
        for talk in self.beside.borrow().iter().chain([&self.talk()]) {
            known.insert(talk.store.borrow().clone());
            known.extend(talk.conversation.borrow().stores());
        }
        self.runtime.spawn_blocking(move || {
            // With one that cannot be read, nobody knows what is still wanted: nothing goes.
            if let Some(stores) = history::stores(&past) {
                known.extend(stores);
                job::tidy(&works, &copies, &known);
            }
        });
    }

    pub(super) fn is_at_work(&self) -> bool {
        self.talk().is_running() || self.beside.borrow().iter().any(|talk| talk.is_running())
    }

    /// Puts a file as it was, or all of them; or what the work did, again.
    fn put(self: &Rc<Self>, [exchange, part, file]: [i32; 3], back: bool) {
        let talk = self.talk();
        // What is being changed now is not put back at the same time.
        let last = talk.exchanges.row_count() as i32 - 1;
        if talk.is_running() && exchange == last {
            return;
        }
        let (Ok(exchange), Ok(part)) = (usize::try_from(exchange), usize::try_from(part)) else { return };
        let which = usize::try_from(file).ok();
        let (left, names) = {
            let mut conversation = talk.conversation.borrow_mut();
            let Some(changes) = conversation.changes_at(exchange, part) else { return };
            let left = if back { changes.undo(which) } else { changes.redo(which) };
            let of = |at: usize| which.is_none_or(|which| which == at);
            let names: Vec<String> =
                changes.files.iter().enumerate().filter(|(at, _)| of(*at)).map(|(_, file)| file.path.clone()).collect();
            (left, names)
        };
        talk.draw(exchange);
        self.keep_conversation(&talk);
        let what = if back { "the person undid your change in" } else { "the person put back your change in" };
        talk.meanwhile.borrow_mut().push_str(&format!("{what} {}. ", names.join(", ")));
        self.window.set_notice(view::left(&left).into());
    }

    // ---- what is shown ----

    fn tell_of_projects(&self, problem: Option<String>) {
        if let Some(problem) = problem {
            let mut view = self.window.get_projects();
            view.problem = problem.into();
            self.window.set_projects(view);
        }
    }

    /// Of the one that is open, over the question.
    pub(super) fn show_project(&self) {
        let name = self.talk().project.borrow().clone().unwrap_or_default();
        self.window.set_project(name.into());
        self.show_projects();
    }

    pub(super) fn show_projects(&self) {
        let open = self.talk().project.borrow().clone();
        let projects: Vec<ProjectView> = self
            .projects
            .borrow()
            .list()
            .into_iter()
            .map(|project| ProjectView {
                name: project.name.as_str().into(),
                folder: project.folder.display().to_string().into(),
                check: project.check.as_str().into(),
                here: open.as_deref() == Some(project.name.as_str()),
            })
            .collect();
        let hands = self.hands();
        let name = |id: &str| self.called(id);
        let at = |id: &str, from: usize| hands.iter().position(|hand| hand == id).map_or(0, |at| at + from) as i32;
        let names = |first: &[&str]| {
            let all = first.iter().map(|text| (*text).into()).chain(hands.iter().map(|id| name(id).into()));
            ModelRc::new(VecModel::from_iter(all))
        };
        let who = match self.who_works() {
            None => "Nenhuma IA ligada pode trabalhar aqui".to_owned(),
            Some(maker) => match self.who_reads(&maker) {
                Some(reader) => format!("{} faz, {} revisa", name(&maker), name(&reader)),
                None => format!("{} faz", name(&maker)),
            },
        };
        let settings = self.settings.borrow();
        self.window.set_projects(ProjectsView {
            projects: ModelRc::new(VecModel::from(projects)),
            makers: names(&[CHOOSES]),
            maker: at(&settings.code.maker, 1),
            reviewers: names(&["Automático: outra IA, se houver", NOBODY]),
            reviewer: if settings.code.reviewer == Code::NOBODY { 1 } else { at(&settings.code.reviewer, 2) },
            plan_first: settings.code.plan_first,
            who: who.into(),
            problem: SharedString::new(),
        });
    }
}
