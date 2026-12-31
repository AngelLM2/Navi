//! Seeing and using this computer, as tools for the model. Off until the person turns it on; then each
//! conversation asks once to see and once to act, and what cannot be taken back is asked every time.
//!
//! What Windows does is behind [`Hands`], so everything that decides is tested without it.

mod keys;
mod risk;
#[cfg(windows)]
mod windows;
mod worker;

use std::sync::{Arc, mpsc};

use futures::future::BoxFuture;
use image::RgbaImage;
use navi_core::tools::internet::Internet;
use navi_core::tools::{Permission, ToolInfo, ToolOutput, ToolSource};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

pub use keys::Key;

pub const SERVER: &str = "Computador";
const SEE: &str = "Navi/ver";
const ACT: &str = "Navi/usar";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: isize,
    pub title: String,
    /// The program's file, without `.exe`.
    pub app: String,
    pub process: u32,
}

/// What has the keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focus {
    /// Its window's title, and its program.
    pub window: String,
    pub app: String,
    pub name: String,
    pub takes_text: bool,
    pub password: bool,
    /// Could the system tell? If not, the rest is empty.
    pub known: bool,
}

/// Something in a window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    /// "Button", "Edit"...
    pub kind: String,
    pub name: String,
    pub value: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

/// A picture of the screen, and where its corner is there.
pub struct Shot {
    pub image: RgbaImage,
    pub left: i32,
    pub top: i32,
}

/// What a system has to do. "The window" is the one the person was in before calling Navi.
pub trait Hands {
    fn window(&mut self) -> Result<WindowInfo, String>;
    fn windows(&mut self) -> Result<Vec<WindowInfo>, String>;
    fn switch_to(&mut self, window: isize) -> Result<(), String>;
    /// Is this window the one in front, right now?
    fn is_there(&mut self, window: isize) -> bool;
    /// What is in the window; [`Hands::press`] takes the place in this list.
    fn elements(&mut self) -> Result<Vec<Element>, String>;
    /// What the element is called now, which may not be what the list says. Nothing if it is gone.
    fn name_of(&mut self, element: usize) -> Option<String>;
    fn press(&mut self, element: usize, button: Button, times: u32) -> Result<(), String>;
    fn shot(&mut self, whole_screen: bool) -> Result<Shot, String>;
    /// What would be pressed at a place. Nothing if the system cannot tell.
    fn name_at(&mut self, x: i32, y: i32) -> Option<String>;
    fn click(&mut self, x: i32, y: i32, button: Button, times: u32) -> Result<(), String>;
    fn scroll(&mut self, at: Option<(i32, i32)>, right: i32, down: i32) -> Result<(), String>;
    fn focus(&mut self) -> Focus;
    /// A few letters, all of one line.
    fn write(&mut self, text: &str) -> Result<(), String>;
    fn keys(&mut self, keys: &[Key]) -> Result<(), String>;
    /// The apps of the Start menu: name, and how to open it.
    fn apps(&mut self) -> Result<Vec<(String, String)>, String>;
    /// A page, a file, a folder, or what `apps` said.
    fn open(&mut self, what: &str) -> Result<(), String>;
    fn selection(&mut self) -> Option<String>;
    /// Did the person press Esc since the last time this was asked?
    fn stopped(&mut self) -> bool;
    fn wait(&mut self, milliseconds: u64);
}

/// Where the person was when they called Navi.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    pub window: WindowInfo,
    pub selection: Option<String>,
}

pub(crate) enum Job {
    /// A new question: what was seen and pressed for the last one is over.
    Begin,
    Call {
        name: String,
        arguments: Map<String, Value>,
        answer: oneshot::Sender<ToolOutput>,
    },
    Danger {
        name: String,
        arguments: Map<String, Value>,
        answer: oneshot::Sender<Option<String>>,
    },
    Context(oneshot::Sender<Option<Context>>),
    Picture(oneshot::Sender<ToolOutput>),
    Reading(oneshot::Sender<ToolOutput>),
    Open(String, oneshot::Sender<ToolOutput>),
}

/// This computer. What it does happens in a thread of its own, one thing at a time.
pub struct Computer {
    jobs: mpsc::Sender<Job>,
    /// Which addresses came from somewhere.
    internet: Option<Arc<Internet>>,
}

impl Computer {
    /// Nothing on a system that has no hands yet.
    pub fn new() -> Option<Self> {
        #[cfg(windows)]
        return Some(Self::with(windows::WindowsHands::new));
        #[cfg(not(windows))]
        None
    }

    /// The hands are made in their thread: Windows' accessibility stays in the thread it began in.
    pub fn with<H: Hands>(hands: impl FnOnce() -> Result<H, String> + Send + 'static) -> Self {
        let (jobs, inbox) = mpsc::channel();
        std::thread::spawn(move || worker::work(&inbox, hands()));
        Self { jobs, internet: None }
    }

    /// With what is known of addresses, to tell the ones the model made up.
    #[must_use]
    pub fn knowing(self, internet: Arc<Internet>) -> Self {
        Self { internet: Some(internet), ..self }
    }

    /// To be called when a question is asked: an Esc from before is not about it.
    pub fn begin(&self) {
        // Without its thread, every use says so.
        let _ = self.jobs.send(Job::Begin);
    }

    /// Where the person is. Asked when Navi is called, before its window comes to the front.
    pub fn context(&self) -> impl Future<Output = Option<Context>> + use<> {
        let (answer, wait) = oneshot::channel();
        let sent = self.jobs.send(Job::Context(answer));
        async move {
            sent.ok()?;
            wait.await.ok()?
        }
    }

    /// The window the person was in, for a question about it.
    pub async fn picture(&self) -> ToolOutput {
        self.ask(Job::Picture).await.unwrap_or_else(gone)
    }

    /// What is written in that window, for a model that sees no pictures.
    pub async fn reading(&self) -> ToolOutput {
        self.ask(Job::Reading).await.unwrap_or_else(gone)
    }

    /// Opens an app, a page, a file or a folder that the person chose themselves.
    pub async fn open(&self, what: String) -> ToolOutput {
        self.ask(|answer| Job::Open(what, answer)).await.unwrap_or_else(gone)
    }

    async fn ask<T>(&self, job: impl FnOnce(oneshot::Sender<T>) -> Job) -> Option<T> {
        let (answer, wait) = oneshot::channel();
        self.jobs.send(job(answer)).ok()?;
        wait.await.ok()
    }
}

fn gone() -> ToolOutput {
    ToolOutput::failure("Navi lost its hands on this computer; it has to be opened again")
}

fn tool(name: &str, title: &str, grant: &str, description: &str, properties: Value, required: &[&str]) -> ToolInfo {
    let schema =
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    ToolInfo {
        title: title.to_owned(),
        permission: Permission::AskEachConversation,
        grant: grant.to_owned(),
        judged: true,
        ..ToolInfo::new(SERVER, name, description, schema)
    }
}

impl ToolSource for Computer {
    fn tools(&self) -> Vec<ToolInfo> {
        let place = json!({"type": "integer", "description": "In the last picture of look_at_screen, in its pixels"});
        vec![
            tool("list_windows", "Ver as janelas abertas", SEE, "Lists the open windows.", json!({}), &[]),
            tool(
                "read_window",
                "Ler a janela",
                SEE,
                "Reads the active window: its texts, fields and buttons, each with a number that click takes. \
                 Fast and exact: prefer it to look_at_screen. Read again after the window changes; the numbers change too.",
                json!({}),
                &[],
            ),
            ToolInfo {
                pictures: true,
                ..tool(
                    "look_at_screen",
                    "Olhar a tela",
                    SEE,
                    "Takes a picture of the active window, or of the whole screen. For what read_window does not tell: \
                     images, layout, apps it cannot read.",
                    json!({"whole_screen": {"type": "boolean"}}),
                    &[],
                )
            },
            tool(
                "open",
                "Abrir",
                ACT,
                "Opens an app by its Start menu name, a web address, a file, a folder, or a page of Windows' settings (ms-settings:display).",
                json!({"what": {"type": "string"}}),
                &["what"],
            ),
            tool(
                "switch_to_window",
                "Trocar de janela",
                ACT,
                "Brings an open window to the front, by a part of its title or its app's name.",
                json!({"window": {"type": "string"}}),
                &["window"],
            ),
            tool(
                "click",
                "Clicar",
                ACT,
                "Clicks an element by its number in the last read_window, by its name (looked for in the window as it is then: \
                 the way for steps that repeat), or a place in the last picture.",
                json!({
                    "element": {"type": "integer"}, "name": {"type": "string"},
                    "kind": {"type": "string", "description": "With name, if several share it: Button, Edit, MenuItem..."},
                    "nth": {"type": "integer", "description": "With name, which of the ones alike, from 0"},
                    "x": place, "y": place,
                    "button": {"type": "string", "enum": ["left", "right"]}, "double": {"type": "boolean"},
                }),
                &[],
            ),
            tool(
                "type_text",
                "Digitar",
                ACT,
                "Types into what has the focus; click the field first. A line at a time runs without asking; more than one asks the person. To send, use press_keys.",
                json!({"text": {"type": "string"}}),
                &["text"],
            ),
            tool(
                "press_keys",
                "Apertar teclas",
                ACT,
                "Presses a key or a shortcut: \"enter\", \"ctrl+s\", \"alt+tab\", \"down\".",
                json!({"keys": {"type": "string"}, "times": {"type": "integer", "minimum": 1, "maximum": 50}}),
                &["keys"],
            ),
            tool(
                "scroll",
                "Rolar",
                ACT,
                "Scrolls what is under a place of the last picture, or the middle of the active window.",
                json!({
                    "direction": {"type": "string", "enum": ["up", "down", "left", "right"]},
                    "amount": {"type": "integer", "minimum": 1, "maximum": 30, "description": "Wheel notches; 5 is about half a page"},
                    "x": place, "y": place,
                }),
                &["direction"],
            ),
            ToolInfo {
                permission: Permission::Free,
                ..tool(
                    "wait",
                    "Esperar",
                    SEE,
                    "Waits for something to load: some seconds, or until a text shows up in the active window.",
                    json!({
                        "until": {"type": "string"},
                        "seconds": {"type": "number", "minimum": 0.1, "maximum": 60, "description": "At most; without until, 10"},
                    }),
                    &[],
                )
            },
        ]
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        let text =
            |name: &str| arguments.get(name).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
        match name {
            "open" => Some(format!("Abrir {}", text("what")?)),
            "click" => Some(format!("Clicar em “{}”", text("name")?)),
            "press_keys" => Some(format!("Apertar {}", text("keys")?)),
            "switch_to_window" => Some(format!("Ir para {}", text("window")?)),
            "wait" => Some(format!("Esperar aparecer “{}”", text("until")?)),
            _ => None,
        }
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let name = name.to_owned();
        Box::pin(async move { self.ask(|answer| Job::Call { name, arguments, answer }).await.unwrap_or_else(gone) })
    }

    fn danger(&self, name: &str, arguments: &Map<String, Value>) -> BoxFuture<'_, Option<String>> {
        let what = arguments.get("what").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
        let is_page = name == "open" && (what.starts_with("https://") || what.starts_with("http://"));
        let doubt = self.internet.as_ref().filter(|_| is_page).and_then(|internet| internet.doubt(&what, true));
        let (name, arguments) = (name.to_owned(), arguments.clone());
        Box::pin(async move { self.ask(|answer| Job::Danger { name, arguments, answer }).await.flatten().or(doubt) })
    }
}
