//! One of the person's AIs at work in a folder. The programs made for that (Claude Code, Codex) go there
//! with their own hands; any other gets the ones of [`Files`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use genai::chat::ChatMessage;
use tokio::sync::{mpsc, oneshot};

use crate::ai::agent::{self, Work};
use crate::ai::bench::{Decision, Event, Events, Question};
use crate::ai::chat::{ChatError, Ending, Target};
use crate::ai::conversation::UseState;
use crate::ai::program::{self, Asking, Heard, Plan, Program, Reach};
use crate::ai::team::Member;
use crate::code::files::Files;
use crate::code::job::Before;
use crate::data::store::lock;
use crate::tools::{Permission, ToolSource, Toolbox, Trust};

/// Where a project says how it wants to be worked on.
const INSTRUCTIONS: &[&str] = &["AGENTS.md", "CLAUDE.md", ".github/copilot-instructions.md"];
const MOST_INSTRUCTIONS: usize = 12_000;

const HANDS: &str = "\n\nYou have the project's files through your tools. Look before you change: list_files, find_in_files and read_file. \
Change with edit_file, a piece at a time, and write_file for a new file. Read a file again after it changed. \
Do the whole work before you answer: do not stop to say what you are going to do.";

/// Where the work is done, and what holds there for whoever does it.
pub(crate) struct Room {
    pub folder: PathBuf,
    /// The command that tells whether the work is good, when the person allowed it.
    pub check: String,
    /// What each of them is told before anything.
    pub rules: String,
    pub trust: Trust,
    pub granted: Arc<Mutex<BTreeSet<String>>>,
    pub searches: bool,
    /// Beside the files: looking things up.
    pub tools: Vec<Arc<dyn ToolSource>>,
    /// How the folder was, once something is going to change in it.
    pub before: Before,
    pub events: Events,
}

impl Room {
    /// Without the long way to the folder, which is the same in every line.
    fn shortened(&self, what: &str) -> String {
        let folder = self.folder.to_string_lossy();
        let with = [format!("{folder}/"), format!("{folder}\\"), folder.into_owned()];
        with.iter().fold(what.to_owned(), |text, long| text.replace(long.as_str(), ""))
    }

    /// Passes a question on to the person, and remembers what was allowed from then on.
    pub fn ask(&self, mut question: Question) {
        let (sender, decided) = oneshot::channel();
        let asker = std::mem::replace(&mut question.answer, sender);
        let grant = (question.permission != Permission::EachTime).then(|| question.grant.clone());
        if self.events.send(Event::Question(question)).is_err() {
            return;
        }
        let granted = self.granted.clone();
        tokio::spawn(async move {
            let decision = decided.await.unwrap_or(Decision::No);
            if let (Decision::Always, Some(grant)) = (decision, grant) {
                lock(&granted).insert(grant);
            }
            // Whoever asked may have been stopped meanwhile.
            let _ = asker.send(decision);
        });
    }
}

/// It remembers what was said to it before in this conversation.
#[derive(Debug, Clone)]
pub struct Worker {
    pub id: String,
    pub name: String,
    target: Target,
    thread: Option<String>,
    messages: Vec<ChatMessage>,
}

impl Worker {
    pub fn new(member: Member) -> Self {
        let Member { id, name, target } = member;
        Self { id, name, target, thread: None, messages: Vec::new() }
    }

    /// The programs keep a conversation in the folder where it was: in another one it begins again.
    pub(crate) fn begin_again(&mut self) {
        self.thread = None;
    }

    /// Nothing was said to it yet.
    pub(crate) fn is_new(&self) -> bool {
        self.thread.is_none() && self.messages.is_empty()
    }

    /// Says `message` to it, there: only to look, or to `change` things. Gives its last words, and what they
    /// cost.
    pub(crate) async fn ask(
        &mut self,
        message: &str,
        change: bool,
        room: &Room,
        tell: &(dyn Fn(String) + Send + Sync),
    ) -> Result<(String, [u64; 2]), ChatError> {
        match self.target.plan.clone() {
            Some(plan) => self.by_plan(&plan, message, change, room, tell).await,
            None => self.by_itself(message, change, room, tell).await,
        }
    }

    async fn by_plan(
        &mut self,
        plan: &Plan,
        message: &str,
        change: bool,
        room: &Room,
        tell: &(dyn Fn(String) + Send + Sync),
    ) -> Result<(String, [u64; 2]), ChatError> {
        let folder = room.folder.clone();
        let reach = if change {
            Reach::Files { folder, alone: room.trust == Trust::Full, check: room.check.clone() }
        } else {
            Reach::Look { folder }
        };
        // What the project says of itself is read by Navi, and not by the program: with that would come what a
        // project may bring to be run (`.claude/settings.json`, `.mcp.json`), and one from the internet may
        // bring anything.
        let own = if plan.program == Program::ClaudeCode { instructions(&room.folder) } else { String::new() };
        let asking = Asking {
            plan,
            prompt: message.to_owned(),
            system: &format!("{}{own}", room.rules),
            model: &self.target.model,
            thread: self.thread.as_deref(),
            reach,
            bridge: None,
            searches: room.searches,
            pictures: Vec::new(),
        };
        let mut heard = |heard| {
            if let Heard::Doing(what) = heard {
                tell(room.shortened(&what));
            }
        };
        let answered = program::ask(&asking, &mut heard).await?;
        self.thread = answered.thread;
        let words = if answered.last.trim().is_empty() { answered.text } else { answered.last };
        Ok((words.trim().to_owned(), answered.tokens))
    }

    async fn by_itself(
        &mut self,
        message: &str,
        change: bool,
        room: &Room,
        tell: &(dyn Fn(String) + Send + Sync),
    ) -> Result<(String, [u64; 2]), ChatError> {
        let files = Files::new(&room.folder, change).map_err(ChatError::Other)?.knowing(room.before.clone());
        let files: Arc<dyn ToolSource> = Arc::new(files);
        let own: Vec<Arc<dyn ToolSource>> = std::iter::once(files).chain(room.tools.iter().cloned()).collect();
        let mut messages = self.messages.clone();
        messages.push(ChatMessage::user(message));
        let work = Work {
            target: self.target.clone(),
            system: format!("{}{HANDS}{}", room.rules, instructions(&room.folder)),
            messages: messages.clone(),
            toolbox: Toolbox::new(&own, &[], BTreeSet::new()),
            granted: lock(&room.granted).clone(),
            trust: room.trust,
            strong: true,
            ..Work::default()
        };
        let (sender, mut happened) = mpsc::unbounded_channel();
        let hear = |event| match event {
            Event::ToolStarted(tool) if tool.state == UseState::Running => tell(tool.title),
            Event::ToolDoing(_, what) => tell(what),
            Event::Handed { why, .. } => tell(why.to_owned()),
            Event::Question(question) => room.ask(question),
            _ => {}
        };
        let answering = agent::answer(work, sender);
        tokio::pin!(answering);
        let report = loop {
            tokio::select! {
                biased;
                Some(event) = happened.recv() => hear(event),
                report = &mut answering => break report?,
            }
        };
        let words = report.work.last().and_then(|message| message.content.joined_texts()).unwrap_or_default();
        let words = match report.ending {
            Ending::Cut => format!("{words}\n\n(A resposta chegou ao limite do modelo e parou aqui.)"),
            Ending::TooManyRounds => "Dei passos demais sem chegar ao fim, e parei.".to_owned(),
            _ => words,
        };
        messages.extend(report.work);
        self.messages = messages;
        Ok((words.trim().to_owned(), report.tokens))
    }
}

/// What the project itself asks of who works in it.
fn instructions(folder: &Path) -> String {
    let found = INSTRUCTIONS.iter().find_map(|name| {
        let text = std::fs::read_to_string(folder.join(name)).ok()?;
        let text: String = text.trim().chars().take(MOST_INSTRUCTIONS).collect();
        (!text.is_empty()).then(|| format!("\n\nWhat the project says of itself, in {name}:\n{text}"))
    });
    found.unwrap_or_default()
}
