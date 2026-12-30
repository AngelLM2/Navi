//! The tools with hands that only take note of what they were told to do.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use image::RgbaImage;
use navi_computer::{Button, Computer, Element, Focus, Hands, Key, Shot, WindowInfo};
use navi_core::tools::{Permission, ToolOutput, ToolSource};
use serde_json::{Map, Value, json};

struct Room {
    done: Vec<String>,
    focus: Focus,
    /// The window the person is in: its id and its process.
    window: (isize, u32),
    /// What the second element is called now.
    second: Option<String>,
    escape: bool,
    /// After this many things done, the person goes to window 9.
    leaves_after: usize,
}

#[derive(Clone)]
struct FakeHands(Arc<Mutex<Room>>);

impl FakeHands {
    fn room(&self) -> MutexGuard<'_, Room> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note(&self, what: String) -> Result<(), String> {
        let mut room = self.room();
        room.done.push(what);
        if room.done.len() == room.leaves_after {
            room.window = (9, 9);
        }
        Ok(())
    }

    fn done(&self) -> Vec<String> {
        std::mem::take(&mut self.room().done)
    }
}

impl Hands for FakeHands {
    fn window(&mut self) -> Result<WindowInfo, String> {
        let (id, process) = self.room().window;
        Ok(WindowInfo { id, title: "Nota".into(), app: "notepad".into(), process })
    }
    fn windows(&mut self) -> Result<Vec<WindowInfo>, String> {
        let window = |id, title: &str, app: &str| WindowInfo { id, title: title.into(), app: app.into(), process: 1 };
        Ok(vec![window(1, "Nota", "notepad"), window(2, "Conversas", "WhatsApp")])
    }
    fn switch_to(&mut self, window: isize) -> Result<(), String> {
        self.room().window = (window, 1);
        self.note(format!("switch {window}"))
    }
    fn is_there(&mut self, window: isize) -> bool {
        self.room().window.0 == window
    }
    fn elements(&mut self) -> Result<Vec<Element>, String> {
        let element = |kind: &str, name: &str, value: &str, enabled| Element {
            kind: kind.into(),
            name: name.into(),
            value: value.into(),
            enabled,
        };
        let second = self.room().second.clone().unwrap_or_default();
        Ok(vec![
            element("Button", "Abrir", "", true),
            element("Button", &second, "", true),
            element("Edit", "Título", "Oi", false),
        ])
    }
    fn name_of(&mut self, element: usize) -> Option<String> {
        if element == 1 { self.room().second.clone() } else { Some(["Abrir", "", "Título"][element].into()) }
    }
    fn press(&mut self, element: usize, button: Button, times: u32) -> Result<(), String> {
        self.note(format!("press {element} {button:?} {times}"))
    }
    fn shot(&mut self, whole_screen: bool) -> Result<Shot, String> {
        let (width, height) = if whole_screen { (3136, 1764) } else { (800, 600) };
        Ok(Shot { image: RgbaImage::new(width, height), left: -100, top: 50 })
    }
    fn name_at(&mut self, x: i32, _y: i32) -> Option<String> {
        Some(if x < 0 { "Excluir".into() } else { "Nada".into() })
    }
    fn click(&mut self, x: i32, y: i32, button: Button, times: u32) -> Result<(), String> {
        self.note(format!("click {x},{y} {button:?} {times}"))
    }
    fn scroll(&mut self, at: Option<(i32, i32)>, right: i32, down: i32) -> Result<(), String> {
        self.note(format!("scroll {at:?} {right},{down}"))
    }
    fn focus(&mut self) -> Focus {
        self.room().focus.clone()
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
        std::mem::take(&mut self.room().escape)
    }
    fn wait(&mut self, _milliseconds: u64) {}
}

fn computer() -> (Computer, FakeHands) {
    let focus = Focus {
        window: "Chat".into(),
        app: "whatsapp".into(),
        name: "Mensagem".into(),
        takes_text: true,
        known: true,
        ..Focus::default()
    };
    let room = Room {
        done: Vec::new(),
        focus,
        window: (1, 1),
        second: Some("Próximo".into()),
        escape: false,
        leaves_after: usize::MAX,
    };
    let hands = FakeHands(Arc::new(Mutex::new(room)));
    let theirs = hands.clone();
    let computer = Computer::with(move || Ok(theirs));
    computer.begin();
    (computer, hands)
}

fn object(arguments: Value) -> Map<String, Value> {
    let Value::Object(arguments) = arguments else { panic!("an object") };
    arguments
}

async fn danger(computer: &Computer, name: &str, arguments: Value) -> Option<String> {
    computer.danger(name, &object(arguments)).await
}

/// As the agent does it: judged, and then done.
async fn call(computer: &Computer, name: &str, arguments: Value) -> ToolOutput {
    danger(computer, name, arguments.clone()).await;
    computer.call(name, object(arguments)).await
}

#[tokio::test]
async fn reads_a_window_and_clicks_by_number() {
    let (computer, hands) = computer();
    assert!(call(&computer, "click", json!({"element": 0})).await.failed, "nothing was read yet");
    let read = call(&computer, "read_window", json!({})).await.text;
    assert!(read.contains("Nota (notepad)") && read.contains("[0] Button \"Abrir\"\n"), "{read}");
    assert!(read.contains("[2] Edit \"Título\" = \"Oi\" (disabled)"), "{read}");
    assert!(!call(&computer, "click", json!({"element": 0, "double": true})).await.failed);
    assert!(call(&computer, "click", json!({"element": 2})).await.failed, "it is disabled");
    assert!(call(&computer, "click", json!({"element": 9})).await.failed);
    assert!(call(&computer, "click", json!({})).await.failed);
    assert_eq!(hands.done(), ["press 0 Left 2"]);
}

#[tokio::test]
async fn clicks_by_name_in_the_window_as_it_is_now() {
    let (computer, hands) = computer();
    let read = call(&computer, "read_window", json!({})).await;
    assert_eq!(read.place.as_deref(), Some("notepad"), "it may have notes about it");
    assert!(!call(&computer, "click", json!({"name": "próximo"})).await.failed);
    hands.room().second = Some("Finalizar compra".into());
    assert!(call(&computer, "click", json!({"name": "Próximo"})).await.text.contains("nothing called"));
    assert!(
        call(&computer, "click", json!({"element": 0})).await.text.contains("numbers changed"),
        "they are of the old one"
    );
    assert!(danger(&computer, "click", json!({"name": "finalizar"})).await.is_some(), "judged by the name it has");
    assert!(!call(&computer, "click", json!({"name": "Abrir", "kind": "Button"})).await.failed);
    assert_eq!(hands.done(), ["press 1 Left 1", "press 0 Left 1"]);

    assert!(!call(&computer, "wait", json!({"until": "TÍTULO"})).await.failed);
    call(&computer, "read_window", json!({})).await;
    assert!(call(&computer, "wait", json!({"until": "nunca", "seconds": 1})).await.failed);
    assert!(call(&computer, "click", json!({"element": 0})).await.failed, "the window was looked at in the meantime");
}

#[tokio::test]
async fn a_button_is_judged_by_its_name_of_now() {
    let (computer, hands) = computer();
    call(&computer, "read_window", json!({})).await;
    assert_eq!(danger(&computer, "click", json!({"element": 1})).await, None);
    hands.room().second = Some("Finalizar compra".into());
    assert!(danger(&computer, "click", json!({"element": 1})).await.expect("a warning").contains("Finalizar"));
    assert!(call(&computer, "click", json!({"element": 1})).await.failed, "it is not what the model read");
    hands.room().second = None;
    assert!(danger(&computer, "click", json!({"element": 1})).await.is_some(), "it cannot be known: ask");
    assert!(hands.done().is_empty());

    // It turned into something else while the person was being asked about the other.
    hands.room().second = Some("Próximo".into());
    assert_eq!(danger(&computer, "click", json!({"element": 1})).await, None);
    hands.room().second = Some("Enviar".into());
    assert!(computer.call("click", object(json!({"element": 1}))).await.failed);
    assert!(hands.done().is_empty());
}

#[tokio::test]
async fn what_was_allowed_is_done_only_there() {
    let (computer, hands) = computer();
    call(&computer, "read_window", json!({})).await;
    let enter = json!({"keys": "enter"});
    assert!(danger(&computer, "press_keys", enter.clone()).await.is_some());
    hands.room().window = (9, 9);
    let output = computer.call("press_keys", object(enter.clone())).await;
    assert!(output.failed && output.text.contains("another window"), "{}", output.text);

    // Judged in the new window, but the model never saw it.
    assert!(call(&computer, "press_keys", enter.clone()).await.failed);
    // Something else than what was judged, or nothing judged at all.
    call(&computer, "read_window", json!({})).await;
    danger(&computer, "press_keys", json!({"keys": "down"})).await;
    assert!(computer.call("press_keys", object(enter.clone())).await.failed);
    assert!(computer.call("press_keys", object(enter.clone())).await.failed);
    assert!(hands.done().is_empty());

    // A dialog of the same program is the same place.
    hands.room().window = (10, 9);
    assert!(!call(&computer, "press_keys", enter).await.failed);
    assert_eq!(hands.done(), ["keys [Enter]"]);
}

#[tokio::test]
async fn places_in_a_picture_are_places_on_the_screen() {
    let (computer, hands) = computer();
    assert!(call(&computer, "click", json!({"x": 1, "y": 1})).await.failed, "there is no picture yet");
    let seen = call(&computer, "look_at_screen", json!({"whole_screen": true})).await;
    assert_eq!((seen.pictures.len(), seen.pictures[0].kind.as_str()), (1, "image/jpeg"));
    assert!(seen.text.contains("1568x882"), "{}", seen.text);
    // Half the size: 100 in the picture is 201 from the corner.
    call(&computer, "click", json!({"x": 100, "y": 10, "button": "right"})).await;
    assert!(call(&computer, "click", json!({"x": 1568, "y": 10})).await.failed, "outside");
    call(&computer, "look_at_screen", json!({})).await;
    call(&computer, "scroll", json!({"direction": "down", "amount": 2, "x": 7, "y": 0})).await;
    assert_eq!(hands.done(), ["click 101,71 Right 1", "scroll Some((-93, 50)) 0,1", "scroll Some((-93, 50)) 0,1"]);

    assert!(danger(&computer, "click", json!({"x": 5, "y": 5})).await.expect("a warning").contains("Excluir"));
    assert_eq!(danger(&computer, "click", json!({"x": 500, "y": 5})).await, None);
}

#[tokio::test]
async fn types_in_bites_and_asks_about_more_than_a_line() {
    let (computer, hands) = computer();
    call(&computer, "read_window", json!({})).await;
    assert!(danger(&computer, "type_text", json!({"text": "uma linha"})).await.is_none());
    assert!(danger(&computer, "type_text", json!({"text": "cmd /c x\n"})).await.is_some());
    assert!(!call(&computer, "type_text", json!({"text": "oi\r\ntudo\tbem"})).await.failed);
    assert_eq!(hands.done(), ["write oi", "keys [Shift, Enter]", "write tudo", "keys [Tab]", "write bem"]);
    assert!(call(&computer, "type_text", json!({"text": "a\u{1b}b"})).await.failed, "a hidden character");
    hands.done();

    // The person goes away after the second bite: the rest is not typed elsewhere.
    hands.room().leaves_after = 2;
    let output = call(&computer, "type_text", json!({"text": "x".repeat(100)})).await;
    assert!(output.failed && !output.stopped && output.text.contains("halfway"), "{}", output.text);
    assert_eq!(hands.done().len(), 2);
}

#[tokio::test]
async fn a_password_is_only_for_the_person() {
    let (computer, hands) = computer();
    call(&computer, "read_window", json!({})).await;
    hands.room().focus.password = true;
    assert!(call(&computer, "type_text", json!({"text": "1234"})).await.failed);
    for keys in ["a", "ctrl+v", "shift+insert", "space"] {
        assert!(call(&computer, "press_keys", json!({"keys": keys})).await.failed, "{keys}");
    }
    assert!(hands.done().is_empty());
    assert!(!call(&computer, "press_keys", json!({"keys": "tab"})).await.failed, "it may leave the field");
}

#[tokio::test]
async fn escape_stops_it_but_not_an_old_one() {
    let (computer, hands) = computer();
    hands.room().escape = true;
    computer.begin();
    call(&computer, "read_window", json!({})).await;
    assert!(!call(&computer, "press_keys", json!({"keys": "down"})).await.stopped, "it was before the question");
    hands.done();

    hands.room().escape = true;
    let output = call(&computer, "press_keys", json!({"keys": "down"})).await;
    assert!(output.stopped && output.failed);
    assert!(hands.done().is_empty());
    assert!(!call(&computer, "press_keys", json!({"keys": "down"})).await.stopped, "only once");

    // While the person was being asked, it was to close something else: then they said yes.
    danger(&computer, "press_keys", json!({"keys": "enter"})).await;
    hands.room().escape = true;
    assert!(!computer.call("press_keys", object(json!({"keys": "enter"}))).await.stopped);
}

#[tokio::test]
async fn opens_apps_by_name_and_places_as_they_are() {
    let (computer, hands) = computer();
    call(&computer, "open", json!({"what": "calculadora"})).await;
    call(&computer, "open", json!({"what": "https://navi.dev"})).await;
    assert!(call(&computer, "open", json!({"what": "Photoshop"})).await.failed);
    call(&computer, "switch_to_window", json!({"window": "whats"})).await;
    assert_eq!(hands.done(), ["open app:calc", "open https://navi.dev", "switch 2"]);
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
