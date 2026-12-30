//! Navi's tools for an AI that lives in another program (Claude Code, Codex): a small MCP server, only for
//! this computer, only while that program answers, and only with the password it was given. Whatever it
//! asks for goes through the same questions to the person as everything else.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify};
use tokio::task::{JoinHandle, JoinSet};

use crate::ai::bench::{Bench, told};

const LONGEST_HEAD: usize = 32 * 1024;
const LONGEST_BODY: usize = 8 * 1024 * 1024;
const SLOWEST_REQUEST: Duration = Duration::from_secs(20);

pub(crate) struct Bridge {
    pub address: String,
    pub password: String,
    /// The person made a sign to stop.
    pub stop: Arc<Stop>,
    task: JoinHandle<()>,
}

#[derive(Default)]
pub(crate) struct Stop {
    told: AtomicBool,
    tell: Notify,
}

impl Stop {
    fn stop(&self) {
        self.told.store(true, Ordering::SeqCst);
        self.tell.notify_waiters();
    }

    pub async fn stopped(&self) {
        loop {
            let told = self.tell.notified();
            if self.told.load(Ordering::SeqCst) {
                return;
            }
            // It may have been told between one line and the other.
            let _ = tokio::time::timeout(Duration::from_millis(500), told).await;
        }
    }
}

struct Shared {
    bench: Arc<Mutex<Bench>>,
    password: String,
    host: String,
    stop: Arc<Stop>,
}

impl Bridge {
    pub async fn open(bench: Arc<Mutex<Bench>>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let host = listener.local_addr()?.to_string();
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
        let password: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let stop = Arc::new(Stop::default());
        let shared = Arc::new(Shared { bench, password: password.clone(), host: host.clone(), stop: stop.clone() });
        let task = tokio::spawn(async move {
            // What is being done ends with this task.
            let mut talks = JoinSet::new();
            loop {
                tokio::select! {
                    came = listener.accept() => if let Ok((socket, _)) = came {
                        talks.spawn(talk(socket, shared.clone()));
                    },
                    Some(_) = talks.join_next() => {}
                }
            }
        });
        Ok(Self { address: format!("http://{host}/mcp"), password, stop, task })
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(header, _)| header == name).map(|(_, value)| value.as_str())
    }
}

/// Nothing for what is not a request this server takes.
async fn read(socket: &mut TcpStream) -> Option<Request> {
    let mut bytes = Vec::new();
    let mut buffer = [0; 16 * 1024];
    let end = loop {
        if let Some(end) = bytes.windows(4).position(|four| four == b"\r\n\r\n") {
            break end;
        }
        let read = socket.read(&mut buffer).await.ok().filter(|read| *read > 0)?;
        bytes.extend_from_slice(&buffer[..read]);
        if bytes.len() > LONGEST_HEAD + buffer.len() {
            return None;
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec()).ok()?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let mut request = Request { method, path, headers, body: bytes.split_off(end + 4) };
    let length = request.header("content-length").map_or(Some(0), |length| length.parse::<usize>().ok())?;
    if length > LONGEST_BODY || request.header("transfer-encoding").is_some() {
        return None;
    }
    while request.body.len() < length {
        let read = socket.read(&mut buffer).await.ok().filter(|read| *read > 0)?;
        request.body.extend_from_slice(&buffer[..read]);
    }
    request.body.truncate(length);
    Some(request)
}

async fn talk(mut socket: TcpStream, shared: Arc<Shared>) {
    let request = tokio::time::timeout(SLOWEST_REQUEST, read(&mut socket)).await.ok().flatten();
    let (status, body) = match &request {
        None => ("400 Bad Request", None),
        Some(request) => match allowed(request, &shared) {
            Some(refused) => (refused, None),
            None => {
                let (mut from, _) = socket.split();
                let mut nothing = [0; 1];
                // The program hung up: what it asked for is not wanted any more.
                let gone = async {
                    loop {
                        if from.read(&mut nothing).await.map_or(true, |read| read == 0) {
                            return;
                        }
                    }
                };
                tokio::select! {
                    answer = answer(request, &shared) => answer,
                    () = gone => return,
                }
            }
        },
    };
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    let kind = if body.is_empty() { "" } else { "content-type: application/json\r\n" };
    let head = format!("HTTP/1.1 {status}\r\n{kind}content-length: {}\r\nconnection: close\r\n\r\n", body.len());
    let _ = socket.write_all(head.as_bytes()).await;
    let _ = socket.write_all(body.as_bytes()).await;
    let _ = socket.shutdown().await;
}

/// Why it is refused, if it is.
fn allowed(request: &Request, shared: &Shared) -> Option<&'static str> {
    // A page open in a browser of this computer can reach it too; it says where it comes from.
    if request.header("origin").is_some() || request.header("host") != Some(shared.host.as_str()) {
        return Some("403 Forbidden");
    }
    let given = request.header("authorization").and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
    let same = given.len() == shared.password.len()
        && given.bytes().zip(shared.password.bytes()).fold(0, |odd, (a, b)| odd | (a ^ b)) == 0;
    if !same {
        return Some("401 Unauthorized");
    }
    if request.path != "/mcp" {
        return Some("404 Not Found");
    }
    // It has nothing to say that was not asked, so there is no stream to listen to.
    (request.method != "POST").then_some("405 Method Not Allowed")
}

async fn answer(request: &Request, shared: &Shared) -> (&'static str, Option<Value>) {
    let Ok(asked) = serde_json::from_slice::<Value>(&request.body) else {
        let error = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "not JSON"}});
        return ("400 Bad Request", Some(error));
    };
    let Some(id) = asked.get("id").filter(|id| !id.is_null()) else { return ("202 Accepted", None) };
    let result = match asked["method"].as_str().unwrap_or_default() {
        "initialize" => Ok(json!({
            "protocolVersion": asked["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "navi", "title": "Navi", "version": env!("CARGO_PKG_VERSION")},
        })),
        "ping" => Ok(json!({})),
        "tools/list" => {
            let listed = shared.bench.lock().await.toolbox.listed();
            let tools: Vec<Value> = listed
                .into_iter()
                .map(|tool| {
                    let mut schema = tool.schema;
                    if schema.get("type").is_none() {
                        schema = json!({"type": "object"});
                    }
                    json!({"name": tool.id, "title": tool.title, "description": tool.description, "inputSchema": schema})
                })
                .collect();
            Ok(json!({"tools": tools}))
        }
        "tools/call" => {
            let params = &asked["params"];
            let name = params["name"].as_str().unwrap_or_default();
            let output = shared.bench.lock().await.use_tool(name, &params["arguments"]).await;
            if output.stopped {
                shared.stop.stop();
            }
            let mut content = vec![json!({"type": "text", "text": told(&output)})];
            for picture in &output.pictures {
                content.push(json!({"type": "image", "mimeType": picture.kind, "data": picture.base64}));
            }
            Ok(json!({"content": content, "isError": output.failed}))
        }
        other => Err(json!({"code": -32601, "message": format!("there is no {other}")})),
    };
    let answer = match result {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    };
    ("200 OK", Some(answer))
}
