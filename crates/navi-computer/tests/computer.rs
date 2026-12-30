//! The tools with hands that only take note of what they were told to do.

use std::sync::{Arc, Mutex};

use image::RgbaImage;
use navi_computer::{Button, Computer, Element, Focus, Hands, Key, Shot, WindowInfo};
use navi_core::tools::{Permission, ToolOutput, ToolSource};
use serde_json::{Value, json};

#[derive(Default)]
struct Room {
    done: Vec<String>,
    focus: Focus,
    escape: bool,
}

struct FakeHands(Arc<Mutex<Room>>);

impl FakeHands {
    fn note(&self, what: String) -> Result<(), String> {
        self.0.lock().expect("the room").done.push(what);
        Ok(())
    }
}

impl Hands for FakeHands {
    fn window(&mut self) -> Result<WindowInfo, String> {
        Ok(WindowInfo { id: 1, title: "Nota".into(), app: "notepad".into() })
    }
    fn windows(&mut self) -> Result<Vec<WindowInfo>, String> {
        let window = |id, title: &str, app: &str| WindowInfo { id, title: title.into(), app: app.into() };
        Ok(vec![window(1, "Nota", "notepad"), window(2, "Conversas", "WhatsApp")])
    }
    fn switch_to(&mut self, window: isize) -> Result<(), String> {
        self.note(format!("switch {window}"))
    }
    fn elements(&mut self) -> Result<Vec<Element>, String> {
        let element = |kind: &str, name: &str, value: &str, enabled| Element {
            kind: kind.into(),
            name: name.into(),
            value: value.into(),
            enabled,
        };
        Ok(vec![
            element("Button", "Abrir", "", true),
            element("Button", "Enviar", "", true),
            element("Edit", "Título", "Oi", false),
        ])
    }
    fn press(&mut self, element: usize, button: Button, times: u32) -> Result<(), String> {
        self.note(format!("press {element} {button:?} {times}"))
    }
    fn shot(&mut self, whole_screen: bool) -> Result<Shot, String> {
        let (width, height) = if whole_screen { (3136, 1764) } else { (800, 600) };
        Ok(Shot { image: RgbaImage::new(width, height), left: -100, top: 50 })
    }
    fn name_at(&mut self, x: i32, _y: i32) -> String {
        if x < 0 { "Excluir".into() } else { "Nada".into() }
    }
    fn click(&mut self, x: i32, y: i32, button: Button, times: u32) -> Result<(), String> {
        self.note(format!("click {x},{y} {button:?} {times}"))
    }
    fn scroll(&mut self, at: Option<(i32, i32)>, right: i32, down: i32) -> Result<(), String> {
        self.note(format!("scroll {at:?} {right},{down}"))
    }
    fn focus(&mut self) -> Focus {
        self.0.lock().expect("the room").focus.clone()
    }
    fn write(&mut self, text: &str) -> Result<(), String> {
        self.note(format!("write {text}"))
    }
    fn keys(&mut self, keys: &[Key]) -> Result<(), String> {
        self.note(format!("keys {keys:?}"))
    }
    fn apps(&mut self) -> Result<Vec<(String, String)>, String> {
        Ok(vec![("Calculadora".into(), "app:calc".into())])
    }
    fn open(&mut self, what: &str) -> Result<(), String> {
        self.note(format!("open {what}"))
    }
    fn selection(&mut self) -> Option<String> {
        Some("  ".into())
    }
    fn stopped(&mut self) -> bool {
        std::mem::take(&mut self.0.lock().expect("the room").escape)
    }
    fn wait(&mut self, _milliseconds: u64) {}
}

fn computer() -> (Computer, Arc<Mutex<Room>>) {
    let room = Arc::new(Mutex::new(Room::default()));
    let hands = FakeHands(room.clone());
    (Computer::with(move || Ok(hands)), room)
}

async fn call(computer: &Computer, name: &str, arguments: Value) -> ToolOutput {
    let Value::Object(arguments) = arguments else { panic!("an object") };
    computer.call(name, arguments).await
}

async fn danger(computer: &Computer, name: &str, arguments: Value) -> Option<String> {
    let Value::Object(arguments) = arguments else { panic!("an object") };
    computer.danger(name, &arguments).await
}

fn done(room: &Mutex<Room>) -> Vec<String> {
    std::mem::take(&mut room.lock().expect("the room").done)
}

#[tokio::test]
async fn reads_a_window_and_clicks_by_number() {
    let (computer, room) = computer();
    assert!(call(&computer, "click", json!({"element": 0})).await.failed, "nothing was read yet");
    let read = call(&computer, "read_window", json!({})).await.text;
    assert!(read.contains("Nota (notepad)") && read.contains("[0] Button \"Abrir\"\n"), "{read}");
    assert!(read.contains("[2] Edit \"Título\" = \"Oi\" (disabled)"), "{read}");
    assert!(!call(&computer, "click", json!({"element": 0, "double": true})).await.failed);
    assert!(call(&computer, "click", json!({"element": 2})).await.failed, "it is disabled");
    assert!(call(&computer, "click", json!({"element": 9})).await.failed);
    assert!(call(&computer, "click", json!({})).await.failed);
    assert_eq!(done(&room), ["press 0 Left 2"]);

    assert_eq!(danger(&computer, "click", json!({"element": 0})).await, None);
    assert!(danger(&computer, "click", json!({"element": 1})).await.expect("a warning").contains("Enviar"));
}

#[tokio::test]
async fn places_in_a_picture_are_places_on_the_screen() {
    let (computer, room) = computer();
    assert!(call(&computer, "click", json!({"x": 1, "y": 1})).await.failed, "there is no picture yet");
    let seen = call(&computer, "look_at_screen", json!({"whole_screen": true})).await;
    assert_eq!((seen.pictures.len(), seen.pictures[0].kind.as_str()), (1, "image/jpeg"));
    assert!(seen.text.contains("1568x882"), "{}", seen.text);
    // Half the size: 100 in the picture is 201 from the corner.
    call(&computer, "click", json!({"x": 100, "y": 10, "button": "right"})).await;
    assert!(call(&computer, "click", json!({"x": 1568, "y": 10})).await.failed, "outside");
    call(&computer, "look_at_screen", json!({})).await;
    call(&computer, "scroll", json!({"direction": "down", "amount": 3, "x": 7, "y": 0})).await;
    assert_eq!(done(&room), ["click 101,71 Right 1", "scroll Some((-93, 50)) 0,3"]);

    assert!(danger(&computer, "click", json!({"x": 5, "y": 5})).await.expect("a warning").contains("Excluir"));
    assert_eq!(danger(&computer, "click", json!({"x": 500, "y": 5})).await, None);
}

#[tokio::test]
async fn types_but_never_a_password_nor_enter_unasked() {
    let (computer, room) = computer();
    room.lock().expect("the room").focus =
        Focus { window: "Chat".into(), name: "Mensagem".into(), takes_text: true, ..Focus::default() };
    assert!(!call(&computer, "type_text", json!({"text": "oi\ntudo"})).await.failed);
    assert!(danger(&computer, "press_keys", json!({"keys": "enter"})).await.is_some());
    assert!(danger(&computer, "press_keys", json!({"keys": "ctrl+a"})).await.is_none());
    call(&computer, "press_keys", json!({"keys": "down", "times": 2})).await;
    assert_eq!(done(&room), ["write oi\ntudo", "keys [Down]", "keys [Down]"]);

    room.lock().expect("the room").focus.password = true;
    assert!(call(&computer, "type_text", json!({"text": "1234"})).await.failed);
    assert!(done(&room).is_empty());
}

#[tokio::test]
async fn escape_stops_it() {
    let (computer, room) = computer();
    room.lock().expect("the room").escape = true;
    let output = call(&computer, "press_keys", json!({"keys": "a"})).await;
    assert!(output.stopped && output.failed);
    assert!(done(&room).is_empty());
    assert!(!call(&computer, "press_keys", json!({"keys": "a"})).await.stopped, "only once");
}

#[tokio::test]
async fn opens_apps_by_name_and_places_as_they_are() {
    let (computer, room) = computer();
    call(&computer, "open", json!({"what": "calculadora"})).await;
    call(&computer, "open", json!({"what": "https://navi.dev"})).await;
    assert!(call(&computer, "open", json!({"what": "Photoshop"})).await.failed);
    call(&computer, "switch_to_window", json!({"window": "whats"})).await;
    assert_eq!(done(&room), ["open app:calc", "open https://navi.dev", "switch 2"]);
    assert!(danger(&computer, "open", json!({"what": "C:\\x.exe"})).await.is_some());
}

#[tokio::test]
async fn nothing_is_free_but_waiting() {
    let (computer, _) = computer();
    for tool in computer.tools() {
        let wanted = if tool.name == "wait" { Permission::Free } else { Permission::AskEachConversation };
        assert_eq!(tool.permission, wanted, "{}", tool.name);
    }
    let context = computer.context().await.expect("a context");
    assert_eq!((context.window.app.as_str(), context.selection), ("notepad", None));

    let broken = Computer::with(|| Err::<FakeHands, _>("sem mãos".to_owned()));
    assert_eq!(call(&broken, "read_window", json!({})).await.text, "sem mãos");
    assert!(broken.context().await.is_none());
}
