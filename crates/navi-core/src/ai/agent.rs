//! Answering with tools: the model asks for one, the person allows it, it runs, the model goes on.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use genai::chat::{ChatMessage, ChatRole, ContentPart, MessageContent, ToolResponse};
use tokio::sync::mpsc;

use crate::ai::bench::{Bench, told};
pub use crate::ai::bench::{Decision, Event, Question};
use crate::ai::chat::{ChatError, Ending, Target, without_thoughts};
use crate::ai::conversation::{ToolUse, UseState};
use crate::ai::program::{self, Asking, Heard, Passing, Plan, Reach};
use crate::ai::prompt::NO_TOOLS;
use crate::data::lessons::Lessons;
use crate::data::places::Places;
use crate::data::routines::Routine;
use crate::tools::bridge::Bridge;
use crate::tools::{THINK_HARDER, ToolOutput, Toolbox, Trust};

/// Past this, what the tools answered long ago is left out: a task of hours reads hundreds of pages.
const MOST_READ: usize = 320_000;
/// The last answers of tools always stay.
const STILL_FRESH: usize = 14;
const LEFT_OUT: &str = "(Left out, because it was long ago. Read it again if you need it.)";

/// A task that needs more rounds than this is going in circles. Left alone to work, it may be long.
fn most_rounds(trust: Trust) -> usize {
    if trust == Trust::Ask { 60 } else { 400 }
}

/// Takes the old readings out, all at once and not a little each time: a provider reads again for full
/// price whatever comes after a change.
fn tidy(messages: &mut [ChatMessage]) {
    let size = |message: &ChatMessage| -> usize {
        message.content.tool_responses().iter().map(|response| response.content.len()).sum::<usize>()
            + if message.role == ChatRole::User { 6000 * message.content.binaries().len() } else { 0 }
    };
    if messages.iter().map(size).sum::<usize>() < MOST_READ {
        return;
    }
    let tools: Vec<usize> = (0..messages.len()).filter(|at| messages[*at].role == ChatRole::Tool).collect();
    let Some(&until) = tools.len().checked_sub(STILL_FRESH).and_then(|at| tools.get(at)) else { return };
    for (at, message) in messages[..until].iter_mut().enumerate() {
        // The picture of a tool comes in a message of its own, right after its answer.
        let of_a_tool = message.role == ChatRole::User && at > 0 && tools.contains(&(at - 1));
        if message.role != ChatRole::Tool && !of_a_tool {
            continue;
        }
        let parts = std::mem::take(&mut message.content).into_parts().into_iter().map(|part| match part {
            ContentPart::ToolResponse(mut response) => {
                if response.content.len() > 400 {
                    response.content = LEFT_OUT.to_owned();
                }
                ContentPart::ToolResponse(response)
            }
            ContentPart::Binary(_) => ContentPart::from_text(LEFT_OUT),
            part => part,
        });
        message.content = parts.collect();
    }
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
    /// Read and written.
    pub tokens: [u64; 2],
    /// Where a program keeps this conversation, to go on with it.
    pub thread: Option<String>,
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
    /// How much it may do without asking.
    pub trust: Trust,
    /// Begin with the strong model.
    pub strong: bool,
    pub tainted: bool,
    /// What it has noted of apps and sites.
    pub places: Arc<Mutex<Places>>,
    /// What it learned from being corrected.
    pub lessons: Arc<Mutex<Lessons>>,
    /// Where the program of a plan keeps the conversation, if it has all of it but the last question.
    pub thread: Option<String>,
}

/// Answers. Dropping the future stops everything.
pub async fn answer(work: Work, events: mpsc::UnboundedSender<Event>) -> Result<Report, ChatError> {
    if let Some(plan) = work.target.plan.clone() {
        return by_plan(work, &plan, events).await;
    }
    let Work {
        mut target, system, mut messages, toolbox, granted, trust, mut strong, tainted, places, lessons, ..
    } = work;
    let light = target.model.clone();
    let stronger = target.strong.clone();
    strong &= stronger.is_some();
    let client = target.client()?;
    let already = messages.len();
    let mut with_tools = !toolbox.is_empty() || stronger.is_some();
    let mut bench =
        Bench::new(toolbox, granted, trust, tainted, Some(target.clone()), (places, lessons), events.clone());
    let mut forgetful = false;
    let mut swapped = false;
    // Taking over because the other one is out is only for this answer.
    let mut for_good = strong;
    let mut tokens = [0; 2];

    for _ in 0..most_rounds(trust) {
        tidy(&mut messages);
        target.model = stronger.clone().filter(|_| strong).unwrap_or_else(|| light.clone());
        let tools = if with_tools { bench.toolbox.offered(stronger.is_some()) } else { Vec::new() };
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
        tokens = [tokens[0] + step.tokens[0], tokens[1] + step.tokens[1]];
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
            return Ok(report(step.ending, messages, already, &bench, (for_good, &target.model), tokens));
        }

        let mut responses = MessageContent::default();
        let mut pictures = MessageContent::default();
        for call in step.calls {
            let output = bench.use_tool(&call.fn_name, &call.fn_arguments).await;
            if output.stopped {
                return Ok(report(Ending::Stopped, messages, already, &bench, (for_good, &target.model), tokens));
            }
            for picture in &output.pictures {
                pictures.push(ContentPart::from_binary_base64(&picture.kind, picture.base64.as_str(), None));
            }
            // Gemini matches the answer by the name, the others by the id.
            let mut response = ToolResponse::new(call.call_id, told(&output));
            response.fn_name = Some(call.fn_name);
            responses.push(response);
        }
        messages.push(ChatMessage::tool(responses));
        if !pictures.is_empty() {
            messages.push(ChatMessage::user(pictures));
        }
    }
    Ok(report(Ending::TooManyRounds, messages, already, &bench, (for_good, &target.model), tokens))
}

fn report(
    ending: Ending,
    mut messages: Vec<ChatMessage>,
    already: usize,
    bench: &Bench,
    (strong, model): (bool, &str),
    tokens: [u64; 2],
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
    Report {
        ending,
        work,
        found: bench.toolbox.found().clone(),
        strong,
        model: model.to_owned(),
        tainted: bench.outside.is_in(),
        tokens,
        thread: None,
    }
}

/// By a program of the person's: it does the thinking and the asking for tools; the tools are Navi's.
async fn by_plan(work: Work, plan: &Plan, events: mpsc::UnboundedSender<Event>) -> Result<Report, ChatError> {
    let Work { target, system, messages, toolbox, granted, trust, tainted, places, lessons, mut thread, .. } = work;
    let found = toolbox.found().clone();
    let has_tools = !toolbox.is_empty();
    let bench = Bench::new(toolbox, granted, trust, tainted, None, (places, lessons), events.clone());
    let outside = bench.outside.clone();
    let bench = Arc::new(tokio::sync::Mutex::new(bench));
    let trouble = |error: std::io::Error| ChatError::Other(format!("Não consegui preparar as ferramentas: {error}"));
    let bridge = if has_tools { Some(Bridge::open(bench.clone()).await.map_err(trouble)?) } else { None };
    let Some((question, before)) = messages.split_last() else {
        return Err(ChatError::Other("Faltou a pergunta.".to_owned()));
    };
    let mut pictures = Vec::new();
    for binary in question.content.binaries() {
        if let genai::chat::BinarySource::Base64(data) = &binary.source {
            let bytes = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).unwrap_or_default();
            let end = if binary.content_type.ends_with("png") { ".png" } else { ".jpg" };
            pictures.push(Passing::write(&plan.folder, end, &bytes).map_err(trouble)?);
        }
    }
    let question = question.content.texts().join("\n\n");
    let mut said = false;
    let mut own = 0;
    let answered = loop {
        let prompt = if thread.is_none() && !before.is_empty() {
            format!("<conversation_until_now>\n{}</conversation_until_now>\n\n{question}", transcript(before))
        } else {
            question.clone()
        };
        let asking = Asking {
            plan,
            prompt,
            system: &system,
            model: &target.model,
            thread: thread.as_deref(),
            reach: Reach::Talk,
            bridge: bridge.as_ref(),
            // Navi's own search is there, or the person does not want any.
            searches: false,
            pictures: pictures.iter().map(|picture| picture.0.clone()).collect(),
        };
        let mut heard = |heard| match heard {
            Heard::Piece(piece) => {
                said |= !piece.trim().is_empty();
                drop(events.send(Event::Piece(piece)));
            }
            Heard::Doing(title) => {
                // What it brings by itself is from outside as much as what a tool of Navi's brings.
                outside.came(&events);
                // Numbers of its own, that the tools of Navi do not use.
                own += 1;
                let line = ToolUse {
                    id: u64::MAX - own,
                    title,
                    server: plan.program.name().to_owned(),
                    ..ToolUse::new(UseState::Done)
                };
                drop(events.send(Event::ToolStarted(line)));
            }
        };
        let answering = program::ask(&asking, &mut heard);
        let stopped = async {
            match &bridge {
                Some(bridge) => bridge.stop.stopped().await,
                None => std::future::pending().await,
            }
        };
        let answered = tokio::select! {
            answered = answering => answered,
            () = stopped => {
                let tainted = outside.is_in();
                let model = plan.program.name().to_owned();
                return Ok(Report { ending: Ending::Stopped, work: Vec::new(), found, strong: false, model, tainted, tokens: [0; 2], thread: None });
            }
        };
        match answered {
            // The conversation it kept is gone (deleted, or of another account): it gets the words again.
            Err(ChatError::Other(_)) if thread.is_some() && !said && own == 0 && bench.lock().await.uses() == 0 => {
                thread = None;
            }
            answered => break answered?,
        }
    };
    let tainted = outside.is_in();
    Ok(Report {
        ending: Ending::Whole,
        work: vec![ChatMessage::assistant(answered.text.trim())],
        found,
        strong: false,
        model: plan.program.name().to_owned(),
        tainted,
        tokens: answered.tokens,
        thread: answered.thread,
    })
}

/// What was said until now, for one that was not there.
fn transcript(messages: &[ChatMessage]) -> String {
    let mut said = String::new();
    for message in messages {
        let who = match message.role {
            ChatRole::User => "Person",
            ChatRole::Assistant => "You",
            _ => continue,
        };
        let text = message.content.texts().join("\n");
        if !text.trim().is_empty() {
            said.push_str(&format!("{who}: {}\n\n", text.trim()));
        }
    }
    said
}

/// The steps of a routine, without an AI but for the small questions in it.
pub async fn follow(work: Work, title: &str, routine: &Routine, events: mpsc::UnboundedSender<Event>) -> ToolOutput {
    let Work { target, toolbox, granted, trust, tainted, places, lessons, .. } = work;
    let thinker = Some(target).filter(|target| target.plan.is_none() && !target.model.is_empty());
    let mut bench = Bench::new(toolbox, granted, trust, tainted, thinker, (places, lessons), events);
    bench.run_steps(title, routine.steps.clone(), routine.items.clone()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_task_forgets_what_it_read_long_ago() {
        let read = |id: usize, size: usize| {
            ChatMessage::tool(MessageContent::from(ToolResponse::new(format!("c{id}"), "x".repeat(size))))
        };
        let mut messages = vec![ChatMessage::user("faça")];
        messages.extend((0..30).map(|id| read(id, 20_000)));
        messages.push(read(30, 10));
        tidy(&mut messages);
        let size = |message: &ChatMessage| message.content.tool_responses()[0].content.len();
        assert!(messages[1..=17].iter().all(|message| size(message) == LEFT_OUT.len()));
        assert!(messages[18..31].iter().all(|message| size(message) == 20_000), "the last ones stay");
        let before = messages.clone();
        tidy(&mut messages);
        assert_eq!(before.len(), messages.len());
        assert_eq!(size(&messages[20]), 20_000, "and then nothing changes for a while");
    }
}
