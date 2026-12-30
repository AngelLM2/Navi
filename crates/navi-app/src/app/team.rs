//! The person's AIs: the plans they have, the keys they gave, how much of each is used, and going on with
//! another when one is over.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use navi_core::ai::chat::Target;
use navi_core::ai::conversation::{Attachment, Part, UseState};
use navi_core::ai::limits::{self, Meter};
use navi_core::ai::program::{Plan, Program};
use navi_core::ai::provider::Provider;
use navi_core::ai::team::{Member, Talks, Team};
use navi_core::data::secrets;
use navi_core::data::usage::Usage;
use slint::{ModelRc, SharedString, VecModel};

use super::App;
use super::keeps::lock;
use crate::ui::{MemberState, MemberView, MeterView, PlanView, TeamView};
use crate::view;

/// How much is used is asked again after an answer, but not after each one.
const FRESH: Duration = Duration::from_secs(4 * 60);
/// From here on the person is told.
const ALMOST_OVER: f32 = 85.0;

#[derive(Debug, Clone, Default)]
struct Found {
    path: Option<PathBuf>,
    /// Nothing until the program says.
    signed_in: Option<bool>,
    meters: Vec<Meter>,
    asked: Option<Instant>,
}

pub(super) struct Teams {
    found: RefCell<BTreeMap<Program, Found>>,
    /// The keys of the ones in the team, once they were needed.
    keys: RefCell<BTreeMap<Provider, Option<String>>>,
    pub talks: Arc<Mutex<Talks>>,
    pub usage: Arc<Mutex<Usage>>,
    /// Those that said they were over: when, and how many times they had answered that day.
    over: RefCell<BTreeMap<String, (Instant, u64)>>,
    problem: RefCell<String>,
    looking: Cell<u32>,
}

impl Teams {
    pub fn new(folder: &std::path::Path) -> Self {
        Self {
            found: RefCell::default(),
            keys: RefCell::default(),
            talks: Arc::default(),
            usage: Arc::new(Mutex::new(Usage::open(Some(folder.join("uso.json"))))),
            over: RefCell::default(),
            problem: RefCell::default(),
            looking: Cell::default(),
        }
    }

    /// It is read again when it is needed.
    pub fn key_changed(&self, provider: Provider) {
        self.keys.borrow_mut().remove(&provider);
    }
}

fn provider_of(id: &str) -> Option<Provider> {
    Provider::ALL.into_iter().find(|provider| provider.id() == id)
}

fn program_of(id: &str) -> Option<Program> {
    Program::ALL.into_iter().find(|program| program.id() == id)
}

/// As people call it.
fn name_of(provider: Provider) -> &'static str {
    if provider == Provider::OpenAi { "GPT" } else { provider.name() }
}

fn meters(meters: &[Meter]) -> ModelRc<MeterView> {
    let views = meters.iter().map(|meter| {
        let back = meter.resets.map(|when| format!(", volta {}", view::until(when))).unwrap_or_default();
        MeterView {
            name: meter.name.as_str().into(),
            used: meter.used / 100.0,
            note: format!("{:.0}% usado{back}", meter.used).into(),
        }
    });
    ModelRc::new(VecModel::from_iter(views))
}

impl App {
    pub(super) fn listen_to_team(self: &Rc<Self>) {
        let window = &self.window;
        window.on_pick_way(self.with(|app, way: i32| {
            let provider = app.settings.borrow().provider;
            if way == 1 && Program::of(provider).is_some() {
                app.settings.borrow_mut().by_plan.insert(provider);
            } else {
                app.settings.borrow_mut().by_plan.remove(&provider);
            }
            app.answers_changed();
        }));
        window.on_look_again(self.then(|app| app.look_at_plans(true)));
        let set = self.with(|app, (id, on): (SharedString, bool)| {
            app.brake(!on);
            if on {
                app.settings.borrow_mut().team.insert(id.into());
            } else {
                app.settings.borrow_mut().team.remove(id.as_str());
            }
            app.settings_changed();
            app.show_team();
        });
        window.on_set_member(move |id, on| set((id, on)));
        let save = self.with(|app, (id, key): (SharedString, SharedString)| app.save_member_key(&id, &key));
        window.on_save_member_key(move |id, key| save((id, key)));
        window.on_open_member_page(self.with(|_, id: SharedString| {
            let page = provider_of(&id).and_then(Provider::key_page).or_else(|| program_of(&id).map(Program::page));
            if let Some(page) = page {
                super::open_link(page);
            }
        }));
        window.on_set_relay(self.with(|app, on: bool| {
            app.settings.borrow_mut().relay = on;
            app.settings_changed();
            app.show_team();
        }));
        window.on_save_folder(self.with(|app, folder: SharedString| app.save_folder(&folder)));
        window.on_go_on_with_other(self.then(|app| {
            if let Some(other) = app.other() {
                app.go_on_with(&other);
            }
        }));
    }

    fn save_member_key(self: &Rc<Self>, id: &str, key: &str) {
        let Some(provider) = provider_of(id).filter(|_| !key.trim().is_empty()) else { return };
        match secrets::save_key(provider, key) {
            Ok(()) => {
                self.teams.problem.borrow_mut().clear();
                self.teams.key_changed(provider);
                self.settings.borrow_mut().team.insert(id.to_owned());
                if self.settings.borrow().provider == provider {
                    self.load_key();
                }
                self.settings_changed();
            }
            Err(error) => {
                self.teams.problem.replace(format!("Não consegui guardar a chave: {error}"));
            }
        }
        self.show_team();
    }

    fn save_folder(self: &Rc<Self>, folder: &str) {
        let folder = folder.trim().trim_matches('"');
        let path = PathBuf::from(folder);
        if folder.is_empty() {
            self.settings.borrow_mut().work_folder = None;
        } else if path.is_absolute() && path.is_dir() {
            self.settings.borrow_mut().work_folder = Some(path);
        } else {
            self.teams.problem.replace(format!("Não achei a pasta “{folder}”. Cole o caminho inteiro dela."));
            return self.show_team();
        }
        self.teams.problem.borrow_mut().clear();
        self.settings_changed();
        self.show_team();
    }

    // ---- the plans ----

    /// The programs that matter now: the one that answers and those in the team.
    fn plans_in_use(&self) -> Vec<Program> {
        let settings = self.settings.borrow();
        let answers = Program::of(settings.provider).filter(|_| settings.uses_plan());
        Program::ALL
            .into_iter()
            .filter(|program| answers == Some(*program) || settings.team.contains(program.id()))
            .collect()
    }

    /// Is each program here, signed in, and how much of its plan is used? `all`: also the ones not in use,
    /// for the settings to show.
    pub(super) fn look_at_plans(self: &Rc<Self>, all: bool) {
        let programs = if all { Program::ALL.to_vec() } else { self.plans_in_use() };
        for program in programs {
            let path = program.find();
            let mut found = self.teams.found.borrow_mut();
            let found = found.entry(program).or_default();
            found.path.clone_from(&path);
            found.asked = Some(Instant::now());
            let Some(path) = path else {
                found.signed_in = None;
                found.meters.clear();
                continue;
            };
            let plan = Plan { program, path, folder: self.plans_folder() };
            let asking = async move {
                if program.is_signed_in(&plan.path).await {
                    (true, limits::of(&plan).await)
                } else {
                    (false, Vec::new())
                }
            };
            self.teams.looking.set(self.teams.looking.get() + 1);
            self.later(asking, move |app, (signed_in, meters)| {
                app.teams.looking.set(app.teams.looking.get() - 1);
                if let Some(found) = app.teams.found.borrow_mut().get_mut(&program) {
                    found.signed_in = Some(signed_in);
                    found.meters = meters;
                }
                app.show_settings();
                app.show_team();
                app.warn_of_limits(program);
            });
        }
        self.show_settings();
        self.show_team();
    }

    /// After an answer by a plan.
    pub(super) fn plan_was_used(self: &Rc<Self>) {
        let old = |program: &Program| {
            let found = self.teams.found.borrow();
            found.get(program).and_then(|found| found.asked).is_none_or(|asked| asked.elapsed() > FRESH)
        };
        if self.plans_in_use().iter().any(old) {
            self.look_at_plans(false);
        }
    }

    /// Under the last answer, when there is little left.
    fn warn_of_limits(&self, program: Program) {
        if self.answering() != program.id() || self.running.borrow().is_some() {
            return;
        }
        let worst = self.teams.found.borrow().get(&program).and_then(|found| {
            let most = found.meters.iter().max_by(|a, b| a.used.total_cmp(&b.used));
            most.filter(|meter| meter.used >= ALMOST_OVER).cloned()
        });
        if let Some(meter) = worst {
            let back = meter.resets.map(|when| format!(" Volta {}.", view::until(when))).unwrap_or_default();
            let what = meter.name.to_lowercase();
            let note = format!("Seu {} está em {:.0}% do limite ({what}).{back}", program.plan(), meter.used);
            self.change_last(|exchange| {
                if exchange.note.is_empty() && exchange.problem.is_empty() {
                    exchange.note = note.into();
                }
            });
        }
    }

    pub(super) fn plans_folder(&self) -> PathBuf {
        self.folder.join("equipe")
    }

    /// The program for this provider's plan. Where it is not found, whoever starts it says so.
    pub(super) fn plan_of(&self, provider: Provider) -> Option<Plan> {
        let program = Program::of(provider)?;
        let known = self.teams.found.borrow().get(&program).and_then(|found| found.path.clone());
        let path = known.or_else(|| program.find()).unwrap_or_else(|| PathBuf::from(program.id()));
        Some(Plan { program, path, folder: self.plans_folder() })
    }

    pub(super) fn plan_is_ready(&self, provider: Provider) -> bool {
        let found = self.teams.found.borrow();
        let found = Program::of(provider).and_then(|program| found.get(&program));
        found.is_some_and(|found| found.path.is_some() && found.signed_in != Some(false))
    }

    fn state_of(&self, program: Program) -> (MemberState, String) {
        let found = self.teams.found.borrow().get(&program).cloned().unwrap_or_default();
        let (name, plan) = (program.name(), program.plan());
        match (&found.path, found.signed_in) {
            (None, _) if found.asked.is_some() => {
                (MemberState::NeedsProgram, format!("Não achei o {name} aqui. Instale e entre na sua conta nele."))
            }
            (_, None) => (MemberState::Looking, format!("Procurando o {name}…")),
            (_, Some(false)) => (
                MemberState::NeedsLogin,
                format!("Falta entrar na sua conta: abra um terminal, rode “{}” e volte aqui.", program.sign_in()),
            ),
            (_, Some(true)) => (MemberState::Ready, format!("Pronto. Usa o seu {plan}.")),
        }
    }

    pub(super) fn plan_view(&self) -> PlanView {
        let settings = self.settings.borrow();
        let Some(program) = Program::of(settings.provider) else { return PlanView::default() };
        let (state, note) = self.state_of(program);
        PlanView {
            can: true,
            on: settings.uses_plan(),
            name: program.name().into(),
            what: program.plan().into(),
            note: note.into(),
            state,
            command: program.sign_in().into(),
            meters: self.teams.found.borrow().get(&program).map(|found| meters(&found.meters)).unwrap_or_default(),
        }
    }

    // ---- the team ----

    fn key_for(&self, provider: Provider) -> Option<String> {
        let mut keys = self.teams.keys.borrow_mut();
        keys.entry(provider).or_insert_with(|| secrets::key_of(provider).ok().flatten()).clone()
    }

    /// The id of who answers in the window.
    pub(super) fn answering(&self) -> &'static str {
        let settings = self.settings.borrow();
        match Program::of(settings.provider).filter(|_| settings.uses_plan()) {
            Some(program) => program.id(),
            None => settings.provider.id(),
        }
    }

    /// One of the person's AIs, if it can be used.
    fn member(&self, id: &str) -> Option<Member> {
        let settings = self.settings.borrow();
        if let Some(program) = program_of(id) {
            let provider = Provider::ALL.into_iter().find(|provider| Program::of(*provider) == Some(program))?;
            if !self.plan_is_ready(provider) {
                return None;
            }
            let model = settings.plan_models.get(&provider).cloned().unwrap_or_default();
            let target = Target { provider, model, plan: self.plan_of(provider), ..Target::default() };
            return Some(Member { id: id.to_owned(), name: program.name().to_owned(), target });
        }
        let provider = provider_of(id)?;
        let endpoint =
            settings.endpoints.get(&provider).map(|place| place.trim().to_owned()).filter(|it| !it.is_empty());
        let picked = settings.models.get(&provider).cloned().filter(|model| !model.is_empty());
        let model = picked.or_else(|| provider.pair(&[]).map(|pair| pair.strong))?;
        let key = if provider.needs_key() { self.key_for(provider) } else { None };
        if provider.needs_key() && key.is_none() && endpoint.is_none() {
            return None;
        }
        let target = Target { provider, model, key, endpoint, ..Target::default() };
        Some(Member { id: id.to_owned(), name: name_of(provider).to_owned(), target })
    }

    /// The others, and the one that answers, so that it can take part when they talk.
    pub(super) fn team(&self) -> Option<Team> {
        let (ids, work, trust, searches) = {
            let settings = self.settings.borrow();
            (settings.team.clone(), settings.work_folder.clone(), settings.trust, settings.internet)
        };
        let answers = self.answering();
        let mut members: Vec<Member> =
            ids.iter().filter(|id| *id != answers).filter_map(|id| self.member(id)).collect();
        if members.is_empty() {
            return None;
        }
        members.extend(self.member(answers));
        Some(Team { members, talks: self.teams.talks.clone(), usage: self.teams.usage.clone(), work, trust, searches })
    }

    /// Who could go on in the place of the one that answers.
    pub(super) fn other(&self) -> Option<Member> {
        let answers = self.answering();
        let ids = self.settings.borrow().team.clone();
        // One that has answered since then is back.
        let answered = |id: &String| lock(&self.teams.usage).today(id).asks;
        let over = |id: &String| {
            let over = self.teams.over.borrow().get(id).copied();
            over.is_some_and(|(when, asks)| when.elapsed() < Duration::from_secs(3600) && answered(id) <= asks)
        };
        ids.iter().filter(|id| *id != answers && !over(id)).find_map(|id| self.member(id))
    }

    /// The one that answers is over its limit. Says if another took its place already.
    pub(super) fn is_over(self: &Rc<Self>) -> bool {
        let answers = self.answering();
        let asks = lock(&self.teams.usage).today(answers).asks;
        self.teams.over.borrow_mut().insert(answers.to_owned(), (Instant::now(), asks));
        let other = self.other();
        self.window.set_other(other.as_ref().map(|other| other.name.as_str()).unwrap_or_default().into());
        if let Some(other) = other.filter(|_| self.settings.borrow().relay) {
            self.go_on_with(&other);
            return true;
        }
        false
    }

    /// From here on `other` answers, beginning with the last question.
    fn go_on_with(self: &Rc<Self>, other: &Member) {
        {
            let mut settings = self.settings.borrow_mut();
            settings.provider = other.target.provider;
            if other.target.plan.is_some() {
                settings.by_plan.insert(other.target.provider);
            } else {
                settings.by_plan.remove(&other.target.provider);
            }
        }
        self.answers_changed();
        self.retry_after(self.already_done());
        self.window.set_notice(format!("Agora quem responde é o {}.", other.name).into());
    }

    /// What the one before did, for the next to go on from there and not do it twice.
    fn already_done(&self) -> Option<Attachment> {
        let conversation = self.conversation.borrow();
        let mut lines = Vec::new();
        for part in &conversation.last()?.answer {
            match part {
                Part::Text(text) if !text.trim().is_empty() => lines.push(format!("It said: {}", text.trim())),
                Part::Tool(tool) if tool.id > 0 => {
                    let how = match tool.state {
                        UseState::Done => "done",
                        UseState::Refused => "the person did not allow it",
                        UseState::Running | UseState::Failed => "it did not end",
                    };
                    let far = if tool.doing.is_empty() { String::new() } else { format!(", at {}", tool.doing) };
                    lines.push(format!("- {} ({}): {how}{far}", tool.title, tool.server));
                }
                Part::Said { who, text } => lines.push(format!("{who} said: {text}")),
                _ => {}
            }
        }
        if lines.is_empty() {
            return None;
        }
        let text = format!(
            "Another AI began this answer and reached its limit. Do not do again what is done: see how things are now, and go on from there.\n{}",
            lines.join("\n")
        );
        Some(Attachment::Text { title: "already_done".to_owned(), text })
    }

    pub(super) fn show_team(&self) {
        let settings = self.settings.borrow().clone();
        let answers = self.answering();
        let mut members = Vec::new();
        for program in Program::ALL {
            let (state, note) = self.state_of(program);
            members.push(MemberView {
                id: program.id().into(),
                name: program.name().into(),
                how: program.plan().into(),
                note: note.into(),
                state,
                on: settings.team.contains(program.id()),
                answers: answers == program.id(),
                meters: self.teams.found.borrow().get(&program).map(|found| meters(&found.meters)).unwrap_or_default(),
                command: program.sign_in().into(),
            });
        }
        let in_settings = self.window.get_in_settings();
        for provider in Provider::ALL {
            // The safe is opened only for whoever is looking, or has it in the team.
            let known = in_settings || settings.team.contains(provider.id());
            let has = known && self.member(provider.id()).is_some();
            let spent = lock(&self.teams.usage).today(provider.id());
            let (state, note) = match (has, provider) {
                (true, _) if spent.asks == 0 => (MemberState::Ready, "Sem uso hoje.".to_owned()),
                (true, _) => {
                    let words = view::thousands(spent.read + spent.written);
                    let times = if spent.asks == 1 { "1 pedido".to_owned() } else { format!("{} pedidos", spent.asks) };
                    (MemberState::Ready, format!("Hoje: {times}, {words} tokens."))
                }
                (false, Provider::Ollama) => (
                    MemberState::Looking,
                    "Escolha o Ollama na aba Geral uma vez, para o Navi saber qual modelo usar.".to_owned(),
                ),
                (false, _) => (MemberState::NeedsKey, String::new()),
            };
            members.push(MemberView {
                id: provider.id().into(),
                name: name_of(provider).into(),
                how: if provider.needs_key() { "chave de API" } else { "neste computador" }.into(),
                note: note.into(),
                state,
                on: settings.team.contains(provider.id()),
                answers: answers == provider.id(),
                meters: ModelRc::default(),
                command: SharedString::new(),
            });
        }
        self.window.set_team(TeamView {
            members: ModelRc::new(VecModel::from(members)),
            relay: settings.relay,
            folder: settings.work_folder.map(|folder| folder.display().to_string()).unwrap_or_default().into(),
            problem: self.teams.problem.borrow().as_str().into(),
        });
    }
}
