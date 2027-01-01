//! The person's AIs: which are on, which one answers, who may talk to whom, and going on with another when
//! one is over.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use navi_core::ai::chat::Target;
use navi_core::ai::conversation::{Attachment, Part, UseState};
use navi_core::ai::program::Program;
use navi_core::ai::provider::Provider;
use navi_core::ai::team::{Member, Team};
use navi_core::data::secrets;
use navi_core::data::usage::Usage;
use slint::{ModelRc, SharedString, VecModel};

use super::App;
use super::keeps::lock;
use super::paste::Pasting;
use super::plans::AllFound;
use super::talk::Talk;
use crate::ui::{MemberState, MemberView, MindsView, OfferView};
use crate::view;

/// Where the person gets it when there is no key to make.
const OLLAMA_PAGE: &str = "https://ollama.com/download";

pub(super) struct Minds {
    pub found: RefCell<AllFound>,
    /// The keys that were needed already.
    pub keys: RefCell<BTreeMap<Provider, Option<String>>>,
    pub pasting: RefCell<Pasting>,
    /// The models that came with trying a key: they are not asked for again.
    pub listed: RefCell<Option<(Provider, Vec<String>)>>,
    pub usage: Arc<Mutex<Usage>>,
    /// Those that said they were over: when, and how many times they had answered that day.
    pub over: RefCell<BTreeMap<String, (Instant, u64)>>,
}

impl Minds {
    pub fn new(folder: &std::path::Path) -> Self {
        Self {
            found: RefCell::default(),
            keys: RefCell::default(),
            pasting: RefCell::default(),
            listed: RefCell::default(),
            usage: Arc::new(Mutex::new(Usage::open(Some(folder.join("uso.json"))))),
            over: RefCell::default(),
        }
    }
}

fn program_of(id: &str) -> Option<Program> {
    Program::ALL.into_iter().find(|program| program.id() == id)
}

fn provider_of(program: Program) -> Option<Provider> {
    Provider::ALL.into_iter().find(|provider| Program::of(*provider) == Some(program))
}

/// As people call it when they talk.
fn name_of(provider: Provider) -> &'static str {
    if provider == Provider::OpenAi { "GPT" } else { provider.name() }
}

/// As people know what they pay for.
fn known_as(program: Program) -> &'static str {
    match program {
        Program::ClaudeCode => "Claude",
        Program::Codex => "ChatGPT",
    }
}

impl App {
    pub(super) fn listen_to_minds(self: &Rc<Self>) {
        let window = &self.window;
        window.on_paste_key(self.with(|app, text: SharedString| app.paste(&text)));
        window.on_choose_company(self.with(|app, id: SharedString| app.choose_company(&id)));
        window.on_use_member(self.with(|app, id: SharedString| {
            app.forget_pasted();
            app.answers_by(&id);
        }));
        window.on_take_away_member(self.with(|app, id: SharedString| app.take_away(&id)));
        window.on_take_offer(self.with(|app, id: SharedString| app.take_offer(&id)));
        window.on_look_again(self.then(|app| app.look_at_plans(true)));
        window.on_sign_in_member(self.with(|app, id: SharedString| {
            if let Some(program) = program_of(&id) {
                app.sign_in_to_plan(program);
            }
        }));
        window.on_open_member_page(self.with(|_, id: SharedString| {
            let of_a_key = Provider::from_id(&id).and_then(Provider::key_page);
            let page = of_a_key.or_else(|| program_of(&id).map(Program::page));
            super::open_link(page.unwrap_or(OLLAMA_PAGE));
        }));
        window.on_set_relay(self.with(|app, on: bool| {
            app.settings.borrow_mut().relay = on;
            app.settings_changed();
        }));
        window.on_go_on_with_other(self.then(|app| {
            let who = app.who_is_at_work(&app.talk());
            if let Some(other) = app.other(&who) {
                app.go_on_with(&app.talk(), &other);
            }
        }));
    }

    // ---- which are on, and who answers ----

    fn key_for(&self, provider: Provider) -> Option<String> {
        let mut keys = self.minds.keys.borrow_mut();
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

    pub(super) fn can_answer(&self, id: &str) -> bool {
        self.member(id).is_some()
    }

    /// Those that are on, the one that answers first.
    pub(super) fn on(&self) -> Vec<String> {
        let answers = self.answering();
        let team = self.settings.borrow().team.clone();
        let first = team.contains(answers) || self.can_answer(answers);
        let first = first.then(|| answers.to_owned());
        first.into_iter().chain(team.iter().filter(|id| *id != answers).cloned()).collect()
    }

    /// From here on this one answers; who answered before stays on.
    pub(super) fn answers_by(self: &Rc<Self>, id: &str) {
        let program = program_of(id);
        let Some(provider) = program.map_or_else(|| Provider::from_id(id), provider_of) else { return };
        let before = Some(self.answering()).filter(|before| self.can_answer(before));
        {
            let mut settings = self.settings.borrow_mut();
            settings.team.extend(before.map(str::to_owned));
            settings.team.insert(id.to_owned());
            settings.provider = provider;
            if program.is_some() {
                settings.by_plan.insert(provider);
            } else {
                settings.by_plan.remove(&provider);
            }
        }
        self.window.set_welcome_step(0);
        self.answers_changed();
    }

    /// When the one that should answer cannot, another that is on does.
    pub(super) fn settle_who_answers(self: &Rc<Self>) {
        if self.talk().is_running() || self.can_answer(self.answering()) {
            return;
        }
        if let Some(other) = self.on().into_iter().find(|id| self.can_answer(id)) {
            self.answers_by(&other);
            // It may cost, or see less: nobody changes without a word.
            self.window.set_notice(format!("Agora quem responde é o {}.", self.called(&other)).into());
        }
    }

    fn take_away(self: &Rc<Self>, id: &str) {
        self.forget_pasted();
        let answered = self.answering() == id;
        self.settings.borrow_mut().team.remove(id);
        if let Some(provider) = Provider::from_id(id) {
            if let Err(error) = secrets::save_key(provider, "") {
                self.window.set_notice(format!("Não consegui apagar a chave: {error}").into());
            }
            self.minds.keys.borrow_mut().remove(&provider);
            let mut settings = self.settings.borrow_mut();
            settings.endpoints.remove(&provider);
            if provider.pair(&[]).is_none() {
                settings.models.remove(&provider);
            }
        } else if let Some(provider) = program_of(id).and_then(provider_of).filter(|_| answered) {
            self.settings.borrow_mut().by_plan.remove(&provider);
        }
        if answered {
            self.settle_who_answers();
        }
        self.answers_changed();
        if self.answering() == id && self.can_answer(id) {
            let variable = Provider::from_id(id).and_then(Provider::key_variable).unwrap_or_default();
            let said =
                format!("Essa chave vem da variável {variable} deste computador: para tirar, apague a variável.");
            self.window.set_notice(said.into());
        }
    }

    /// What may be used without pasting anything, and is not on.
    fn offers(&self) -> Vec<OfferView> {
        let on = self.on();
        let offer = |id: &str, name: String| OfferView { id: id.into(), name: name.into() };
        let is_off = |id: &str| !on.iter().any(|other| other == id);
        let plans = Program::ALL
            .into_iter()
            .filter(|program| is_off(program.id()))
            .map(|program| offer(program.id(), format!("Meu plano do {}", known_as(program))));
        let found = Provider::ALL
            .into_iter()
            .filter(|provider| is_off(provider.id()) && secrets::from_environment(*provider).is_some())
            .map(|provider| offer(provider.id(), format!("{} (achei a chave)", provider.name())));
        let mut offers: Vec<OfferView> = plans.chain(found).collect();
        let has = |offers: &[OfferView], provider: Provider| offers.iter().any(|offer| offer.id == provider.id());
        if is_off(Provider::Gemini.id()) && !has(&offers, Provider::Gemini) {
            offers.push(offer(Provider::Gemini.id(), "Gemini, grátis".to_owned()));
        }
        if is_off(Provider::Ollama.id()) {
            offers.push(offer(Provider::Ollama.id(), "Ollama, no meu PC".to_owned()));
        }
        offers
    }

    fn take_offer(self: &Rc<Self>, id: &str) {
        self.forget_pasted();
        if program_of(id).is_some() {
            self.settings.borrow_mut().team.insert(id.to_owned());
            self.settings_changed();
            self.look_at_plans(true);
            return;
        }
        let Some(provider) = Provider::from_id(id) else { return };
        if provider == Provider::Ollama {
            return self.try_out(provider, None, None);
        }
        if let Some(key) = secrets::from_environment(provider) {
            return self.try_out(provider, Some(key), None);
        }
        if let Some(page) = provider.key_page() {
            super::open_link(page);
        }
    }

    /// One of the person's AIs, if it can be used.
    pub(super) fn member(&self, id: &str) -> Option<Member> {
        let settings = self.settings.borrow();
        if let Some(program) = program_of(id) {
            let provider = provider_of(program)?;
            if !self.plan_is_ready(provider) {
                return None;
            }
            let model = settings.plan_models.get(&provider).cloned().unwrap_or_default();
            let target = Target { provider, model, plan: self.plan_of(provider), ..Target::default() };
            return Some(Member { id: id.to_owned(), name: program.name().to_owned(), target });
        }
        let provider = Provider::from_id(id)?;
        let endpoint =
            settings.endpoints.get(&provider).map(|place| place.trim().to_owned()).filter(|it| !it.is_empty());
        let picked = settings.models.get(&provider).cloned().filter(|model| !model.is_empty());
        let model = picked.or_else(|| settings.pair(provider, &[]).map(|pair| pair.strong))?;
        let key = if provider == Provider::Ollama { None } else { self.key_for(provider) };
        if provider.needs_key() && key.is_none() && endpoint.is_none()
            || provider == Provider::Address && endpoint.is_none()
        {
            return None;
        }
        let target = Target { provider, model, key, endpoint, ..Target::default() };
        Some(Member { id: id.to_owned(), name: name_of(provider).to_owned(), target })
    }

    // ---- together ----

    /// The others, and the one that answers, so that it can take part when they talk.
    pub(super) fn team(&self, talk: &Rc<Talk>) -> Option<Team> {
        let (ids, searches) = {
            let settings = self.settings.borrow();
            (settings.team.clone(), settings.internet)
        };
        let answers = self.answering();
        let mut members: Vec<Member> =
            ids.iter().filter(|id| *id != answers).filter_map(|id| self.member(id)).collect();
        if members.is_empty() {
            return None;
        }
        members.extend(self.member(answers));
        Some(Team { members, talks: talk.others.clone(), usage: self.minds.usage.clone(), searches })
    }

    /// It said a while ago that it is over its limit. One that has answered since then is back.
    pub(super) fn is_spent(&self, id: &str) -> bool {
        let over = self.minds.over.borrow().get(id).copied();
        let answered = || lock(&self.minds.usage).today(id).asks;
        over.is_some_and(|(when, asks)| when.elapsed() < Duration::from_secs(3600) && answered() <= asks)
    }

    /// As it is called when it speaks: "Claude Code", "GPT".
    pub(super) fn called(&self, id: &str) -> &'static str {
        program_of(id).map(Program::name).or_else(|| Provider::from_id(id).map(name_of)).unwrap_or_default()
    }

    /// Who could go on in the place of `who`.
    pub(super) fn other(&self, who: &str) -> Option<Member> {
        let ids = self.settings.borrow().team.clone();
        ids.iter().filter(|id| *id != who && !self.is_spent(id)).find_map(|id| self.member(id))
    }

    fn who_is_at_work(&self, talk: &Rc<Talk>) -> String {
        if talk.project.borrow().is_some() { talk.at_work.borrow().clone() } else { self.answering().to_owned() }
    }

    pub(super) fn note_over(&self, who: &str) {
        let asks = lock(&self.minds.usage).today(who).asks;
        self.minds.over.borrow_mut().insert(who.to_owned(), (Instant::now(), asks));
    }

    /// `who` is over its limit. Says if another took its place already.
    pub(super) fn is_over(self: &Rc<Self>, talk: &Rc<Talk>, who: &str) -> bool {
        self.note_over(who);
        let other = self.other(who);
        self.window.set_other(other.as_ref().map(|other| other.name.as_str()).unwrap_or_default().into());
        if let Some(other) = other.filter(|_| self.settings.borrow().relay) {
            self.go_on_with(talk, &other);
            return true;
        }
        false
    }

    /// From here on `other` answers, beginning with the last question.
    fn go_on_with(self: &Rc<Self>, talk: &Rc<Talk>, other: &Member) {
        let done = Self::already_done(talk);
        if talk.project.borrow().is_some() {
            // In a project, whoever can work there does; who answers the rest stays.
            self.retry_after(talk, done);
            let who = self.who_works().unwrap_or_default();
            return self.window.set_notice(format!("Agora quem trabalha é o {}.", self.called(&who)).into());
        }
        self.answers_by(&other.id);
        self.retry_after(talk, done);
        self.window.set_notice(format!("Agora quem responde é o {}.", other.name).into());
    }

    /// What the one before did, for the next to go on from there and not do it twice.
    fn already_done(talk: &Rc<Talk>) -> Option<Attachment> {
        let conversation = talk.conversation.borrow();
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

    // ---- the page ----

    fn member_view(&self, id: &str) -> MemberView {
        let answers = self.answering() == id;
        if let Some(program) = program_of(id) {
            let (state, note, meters) = self.state_of(program);
            return MemberView {
                id: id.into(),
                name: known_as(program).into(),
                how: "seu plano".into(),
                note: note.into(),
                state,
                answers,
                meters,
                command: program.sign_in().into(),
            };
        }
        let provider = Provider::from_id(id).unwrap_or_default();
        let place = self.settings.borrow().endpoints.get(&provider).cloned();
        let host = place.as_deref().and_then(|place| place.split_once("://")).map(|(_, rest)| rest);
        let host = host.and_then(|rest| rest.split('/').next()).unwrap_or_default();
        let (name, how) = match provider {
            Provider::Address => (host, "seu endereço"),
            Provider::Ollama if host.is_empty() => (provider.name(), "neste computador"),
            Provider::Ollama => (provider.name(), host),
            _ if !host.is_empty() => (provider.name(), host),
            _ => (provider.name(), "chave"),
        };
        let spent = lock(&self.minds.usage).today(id);
        let refused = answers && self.key_refused.get();
        let note = if refused {
            "Não aceita mais esta chave. Cole outra aqui embaixo.".to_owned()
        } else if !self.can_answer(id) {
            "A chave não está mais neste computador. Cole de novo aqui embaixo.".to_owned()
        } else if spent.asks == 0 {
            "Sem uso hoje.".to_owned()
        } else {
            let words = view::thousands(spent.read + spent.written);
            let times = if spent.asks == 1 { "1 pedido".to_owned() } else { format!("{} pedidos", spent.asks) };
            format!("Hoje: {times}, {words} tokens.")
        };
        MemberView {
            id: id.into(),
            name: name.into(),
            how: how.into(),
            note: note.into(),
            state: if refused || !self.can_answer(id) { MemberState::Refused } else { MemberState::Ready },
            answers,
            meters: ModelRc::default(),
            command: SharedString::new(),
        }
    }

    /// The safe is opened only for whoever is looking, or is on.
    pub(super) fn show_minds(&self) {
        let list = |views: Vec<MemberView>| ModelRc::new(VecModel::from(views));
        let members: Vec<MemberView> = self.on().iter().map(|id| self.member_view(id)).collect();
        let who = members.iter().find(|member| member.answers).cloned().unwrap_or_default();
        let plans = Program::ALL.into_iter().map(|program| self.member_view(program.id())).collect();
        let answers = self.models_view();
        let pasting = self.minds.pasting.borrow();
        self.window.set_minds(MindsView {
            who: who.name,
            who_note: who.note,
            members: list(members),
            plans: list(plans),
            offers: ModelRc::new(VecModel::from(self.offers())),
            said: pasting.said.as_str().into(),
            trouble: pasting.trouble,
            testing: pasting.testing,
            candidates: pasting.candidates(),
            relay: self.settings.borrow().relay,
            signs_in: cfg!(windows),
            free_terms: Provider::Gemini.terms().into(),
            ..answers
        });
    }
}
