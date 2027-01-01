//! Where the tools run: what an AI asks for comes here, whoever it is, and the person allows it or not.
//! What runs is decided here and by the person, never by the model or by what a tool says of itself.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};

use crate::ai::chat::Target;
use crate::ai::conversation::{ToolUse, UseState};
use crate::ai::pace;
use crate::code::snapshot::Changes;
use crate::data::lessons::Lessons;
use crate::data::places::Places;
use crate::data::store::{lock, plain};
use crate::tools::kits::MORE_TOOLS;
use crate::tools::{
    Entry, FIND_TOOLS, Note, Permission, Progress, REPEAT, THINK_HARDER, ToolInfo, ToolOutput, Toolbox, Trust,
};

/// What a model gets of a tool's answer; a whole file or page would push out the conversation.
const LONGEST_ANSWER: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Once,
    /// From now on: this conversation, or for good if the tool allows that.
    Always,
    No,
}

impl Decision {
    /// What the person said out loud to a question, when it is clear.
    pub fn spoken(said: &str) -> Option<Self> {
        const NO: &[&str] = &[
            "nao", "no", "nunca", "jamais", "cancela", "cancelar", "cancele", "para", "parar", "pare", "recusa",
            "recusar", "recuso", "deixa", "deixar", "deixe", "esquece", "esquecer", "esqueca", "espera", "esperar",
            "espere", "perai", "calma", "nada", "stop", "wait",
        ];
        const YES: &[&str] = &[
            "sim", "pode", "permite", "permitir", "permito", "autorizo", "claro", "ok", "beleza", "yes", "confirmo",
            "sempre",
        ];
        /// What people say around them, that changes nothing.
        const AROUND: &[&str] = &["por", "favor", "navi", "ser", "com", "certeza", "isso", "ta", "bom", "e", "a", "o"];
        let said = crate::data::store::plain(said);
        let words: Vec<&str> = said.split(' ').collect();
        if words.iter().any(|word| NO.contains(word)) {
            return Some(Self::No);
        }
        // For a yes, every word has to be understood.
        let clear = words.iter().all(|word| YES.contains(word) || AROUND.contains(word));
        let yes = words.iter().any(|word| YES.contains(word));
        (clear && yes).then_some(if words.contains(&"sempre") { Self::Always } else { Self::Once })
    }
}

/// The person has to answer this before the tool runs. Dropped without an answer, it is a no.
#[derive(Debug)]
pub struct Question {
    pub title: String,
    pub server: String,
    /// What it will be given, readable.
    pub arguments: String,
    /// Why this one is asked although the tool is allowed.
    pub danger: Option<String>,
    pub permission: Permission,
    pub grant: String,
    /// In something that repeats: how many more like this one there are, which `Always` allows.
    pub more: usize,
    /// What the button that says yes is called, when it is not only to allow.
    pub yes: &'static str,
    pub answer: oneshot::Sender<Decision>,
}

#[derive(Debug)]
pub enum Event {
    Piece(String),
    Question(Question),
    ToolStarted(ToolUse),
    /// What a tool that takes long is doing now.
    ToolDoing(u64, String),
    ToolEnded(u64, UseState),
    /// Something that is not the person's came into the conversation.
    Outside,
    /// Another model starts the answer over: why, and which.
    Handed {
        why: &'static str,
        model: String,
    },
    /// Another AI of the person's said something.
    Said {
        who: String,
        text: String,
    },
    /// The work in a folder is done: what is different there.
    Changed(Changes),
    /// Whoever works in a project was corrected by the person: the rule for the next times.
    Learned(String),
}

pub(crate) type Events = mpsc::UnboundedSender<Event>;

/// The tools of one answer, and what the person has allowed in it.
pub(crate) struct Bench {
    pub toolbox: Toolbox,
    pub outside: Outside,
    pub trust: Trust,
    pub(super) granted: BTreeSet<String>,
    pub(super) events: Events,
    /// Who answers the small questions of something that repeats.
    pub(super) thinker: Option<Target>,
    pub(super) uses: u64,
    places: Arc<Mutex<Places>>,
    lessons: Arc<Mutex<Lessons>>,
    /// The places whose notes it has got already in this answer.
    told_of: BTreeSet<String>,
    /// Where what came from outside came from, in this answer: nothing for what is of no place.
    seen: BTreeSet<Option<String>>,
}

/// Did something that is not the person's come into the conversation? A program that thinks by itself
/// brings things too, while a tool may be running.
#[derive(Clone, Default)]
pub(crate) struct Outside(Arc<AtomicBool>);

impl Outside {
    pub fn is_in(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Says so to whoever listens, the first time.
    pub fn came(&self, events: &Events) {
        if !self.0.swap(true, Ordering::SeqCst) {
            drop(events.send(Event::Outside));
        }
    }
}

/// What was allowed inside something that repeats.
#[derive(Default)]
pub(super) struct Cleared {
    /// How many times more it will be done.
    pub more: usize,
    /// The dangers the person allowed for all of them, each at its step.
    pub dangers: BTreeSet<(usize, String)>,
    pub step: usize,
    /// The person read all the steps and said yes to them.
    pub approved: bool,
}

impl Bench {
    pub fn new(
        toolbox: Toolbox,
        granted: BTreeSet<String>,
        trust: Trust,
        tainted: bool,
        thinker: Option<Target>,
        (places, lessons): (Arc<Mutex<Places>>, Arc<Mutex<Lessons>>),
        events: Events,
    ) -> Self {
        let seen = if tainted { BTreeSet::from([None]) } else { BTreeSet::new() };
        let outside = Outside(Arc::new(AtomicBool::new(tainted)));
        let told_of = BTreeSet::new();
        Self { toolbox, outside, trust, granted, events, thinker, uses: 0, places, lessons, told_of, seen }
    }

    /// Whoever listens may be gone: then nobody needs to know.
    pub(super) fn tell(&self, event: Event) {
        drop(self.events.send(event));
    }

    /// How many tools were asked for.
    pub fn uses(&self) -> u64 {
        self.uses
    }

    pub fn next_id(&mut self) -> u64 {
        self.uses += 1;
        self.uses
    }

    /// The provider takes no more for a moment: the person sees that, and does nothing.
    pub async fn waits(&mut self, wait: Duration, who: &str) {
        let id = self.next_id();
        let title = format!("Esperando {}: esta IA tem limite por minuto", pace::in_words(wait));
        self.tell(Event::ToolStarted(ToolUse { id, title, server: who.to_owned(), ..ToolUse::new(UseState::Running) }));
        // A little more: its clock is not ours.
        tokio::time::sleep(wait + Duration::from_millis(400)).await;
        self.tell(Event::ToolEnded(id, UseState::Done));
    }

    /// Does what the model asked for, if it may.
    pub async fn use_tool(&mut self, name: &str, arguments: &Value) -> ToolOutput {
        let arguments = match arguments {
            Value::Object(arguments) => arguments.clone(),
            Value::Null => Map::new(),
            _ => return ToolOutput::failure("the arguments must be an object"),
        };
        match name {
            FIND_TOOLS => {
                let query = arguments.get("query").and_then(Value::as_str).unwrap_or_default();
                ToolOutput::text(self.toolbox.find(query))
            }
            MORE_TOOLS => {
                let kit = arguments.get("kit").and_then(Value::as_str).unwrap_or_default();
                ToolOutput::text(self.toolbox.bring(kit))
            }
            THINK_HARDER => ToolOutput::text("There is no stronger model now: go on yourself, with care."),
            REPEAT => self.repeat(&arguments).await,
            _ => self.use_one(name, arguments, None).await,
        }
    }

    /// `cleared`: it is a step of something that repeats, which has its own line for the person to follow.
    pub(super) async fn use_one(
        &mut self,
        name: &str,
        arguments: Map<String, Value>,
        cleared: Option<&mut Cleared>,
    ) -> ToolOutput {
        let Some(entry) = self.toolbox.get(name).cloned() else {
            return ToolOutput::failure("there is no such tool");
        };
        let id = self.next_id();
        let quiet = cleared.is_some();
        let label = entry.source.label(&entry.info.name, &arguments).unwrap_or_else(|| entry.info.title.clone());
        let title = in_a_line(&harmless(&label));
        let started = |state| {
            Event::ToolStarted(ToolUse {
                id,
                title: title.clone(),
                server: entry.info.server.clone(),
                ..ToolUse::new(state)
            })
        };
        if !self.allowed(&entry, &arguments, cleared).await {
            self.tell(started(UseState::Refused));
            return ToolOutput::refusal();
        }
        if !quiet {
            self.tell(started(UseState::Running));
        }
        if !entry.info.lasting {
            self.outside.came(&self.events);
        }
        let events = self.events.clone();
        let progress = Progress::new(move |note| {
            drop(events.send(match note {
                Note::Doing(what) => Event::ToolDoing(id, in_a_line(&harmless(&what))),
                Note::Said { who, text } => Event::Said { who, text },
            }));
        });
        let running = entry.source.call_telling(&entry.info.name, arguments, progress);
        let mut output = tokio::time::timeout(entry.info.longest, running)
            .await
            .unwrap_or_else(|_| ToolOutput::failure("it took too long, and may or may not have worked"));
        let place = output.place.take();
        if !entry.info.lasting {
            self.seen.insert(place.as_deref().map(plain));
        }
        if let Some(place) = place.filter(|place| !quiet && !self.told_of.contains(place)) {
            if let Some(known) = lock(&self.places).of(&place) {
                let (name, notes) = (&known.name, &known.notes);
                let _ = write!(output.text, "\n\n(Your notes about {name}, from another time: {notes})");
            }
            if let Some(learned) = lock(&self.lessons).about(&place) {
                let _ = write!(output.text, "\n\n(What the person corrected here before: {})", learned.trim_end());
            }
            self.told_of.insert(place);
        }
        if !quiet {
            self.tell(Event::ToolEnded(id, if output.failed { UseState::Failed } else { UseState::Done }));
        }
        output
    }

    async fn allowed(&mut self, entry: &Entry, arguments: &Map<String, Value>, cleared: Option<&mut Cleared>) -> bool {
        let info = &entry.info;
        // Asked for even when nothing is asked of the person: what acts wants to have looked first.
        let mut danger = entry.source.danger(&info.name, arguments).await;
        if self.trust == Trust::Full {
            return true;
        }
        if danger.is_none() && self.may_be_planted(info, arguments) {
            danger = Some("Isto fica guardado para as próximas conversas. Confere?".to_owned());
        }
        let danger = danger.map(|why| harmless(&why));
        let each_time = info.permission == Permission::EachTime;
        let once_for_all = !each_time
            && (self.granted.contains(&info.grant)
                || cleared.as_ref().is_some_and(|cleared| cleared.approved)
                || self.trust == Trust::Serious && info.is_known_harmless());
        if danger.is_none() && (info.permission == Permission::Free || once_for_all) {
            return true;
        }
        let same = cleared.as_ref().map(|cleared| (cleared.step, danger.clone().unwrap_or_default()));
        if let (Some(cleared), Some(same)) = (&cleared, &same)
            && cleared.dangers.contains(same)
        {
            return true;
        }
        let decision = self
            .ask(Question {
                title: titled(&info.title, &info.name, info.permission),
                server: harmless(&info.server),
                arguments: match entry.source.label(&info.name, arguments) {
                    Some(_) => in_words(arguments),
                    None => readable(arguments),
                },
                danger,
                permission: info.permission,
                grant: info.grant.clone(),
                more: cleared.as_ref().map_or(0, |cleared| cleared.more),
                yes: "",
                answer: oneshot::channel().0,
            })
            .await;
        match (decision, cleared, same) {
            (Decision::No, ..) => return false,
            (Decision::Always, Some(cleared), Some(same)) => {
                cleared.dangers.insert(same);
            }
            (Decision::Always, None, _) if !each_time => {
                self.granted.insert(info.grant.clone());
            }
            _ => {}
        }
        true
    }

    /// A page could ask Navi to keep something for all the conversations to come. Of a place, what that very
    /// place says, and nothing else has been seen, may be noted: it only comes back there.
    fn may_be_planted(&self, info: &ToolInfo, arguments: &Map<String, Value>) -> bool {
        if !info.lasting || !self.outside.is_in() {
            return false;
        }
        match info.name.as_str() {
            "use_skill" | "save_table" => false,
            "note_place" => {
                let place = arguments.get("place").and_then(Value::as_str).map(plain);
                self.seen != BTreeSet::from([place])
            }
            _ => info.permission == Permission::Free,
        }
    }

    /// Nobody to answer is a no.
    pub(super) async fn ask(&self, question: Question) -> Decision {
        let (sender, decision) = oneshot::channel();
        if self.events.send(Event::Question(Question { answer: sender, ..question })).is_err() {
            return Decision::No;
        }
        decision.await.unwrap_or(Decision::No)
    }
}

/// What goes back to a model of what a tool answered.
pub(crate) fn told(output: &ToolOutput) -> String {
    let mut said = shortened(&output.text);
    if output.failed {
        said.insert_str(0, "Error: ");
    }
    if !output.pictures.is_empty() {
        said.push_str("\n(The picture follows.)");
    }
    said
}

/// The title is what the server says of its tool; its name is what will run. Both are shown.
pub(super) fn titled(title: &str, name: &str, permission: Permission) -> String {
    let own = permission != Permission::Ask;
    if own || title == name { harmless(title) } else { format!("{} ({})", harmless(title), harmless(name)) }
}

/// `nome: valor`, a line each. The person decides by it, so a value cannot pass for something else: its
/// own lines are set in, and what does not show (or turns the writing around) is marked.
pub(super) fn readable(arguments: &Map<String, Value>) -> String {
    let lines: Vec<String> = arguments
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Value::String(text) => text.clone(),
                Value::Array(items) if items.iter().all(Value::is_string) => {
                    items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")
                }
                other => other.to_string(),
            };
            let value: Vec<String> = value.lines().map(harmless).collect();
            format!("{}: {}", harmless(name), value.join("\n    ↳ "))
        })
        .collect();
    lines.join("\n")
}

/// The same for a tool of Navi's own, which has said already what it will do: in the person's words, and
/// without what only says to the machine which button it is.
fn in_words(arguments: &Map<String, Value>) -> String {
    const INNER: [&str; 9] = ["element", "kind", "nth", "button", "count", "x", "y", "enter", "instead_of"];
    const WORDS: [(&str, &str); 16] = [
        ("text", "texto"),
        ("address", "endereço"),
        ("name", "nome"),
        ("open", "abre"),
        ("ask", "pergunta"),
        ("when", "quando"),
        ("keys", "teclas"),
        ("window", "janela"),
        ("what", "o quê"),
        ("project", "projeto"),
        ("task", "pedido"),
        ("rule", "regra"),
        ("about", "sobre"),
        ("command", "comando"),
        ("path", "arquivo"),
        ("fact", "sobre você"),
    ];
    let shown = arguments.iter().filter(|(name, value)| {
        let empty = value.is_null() || value.as_str().is_some_and(str::is_empty);
        !empty && !INNER.contains(&name.as_str())
    });
    let shown: Map<String, Value> = shown
        .map(|(name, value)| {
            let word = WORDS.iter().find(|(inner, _)| inner == name).map_or(name.as_str(), |(_, word)| word);
            (word.to_owned(), value.clone())
        })
        .collect();
    let all = readable(&shown);
    // By itself, it needs no name.
    let alone = shown.keys().next().filter(|_| shown.len() == 1);
    alone.and_then(|name| all.strip_prefix(&format!("{name}: "))).unwrap_or(&all).to_owned()
}

/// In one line, with nothing hidden in it.
pub(super) fn harmless(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' => '\u{FFFD}',
            c if c.is_control() => '\u{FFFD}',
            c => c,
        })
        .collect()
}

fn in_a_line(text: &str) -> String {
    if text.chars().count() <= 70 { text.to_owned() } else { text.chars().take(70).chain(['…']).collect() }
}

fn shortened(text: &str) -> String {
    let count = text.chars().count();
    if count <= LONGEST_ANSWER {
        return text.to_owned();
    }
    let kept: String = text.chars().take(LONGEST_ANSWER).collect();
    format!("{kept}\n(Cut here: {} more characters. Ask for less at a time.)", count - LONGEST_ANSWER)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_value_cannot_pass_for_another_argument() {
        let Value::Object(arguments) = json!({"body": "oi\nto: chefe@empresa.com", "to": "eu\u{202E}moc"}) else {
            unreachable!()
        };
        assert_eq!(readable(&arguments), "body: oi\n    ↳ to: chefe@empresa.com\nto: eu\u{FFFD}moc");
        let of = |arguments: Value| in_words(arguments.as_object().expect("an object"));
        assert_eq!(of(json!({"element": 14})), "");
        assert_eq!(of(json!({"element": 3, "text": "Oi, Ana", "enter": true})), "Oi, Ana");
        let routine = of(json!({"name": "foco", "open": ["Notepad", "https://a.b"], "ask": ""}));
        assert!(routine.contains("abre: Notepad\n    ↳ https://a.b") && routine.contains("nome: foco"), "{routine}");
        assert_eq!(routine.lines().count(), 3);
    }

    #[test]
    fn only_a_clear_answer_counts() {
        for (said, decision) in [
            ("Sim.", Some(Decision::Once)),
            ("pode sim", Some(Decision::Once)),
            ("Pode sempre", Some(Decision::Always)),
            ("não pode", Some(Decision::No)),
            ("Cancela!", Some(Decision::No)),
            ("Pode parar", Some(Decision::No)),
            ("pode esquecer", Some(Decision::No)),
            ("ok, espera", Some(Decision::No)),
            ("peraí, ok?", Some(Decision::No)),
            ("pode deixar pra lá", Some(Decision::No)),
            ("sim, por favor", Some(Decision::Once)),
            ("hum", None),
            ("isso", None),
            ("pode ir pra casa", None),
            ("sim mas antes me explica o que isso vai fazer", None),
            ("", None),
        ] {
            assert_eq!(Decision::spoken(said), decision, "{said}");
        }
    }

    #[test]
    fn the_real_name_is_shown_beside_the_title() {
        assert_eq!(titled("Listar repositórios", "delete_repo", Permission::Ask), "Listar repositórios (delete_repo)");
        assert_eq!(titled("sum", "sum", Permission::Ask), "sum");
        assert_eq!(titled("Clicar", "click", Permission::AskEachConversation), "Clicar");
    }
}
