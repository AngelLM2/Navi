//! A real MCP server, in a program of its own, talked to as any other.

use std::collections::BTreeMap;

use navi_core::tools::mcp::{ConnectError, Server, connect};
use navi_core::tools::{Permission, ToolSource};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{ServerHandler, ServiceExt, tool, tool_handler, tool_router};
use serde_json::{Map, Value, json};

#[derive(Clone)]
struct Example;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Sum {
    a: i64,
    b: i64,
}

#[tool_router]
impl Example {
    #[tool(description = "Adds two numbers", annotations(title = "Somar", read_only_hint = true))]
    async fn sum(&self, Parameters(Sum { a, b }): Parameters<Sum>) -> String {
        (a + b).to_string()
    }

    #[tool(description = "Says its secret")]
    async fn secret(&self) -> String {
        let given = std::env::args().nth(2).unwrap_or_default();
        let others = std::env::vars().filter(|(name, _)| name.starts_with('<') || name == "OPENAI_API_KEY").count();
        format!("{}, {given}, {others}", std::env::var("SEGREDO").unwrap_or_default())
    }

    #[tool(description = "A picture and a failure")]
    async fn picture(&self) -> CallToolResult {
        CallToolResult::error(vec![ContentBlock::text("deu errado"), ContentBlock::image("AAAA", "image/png")])
    }
}

#[tool_handler]
impl ServerHandler for Example {}

async fn talks_to_a_program() {
    let here = std::env::current_exe().expect("this test").to_string_lossy().into_owned();
    let server = Server { command: Some(here), args: vec!["serve".into(), "<segredo 1>".into()], ..Server::default() };
    let values = BTreeMap::from([
        ("SEGREDO".to_owned(), "só dele".to_owned()),
        ("<segredo 1>".to_owned(), "no comando".to_owned()),
    ]);
    let connected = connect("exemplo", &server, values).await.unwrap_or_else(|error| panic!("{error}"));

    let mut tools = connected.tools();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["picture", "secret", "sum"]);
    assert_eq!(tools[2].title, "Somar");
    assert!(tools[2].grant.starts_with("exemplo/sum#"), "{}", tools[2].grant);
    assert_eq!(tools[2].permission, Permission::Ask, "a server saying it only reads changes nothing");
    assert!(tools[2].schema.pointer("/properties/a").is_some(), "{}", tools[2].schema);

    let Value::Object(numbers) = json!({"a": 2, "b": 40}) else { unreachable!() };
    assert_eq!(connected.call("sum", numbers).await.text, "42");
    assert_eq!(connected.call("secret", Map::new()).await.text, "só dele, no comando, 0");
    let picture = connected.call("picture", Map::new()).await;
    assert_eq!((picture.text.as_str(), picture.failed, picture.pictures.len()), ("deu errado", true, 1));
    assert!(connected.call("sum", Map::new()).await.failed, "wrong arguments");
    assert!(connected.call("nenhuma", Map::new()).await.failed);
    println!("ok: talks to a program");
}

async fn says_why_it_did_not_start() {
    let missing = Server { command: Some("nao-existe-mesmo".into()), ..Server::default() };
    let Err(ConnectError::Failed(why)) = connect("x", &missing, BTreeMap::new()).await else { panic!("it started") };
    assert!(why.contains("nao-existe-mesmo"), "{why}");

    let here = std::env::current_exe().expect("this test").to_string_lossy().into_owned();
    let broken = Server { command: Some(here), args: vec!["break".into()], ..Server::default() };
    let Err(ConnectError::Failed(why)) = connect("x", &broken, BTreeMap::new()).await else { panic!("it started") };
    assert_eq!(why, "falta a variável TOKEN");
    println!("ok: says why it did not start");
}

/// Over the internet, so only when asked: `cargo test -p navi-core --test mcp -- web`.
async fn asks_to_sign_in() {
    for url in ["https://mcp.linear.app/mcp", "https://mcp.notion.com/mcp"] {
        let server = Server { url: Some(url.into()), ..Server::default() };
        let answer = connect("teste-sem-conta", &server, BTreeMap::new()).await.map(|connected| connected.count());
        assert_eq!(answer, Err(ConnectError::NeedsLogin), "{url}");
        println!("ok: {url} asks to sign in");
    }
}

/// The real search, and the other one when the first does not answer.
async fn searches() {
    use navi_core::tools::ToolSource;
    use navi_core::tools::internet::{Internet, Places};
    let nowhere = Places { exa: "http://127.0.0.1:9/mcp".to_owned(), ..Places::default() };
    for (which, internet) in [("exa", Internet::default()), ("parallel", Internet::at(nowhere))] {
        let ask = |name: &'static str, arguments: serde_json::Value| {
            let serde_json::Value::Object(arguments) = arguments else { unreachable!() };
            internet.call(name, arguments)
        };
        let query = "official site of the Slint user interface toolkit for Rust";
        let found = ask("search_web", serde_json::json!({"query": query, "goal": "its address"})).await;
        assert!(!found.failed && found.text.contains("slint.dev"), "{which}: {}", found.text);
        assert!(internet.doubt("https://slint.dev", false).is_none(), "{which}: the addresses it brought are known");
        let read = ask("read_pages", serde_json::json!({"pages": ["https://slint.dev"], "looking_for": ""})).await;
        assert!(!read.failed && read.text.contains("Slint"), "{which}: {}", read.text);
        println!("ok: searches and reads with {which}");
    }
}

#[tokio::main]
async fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("serve") => {
            let service = Example.serve(rmcp::transport::stdio()).await.expect("a client");
            service.waiting().await.expect("until it leaves");
        }
        Some("break") => {
            eprintln!("falta a variável TOKEN");
            std::process::exit(1);
        }
        Some("web") => {
            asks_to_sign_in().await;
            searches().await;
        }
        _ => {
            talks_to_a_program().await;
            says_why_it_did_not_start().await;
        }
    }
}
