//! MCP servers: reading how to reach one from whatever its page tells to paste, connecting, and using
//! its tools.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use rmcp::model::{CallToolRequestParams, ContentBlock, ResourceContents};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ServiceError, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::ai::provider::Provider;
use crate::tools::login;
use crate::tools::{Picture, ToolInfo, ToolOutput, ToolSource};

/// The first time, `npx` and `uvx` download the server before it answers.
const LONGEST_START: Duration = Duration::from_secs(120);

/// How to reach a server. Values that may be secret (its environment, its headers) are not here: only
/// their names, and `secrets` has the values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    /// A program of this computer...
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// ...or an address on the web.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The names of its secrets: environment variables of a program, headers of an address.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

impl Server {
    /// What the person reads before trusting it: exactly what will run or be reached.
    pub fn summary(&self) -> String {
        match (&self.url, &self.command) {
            (Some(url), _) => url.clone(),
            (None, Some(command)) => {
                std::iter::once(command).chain(&self.args).map(|part| quoted(part)).collect::<Vec<_>>().join(" ")
            }
            (None, None) => String::new(),
        }
    }
}

fn quoted(part: &str) -> String {
    if part.is_empty() || part.contains(char::is_whitespace) { format!("\"{part}\"") } else { part.to_owned() }
}

/// In the place of a secret, in a command or an address. The safe has the value under this very name.
fn hidden(number: usize) -> String {
    format!("<segredo {number}>")
}

/// Takes what looks like a secret out of the command's arguments and the address, into `values`. When in
/// doubt it is one: hiding too much only makes the settings less readable.
fn hide_secrets(server: &mut Server, values: &mut BTreeMap<String, String>) {
    let mut hide = |secret: &str| {
        let name = hidden(values.len() + 1);
        values.insert(name.clone(), secret.to_owned());
        name
    };
    let mut after_secret_flag = false;
    for arg in &mut server.args {
        let is_flag = arg.starts_with('-');
        let (before, value) = match arg.split_once(['=', ':']) {
            Some((name, value)) if !name.contains("//") && !value.starts_with("//") && name.len() > 1 => (name, value),
            _ => ("", arg.as_str()),
        };
        if after_secret_flag && !is_flag {
            // `-e NAME=value`, `--header "Name: value"`: the name is no secret.
            let kept = if before.is_empty() { "" } else { &arg[..=before.len()] };
            *arg = format!("{kept}{}", hide(value.trim_start()));
            after_secret_flag = false;
            continue;
        }
        after_secret_flag =
            is_flag && !arg.contains('=') && (names_a_secret(arg) || matches!(arg.as_str(), "-e" | "--env" | "-H"));
        if after_secret_flag {
            continue;
        }
        if !before.is_empty() && !value.is_empty() && (names_a_secret(before) || looks_secret(value)) {
            *arg = format!("{}{}", &arg[..=before.len()], hide(value.trim_start()));
        } else if looks_secret(arg) {
            *arg = hide(arg);
        }
    }
    if let Some(url) = &mut server.url {
        let (address, query) = match url.split_once('?') {
            Some((address, query)) => (address.to_owned(), Some(query.to_owned())),
            None => (url.clone(), None),
        };
        let mut parts: Vec<String> = address.split('/').map(str::to_owned).collect();
        // Some addresses carry the key as one of their folders.
        for part in parts.iter_mut().skip(3).filter(|part| looks_secret(part)) {
            *part = hide(part);
        }
        *url = parts.join("/");
        if let Some(query) = query.filter(|query| !query.is_empty()) {
            *url = format!("{url}?{}", hide(&query));
        }
    }
}

fn names_a_secret(name: &str) -> bool {
    const ANYWHERE: [&str; 9] =
        ["token", "secret", "senha", "password", "passwd", "credential", "cookie", "bearer", "apikey"];
    // Too short to look for inside other words: "path" has "pat".
    const WHOLE: [&str; 8] = ["key", "keys", "auth", "authorization", "pat", "pwd", "header", "headers"];
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| WHOLE.contains(&word) || ANYWHERE.iter().any(|sign| word.contains(sign)))
}

/// A password inside an address, or a long run of letters and numbers that is no word nor package.
fn looks_secret(text: &str) -> bool {
    let has_password =
        text.split_once("://").is_some_and(|(_, rest)| rest.split('/').next().is_some_and(|host| host.contains('@')));
    let long = text.len() >= 20
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '~' | '+' | '='));
    let mixed = text.chars().any(|c| c.is_ascii_digit()) && text.chars().any(|c| c.is_ascii_alphabetic());
    has_password
        || text.to_lowercase().contains("bearer ")
        || (long && mixed && !text.starts_with('-') && !text.contains("--"))
}

/// The way to the server with its secrets back in place.
fn with_secrets(server: &Server, values: &BTreeMap<String, String>) -> Server {
    let fill = |text: &String| {
        values
            .iter()
            .filter(|(name, _)| name.starts_with('<'))
            .fold(text.clone(), |text, (name, value)| text.replace(name, value))
    };
    Server { args: server.args.iter().map(fill).collect(), url: server.url.as_ref().map(fill), ..server.clone() }
}

/// A server as pasted, with its secrets still in hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pasted {
    pub name: String,
    pub server: Server,
    pub values: BTreeMap<String, String>,
}

/// Takes what a server's page gives: an address, a command, or the JSON of Claude Desktop, Cursor and
/// VS Code.
pub fn read_pasted(text: &str) -> Result<Vec<Pasted>, String> {
    let mut found = read(text)?;
    for pasted in &mut found {
        hide_secrets(&mut pasted.server, &mut pasted.values);
        pasted.server.secrets = pasted.values.keys().cloned().collect();
    }
    Ok(found)
}

fn read(text: &str) -> Result<Vec<Pasted>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Cole o endereço, o comando ou o JSON do servidor.".to_owned());
    }
    if text.starts_with('{') || text.starts_with('"') {
        return read_json(text);
    }
    if text.starts_with("https://") || text.starts_with("http://") {
        check_address(text)?;
        let server = Server { url: Some(text.to_owned()), ..Server::default() };
        return Ok(vec![Pasted { name: name_of_address(text), server, values: BTreeMap::new() }]);
    }
    let mut parts = split_command(text)?.into_iter();
    let command = parts.next().unwrap_or_default();
    let args: Vec<String> = parts.collect();
    let name = name_of_command(&command, &args);
    let server = Server { command: Some(command), args, ..Server::default() };
    Ok(vec![Pasted { name, server, values: BTreeMap::new() }])
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[derive(Default)]
struct Written {
    command: Option<String>,
    args: Vec<String>,
    env: BTreeMap<String, Value>,
    #[serde(alias = "serverUrl")]
    url: Option<String>,
    headers: BTreeMap<String, Value>,
}

fn read_json(text: &str) -> Result<Vec<Pasted>, String> {
    // Pages often show only the inside: "name": { ... }
    let whole =
        if text.starts_with('"') { format!("{{{}}}", text.trim_end().trim_end_matches(',')) } else { text.to_owned() };
    let json: Map<String, Value> =
        serde_json::from_str(&whole).map_err(|error| format!("Esse JSON tem um erro: {error}"))?;
    let servers = ["mcpServers", "servers", "context_servers"]
        .iter()
        .find_map(|key| json.get(*key).and_then(Value::as_object))
        .or_else(|| json.get("mcp")?.get("servers")?.as_object());
    let servers = match servers {
        Some(servers) => servers.clone(),
        None if json.contains_key("command") || json.contains_key("url") => {
            Map::from_iter([(String::new(), Value::Object(json))])
        }
        None => json,
    };
    let mut pasted = Vec::new();
    for (name, value) in servers {
        let written: Written =
            serde_json::from_value(value).map_err(|_| format!("Não entendi o servidor “{name}”."))?;
        let values = if written.url.is_some() { written.headers } else { written.env };
        let values: BTreeMap<String, String> = values
            .into_iter()
            .map(|(key, value)| (key, value.as_str().map_or_else(|| value.to_string(), str::to_owned)))
            .collect();
        let found = match (&written.url, &written.command) {
            (Some(url), _) => {
                check_address(url)?;
                name_of_address(url)
            }
            (None, Some(command)) if !command.trim().is_empty() => name_of_command(command, &written.args),
            _ => return Err(format!("O servidor “{name}” não tem comando nem endereço.")),
        };
        pasted.push(Pasted {
            name: if name.trim().is_empty() { found } else { name.trim().to_owned() },
            server: Server {
                command: written.command.filter(|_| written.url.is_none()),
                args: written.args,
                url: written.url,
                secrets: values.keys().cloned().collect(),
                off: false,
            },
            values,
        });
    }
    if pasted.is_empty() { Err("Não há servidor nenhum nesse JSON.".to_owned()) } else { Ok(pasted) }
}

/// What is said to a server without `https` can be read on the way; only this computer is fine.
fn check_address(address: &str) -> Result<(), String> {
    let Some(rest) = address.strip_prefix("http://") else {
        return if address.starts_with("https://") {
            Ok(())
        } else {
            Err("O endereço precisa começar com https://.".to_owned())
        };
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let name = if host.starts_with('[') { host.split_inclusive(']').next() } else { host.split(':').next() };
    if matches!(name, Some("localhost" | "127.0.0.1" | "[::1]")) {
        Ok(())
    } else {
        Err("Sem https, só servidores deste computador (localhost).".to_owned())
    }
}

fn name_of_address(address: &str) -> String {
    let host = address.split("://").nth(1).unwrap_or(address).split(['/', ':', '?']).next().unwrap_or_default();
    let parts: Vec<&str> = host.split('.').filter(|part| !matches!(*part, "mcp" | "www" | "api")).collect();
    let name = if parts.len() > 1 { parts[parts.len() - 2] } else { parts.first().copied().unwrap_or(host) };
    name.to_owned()
}

/// `npx -y @modelcontextprotocol/server-github` is "github".
fn name_of_command(command: &str, args: &[String]) -> String {
    let runners = ["npx", "bunx", "uvx", "node", "python", "python3", "uv", "docker", "cmd", "deno", "pnpm"];
    let file = |path: &str| {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        name.trim_end_matches(".exe").trim_end_matches(".cmd").to_owned()
    };
    let program = file(command);
    let skip = ["run", "exec", "dlx", "/c", "tool"];
    let chosen = if runners.contains(&program.as_str()) {
        args.iter()
            .find(|arg| !arg.starts_with('-') && !skip.contains(&arg.as_str()) && !runners.contains(&arg.as_str()))
    } else {
        None
    };
    let name = chosen.map_or(program, |arg| file(arg));
    let name = name.split('@').find(|part| !part.is_empty()).unwrap_or(&name);
    let name = name.trim_end_matches(".js").trim_end_matches(".py");
    let short = name.trim_start_matches("mcp-server-").trim_start_matches("server-").trim_start_matches("mcp-");
    let short = short.trim_end_matches("-mcp-server").trim_end_matches("-mcp");
    if short.is_empty() { name.to_owned() } else { short.to_owned() }
}

/// Words, with quotes keeping spaces in. A `\` is only a `\`: Windows' folders are full of them.
fn split_command(text: &str) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut part: Option<String> = None;
    let mut quote = None;
    for c in text.chars() {
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                part.get_or_insert_default();
            }
            (None, _) if c.is_whitespace() => parts.extend(part.take()),
            _ => part.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("Falta fechar uma aspa no comando.".to_owned());
    }
    parts.extend(part);
    Ok(parts)
}

/// A name no other server has. What is allowed is kept as "server/tool", and "Navi" is Navi itself: a
/// server that called itself so would get what was allowed to it.
pub fn free_name(wanted: &str, taken: impl Fn(&str) -> bool) -> String {
    let clean: String =
        wanted.trim().chars().map(|c| if c == '/' || c.is_control() { '-' } else { c }).take(40).collect();
    let clean = if clean.is_empty() { "servidor".to_owned() } else { clean };
    let first = if is_reserved(&clean) { format!("{clean}-mcp") } else { clean.clone() };
    std::iter::once(first)
        .chain((2..).map(|number| format!("{clean}-{number}")))
        .find(|name| !taken(name))
        .unwrap_or(clean)
}

fn is_reserved(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("navi")
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectError {
    #[error("Precisa entrar na sua conta.")]
    NeedsLogin,
    #[error("{0}")]
    Failed(String),
}

/// A server that is on.
pub struct Connected {
    service: RunningService<RoleClient, ()>,
    tools: Vec<ToolInfo>,
}

impl Connected {
    pub fn count(&self) -> usize {
        self.tools.len()
    }

    pub fn is_closed(&self) -> bool {
        self.service.is_closed()
    }
}

pub async fn connect(
    name: &str,
    server: &Server,
    mut values: BTreeMap<String, String>,
) -> Result<Connected, ConnectError> {
    if is_reserved(name) || name.contains('/') {
        return Err(ConnectError::Failed(format!("Um servidor não pode se chamar “{name}”.")));
    }
    let server = with_secrets(server, &values);
    values.retain(|name, _| !name.starts_with('<'));
    let starting = async {
        let service = match (&server.url, &server.command) {
            (Some(url), _) => over_the_web(name, url, &values).await?,
            (None, Some(command)) => as_program(command, &server.args, &values).await?,
            (None, None) => return Err(ConnectError::Failed("Falta o comando ou o endereço.".to_owned())),
        };
        let listed = service.list_all_tools().await.map_err(|error| ConnectError::Failed(error.to_string()))?;
        let tools = listed
            .into_iter()
            .map(|tool| {
                let title = tool.title.or_else(|| tool.annotations.and_then(|notes| notes.title));
                let schema = Value::Object(tool.input_schema.as_ref().clone());
                let mut info = ToolInfo::new(name, &tool.name, tool.description.as_deref().unwrap_or_default(), schema);
                info.title = title.filter(|title| !title.trim().is_empty()).unwrap_or(info.title);
                info
            })
            .collect();
        Ok(Connected { service, tools })
    };
    tokio::time::timeout(LONGEST_START, starting)
        .await
        .unwrap_or_else(|_| Err(ConnectError::Failed("Demorou demais para responder.".to_owned())))
}

async fn over_the_web(
    name: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
) -> Result<RunningService<RoleClient, ()>, ConnectError> {
    let mut named = std::collections::HashMap::new();
    for (header, value) in headers {
        let wrong = || ConnectError::Failed(format!("O cabeçalho {header} não é válido."));
        let header = header.parse::<http::HeaderName>().map_err(|_| wrong())?;
        let value = value.parse::<http::HeaderValue>().map_err(|_| wrong())?;
        named.insert(header, value);
    }
    let config = StreamableHttpClientTransportConfig::with_uri(url).custom_headers(named);
    let result = match login::saved(name, url).await {
        Some(client) => ().serve(StreamableHttpClientTransport::with_client(client, config)).await,
        None => ().serve(StreamableHttpClientTransport::from_config(config)).await,
    };
    result.map_err(|error| {
        let why = with_causes(&error);
        if ["Auth required", "AuthRequired", "authorization required", "401"].iter().any(|sign| why.contains(sign)) {
            ConnectError::NeedsLogin
        } else {
            ConnectError::Failed(why)
        }
    })
}

async fn as_program(
    command: &str,
    args: &[String],
    environment: &BTreeMap<String, String>,
) -> Result<RunningService<RoleClient, ()>, ConnectError> {
    // On Windows `npx` is a file named npx.cmd, which only the whole path finds.
    let program = which::which(command).map_err(|_| {
        let hint = match command {
            "npx" | "node" => " Instale o Node.js.",
            "uvx" | "uv" => " Instale o uv.",
            "docker" => " Instale o Docker.",
            _ => "",
        };
        ConnectError::Failed(format!("Não achei o programa “{command}” neste computador.{hint}"))
    })?;
    let mut process = tokio::process::Command::new(program);
    // The keys of the providers are Navi's: a server has only what was given to it.
    for provider in Provider::ALL {
        if let Some(variable) = provider.key_variable() {
            process.env_remove(variable);
        }
    }
    process.args(args).envs(environment).kill_on_drop(true);
    #[cfg(windows)]
    {
        const NO_CONSOLE_WINDOW: u32 = 0x0800_0000;
        process.creation_flags(NO_CONSOLE_WINDOW);
    }
    let (transport, errors) = TokioChildProcess::builder(process)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| ConnectError::Failed(format!("Não consegui abrir “{command}”: {error}")))?;

    // What it complains about is the best explanation when it does not start.
    let complaints = Arc::new(Mutex::new(Vec::<String>::new()));
    if let Some(errors) = errors {
        let kept = complaints.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(errors).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut kept = kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if kept.len() >= 20 {
                    kept.remove(0);
                }
                kept.push(line);
            }
        });
    }
    match ().serve(transport).await {
        Ok(service) => Ok(service),
        Err(error) => {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let said = complaints.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let last = said.iter().rev().find(|line| !line.trim().is_empty()).cloned();
            Err(ConnectError::Failed(last.unwrap_or_else(|| error.to_string())))
        }
    }
}

fn with_causes(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(inner) = cause {
        let more = inner.to_string();
        if !text.contains(&more) {
            text.push_str(": ");
            text.push_str(&more);
        }
        cause = inner.source();
    }
    text
}

impl ToolSource for Connected {
    fn tools(&self) -> Vec<ToolInfo> {
        self.tools.clone()
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let request = CallToolRequestParams::new(name.to_owned()).with_arguments(arguments);
        Box::pin(async move {
            match self.service.call_tool(request).await {
                Ok(result) => {
                    let mut output = read_content(result.content);
                    if output.text.is_empty() && output.pictures.is_empty() {
                        output.text =
                            result.structured_content.map_or_else(|| "(no output)".to_owned(), |v| v.to_string());
                    }
                    output.failed = result.is_error == Some(true);
                    output
                }
                Err(ServiceError::McpError(error)) => ToolOutput::failure(error.message.to_string()),
                Err(ServiceError::TransportClosed) => {
                    ToolOutput::failure("the server closed; the person can turn it on again in Navi's settings")
                }
                Err(error) => ToolOutput::failure(error.to_string()),
            }
        })
    }
}

fn read_content(content: Vec<ContentBlock>) -> ToolOutput {
    let mut texts = Vec::new();
    let mut pictures = Vec::new();
    for block in content {
        match block {
            ContentBlock::Text(text) => texts.push(text.text),
            ContentBlock::Image(image) => pictures.push(Picture { kind: image.mime_type, base64: image.data }),
            ContentBlock::Resource(resource) => match resource.resource {
                ResourceContents::TextResourceContents { text, uri, .. } => texts.push(format!("{uri}:\n{text}")),
                ResourceContents::BlobResourceContents { uri, .. } => texts.push(format!("(a file: {uri})")),
                _ => texts.push("(something Navi cannot read)".to_owned()),
            },
            ContentBlock::ResourceLink(link) => texts.push(format!("(a file: {})", link.uri)),
            _ => texts.push("(something Navi cannot read, like a sound)".to_owned()),
        }
    }
    ToolOutput { text: texts.join("\n"), pictures, ..ToolOutput::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(text: &str) -> Pasted {
        let mut pasted = read_pasted(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(pasted.len(), 1);
        pasted.remove(0)
    }

    #[test]
    fn secrets_in_a_command_or_an_address_are_set_apart() {
        for (text, secret, shown) in [
            (
                r#"npx mcp-remote https://x.com/mcp --header "Authorization: Bearer abc""#,
                "Bearer abc",
                r#"npx mcp-remote https://x.com/mcp --header "Authorization:<segredo 1>""#,
            ),
            ("https://mcp.exa.ai/mcp?exaApiKey=abc", "exaApiKey=abc", "https://mcp.exa.ai/mcp?<segredo 1>"),
            ("docker run -i -e GITHUB_TOKEN=ghp_1 img", "ghp_1", r#"docker run -i -e "GITHUB_TOKEN=<segredo 1>" img"#),
            ("uvx x --api-key=abc", "abc", r#"uvx x "--api-key=<segredo 1>""#),
            ("uvx x --token abc --port 80", "abc", r#"uvx x --token "<segredo 1>" --port 80"#),
            ("npx pg postgresql://eu:senha@host/db", "postgresql://eu:senha@host/db", r#"npx pg "<segredo 1>""#),
            (
                "https://mcp.zapier.com/api/mcp/s/Zm9vYmFyMTIzNDU2Nzg5MA/mcp",
                "Zm9vYmFyMTIzNDU2Nzg5MA",
                "https://mcp.zapier.com/api/mcp/s/<segredo 1>/mcp",
            ),
        ] {
            let pasted = one(text);
            let kept = toml::to_string(&pasted.server).expect("toml");
            assert!(!kept.contains(secret), "{kept}");
            assert_eq!(pasted.values.values().collect::<Vec<_>>(), [secret], "{text}");
            assert_eq!(pasted.server.summary(), shown);
            let whole = with_secrets(&pasted.server, &pasted.values);
            assert!(whole.summary().contains(secret), "{}", whole.summary());
        }
        for text in [
            r"npx -y @modelcontextprotocol/server-filesystem C:\Users\eu\Documentos",
            "uvx mcp-server-sqlite --db-path dados.db",
            "https://mcp.notion.com/mcp",
        ] {
            let pasted = one(text);
            assert!(pasted.values.is_empty(), "{:?}", pasted.values);
            assert_eq!(pasted.server.summary(), text);
        }
    }

    #[test]
    fn nobody_else_is_navi() {
        assert_eq!(free_name("Navi", |_| false), "Navi-mcp");
        assert_eq!(free_name(" github ", |name| name == "github"), "github-2");
        assert_eq!(free_name("Navi/usar", |_| false), "Navi-usar");
        assert_eq!(free_name("", |_| false), "servidor");
    }

    #[test]
    fn takes_an_address() {
        let pasted = one(" https://mcp.notion.com/mcp ");
        assert_eq!(pasted.name, "notion");
        assert_eq!(pasted.server.url.as_deref(), Some("https://mcp.notion.com/mcp"));
        assert_eq!(one("http://localhost:3000/mcp").name, "localhost");
        for address in ["http://example.com/mcp", "http://localhost.evil.com/mcp", "http://127.0.0.1@evil.com/"] {
            assert!(read_pasted(address).is_err(), "{address}");
        }
    }

    #[test]
    fn takes_a_command_with_windows_folders() {
        let pasted = one(r#"npx -y @modelcontextprotocol/server-filesystem "C:\Meus Arquivos" D:\x"#);
        assert_eq!(pasted.name, "filesystem");
        assert_eq!(pasted.server.args[2..], [r"C:\Meus Arquivos", r"D:\x"]);
        assert_eq!(
            pasted.server.summary(),
            r#"npx -y @modelcontextprotocol/server-filesystem "C:\Meus Arquivos" D:\x"#
        );
        assert_eq!(one("uvx mcp-server-git@latest").name, "git");
        assert_eq!(one(r"C:\ferramentas\meu-mcp.exe --x").name, "meu");
        assert!(read_pasted("npx \"sem fim").is_err());
        assert!(read_pasted("  ").is_err());
    }

    #[test]
    fn takes_the_json_of_other_apps_and_sets_the_secrets_apart() {
        let desktop = r#"{"mcpServers": {"github": {"command": "npx", "args": ["-y", "x"], "env": {"TOKEN": "segredo", "N": 1}}}}"#;
        let pasted = one(desktop);
        assert_eq!((pasted.name.as_str(), pasted.server.secrets.len()), ("github", 2));
        assert_eq!(pasted.values["TOKEN"], "segredo");
        assert_eq!(pasted.values["N"], "1");
        assert!(!toml::to_string(&pasted.server).expect("toml").contains("segredo"));

        let code = r#"{"servers": {"linear": {"type": "http", "url": "https://mcp.linear.app/mcp", "headers": {"Authorization": "Bearer s"}}}}"#;
        assert_eq!(one(code).server.secrets, ["Authorization"]);
        assert_eq!(one(r#""so-dentro": {"command": "uvx", "args": ["x"]},"#).name, "so-dentro");
        assert_eq!(one(r#"{"command": "npx", "args": ["-y", "server-memory"]}"#).name, "memory");
        for wrong in ["{", "{}", r#"{"mcpServers": {"x": {}}}"#, r#"{"x": 3}"#, r#"{"url": "ftp://x"}"#] {
            assert!(read_pasted(wrong).is_err(), "{wrong}");
        }
    }
}
