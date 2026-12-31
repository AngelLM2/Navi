//! The MCP servers, this computer, and what the person allows.

use std::rc::Rc;
use std::sync::Arc;

use navi_computer::Access;
use navi_core::ai::agent::{Decision, Question};
use navi_core::data::{secrets, skills};
use navi_core::tools::login;
use navi_core::tools::mcp::{self, ConnectError, Connected};
use navi_core::tools::own::{self, Own};
use navi_core::tools::{Permission, ToolSource, Toolbox, Trust};
use slint::{ModelRc, SharedString, VecModel};
use tokio::task::AbortHandle;

use super::App;
use super::talk::Talk;
use crate::ui::{PermissionView, ServerState, ServerView, Speech, ToolsView};
use crate::view;

pub(super) enum ServerStatus {
    Connecting(AbortHandle),
    On(Arc<Connected>),
    NeedsLogin,
    Failed(String),
}

impl App {
    pub(super) fn listen_to_tools(self: &Rc<Self>) {
        let window = &self.window;
        window.on_pick_trust(self.with(|app, index: i32| {
            let trust =
                usize::try_from(index).ok().and_then(|index| Trust::ALL.get(index)).copied().unwrap_or_default();
            // The answer being made goes on with what it had: with less, it stops.
            app.brake(trust != Trust::Full);
            app.settings.borrow_mut().trust = trust;
            app.settings_changed();
            app.tell_again();
            app.show_tools();
            app.show_pet_settings();
        }));
        window.on_set_computer(self.with(|app, on: bool| {
            app.brake(!on);
            app.settings.borrow_mut().computer = on;
            app.settings_changed();
            app.show_tools();
            app.show_access();
            app.tell_again();
        }));
        window.on_set_internet(self.with(|app, on: bool| {
            app.brake(!on);
            app.settings.borrow_mut().internet = on;
            app.settings_changed();
            app.show_tools();
        }));
        window.on_set_browser(self.with(|app, on: bool| {
            app.brake(!on);
            app.settings.borrow_mut().browser = on;
            app.settings_changed();
            app.show_tools();
        }));
        window.on_add_server(self.with(|app, text: SharedString| app.add_servers(&text)));
        let set = self.with(|app, (name, on): (SharedString, bool)| app.set_server(&name, on));
        window.on_set_server(move |name, on| set((name, on)));
        window.on_sign_in(self.with(|app, name: SharedString| app.sign_in(&name)));
        window.on_remove_server(self.with(|app, name: SharedString| app.remove_server(&name)));
        window.on_forget_allowed(self.then(|app| {
            app.brake(true);
            app.settings.borrow_mut().allowed.clear();
            app.settings_changed();
            app.show_tools();
        }));
    }

    /// Each answer being made has its own copy of what it may use: taking something away stops them all.
    pub(super) fn brake(self: &Rc<Self>, taken_away: bool) {
        if taken_away {
            self.stop_where(|_| true);
        }
    }

    // ---- the servers ----

    pub(super) fn connect_servers(self: &Rc<Self>) {
        let names: Vec<String> = self
            .settings
            .borrow()
            .servers
            .iter()
            .filter(|(_, server)| !server.off)
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            self.connect(&name);
        }
        self.show_tools();
    }

    fn connect(self: &Rc<Self>, name: &str) {
        self.disconnect(name);
        let Some(server) = self.settings.borrow().servers.get(name).cloned() else { return };
        let values = match secrets::server_values(name) {
            Ok(values) => values,
            Err(error) => {
                let failed = ServerStatus::Failed(format!("não consegui ler os segredos: {error}"));
                self.servers.borrow_mut().insert(name.to_owned(), failed);
                return self.show_tools();
            }
        };
        let to = name.to_owned();
        let connecting = async move { mcp::connect(&to, &server, values).await };
        let of = name.to_owned();
        let task = self.later(connecting, move |app, answer| {
            let status = match answer {
                Ok(connected) => ServerStatus::On(Arc::new(connected)),
                Err(ConnectError::NeedsLogin) => ServerStatus::NeedsLogin,
                Err(ConnectError::Failed(why)) => ServerStatus::Failed(why),
            };
            app.servers.borrow_mut().insert(of, status);
            app.show_tools();
        });
        self.servers.borrow_mut().insert(name.to_owned(), ServerStatus::Connecting(task));
        self.show_tools();
    }

    /// Its program ends when nobody holds it any more.
    fn disconnect(&self, name: &str) {
        if let Some(ServerStatus::Connecting(task)) = self.servers.borrow_mut().remove(name) {
            task.abort();
        }
    }

    fn add_servers(self: &Rc<Self>, text: &str) {
        let pasted = match mcp::read_pasted(text) {
            Ok(pasted) => pasted,
            Err(problem) => return self.tell_problem(problem),
        };
        for server in pasted {
            let name = mcp::free_name(&server.name, |name| self.settings.borrow().servers.contains_key(name));
            if let Err(error) = secrets::save_server_values(&name, &server.values) {
                return self.tell_problem(format!("Não consegui guardar os segredos de {name}: {error}"));
            }
            self.settings.borrow_mut().servers.insert(name.clone(), server.server);
            self.connect(&name);
        }
        self.window.set_pasted(SharedString::new());
        self.tools_problem.borrow_mut().clear();
        self.settings_changed();
        self.show_tools();
    }

    fn set_server(self: &Rc<Self>, name: &str, on: bool) {
        self.brake(!on);
        if let Some(server) = self.settings.borrow_mut().servers.get_mut(name) {
            server.off = !on;
        }
        self.settings_changed();
        if on {
            self.connect(name);
        } else {
            self.disconnect(name);
        }
        self.show_tools();
    }

    fn remove_server(self: &Rc<Self>, name: &str) {
        self.brake(true);
        self.disconnect(name);
        self.settings.borrow_mut().remove_server(name);
        self.settings_changed();
        match secrets::forget_server(name) {
            Ok(()) => self.show_tools(),
            Err(error) => self.tell_problem(format!("Removi {name}, mas os segredos dele ficaram: {error}")),
        }
    }

    fn sign_in(self: &Rc<Self>, name: &str) {
        let Some(url) = self.settings.borrow().servers.get(name).and_then(|server| server.url.clone()) else { return };
        let (to, of) = (name.to_owned(), name.to_owned());
        let task = self.later(async move { login::sign_in(&to, &url).await }, move |app, answer| match answer {
            Ok(()) => app.connect(&of),
            Err(why) => {
                app.servers.borrow_mut().insert(of, ServerStatus::NeedsLogin);
                app.tell_problem(why);
            }
        });
        self.servers.borrow_mut().insert(name.to_owned(), ServerStatus::Connecting(task));
        self.show_tools();
    }

    fn tell_problem(&self, problem: String) {
        self.tools_problem.replace(problem);
        self.show_tools();
    }

    pub(super) fn show_tools(&self) {
        let settings = self.settings.borrow();
        let statuses = self.servers.borrow();
        let servers = settings.servers.iter().map(|(name, server)| {
            let (state, note) = match statuses.get(name) {
                None => (ServerState::Off, String::new()),
                Some(ServerStatus::Connecting(_)) => (ServerState::Connecting, "conectando…".to_owned()),
                Some(ServerStatus::On(connected)) if connected.is_closed() => {
                    (ServerState::Failed, "o servidor fechou".to_owned())
                }
                Some(ServerStatus::On(connected)) => (
                    ServerState::On,
                    match connected.count() {
                        1 => "1 ferramenta".to_owned(),
                        count => format!("{count} ferramentas"),
                    },
                ),
                Some(ServerStatus::NeedsLogin) => (ServerState::NeedsLogin, "precisa da sua conta".to_owned()),
                Some(ServerStatus::Failed(why)) => (ServerState::Failed, why.clone()),
            };
            ServerView { name: name.into(), summary: server.summary().into(), state, note: note.into() }
        });
        self.window.set_tools(ToolsView {
            trust: Trust::ALL.iter().position(|trust| *trust == settings.trust).unwrap_or(0) as i32,
            can_use_computer: self.computer.is_some(),
            computer: settings.computer,
            internet: settings.internet,
            browser: settings.browser,
            browser_name: self.pages.browser().unwrap_or_default().into(),
            skills: skills::all(Some(&self.skills_folder()))
                .iter()
                .map(|skill| skill.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
                .into(),
            servers: ModelRc::new(VecModel::from_iter(servers)),
            allowed: settings.allowed.len() as i32,
            problem: self.tools_problem.borrow().as_str().into(),
        });
    }

    /// Every tool that is on now.
    pub(super) fn toolbox(&self, talk: &Rc<Talk>) -> Toolbox {
        let settings = self.settings.borrow();
        let abilities = self.abilities.get();
        if !abilities.tools {
            return Toolbox::default();
        }
        let mut own: Vec<Arc<dyn ToolSource>> = vec![Arc::new(Own {
            memory: self.memory.clone(),
            routines: self.routines.clone(),
            skills: skills::all(Some(&self.skills_folder())),
            remembers: settings.memory,
            lessons: self.lessons.clone(),
            places: self.places.clone(),
            tables: own::tables_folder(),
            guides: self.guides.clone(),
            teach: self.computer.is_some().then(|| self.teach.clone()),
        })];
        if settings.internet {
            own.push(self.internet.clone());
        }
        // Who wants to do things with their own hands does not want them done in a browser of Navi's.
        let shows = settings.access.shows && settings.computer;
        if settings.browser && self.pages.browser().is_some() && !shows {
            own.push(self.pages.clone());
        }
        if let Some(computer) = self.computer.as_ref().filter(|_| settings.computer) {
            own.push(computer.clone());
        }
        // These are there for everybody: they show the model nothing, and change nothing.
        if let (Some(computer), Some(reader)) = (&self.computer, &self.aloud.reader) {
            let (computer, reader) = (computer.clone(), reader.clone());
            own.push(Arc::new(Access { reader, computer, own_size: self.own_size.clone() }));
        }
        if let Some(projects) = self.projects_tool() {
            own.push(projects);
        }
        if let Some(team) = self.team(talk) {
            own.push(Arc::new(team));
        }
        let others: Vec<Arc<dyn ToolSource>> = self
            .servers
            .borrow()
            .values()
            .filter_map(|status| match status {
                ServerStatus::On(connected) if !connected.is_closed() => Some(connected.clone() as Arc<dyn ToolSource>),
                _ => None,
            })
            .collect();
        let toolbox = Toolbox::new(&own, &others, talk.conversation.borrow().found.clone());
        if abilities.pictures { toolbox } else { toolbox.blind() }
    }

    // ---- what the person allows ----

    pub(super) fn show_question(self: &Rc<Self>, talk: &Rc<Talk>, question: Question) {
        let title = question.title.clone();
        talk.question.replace(Some(question));
        if !self.is_here(talk) {
            // The person is in the middle of something else, or of a sentence: it calls, and waits.
            let before = self.talk();
            if before.is_running() || self.is_in_front() || self.window.get_speech() != Speech::None {
                self.show_works();
                let project = talk.project.borrow().clone().unwrap_or_default();
                return self.say(&format!("{project} espera por você: {title}"), false);
            }
            self.open_talk(talk);
            // Kept nowhere else, it would be lost by something the person did not do.
            if !self.settings.borrow().history && !before.conversation.borrow().is_empty() {
                self.beside.borrow_mut().push(before);
                self.show_works();
            }
        }
        self.show_permission();
        // Navi may be hidden, or behind the window it is using.
        if !self.is_in_front() {
            self.come_to_front();
        }
    }

    /// What the conversation in the window waits for, if it waits.
    pub(super) fn show_permission(&self) {
        let talk = self.talk();
        let question = talk.question.borrow();
        if let Some(question) = question.as_ref() {
            let more = (question.more > 0).then(|| format!("Permitir nas outras {}", question.more));
            let always = match question.permission {
                _ if more.is_some() => more.as_deref().unwrap_or_default(),
                // Allowed for good, it would still be asked about this: the button would promise what is not so.
                _ if question.danger.is_some() => "",
                Permission::Ask => "Sempre permitir",
                Permission::AskEachConversation => "Permitir nesta conversa",
                Permission::Free | Permission::EachTime => "",
            };
            self.window.set_permission(PermissionView {
                title: question.title.as_str().into(),
                server: question.server.as_str().into(),
                arguments: if question.yes.is_empty() {
                    question.arguments.as_str().into()
                } else {
                    view::spoken(&question.arguments).into()
                },
                prose: !question.yes.is_empty(),
                danger: question.danger.as_deref().unwrap_or_default().into(),
                always: always.into(),
                yes: if question.yes.is_empty() { "Permitir" } else { question.yes }.into(),
            });
        }
        self.window.set_asking_permission(question.is_some());
    }

    pub(super) fn decide(self: &Rc<Self>, decision: Decision) {
        let talk = self.talk();
        let Some(question) = talk.question.take() else { return };
        self.window.set_asking_permission(false);
        // A “sim” still being written down was for this one, not for the next.
        self.forget_speech();
        // In something that repeats, it was only for that.
        if decision == Decision::Always && question.more == 0 {
            match question.permission {
                Permission::Ask => {
                    self.settings.borrow_mut().allowed.insert(question.grant);
                    self.settings_changed();
                    self.show_tools();
                }
                Permission::AskEachConversation => {
                    talk.conversation.borrow_mut().granted.insert(question.grant);
                }
                Permission::Free | Permission::EachTime => {}
            }
        }
        // Nobody waits for it any more if it was stopped.
        let _ = question.answer.send(decision);
    }

    /// Without an answer, it is a no.
    pub(super) fn close_question(&self, talk: &Rc<Talk>) {
        let asked = talk.question.take().is_some();
        if self.is_here(talk) {
            if asked {
                self.forget_speech();
            }
            self.window.set_asking_permission(false);
        }
    }
}
