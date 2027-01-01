//! Seeing and using this computer, as tools for the model. Off until the person turns it on; then each
//! conversation asks once to see and once to act, and what cannot be taken back is asked every time.
//!
//! What Windows does is behind [`Hands`], so everything that decides is tested without it.

mod access;
pub mod guard;
pub mod guide;
mod keys;
pub mod reading;
mod risk;
#[cfg(windows)]
mod windows;
mod worker;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use futures::future::BoxFuture;
use image::RgbaImage;
use navi_core::tools::internet::Internet;
use navi_core::tools::{Permission, ToolInfo, ToolOutput, ToolSource, kits};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::sync::oneshot;

pub use access::Access;
pub use keys::Key;
use reading::Area;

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

/// Of what is on the screen: larger, smaller, or as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Larger,
    Smaller,
    Normal,
}

/// Something shown to the person: where it is, and what to do with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pointed {
    pub area: Area,
    pub say: String,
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
    /// Where it is on the screen; nothing if it is gone or out of sight.
    fn area_of(&mut self, element: usize) -> Option<Area>;
    /// Where the person pressed the mouse since the last time this was asked, if they did.
    fn pressed(&mut self) -> Option<(i32, i32)>;
    fn shot(&mut self, whole_screen: bool) -> Result<Shot, String>;
    /// What would be pressed at a place. Nothing if the system cannot tell.
    fn name_at(&mut self, x: i32, y: i32) -> Option<String>;
    fn click(&mut self, x: i32, y: i32, button: Button, times: u32) -> Result<(), String>;
    fn scroll(&mut self, at: Option<(i32, i32)>, right: i32, down: i32) -> Result<(), String>;
    /// One step of the size of what the window shows, as Ctrl and the wheel do it.
    fn resize(&mut self, larger: bool) -> Result<(), String>;
    /// The whole screen, by the system's own magnifier. How many times as large it is now.
    fn magnify(&mut self, to: Size) -> Result<f32, String>;
    /// How many times as large as it is the screen is shown.
    fn magnified(&mut self) -> f32;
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
    GoTo(String, oneshot::Sender<ToolOutput>),
    GoBack(isize, oneshot::Sender<ToolOutput>),
    Zoom {
        to: Size,
        whole_screen: bool,
        times: Option<u32>,
        answer: oneshot::Sender<ToolOutput>,
    },
}

/// This computer. What it does happens in a thread of its own, one thing at a time.
pub struct Computer {
    jobs: mpsc::Sender<Job>,
    /// What is being shown to the person, or nothing any more.
    pointed: Mutex<Option<UnboundedReceiver<Option<Pointed>>>>,
    /// It shows the person what to press, and presses nothing itself.
    only_shows: AtomicBool,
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
        let (point, pointed) = unbounded_channel();
        std::thread::spawn(move || worker::work(inbox, hands(), point));
        Self { jobs, pointed: Mutex::new(Some(pointed)), only_shows: AtomicBool::new(false), internet: None }
    }

    /// What is to be marked on the screen, as it comes. Only the first who asks gets it.
    pub fn pointed(&self) -> Option<UnboundedReceiver<Option<Pointed>>> {
        self.pointed.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// For who wants to do things themselves: the tools that click and type are not there.
    pub fn only_shows(&self, on: bool) {
        self.only_shows.store(on, Ordering::Relaxed);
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

    /// To a window of this app, by its name; it is opened if there is none.
    pub async fn go_to(&self, app: String) -> ToolOutput {
        self.ask(|answer| Job::GoTo(app, answer)).await.unwrap_or_else(gone)
    }

    /// To this very window. A failure if it is gone.
    pub async fn go_back(&self, window: isize) -> ToolOutput {
        self.ask(|answer| Job::GoBack(window, answer)).await.unwrap_or_else(gone)
    }

    /// Makes what the person is looking at larger or smaller. `times`: how many steps, if not the usual.
    pub async fn zoom(&self, to: Size, whole_screen: bool, times: Option<u32>) -> ToolOutput {
        self.ask(|answer| Job::Zoom { to, whole_screen, times, answer }).await.unwrap_or_else(gone)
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
        kits: &[kits::COMPUTER],
        judged: true,
        ..ToolInfo::new(SERVER, name, description, schema)
    }
}

impl ToolSource for Computer {
    fn tools(&self) -> Vec<ToolInfo> {
        let place = json!({"type": "integer", "description": "In the last picture of look_at_screen, in its pixels"});
        let mut tools = vec![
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
            ToolInfo {
                permission: Permission::Free,
                ..tool(
                    "point_at",
                    "Mostrar onde clicar",
                    SEE,
                    "Shows the person where to click instead of clicking: a mark over it, with your words beside, until they do it. \
                     For who asks where or how, or wants to learn or do it themselves. One step at a time: look, point, and look again.",
                    json!({
                        "element": {"type": "integer"}, "name": {"type": "string"},
                        "kind": {"type": "string", "description": "With name, if several share it"},
                        "nth": {"type": "integer", "description": "With name, which of the ones alike, from 0"},
                        "x": place, "y": place,
                        "say": {"type": "string", "description": "What to do there, in a few words and in their language: “Clique em Salvar”"},
                        "seconds": {"type": "number", "minimum": 5, "maximum": 150, "description": "How long to wait for them; 60 if not said"},
                    }),
                    &["say"],
                )
            },
        ];
        if self.only_shows.load(Ordering::Relaxed) {
            tools.retain(|tool| !["click", "type_text", "press_keys"].contains(&tool.name.as_str()));
        }
        tools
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
            "point_at" => Some(text("say")?.to_owned()),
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
