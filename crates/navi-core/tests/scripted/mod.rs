//! An AI that follows a script, for the tests: it gives one answer to each request, and keeps what was asked.

use std::sync::{Arc, Mutex};

use navi_core::ai::chat::Target;
use navi_core::ai::provider::Provider;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

pub type Asked = Arc<Mutex<Vec<Value>>>;

pub async fn provider(answers: Vec<(u16, String)>) -> (Target, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let endpoint = Some(format!("http://{}/v1/", listener.local_addr().expect("its address")));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = asked.clone();
    tokio::spawn(async move {
        for (status, answer) in answers {
            let (mut socket, _) = listener.accept().await.expect("a request");
            let mut request = Vec::new();
            let mut buffer = [0; 65_536];
            let (head, body) = loop {
                let read = socket.read(&mut buffer).await.expect("read");
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let length = head.lines().find_map(|line| {
                        line.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok()
                    });
                    if body.len() >= length.unwrap_or(0) {
                        break (head.to_ascii_lowercase(), body.to_owned());
                    }
                }
                assert!(read > 0, "the request was cut");
            };
            let mut body: Value = serde_json::from_str(&body).expect("json");
            body["head"] = head.into();
            kept.lock().expect("kept").push(body);
            let kind = if status == 200 { "text/event-stream" } else { "application/json" };
            let head = format!("HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n");
            socket.write_all(format!("{head}{answer}").as_bytes()).await.expect("answered");
            socket.shutdown().await.expect("closed");
        }
    });
    let target =
        Target { provider: Provider::OpenAi, model: "m".into(), key: Some("k".into()), endpoint, ..Target::default() };
    (target, asked)
}

pub fn says(text: &str) -> (u16, String) {
    let words = json!({"choices": [{"index": 0, "delta": {"content": text}}]});
    let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
    (200, format!("data: {words}\n\ndata: {end}\n\ndata: [DONE]\n\n"))
}

pub fn calls(calls: &[(&str, Value)]) -> (u16, String) {
    let calls: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(index, (name, arguments))| {
            json!({"index": index, "id": format!("c{index}"), "type": "function",
                   "function": {"name": name, "arguments": arguments.to_string()}})
        })
        .collect();
    let call = json!({"choices": [{"index": 0, "delta": {"content": "Vou ver. ", "tool_calls": calls}}]});
    let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]});
    (200, format!("data: {call}\n\ndata: {end}\n\ndata: [DONE]\n\n"))
}
