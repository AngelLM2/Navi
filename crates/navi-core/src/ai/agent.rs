//! Answering with tools: the model asks for one, the person allows it, it runs, the model goes on. What
//! runs is decided here and by the person, never by the model or by what a tool says of itself.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use genai::chat::{ChatMessage, ContentPart, MessageContent, ToolCall, ToolResponse};
use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};

use crate::ai::chat::{ChatError, Ending, Target, without_thoughts};
use crate::ai::conversation::{ToolUse, UseState};
use crate::ai::prompt::NO_TOOLS;
use crate::tools::{Entry, FIND_TOOLS, Permission, THINK_HARDER, ToolOutput, Toolbox};

/// A task that needs more rounds than this is going in circles.
const MOST_ROUNDS: usize = 40;
const LONGEST_CALL: Duration = Duration::from_secs(180);
/// What a model gets of a tool's answer; a whole file or page would push out the conversation.
const LONGEST_ANSWER: usize = 40_000;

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
    pub answer: oneshot::Sender<Decision>,
}

#[derive(Debug)]
pub enum Event {
    Piece(String),
    Question(Question),
    ToolStarted(ToolUse),
    /// Something that is not the person's came into the conversation.
    Outside,
    /// Another model starts the answer over: why, and which.
    Handed {
        why: &'static str,
        model: String,
    },
    ToolEnded(u64, UseState),
}

#[derive(Debug)]
pub struct Report {
    pub ending: Ending,
    /// The answer as the provider needs it back.
    pub work: Vec<ChatMessage>,
    /// The tools that searches brought.
    pub found: BTreeSet<String>,
    /// The strong model answered.
    pub strong: bool,
    /// Which one it was.
    pub model: String,
    /// Something from outside came in.
    pub tainted: bool,
}

/// All it takes to answer.
#[derive(Clone, Default)]
pub struct Work {
    pub target: Target,
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub toolbox: Toolbox,
    /// What the person has already allowed.
    pub granted: BTreeSet<String>,
    /// Begin with the strong model.
    pub strong: bool,
    pub tainted: bool,
}

/// Answers. Dropping the future stops everything.
pub async fn answer(work: Work, events: mpsc::UnboundedSender<Event>) -> Result<Report, ChatError> {
    let Work { mut target, system, mut messages, mut toolbox, mut granted, mut strong, mut tainted } = work;
    let light = target.model.clone();
    let stronger = target.strong.clone();
    strong &= stronger.is_some();
    let client = target.client()?;
    let already = messages.len();
    let mut with_tools = !toolbox.is_empty() || stronger.is_some();
    let mut uses = 0;
    let mut forgetful = false;
    let mut swapped = false;
    // Taking over because the other one is out is only for this answer.
    let mut for_good = strong;

    for _ in 0..MOST_ROUNDS {
        target.model = stronger.clone().filter(|_| strong).unwrap_or_else(|| light.clone());
        let tools = if with_tools { toolbox.offered(stronger.is_some()) } else { Vec::new() };
        let system = if with_tools { system.clone() } else { format!("{system}{NO_TOOLS}") };
        let said = AtomicBool::new(false);
        let say = |piece| {
            said.store(true, Ordering::Relaxed);
            drop(events.send(Event::Piece(piece)));
        };
        let step = match target.step(&client, &messages, &system, &tools, &mut forgetful, say).await {
            // Some small local models know no tools: they still can talk.
            Err(ChatError::Other(why)) if with_tools && why.contains("does not support tools") => {
                with_tools = false;
                continue;
            }
            // Each model has its own limit: the other one may still answer.
            Err(error)
                if error.is_of_the_model() && stronger.is_some() && !swapped && !said.load(Ordering::Relaxed) =>
            {
                swapped = true;
                strong = !strong;
                messages.iter_mut().for_each(|message| *message = without_thoughts(message));
                let model = stronger.clone().filter(|_| strong).unwrap_or_else(|| light.clone());
                drop(events.send(Event::Handed { why: "Troquei de modelo, o outro não respondeu", model }));
                continue;
            }
            step => step?,
        };
        // What the light one began is left out: the strong one starts from the question.
        if !strong
            && let Some(model) = &stronger
            && !swapped
            && step.calls.iter().any(|call| call.fn_name == THINK_HARDER)
        {
            strong = true;
            for_good = true;
            messages.iter_mut().for_each(|message| *message = without_thoughts(message));
            drop(events.send(Event::Handed { why: "Pensar melhor", model: model.clone() }));
            continue;
        }
        messages.push(step.message);
        if step.calls.is_empty() || step.ending != Ending::Whole {
            // A call cut in the middle is not run: what it asks for is not all there.
            if !step.calls.is_empty() {
                messages.pop();
            }
            return Ok(report(step.ending, messages, already, &toolbox, (for_good, &target.model), tainted));
        }

        let mut responses = MessageContent::default();
        let mut pictures = MessageContent::default();
        for call in step.calls {
            uses += 1;
            let output = use_tool(uses, &call, &mut toolbox, &mut granted, &mut tainted, &events).await;
            if output.stopped {
                return Ok(report(Ending::Stopped, messages, already, &toolbox, (for_good, &target.model), tainted));
            }
            for picture in &output.pictures {
                pictures.push(ContentPart::from_binary_base64(&picture.kind, picture.base64.as_str(), None));
            }
            let mut said = shortened(&output.text);
            if output.failed {
                said.insert_str(0, "Error: ");
            }
            if !output.pictures.is_empty() {
                said.push_str("\n(The picture follows.)");
            }
            // Gemini matches the answer by the name, the others by the id.
            let mut response = ToolResponse::new(call.call_id, said);
            response.fn_name = Some(call.fn_name);
            responses.push(response);
        }
        messages.push(ChatMessage::tool(responses));
        if !pictures.is_empty() {
            messages.push(ChatMessage::user(pictures));
        }
    }
    Ok(report(Ending::TooManyRounds, messages, already, &toolbox, (for_good, &target.model), tainted))
}

fn report(
    ending: Ending,
    mut messages: Vec<ChatMessage>,
    already: usize,
    toolbox: &Toolbox,
    (strong, model): (bool, &str),
    tainted: bool,
) -> Report {
    let mut work = messages.split_off(already);
    // Providers want an answer to end with the assistant's words.
    if ending == Ending::TooManyRounds {
        // All it did stays, so the person can ask it to go on from there.
        work.push(ChatMessage::assistant("(I stopped here: too many steps in one answer.)"));
    } else if ending != Ending::Whole {
        while work.last().is_some_and(|message| {
            message.role != genai::chat::ChatRole::Assistant || message.content.contains_tool_call()
        }) {
            work.pop();
        }
    }
    Report { ending, work, found: toolbox.found().clone(), strong, model: model.to_owned(), tainted }
}

async fn use_tool(
    id: u64,
    call: &ToolCall,
    toolbox: &mut Toolbox,
    granted: &mut BTreeSet<String>,
    tainted: &mut bool,
    events: &mpsc::UnboundedSender<Event>,
) -> ToolOutput {
    let arguments = match &call.fn_arguments {
        Value::Object(arguments) => arguments.clone(),
        Value::Null => Map::new(),
        _ => return ToolOutput::failure("the arguments must be an object"),
    };
    if call.fn_name == FIND_TOOLS {
        let query = arguments.get("query").and_then(Value::as_str).unwrap_or_default();
        return ToolOutput::text(toolbox.find(query));
    }
    if call.fn_name == THINK_HARDER {
        return ToolOutput::text("There is no stronger model now: go on yourself, with care.");
    }
    let Some(entry) = toolbox.get(&call.fn_name).cloned() else {
        return ToolOutput::failure("there is no such tool");
    };
    let label = entry.source.label(&entry.info.name, &arguments).unwrap_or_else(|| entry.info.title.clone());
    let title = in_a_line(&harmless(&label));
    let started =
        |state| Event::ToolStarted(ToolUse { id, title: title.clone(), server: entry.info.server.clone(), state });
    if !allowed(&entry, &arguments, granted, *tainted, events).await {
        drop(events.send(started(UseState::Refused)));
        return ToolOutput::failure("the person did not allow it");
    }
    drop(events.send(started(UseState::Running)));
    if !entry.info.lasting && !*tainted {
        *tainted = true;
        drop(events.send(Event::Outside));
    }
    let running = entry.source.call(&entry.info.name, arguments);
    let output = tokio::time::timeout(LONGEST_CALL, running)
        .await
        .unwrap_or_else(|_| ToolOutput::failure("it took too long, and may or may not have worked"));
    drop(events.send(Event::ToolEnded(id, if output.failed { UseState::Failed } else { UseState::Done })));
    output
}

async fn allowed(
    entry: &Entry,
    arguments: &Map<String, Value>,
    granted: &mut BTreeSet<String>,
    tainted: bool,
    events: &mpsc::UnboundedSender<Event>,
) -> bool {
    let info = &entry.info;
    let mut danger = entry.source.danger(&info.name, arguments).await;
    // A page could ask Navi to "remember" something for all the conversations to come.
    if danger.is_none() && info.lasting && tainted && info.name != "use_skill" && info.permission == Permission::Free {
        danger = Some("Isto fica guardado para as próximas conversas. Confere?".to_owned());
    }
    let once_for_all = info.permission != Permission::EachTime && granted.contains(&info.grant);
    if danger.is_none() && (info.permission == Permission::Free || once_for_all) {
        return true;
    }
    let (sender, decision) = oneshot::channel();
    let question = Question {
        title: titled(&info.title, &info.name, info.permission),
        server: harmless(&info.server),
        arguments: readable(arguments),
        danger: danger.map(|why| harmless(&why)),
        permission: info.permission,
        grant: info.grant.clone(),
        answer: sender,
    };
    if events.send(Event::Question(question)).is_err() {
        return false;
    }
    match decision.await {
        Ok(Decision::Always) if info.permission != Permission::EachTime => {
            granted.insert(info.grant.clone());
            true
        }
        Ok(Decision::Always | Decision::Once) => true,
        Ok(Decision::No) | Err(_) => false,
    }
}

/// The title is what the server says of its tool; its name is what will run. Both are shown.
fn titled(title: &str, name: &str, permission: Permission) -> String {
    let own = permission != Permission::Ask;
    if own || title == name { harmless(title) } else { format!("{} ({})", harmless(title), harmless(name)) }
}

/// `nome: valor`, a line each. The person decides by it, so a value cannot pass for something else: its
/// own lines are set in, and what does not show (or turns the writing around) is marked.
fn readable(arguments: &Map<String, Value>) -> String {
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

/// In one line, with nothing hidden in it.
fn harmless(text: &str) -> String {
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
