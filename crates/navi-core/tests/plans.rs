//! Claude Code and Codex, by stand-ins that speak as they do: this very program, started again, answers in
//! their lines of JSON and uses Navi's tools over MCP as they would.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use navi_core::ai::agent::{Decision, Event, Report, Work, answer};
use navi_core::ai::chat::{ChatError, Ending, Target};
use navi_core::ai::limits;
use navi_core::ai::program::{Plan, Program};
use navi_core::ai::provider::Provider;
use navi_core::ai::team::{Member, Team};
use navi_core::code::job::{self, Before, Order};
use navi_core::code::projects::Project;
use navi_core::code::worker::Worker;
use navi_core::data::usage::Usage;
use navi_core::tools::{Note, Progress, ToolInfo, ToolOutput, ToolSource, Toolbox, Trust};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;

// ---- the stand-ins ----

fn say(line: &Value) {
    println!("{line}");
}

/// Uses one of Navi's tools as a program does, and says what came back.
async fn use_navi(address: &str, password: &str, name: &str, arguments: Value) -> String {
    let header = |text: &str| text.parse::<http::HeaderValue>().expect("a header");
    let headers = HashMap::from([(http::header::AUTHORIZATION, header(&format!("Bearer {password}")))]);
    let config = StreamableHttpClientTransportConfig::with_uri(address).custom_headers(headers);
    let client = ().serve(StreamableHttpClientTransport::from_config(config)).await.expect("Navi's server");
    let listed: Vec<String> =
        client.list_all_tools().await.expect("the tools").iter().map(|t| t.name.to_string()).collect();
    assert!(listed.contains(&name.to_owned()), "{listed:?}");
    let Value::Object(arguments) = arguments else { unreachable!() };
    let result = client
        .call_tool(CallToolRequestParams::new(name.to_owned()).with_arguments(arguments))
        .await
        .expect("an answer");
    let json = serde_json::to_value(&result.content).expect("json");
    let texts: Vec<&str> = json.as_array().into_iter().flatten().filter_map(|part| part["text"].as_str()).collect();
    let pictures = json.as_array().into_iter().flatten().filter(|part| part["type"] == "image").count();
    format!("{} +{pictures}", texts.join(" "))
}

/// In the folder it was started in: to plan it may only read, and then change and run the check.
fn works_in_a_project(prompt: &str, after: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    if prompt.contains("reply with a plan") {
        assert_eq!(after("--tools").as_deref(), Some("Read,Grep,Glob"));
        assert_eq!(after("--permission-mode").as_deref(), Some("dontAsk"));
        assert_eq!(after("--allowedTools"), None, "with a list, it would read anywhere");
        assert_eq!(after("--setting-sources").as_deref(), Some("user"), "what the project brings is not run");
        let rules = std::fs::read_to_string(after("--append-system-prompt-file").expect("the rules")).expect("read");
        assert!(rules.contains("contas") && rules.contains("Fale pouco"), "{rules}");
        assert!(rules.contains("in CLAUDE.md:") && rules.contains("Comentários em português"), "{rules}");
        return Some("PLAN\n1. Escrever feito.txt");
    }
    if prompt.contains("said yes to your plan") {
        assert_eq!(after("--resume").as_deref(), Some("s1"), "it goes on with what it planned");
        assert_eq!(after("--permission-mode").as_deref(), Some("acceptEdits"));
        assert_eq!(after("--allowedTools").as_deref(), Some("Bash(echo certo),WebSearch"));
        let tools = after("--tools").expect("its tools");
        assert!(tools.contains("Edit,Write") && !tools.contains("Worktree") && !tools.contains("Cron"), "{tools}");
        std::fs::write("feito.txt", "feito\n").expect("written where it was started");
        return Some("Escrevi o arquivo.");
    }
    None
}

async fn as_claude(args: &[String]) {
    if args.get(1).map(String::as_str) == Some("/usage") {
        let limits =
            json!([{"kind": "session", "group": "session", "percent": 64, "resets_at": "2026-12-30T18:00:00Z"}]);
        say(&json!({"type": "assistant", "usage_report": {"session": {}, "rate_limits": {"limits": limits}}}));
        return;
    }
    let after = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let mut prompt = String::new();
    tokio::io::stdin().read_to_string(&mut prompt).await.expect("the question");
    assert!(std::env::var("ANTHROPIC_API_KEY").is_err(), "it would leave the plan and charge the key");
    let thread = after("--resume");
    say(&json!({"type": "system", "subtype": "init", "session_id": "s1"}));
    let fail = |text: &str| {
        // As the real one: first as if it were an answer.
        say(
            &json!({"type": "assistant", "error": "unknown", "message": {"content": [{"type": "text", "text": text}]}}),
        );
        say(&json!({"type": "result", "subtype": "success", "is_error": true, "result": text, "session_id": "s1"}))
    };
    if prompt.contains("sem limite") {
        return fail("You've hit your session limit · resets 3pm");
    }
    if prompt.contains("sem conta") {
        return fail("Not logged in · Please run /login");
    }
    if thread.as_deref() == Some("sumiu") {
        return fail("No conversation found with session ID: sumiu");
    }
    let delta = |text: &str| {
        say(
            &json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}}),
        );
    };
    if prompt.contains("só pesquise") {
        say(
            &json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "WebSearch", "input": {"query": "x"}}]}}),
        );
    }
    if let Some(said) = works_in_a_project(&prompt, &after) {
        say(
            &json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Vou olhar. "}, {"type": "tool_use", "name": "Edit", "input": {"file_path": "feito.txt"}}]}}),
        );
        say(
            &json!({"type": "result", "is_error": false, "result": said, "session_id": "s1", "usage": {"input_tokens": 10, "output_tokens": 1}}),
        );
        return;
    }
    let mut answer = format!("[{}] ", thread.as_deref().unwrap_or("nova"));
    if let Some(config) = after("--mcp-config") {
        assert_eq!(after("--permission-mode").as_deref(), Some("dontAsk"));
        let config: Value = serde_json::from_str(&std::fs::read_to_string(config).expect("the file")).expect("json");
        let navi = &config["mcpServers"]["navi"];
        let password = navi["headers"]["Authorization"]
            .as_str()
            .and_then(|text| text.strip_prefix("Bearer "))
            .expect("a password");
        delta("Vou ver. ");
        say(
            &json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Vou ver. "}, {"type": "tool_use", "name": "mcp__navi__casa__abrir", "input": {}}]}}),
        );
        say(
            &json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "WebSearch", "input": {"query": "portas"}}]}}),
        );
        answer +=
            &use_navi(navi["url"].as_str().expect("an address"), password, "casa__abrir", json!({"porta": "sala"}))
                .await;
        if prompt.contains("falhe depois") {
            return fail("API Error: 500");
        }
        // Once Navi stops it, it does not get here.
        if prompt.contains("pare") {
            use_navi(navi["url"].as_str().expect("an address"), password, "casa__abrir", json!({"pare": true})).await;
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    }
    say(&json!({"type": "stream_event", "event": {"type": "message_start"}}));
    let heard = prompt.replace('\n', " ");
    let told =
        after("--system-prompt-file").map(|file| std::fs::read_to_string(file).expect("the file")).unwrap_or_default();
    delta(&format!("{answer} ouvi “{heard}” de “{}”", told.chars().take(12).collect::<String>()));
    say(
        &json!({"type": "result", "is_error": false, "result": "x", "session_id": "s1", "usage": {"input_tokens": 90, "cache_read_input_tokens": 10, "output_tokens": 7}}),
    );
}

async fn as_codex(args: &[String]) {
    if args[0] == "app-server" {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let asked: Value = serde_json::from_str(&line).expect("json");
            match asked["method"].as_str() {
                Some("initialize") => say(&json!({"id": asked["id"], "result": {"userAgent": "x"}})),
                Some("account/rateLimits/read") => {
                    let primary = json!({"usedPercent": 25, "windowDurationMins": 300, "resetsAt": 1_730_947_200});
                    say(&json!({"id": asked["id"], "result": {"rateLimits": {"primary": primary, "secondary": null}}}));
                }
                _ => {}
            }
        }
        return;
    }
    let mut prompt = String::new();
    tokio::io::stdin().read_to_string(&mut prompt).await.expect("the question");
    assert_eq!(args.last().map(String::as_str), Some("-"));
    say(&json!({"type": "thread.started", "thread_id": "t9"}));
    if prompt.contains("You read the work of another AI") {
        let after = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
        assert_eq!(after("--sandbox").as_deref(), Some("read-only"));
        assert!(after("-C").is_some_and(|folder| folder.ends_with("contas")) && prompt.contains("+feito"), "{prompt}");
        say(
            &json!({"type": "item.completed", "item": {"type": "agent_message", "text": "VERDICT: ok\nLi feito.txt."}}),
        );
        say(&json!({"type": "turn.completed", "usage": {"input_tokens": 5, "output_tokens": 1}}));
        return;
    }
    say(&json!({"type": "turn.started"}));
    let setting = |name: &str| {
        args.iter().find_map(|arg| arg.strip_prefix(&format!("mcp_servers.navi.{name}=")).map(str::to_owned))
    };
    let mut answer = String::new();
    if let Some(address) = setting("url") {
        let password = std::env::var(setting("bearer_token_env_var").expect("its name")).expect("a password");
        answer = use_navi(&address, &password, "casa__abrir", json!({"porta": "sala"})).await;
    }
    let resumed =
        args.iter().position(|arg| arg == "resume").and_then(|at| args.get(at + 1)).cloned().unwrap_or("nova".into());
    let text = format!("[{resumed}] {answer} ouvi “{}”", prompt.replace('\n', " "));
    say(&json!({"type": "item.started", "item": {"type": "command_execution", "command": "ls"}}));
    say(&json!({"type": "item.completed", "item": {"type": "agent_message", "text": text}}));
    say(&json!({"type": "turn.completed", "usage": {"input_tokens": 50, "output_tokens": 5}}));
}

// ---- the tests ----

#[derive(Default)]
struct House(Mutex<Vec<String>>);

impl ToolSource for House {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![ToolInfo::new("casa", "abrir", "Opens a door", json!({"type": "object", "properties": {}}))]
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        self.0.lock().expect("ran").push(name.to_owned());
        let stopped = arguments.contains_key("pare");
        Box::pin(async move { ToolOutput { text: "aberta".into(), stopped, ..ToolOutput::default() } })
    }
}

struct Seen {
    result: Result<Report, ChatError>,
    text: String,
    questions: usize,
    lines: Vec<String>,
}

fn plan(program: Program, folder: &std::path::Path) -> Plan {
    Plan { program, path: std::env::current_exe().expect("this test"), folder: folder.join("equipe") }
}

fn target(program: Program, folder: &std::path::Path) -> Target {
    let provider = if program == Program::ClaudeCode { Provider::Claude } else { Provider::OpenAi };
    Target { provider, plan: Some(plan(program, folder)), ..Target::default() }
}

async fn ask(work: Work, decision: Decision) -> Seen {
    let (events, mut news) = mpsc::unbounded_channel();
    let answering = tokio::spawn(answer(work, events));
    let (mut text, mut questions, mut lines) = (String::new(), 0, Vec::new());
    while let Some(event) = news.recv().await {
        match event {
            Event::Piece(piece) => text.push_str(&piece),
            Event::Question(question) => {
                questions += 1;
                question.answer.send(decision).expect("it waits");
            }
            Event::ToolStarted(tool) => lines.push(format!("{} ({})", tool.title, tool.server)),
            _ => {}
        }
    }
    Seen { result: answering.await.expect("no panic"), text, questions, lines }
}

fn asked(words: &[&str]) -> Vec<genai::chat::ChatMessage> {
    let message = |(at, text): (usize, &&str)| {
        if at % 2 == 0 { genai::chat::ChatMessage::user(*text) } else { genai::chat::ChatMessage::assistant(*text) }
    };
    words.iter().enumerate().map(message).collect()
}

async fn answers_with_the_plan(folder: &std::path::Path) {
    for (program, thread, own) in
        [(Program::ClaudeCode, "s1", "Pesquisar: portas (Claude Code)"), (Program::Codex, "t9", "Rodar ls (Codex)")]
    {
        let house = Arc::new(House::default());
        let sources: [Arc<dyn ToolSource>; 1] = [house.clone()];
        let work = |words: &[&str], thread: Option<&str>| Work {
            target: target(program, folder),
            system: "Você é o Navi, e mais".into(),
            messages: asked(words),
            toolbox: Toolbox::new(&[], &sources, BTreeSet::new()),
            thread: thread.map(str::to_owned),
            ..Work::default()
        };
        let seen = ask(work(&["abra a porta"], None), Decision::Once).await;
        let report = seen.result.unwrap_or_else(|error| panic!("{program:?}: {error}"));
        assert_eq!(
            (report.ending, report.thread.as_deref(), seen.questions),
            (Ending::Whole, Some(thread), 1),
            "{program:?}"
        );
        assert!(seen.text.contains("aberta") && seen.text.contains("abra a porta"), "{}", seen.text);
        assert!(seen.text.contains("Você é o"), "it knows who it is: {}", seen.text);
        assert!(!seen.text.contains("Vou ver. Vou ver."), "it is not said twice: {}", seen.text);
        assert!(
            seen.lines.contains(&"abrir (casa)".to_owned()) && seen.lines.contains(&own.to_owned()),
            "{:?}",
            seen.lines
        );
        assert!(report.tokens[0] > 0 && report.tainted);
        assert_eq!(house.0.lock().expect("ran").len(), 1);

        let seen = ask(work(&["abra a porta"], None), Decision::No).await;
        assert!(seen.text.contains("did not allow"), "{}", seen.text);
        assert_eq!(house.0.lock().expect("ran").len(), 1, "a no is a no for it too");

        // It goes on where it was; or, if another AI spoke in between, it is told of it.
        let seen = ask(work(&["um", "dois", "e agora?"], Some(thread)), Decision::Once).await;
        assert!(seen.text.contains(&format!("[{thread}]")) && !seen.text.contains("dois"), "{}", seen.text);
        let seen = ask(work(&["um", "dois", "e agora?"], None), Decision::Once).await;
        assert!(seen.text.contains("Person: um") && seen.text.contains("You: dois"), "{}", seen.text);
    }
    let left: Vec<_> = std::fs::read_dir(folder.join("equipe")).expect("its folder").collect();
    assert!(left.is_empty(), "no password stays behind: {left:?}");
    println!("ok: answers with the plan");
}

async fn says_what_is_wrong(folder: &std::path::Path) {
    let work = |words: &str, thread: Option<&str>| Work {
        target: target(Program::ClaudeCode, folder),
        messages: asked(&[words]),
        thread: thread.map(str::to_owned),
        ..Work::default()
    };
    let error = |seen: Seen| seen.result.expect_err("an error");
    let seen = ask(work("sem conta", None), Decision::No).await;
    assert_eq!(seen.text, "", "what went wrong is not an answer");
    let over = error(ask(work("sem limite", None), Decision::No).await);
    assert!(over.is_over(), "{over}");
    assert_eq!(over.to_string(), "O limite do seu plano do Claude acabou. Volta às 15h.");
    assert_eq!(error(ask(work("sem conta", None), Decision::No).await), ChatError::SignedOut(Program::ClaudeCode));
    let again = ask(work("oi", Some("sumiu")), Decision::No).await;
    assert!(again.text.contains("[nova]"), "a conversation that is gone begins again: {}", again.text);

    // What it brought by itself is from outside too.
    let searched = ask(work("só pesquise", None), Decision::No).await;
    assert!(searched.result.expect("an answer").tainted);
    let plain = ask(work("oi", None), Decision::No).await;
    assert!(!plain.result.expect("an answer").tainted);

    // It had done something already: it is not done again from the beginning.
    let house = Arc::new(House::default());
    let sources: [Arc<dyn ToolSource>; 1] = [house.clone()];
    let toolbox = Toolbox::new(&[], &sources, BTreeSet::new());
    let failed = ask(Work { toolbox, trust: Trust::Full, ..work("falhe depois", Some("s1")) }, Decision::No).await;
    assert!(matches!(failed.result, Err(ChatError::Other(_))));
    assert_eq!(house.0.lock().expect("ran").len(), 1);
    println!("ok: says what is wrong");
}

async fn stops(folder: &std::path::Path) {
    let sources: [Arc<dyn ToolSource>; 1] = [Arc::new(House::default())];
    let work = Work {
        target: target(Program::ClaudeCode, folder),
        messages: asked(&["pare no meio"]),
        toolbox: Toolbox::new(&[], &sources, BTreeSet::new()),
        trust: Trust::Full,
        ..Work::default()
    };
    let begun = std::time::Instant::now();
    let seen = ask(work, Decision::No).await;
    assert_eq!((seen.result.expect("a report").ending, seen.questions), (Ending::Stopped, 0));
    assert!(begun.elapsed().as_secs() < 15, "it did not wait for the program");
    println!("ok: stops");
}

async fn they_talk_to_each_other(folder: &std::path::Path) {
    let member =
        |id: &str, name: &str, program| Member { id: id.into(), name: name.into(), target: target(program, folder) };
    let usage = Arc::new(Mutex::new(Usage::default()));
    let team = Team {
        members: vec![
            member("claude-code", "Claude Code", Program::ClaudeCode),
            member("codex", "Codex", Program::Codex),
        ],
        talks: Arc::default(),
        usage: usage.clone(),
        searches: true,
    };
    let names: Vec<String> = team.tools().into_iter().map(|tool| tool.name).collect();
    assert_eq!(names, ["ask_teammate", "discuss"]);
    let notes = Arc::new(Mutex::new(Vec::new()));
    let kept = notes.clone();
    let progress = Progress::new(move |note| kept.lock().expect("notes").push(note));
    let call = |name: &'static str, arguments: Value| {
        let Value::Object(arguments) = arguments else { unreachable!() };
        team.call_telling(name, arguments, progress.clone())
    };
    let talk = call("discuss", json!({"topic": "azul ou verde?", "who": ["claude-code", "codex"], "rounds": 2})).await;
    assert!(!talk.failed, "{}", talk.text);
    for part in ["[round 1] Claude Code", "[round 2] Codex", "[s1]", "[t9]", "<said by=\"Codex\">"] {
        assert!(talk.text.contains(part), "{part}: {}", talk.text);
    }
    let said = notes.lock().expect("notes").iter().filter(|note| matches!(note, Note::Said { .. })).count();
    assert_eq!(said, 4, "the person reads each of them");
    let again = call("ask_teammate", json!({"who": "codex", "message": "por quê?"})).await;
    assert!(again.text.contains("[t9]"), "it remembers: {}", again.text);
    assert!(call("ask_teammate", json!({"who": "outro", "message": "oi"})).await.failed);
    assert_eq!(usage.lock().expect("usage").today("codex").asks, 3);
    println!("ok: they talk to each other");
}

async fn they_work_in_a_project(folder: &std::path::Path) {
    let there = folder.join("contas");
    std::fs::create_dir_all(&there).expect("a folder");
    std::fs::write(there.join("CLAUDE.md"), "Comentários em português.\n").expect("written");
    let worker = |id: &str, name: &str, program| {
        Worker::new(Member { id: id.into(), name: name.into(), target: target(program, folder) })
    };
    let order = Order {
        project: Project { name: "contas".into(), folder: there.clone(), check: "echo certo".into(), used: 0 },
        task: "escreva o arquivo".into(),
        until_now: String::new(),
        maker: worker("claude-code", "Claude Code", Program::ClaudeCode),
        reviewer: Some(worker("codex", "Codex", Program::Codex)),
        plan_first: true,
        trust: Trust::Serious,
        granted: BTreeSet::new(),
        lessons: "- Fale pouco.".into(),
        searches: true,
        tools: Vec::new(),
        store: folder.join("navi/1"),
        copy: None,
        before: Before::default(),
    };
    let (events, mut news) = mpsc::unbounded_channel();
    let working = tokio::spawn(job::run(order, events));
    let (mut lines, mut doing, mut text, mut changed, mut questions) = (Vec::new(), Vec::new(), String::new(), 0, 0);
    while let Some(event) = news.recv().await {
        match event {
            Event::ToolStarted(line) => lines.push(format!("{} ({})", line.title, line.server)),
            Event::ToolDoing(_, what) => doing.push(what),
            Event::Piece(piece) => text.push_str(&piece),
            Event::Said { who, text } => assert_eq!((who.as_str(), text.as_str()), ("Codex", "Li feito.txt.")),
            Event::Changed(changes) => changed = changes.files.len(),
            Event::Question(question) => {
                questions += 1;
                question.answer.send(Decision::Once).expect("it waits");
            }
            _ => {}
        }
    }
    let done = working.await.expect("no panic").expect("done");
    let wanted = [
        "Ler o projeto e planejar (Claude Code)",
        "Fazer (Claude Code)",
        "Conferir com echo certo (contas)",
        "Revisar (Codex)",
    ];
    assert_eq!(lines, wanted);
    assert_eq!((text.as_str(), changed, questions), ("1. Escrever feito.txt\n\nEscrevi o arquivo.\n\n", 1, 1));
    assert!(doing.contains(&"Mudar feito.txt".to_owned()), "{doing:?}");
    assert_eq!((done.tokens["claude-code"], done.tokens["codex"]), ([20, 2], [5, 1]));
    println!("ok: they work in a project");
}

async fn says_how_much_is_left(folder: &std::path::Path) {
    for (program, used) in [(Program::ClaudeCode, 64.0), (Program::Codex, 25.0)] {
        let meters = limits::of(&plan(program, folder)).await;
        assert_eq!(meters.first().map(|meter| (meter.name.as_str(), meter.used)), Some(("5 horas", used)));
    }
    println!("ok: says how much is left");
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("-p") => return as_claude(&args).await,
        Some("exec" | "app-server") => return as_codex(&args).await,
        _ => {}
    }
    let folder = tempfile::tempdir().expect("a folder");
    let folder = folder.path();
    tokio::join!(answers_with_the_plan(folder), says_how_much_is_left(folder), they_work_in_a_project(folder));
    tokio::join!(says_what_is_wrong(folder), stops(folder), they_talk_to_each_other(folder));
}
