//! Talking to the browser: the DevTools protocol, JSON over a WebSocket to this computer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

const LONGEST_CALL: Duration = Duration::from_secs(20);

/// A tab, or a frame of another site inside one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub target: String,
    pub session: String,
    /// The tab it is in, when it is a frame.
    pub inside: Option<String>,
}

/// A question the page put over itself (`confirm`, `prompt`): nothing else answers until it closes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dialog {
    pub session: String,
    pub text: String,
}

/// What the browser tells by itself.
#[derive(Debug, Default)]
pub struct Known {
    pub tabs: Vec<Tab>,
    pub dialog: Option<Dialog>,
    /// What pages said in an `alert`, already closed.
    pub alerts: Vec<String>,
    pub closed: bool,
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

pub struct Wire {
    out: mpsc::UnboundedSender<Value>,
    waiting: Waiting,
    known: Arc<Mutex<Known>>,
    /// A dialog opened, or the browser closed.
    pub changed: Arc<Notify>,
    next: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Wire {
    pub async fn open(address: &str) -> Result<Self, String> {
        // A page's whole tree, or a picture, passes the usual limit.
        let limits = WebSocketConfig::default().max_message_size(Some(256 << 20)).max_frame_size(Some(256 << 20));
        let (socket, _) = tokio_tungstenite::connect_async_with_config(address, Some(limits), false)
            .await
            .map_err(|error| error.to_string())?;
        let (mut sink, mut stream) = socket.split();
        let (out, mut going) = mpsc::unbounded_channel::<Value>();
        let waiting = Waiting::default();
        let known = Arc::new(Mutex::new(Known::default()));
        let changed = Arc::new(Notify::new());

        tokio::spawn(async move {
            while let Some(message) = going.recv().await {
                if sink.send(Message::text(message.to_string())).await.is_err() {
                    return;
                }
            }
        });
        let (answers, seen, tell, back) = (waiting.clone(), known.clone(), changed.clone(), out.downgrade());
        tokio::spawn(async move {
            while let Some(Ok(message)) = stream.next().await {
                let Ok(text) = message.to_text() else { continue };
                let Ok(mut message) = serde_json::from_str::<Value>(text) else { continue };
                if let Some(id) = message["id"].as_u64() {
                    if let Some(wait) = lock(&answers).remove(&id) {
                        let answer = match message.get("error") {
                            Some(error) => Err(error["message"].as_str().unwrap_or("it failed").to_owned()),
                            None => Ok(message["result"].take()),
                        };
                        // Whoever asked may have given up.
                        let _ = wait.send(answer);
                    }
                } else if let Some(out) = back.upgrade() {
                    for answer in happened(&message, &seen) {
                        let _ = out.send(answer);
                    }
                }
                if lock(&seen).dialog.is_some() {
                    tell.notify_waiters();
                }
            }
            lock(&seen).closed = true;
            lock(&answers).clear();
            tell.notify_waiters();
        });
        Ok(Self { out, waiting, known, changed, next: AtomicU64::new(1_000) })
    }

    pub fn known(&self) -> MutexGuard<'_, Known> {
        lock(&self.known)
    }

    /// `session` is a tab; without it, the browser itself.
    pub async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (sender, answer) = oneshot::channel();
        lock(&self.waiting).insert(id, sender);
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let gone = || "the browser window was closed".to_owned();
        self.out.send(message).map_err(|_| gone())?;
        if self.known().closed {
            return Err(gone());
        }
        match tokio::time::timeout(LONGEST_CALL, answer).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(gone()),
            Err(_) => {
                lock(&self.waiting).remove(&id);
                Err("the page did not answer".to_owned())
            }
        }
    }
}

/// Keeps what an event tells, and says what to send back for it.
fn happened(message: &Value, known: &Mutex<Known>) -> Vec<Value> {
    let params = &message["params"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut known = lock(known);
    match message["method"].as_str().unwrap_or_default() {
        "Target.attachedToTarget" => {
            let info = &params["targetInfo"];
            let session = text(&params["sessionId"]);
            let kind = info["type"].as_str().unwrap_or_default();
            if matches!(kind, "page" | "iframe") {
                let inside = (kind == "iframe").then(|| text(&message["sessionId"]));
                known.tabs.push(Tab { target: text(&info["targetId"]), session: session.clone(), inside });
            }
            let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
            // Its own frames of other sites come the same way; and its dialogs have to be told.
            return vec![
                json!({"id": 1, "sessionId": session, "method": "Target.setAutoAttach", "params": attach}),
                json!({"id": 2, "sessionId": session, "method": "Page.enable", "params": {}}),
            ];
        }
        "Target.detachedFromTarget" => {
            let session = text(&params["sessionId"]);
            known.tabs.retain(|tab| tab.session != session && tab.inside.as_deref() != Some(&session));
            known.dialog.take_if(|dialog| dialog.session == session);
        }
        "Page.javascriptDialogOpening" => {
            let session = text(&message["sessionId"]);
            let said = text(&params["message"]);
            if params["type"] == "alert" {
                known.alerts.push(said);
                let accept = json!({"accept": true});
                return vec![
                    json!({"id": 3, "sessionId": session, "method": "Page.handleJavaScriptDialog", "params": accept}),
                ];
            }
            known.dialog = Some(Dialog { session, text: said });
        }
        "Page.javascriptDialogClosed" => known.dialog = None,
        _ => {}
    }
    Vec::new()
}
