//! The AIs of the person's own plans, through the programs their makers give for that: Claude Code and
//! Codex. Navi runs the program as it was installed; the person signs in there, and Navi never sees the
//! account. Each answers in lines of JSON, read here.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use crate::ai::chat::ChatError;
use crate::ai::provider::Provider;
use crate::tools::bridge::Bridge;
use crate::tools::process::{Running, quiet};

/// The person may take long to say yes to a tool.
const A_DAY: &str = "86400000";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Program {
    ClaudeCode,
    Codex,
}

impl Program {
    pub const ALL: [Self; 2] = [Self::ClaudeCode, Self::Codex];

    /// The one that uses this provider's plan.
    pub fn of(provider: Provider) -> Option<Self> {
        match provider {
            Provider::Claude => Some(Self::ClaudeCode),
            Provider::OpenAi => Some(Self::Codex),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// What it uses, as the person knows it.
    pub fn plan(self) -> &'static str {
        match self {
            Self::ClaudeCode => "plano do Claude",
            Self::Codex => "plano do ChatGPT",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
        }
    }

    /// What the person types in a terminal to sign in.
    pub fn sign_in(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude auth login",
            Self::Codex => "codex login",
        }
    }

    /// Opens the program's own sign-in in a window of its own: it is between the person and the program, and
    /// Navi sees nothing of it. The window closes by itself when it went well.
    #[cfg(windows)]
    pub fn open_sign_in(self, path: &Path) -> std::io::Result<()> {
        use std::os::windows::process::CommandExt;
        const NEW_CONSOLE: u32 = 0x10;
        let arguments = self.sign_in().split_once(' ').map_or("", |(_, arguments)| arguments);
        std::process::Command::new("cmd")
            .raw_arg(format!("/D /S /C \"\"{}\" {arguments} || pause\"", path.display()))
            .creation_flags(NEW_CONSOLE)
            .spawn()
            .map(drop)
    }

    pub fn page(self) -> &'static str {
        match self {
            Self::ClaudeCode => "https://code.claude.com/docs/en/setup",
            Self::Codex => "https://developers.openai.com/codex/cli",
        }
    }

    /// The models it can be told to use; without one, the plan's own choice.
    pub fn models(self) -> &'static [&'static str] {
        match self {
            Self::ClaudeCode => &["opus", "sonnet", "haiku"],
            Self::Codex => &[],
        }
    }

    /// Where it is on this computer. A folder in `NAVI_PROGRAMS` comes first (for the tests).
    pub fn find(self) -> Option<PathBuf> {
        let home = directories::BaseDirs::new()?;
        let mut places: Vec<PathBuf> = std::env::var_os("NAVI_PROGRAMS").map(PathBuf::from).into_iter().collect();
        let only = !places.is_empty();
        if !only {
            places.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
            // An app opened from an icon may not have what a terminal has.
            places.push(home.home_dir().join(".local/bin"));
            places.push(home.config_dir().join("npm"));
            #[cfg(unix)]
            places.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        let paths = std::env::join_paths(places).ok()?;
        which::which_in(self.command(), Some(paths), home.home_dir()).ok()
    }

    /// Did the person sign in there? It asks the program, which answers from what it has here. Nothing if
    /// it did not answer: that says nothing of the account.
    pub async fn is_signed_in(self, path: &Path) -> Option<bool> {
        let mut command = quiet(path);
        match self {
            Self::ClaudeCode => command.args(["auth", "status"]),
            Self::Codex => command.args(["login", "status"]),
        };
        Running::finish(command, Duration::from_secs(20)).await.map(|(went_well, _)| went_well)
    }

    fn refused(self, said: &str) -> ChatError {
        let lower = said.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
        if has(&["hit your", "limit reached", "usage limit", "rate limit", "rate_limit", "out of credits"]) {
            ChatError::PlanOver { program: self, said: when_it_is_back(said) }
        } else if has(&["/login", "log in", "logged in", "login", "authentication", "unauthorized", "401", "sign in"]) {
            ChatError::SignedOut(self)
        } else if said.trim().is_empty() {
            ChatError::Other(format!("O {} fechou sem responder.", self.name()))
        } else {
            ChatError::Other(format!("{}: {}", self.name(), short(said)))
        }
    }
}

/// The person's own settings hold, and a project's do not: they may name programs to be run.
const ONLY_OF_THE_PERSON: [&str; 3] = ["--setting-sources", "user", "--strict-mcp-config"];

/// "You've hit your session limit · resets 3pm" is " Volta às 15h.", in the words of the person's language.
fn when_it_is_back(said: &str) -> String {
    let lower = said.to_lowercase();
    let after = ["resets at ", "resets in ", "resets ", "try again at ", "try again in "].iter().find_map(|word| {
        // The same place in both only while every letter is as long in small letters.
        lower.find(word).filter(|_| lower.len() == said.len()).and_then(|at| said.get(at + word.len()..))
    });
    let when = after.and_then(|after| after.lines().next()).unwrap_or_default().trim().trim_end_matches('.');
    if when.is_empty() {
        String::new()
    } else if let Some(hour) = as_a_clock_says(when) {
        format!(" Volta às {hour}.")
    } else {
        format!(" Volta: {}.", short(when))
    }
}

/// "3pm" and "3:30 PM (America/Recife)" are 15h and 15h30. Nothing when there is a day in it.
fn as_a_clock_says(when: &str) -> Option<String> {
    let when = when.split('(').next()?.trim().to_lowercase();
    let (time, later) = match (when.strip_suffix("am"), when.strip_suffix("pm")) {
        (Some(time), _) => (time, 0),
        (_, Some(time)) => (time, 12),
        _ => return None,
    };
    let (hour, minutes) = time.trim().split_once(':').unwrap_or((time.trim(), ""));
    let hour = hour.parse::<u32>().ok().filter(|hour| (1..=12).contains(hour))? % 12 + later;
    let whole = minutes.is_empty() || minutes == "00";
    Some(if whole {
        format!("{hour}h")
    } else {
        format!("{hour}h{}", minutes.parse::<u32>().ok().map(|m| format!("{m:02}"))?)
    })
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 240 { line } else { line.chars().take(240).chain(['…']).collect() }
}

/// A program that is here, and a folder for it to be in: an empty one, so that nothing of the person's
/// is taken for a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub program: Program,
    pub path: PathBuf,
    pub folder: PathBuf,
}

/// What it may do by itself, beside the tools Navi gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reach {
    /// Only talk.
    Talk,
    /// Read the files of this folder.
    Look { folder: PathBuf },
    /// Change them too. Codex runs commands there, shut in; Claude Code only `check`, which the person
    /// allowed, unless they want nothing asked (`alone`).
    Files { folder: PathBuf, alone: bool, check: String },
}

pub(crate) struct Asking<'a> {
    pub plan: &'a Plan,
    pub prompt: String,
    pub system: &'a str,
    pub model: &'a str,
    /// The conversation it is to go on with.
    pub thread: Option<&'a str>,
    pub reach: Reach,
    pub bridge: Option<&'a Bridge>,
    /// It may search the web by itself. It never opens an address of its own choice: an address can carry
    /// away what it knows.
    pub searches: bool,
    /// Files, in its folder.
    pub pictures: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Heard {
    Piece(String),
    /// Something it does by itself.
    Doing(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Answered {
    pub text: String,
    /// What it said at the very end, without what it said on the way.
    pub last: String,
    pub thread: Option<String>,
    pub tokens: [u64; 2],
}

/// What a Navi that ended badly left there: questions, pictures of windows. To be called when it opens.
pub fn tidy(folder: &Path) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if file.file_name().to_string_lossy().starts_with("navi-") {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// A file that is there only while someone holds it.
pub(crate) struct Passing(pub PathBuf);

impl Passing {
    pub fn write(folder: &Path, end: &str, bytes: &[u8]) -> std::io::Result<Self> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(folder)?;
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!("navi-{}-{number}{end}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path)?.write_all(bytes)?;
        Ok(Self(path))
    }
}

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Asks, and calls `heard` with what comes. Dropping the future ends the program.
pub(crate) async fn ask(asking: &Asking<'_>, heard: &mut (dyn FnMut(Heard) + Send)) -> Result<Answered, ChatError> {
    let program = asking.plan.program;
    let trouble = |error: std::io::Error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            return ChatError::NoProgram(program);
        }
        ChatError::Other(format!("Não consegui abrir o {}: {error}", program.name()))
    };
    let mut files = Vec::new();
    std::fs::create_dir_all(&asking.plan.folder).map_err(trouble)?;
    let mut command = quiet(&asking.plan.path);
    // With one of these around, it would leave the plan and charge a key.
    for variable in ["ANTHROPIC_AUTH_TOKEN", "CODEX_API_KEY", "CLAUDECODE"] {
        command.env_remove(variable);
    }
    let folder = match &asking.reach {
        Reach::Talk => &asking.plan.folder,
        Reach::Look { folder } | Reach::Files { folder, .. } => folder,
    };
    command.current_dir(folder);
    let mut prompt = String::new();
    match program {
        Program::ClaudeCode => {
            command.args(["-p", "--output-format", "stream-json", "--verbose", "--include-partial-messages"]);
            command.envs([
                ("MCP_TOOL_TIMEOUT", A_DAY),
                ("CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT", A_DAY),
                ("CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS", "0"),
                ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
            ]);
            if !asking.system.is_empty() {
                let file =
                    Passing::write(&asking.plan.folder, "-instrucoes.md", asking.system.as_bytes()).map_err(trouble)?;
                let flag =
                    if asking.reach == Reach::Talk { "--system-prompt-file" } else { "--append-system-prompt-file" };
                command.arg(flag).arg(&file.0);
                files.push(file);
            }
            match &asking.reach {
                Reach::Talk => {
                    // It reads only what is in its own folder: the pictures that go with a question.
                    let tools = if asking.searches { "Read,WebSearch" } else { "Read" };
                    let mut allowed = Vec::new();
                    if asking.searches {
                        allowed.push("WebSearch");
                    }
                    if asking.bridge.is_some() {
                        allowed.push("mcp__navi");
                    }
                    command.args(["--tools", tools]);
                    if !allowed.is_empty() {
                        command.args(["--allowedTools", &allowed.join(",")]);
                    }
                    command.args(["--permission-mode", "dontAsk", "--strict-mcp-config"]);
                }
                // Without a list of what is allowed, it reads in the folder and nowhere else.
                Reach::Look { .. } => {
                    command.args(["--tools", "Read,Grep,Glob", "--permission-mode", "dontAsk"]);
                    command.args(ONLY_OF_THE_PERSON);
                }
                Reach::Files { alone, check, .. } => {
                    // Not the ones that would take the work to another folder, or leave it for later.
                    let mut tools = "Read,Grep,Glob,Edit,Write,NotebookEdit,Bash,Task,Skill".to_owned();
                    let mut allowed = Vec::new();
                    if !check.is_empty() {
                        allowed.push(format!("Bash({check})"));
                    }
                    // To look things up, and not to open any address: one may take what it read away.
                    if asking.searches {
                        tools.push_str(",WebSearch");
                        allowed.push("WebSearch".to_owned());
                    }
                    command.args(["--tools", &tools]);
                    command.args(ONLY_OF_THE_PERSON);
                    command.args(["--permission-mode", if *alone { "bypassPermissions" } else { "acceptEdits" }]);
                    if !allowed.is_empty() && !*alone {
                        command.args(["--allowedTools", &allowed.join(",")]);
                    }
                }
            }
            if let Some(bridge) = asking.bridge {
                let config = json!({"mcpServers": {"navi": {
                    "type": "http", "url": bridge.address, "timeout": 86_400_000,
                    "headers": {"Authorization": format!("Bearer {}", bridge.password)},
                }}});
                let file =
                    Passing::write(&asking.plan.folder, "-mcp.json", config.to_string().as_bytes()).map_err(trouble)?;
                command.arg("--mcp-config").arg(&file.0);
                files.push(file);
            }
            if !asking.model.is_empty() {
                command.args(["--model", asking.model]);
            }
            if let Some(thread) = asking.thread {
                command.args(["--resume", thread]);
            }
            for picture in &asking.pictures {
                let _ = writeln!(prompt, "(A picture goes with this: read it at {})", picture.display());
            }
        }
        Program::Codex => {
            command.arg("exec");
            for picture in &asking.pictures {
                command.arg("-i").arg(picture);
            }
            command.args(["--json", "--skip-git-repo-check", "--sandbox"]);
            let changes = matches!(asking.reach, Reach::Files { .. });
            command.arg(if changes { "workspace-write" } else { "read-only" });
            command.arg("-C").arg(folder);
            let search = if asking.searches { "web_search=live" } else { "web_search=disabled" };
            command.args(["-c", "approval_policy=never", "-c", search]);
            if asking.reach == Reach::Talk {
                // Its sandbox keeps it from writing, not from reading the person's files.
                command.args(["-c", "features.shell_tool=false"]);
            }
            if let Some(bridge) = asking.bridge {
                command.env("NAVI_BRIDGE", &bridge.password);
                for setting in [
                    format!("mcp_servers.navi.url={}", bridge.address),
                    "mcp_servers.navi.bearer_token_env_var=NAVI_BRIDGE".to_owned(),
                    "mcp_servers.navi.tool_timeout_sec=86400".to_owned(),
                    "mcp_servers.navi.default_tools_approval_mode=approve".to_owned(),
                ] {
                    command.args(["-c", &setting]);
                }
            }
            if !asking.model.is_empty() {
                command.args(["-m", asking.model]);
            }
            match asking.thread {
                Some(thread) => {
                    command.args(["resume", thread]);
                }
                // It has no place for instructions but the conversation; it keeps them from there on.
                None if !asking.system.is_empty() => {
                    let _ = write!(prompt, "<instructions>\n{}\n</instructions>\n\n", asking.system);
                }
                None => {}
            }
            command.arg("-");
        }
    }
    prompt.push_str(&asking.prompt);

    let mut running = Running::start(command).map_err(trouble)?;
    let (stdin, stdout, stderr) = (running.0.stdin.take(), running.0.stdout.take(), running.0.stderr.take());
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) = (stdin, stdout, stderr) else {
        return Err(program.refused(""));
    };
    let telling = async move {
        // It may refuse before it has read it all: what it says of that is what counts.
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    };
    let complaining = async move {
        let mut said = Vec::new();
        let _ = (&mut stderr).take(64 * 1024).read_to_end(&mut said).await;
        // What is too long to keep still has to be read, or the program waits.
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        String::from_utf8_lossy(&said).into_owned()
    };
    let mut reader = Reader::default();
    let listening = async {
        let mut lines = BufReader::new(stdout).split(b'\n');
        while let Ok(Some(line)) = lines.next_segment().await {
            let Ok(line) = serde_json::from_slice::<Value>(&line) else { continue };
            match program {
                Program::ClaudeCode => reader.claude(&line, heard),
                Program::Codex => reader.codex(&line, heard),
            }
        }
    };
    let ((), complaint, ()) = tokio::join!(telling, complaining, listening);
    let _ = running.0.wait().await;
    drop(files);
    let Reader { answered, trouble, whole, .. } = reader;
    match trouble {
        Some(said) => Err(program.refused(&said)),
        None if !whole => {
            let last = complaint.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
            Err(program.refused(last))
        }
        None => Ok(answered),
    }
}

#[derive(Default)]
struct Reader {
    answered: Answered,
    /// The last message came in pieces: it is not said twice.
    in_pieces: bool,
    /// It said how it ended.
    whole: bool,
    trouble: Option<String>,
}

impl Reader {
    fn say(&mut self, text: &str, heard: &mut (dyn FnMut(Heard) + Send)) {
        self.answered.text.push_str(text);
        heard(Heard::Piece(text.to_owned()));
    }

    /// Between one paragraph of its and the next.
    fn breathe(&mut self, heard: &mut (dyn FnMut(Heard) + Send)) {
        if !self.answered.text.is_empty() {
            self.say("\n\n", heard);
        }
    }

    fn claude(&mut self, line: &Value, heard: &mut (dyn FnMut(Heard) + Send)) {
        if let Some(thread) = line["session_id"].as_str() {
            self.answered.thread = Some(thread.to_owned());
        }
        // What its helpers say is for it, not for the person.
        if line["parent_tool_use_id"].is_string() {
            return;
        }
        match line["type"].as_str().unwrap_or_default() {
            "stream_event" => {
                let event = &line["event"];
                match event["type"].as_str().unwrap_or_default() {
                    "message_start" => self.in_pieces = false,
                    "content_block_start" if event["content_block"]["type"] == "text" => self.breathe(heard),
                    "content_block_delta" => {
                        if let Some(text) = event["delta"]["text"].as_str() {
                            self.in_pieces = true;
                            self.say(text, heard);
                        }
                    }
                    _ => {}
                }
            }
            // What went wrong, as if it were an answer: the end says it again.
            "assistant" if line["error"].is_string() => {}
            "assistant" => {
                for part in line["message"]["content"].as_array().into_iter().flatten() {
                    match part["type"].as_str().unwrap_or_default() {
                        "text" if !self.in_pieces => {
                            self.breathe(heard);
                            self.say(part["text"].as_str().unwrap_or_default(), heard);
                        }
                        "tool_use" => {
                            let name = part["name"].as_str().unwrap_or_default();
                            // Navi's own tools have their own lines.
                            if !name.starts_with("mcp__navi") {
                                heard(Heard::Doing(doing(name, &part["input"])));
                            }
                        }
                        _ => {}
                    }
                }
            }
            "result" => {
                self.whole = true;
                let said = line["result"].as_str().unwrap_or_default();
                let of = |name: &str| line["usage"][name].as_u64().unwrap_or(0);
                let read = of("input_tokens") + of("cache_read_input_tokens") + of("cache_creation_input_tokens");
                self.answered.tokens = [read, of("output_tokens")];
                said.clone_into(&mut self.answered.last);
                if line["is_error"] == true {
                    let errors = line["errors"]
                        .as_array()
                        .map(|all| all.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
                    self.trouble = Some(if said.is_empty() { errors.unwrap_or_default() } else { said.to_owned() });
                } else if self.answered.text.trim().is_empty() && !said.is_empty() {
                    self.say(said, heard);
                }
            }
            _ => {}
        }
    }

    fn codex(&mut self, line: &Value, heard: &mut (dyn FnMut(Heard) + Send)) {
        let item = &line["item"];
        match line["type"].as_str().unwrap_or_default() {
            "thread.started" => self.answered.thread = line["thread_id"].as_str().map(str::to_owned),
            "item.started" => match item["type"].as_str().unwrap_or_default() {
                "command_execution" => {
                    heard(Heard::Doing(format!("Rodar {}", item["command"].as_str().unwrap_or_default())));
                }
                "web_search" => {
                    heard(Heard::Doing(format!("Pesquisar {}", item["query"].as_str().unwrap_or_default())))
                }
                "file_change" => heard(Heard::Doing("Mudar arquivos".to_owned())),
                "mcp_tool_call" if item["server"] != "navi" => {
                    heard(Heard::Doing(item["tool"].as_str().unwrap_or("Ferramenta").to_owned()));
                }
                _ => {}
            },
            "item.completed" if item["type"] == "agent_message" => {
                self.breathe(heard);
                let said = item["text"].as_str().unwrap_or_default();
                said.clone_into(&mut self.answered.last);
                self.say(said, heard);
            }
            "turn.completed" => {
                self.whole = true;
                let of = |name: &str| line["usage"][name].as_u64().unwrap_or(0);
                self.answered.tokens = [of("input_tokens"), of("output_tokens")];
            }
            "turn.failed" => self.trouble = Some(line["error"]["message"].as_str().unwrap_or_default().to_owned()),
            _ => {}
        }
    }
}

/// What it does by itself, for the person.
fn doing(tool: &str, input: &Value) -> String {
    let of = |name: &str| input[name].as_str().unwrap_or_default();
    match tool {
        "WebSearch" => format!("Pesquisar: {}", of("query")),
        "WebFetch" => format!("Ler {}", crate::tools::internet::host(of("url"))),
        "Bash" | "PowerShell" => format!("Rodar {}", of("command")),
        "Read" => format!("Ler {}", of("file_path")),
        "Edit" | "Write" => format!("Mudar {}", of("file_path")),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_it_is_back_is_told_as_a_clock_does_here() {
        for (said, back) in [
            ("You've hit your session limit · resets 3pm", " Volta às 15h."),
            ("You've hit your limit · resets 12:30 AM (America/Recife).", " Volta às 0h30."),
            ("limit reached, resets 12pm", " Volta às 12h."),
            ("weekly limit · resets Jan 3, 3pm", " Volta: Jan 3, 3pm."),
            ("try again in 2h 5m.", " Volta: 2h 5m."),
            ("no more", ""),
        ] {
            assert_eq!(when_it_is_back(said), back, "{said}");
        }
    }
}
