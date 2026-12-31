//! The tools with hands that only take note of what they were told to do.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use image::RgbaImage;
use navi_computer::reading::Area;
use navi_computer::{Button, Computer, Element, Focus, Hands, Key, Pointed, Shot, Size, WindowInfo};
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
    /// Where the second element is.
    place: Option<Area>,
    /// Where the person will have pressed the mouse, each time it is asked.
    presses: Vec<Option<(i32, i32)>>,
    program: &'static str,
    title: &'static str,
    magnified: f32,
    slow: bool,
    /// After it waits this many times, they press the second element, and it goes away at once.
    clicks_after: Option<usize>,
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
        let Room { window: (id, process), program: app, title, .. } = *self.room();
        Ok(WindowInfo { id, title: title.into(), app: app.into(), process })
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
    fn area_of(&mut self, _element: usize) -> Option<Area> {
        self.room().place
    }
    fn pressed(&mut self) -> Option<(i32, i32)> {
        let mut room = self.room();
        if room.presses.is_empty() { None } else { room.presses.remove(0) }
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
    fn resize(&mut self, larger: bool) -> Result<(), String> {
        self.note(format!("wheel {larger}"))
    }
    fn magnify(&mut self, to: Size) -> Result<f32, String> {
        let mut room = self.room();
        room.magnified = match to {
            Size::Larger => room.magnified + 1.0,
            Size::Smaller => (room.magnified - 1.0).max(1.0),
            Size::Normal => 1.0,
        };
        Ok(room.magnified)
    }
    fn magnified(&mut self) -> f32 {
        self.room().magnified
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
    fn wait(&mut self, milliseconds: u64) {
        let mut room = self.room();
        room.clicks_after = room.clicks_after.and_then(|left| left.checked_sub(1));
        if room.clicks_after == Some(0)
            && let Some(place) = room.place.take()
        {
            room.presses = vec![Some((place.left, place.top))];
        }
        let slow = room.slow;
        drop(room);
        if slow {
            std::thread::sleep(std::time::Duration::from_millis(milliseconds));
        }
    }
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
        place: Some(Area { left: 100, top: 100, right: 180, bottom: 130 }),
        presses: Vec::new(),
        program: "notepad",
        title: "Nota",
        magnified: 1.0,
        slow: false,
        clicks_after: None,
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

#[tokio::test]
async fn it_goes_to_an_app_that_is_open_and_opens_one_that_is_not() {
    let (computer, hands) = computer();
    assert!(!computer.go_to("WhatsApp".into()).await.failed && !computer.go_to("Bloco de Notas".into()).await.failed);
    assert_eq!(hands.done(), ["switch 2", "switch 1"]);
    assert!(!computer.go_to("Calculadora".into()).await.failed);
    assert_eq!(hands.done(), ["open app:calc"]);
    for place in [r"C:\x.exe", "file:///c:/x.exe", "ms-settings:"] {
        assert!(computer.go_to(place.into()).await.failed, "{place} is no app");
    }
    assert!(hands.done().is_empty());
    assert!(!computer.go_back(2).await.failed && computer.go_back(7).await.failed);
    assert_eq!(hands.done(), ["switch 2"]);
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
async fn it_shows_where_to_click_and_waits_for_them() {
    let (computer, hands) = computer();
    let mut pointed = computer.pointed().expect("what is shown");
    assert!(computer.pointed().is_none(), "there is one who shows it");
    // They press somewhere else, and then there.
    hands.room().presses = vec![None, None, Some((5, 5)), None, Some((185, 134))];
    let output = call(&computer, "point_at", json!({"name": "Próximo", "say": "Clique em Próximo"})).await;
    assert!(!output.failed && output.text.contains("clicked"), "{}", output.text);
    let shown = Pointed { area: hands.room().place.expect("a place"), say: "Clique em Próximo".into() };
    assert_eq!(pointed.try_recv(), Ok(Some(shown)));
    assert_eq!(pointed.try_recv(), Ok(None), "and the mark goes away");
    assert!(hands.done().is_empty(), "it did nothing itself");

    // What they press turns into something else at once, whenever that is.
    let place = hands.room().place;
    for after in 1..=11 {
        (hands.room().place, hands.room().clicks_after) = (place, Some(after));
        let output = call(&computer, "point_at", json!({"name": "Próximo", "say": "Ali", "seconds": 5})).await;
        assert!(output.text.contains("clicked"), "{after}: {}", output.text);
    }
    hands.room().place = place;

    // Nobody presses anything.
    let output = call(&computer, "point_at", json!({"name": "Próximo", "say": "Ali", "seconds": 5})).await;
    assert!(output.text.contains("have not clicked"), "{}", output.text);
    hands.room().place = None;
    assert!(call(&computer, "point_at", json!({"name": "Próximo", "say": "Ali"})).await.failed, "it is out of sight");
    assert!(call(&computer, "point_at", json!({"name": "Próximo"})).await.failed, "nothing to say");
    while let Ok(last) = pointed.try_recv() {
        assert!(last.is_none() || last.is_some_and(|last| last.say == "Ali"));
    }

    // Shown and gone: maybe they did it with the keyboard.
    hands.room().place = Some(Area { left: 0, top: 0, right: 9, bottom: 9 });
    hands.room().escape = true;
    let output = call(&computer, "point_at", json!({"name": "Próximo", "say": "Ali"})).await;
    assert!(output.stopped, "Esc ends it");
}

#[tokio::test]
async fn what_the_person_asks_does_not_wait_for_what_only_waits() {
    let (computer, hands) = computer();
    // Real time, as a person takes.
    hands.room().slow = true;
    let place = hands.room().place;
    let until = json!({"until": "Relatório pronto", "seconds": 1.5});
    // Asked while it waits, or before it had even begun: it is done at once, and the other goes on waiting.
    for after in [150, 0] {
        for (tool, arguments, end) in [
            ("point_at", json!({"name": "Próximo", "say": "Ali"}), "clicked there"),
            ("wait", until.clone(), "did not show up"),
        ] {
            (hands.room().place, hands.room().clicks_after) = (place, Some(15));
            let began = std::time::Instant::now();
            let waiting = async { (call(&computer, tool, arguments).await, began.elapsed()) };
            let asking = async {
                tokio::time::sleep(std::time::Duration::from_millis(after)).await;
                let context = computer.context().await;
                (context, computer.zoom(Size::Larger, false, Some(1)).await, began.elapsed())
            };
            let ((waited, ended), (context, zoomed, answered)) = tokio::join!(waiting, asking);
            assert!(context.is_some() && !zoomed.failed && answered < ended, "{answered:?} of {ended:?}");
            assert!(waited.text.contains(end), "{}", waited.text);
        }
    }
    // What another AI wants meanwhile has its turn after that, and is not lost.
    let (waited, read) = tokio::join!(call(&computer, "wait", until), call(&computer, "read_window", json!({})));
    assert!(waited.failed && read.text.contains("Próximo"), "{}", read.text);
}

#[tokio::test]
async fn who_wants_to_do_it_themselves_is_only_shown() {
    let (computer, _) = computer();
    let names = |computer: &Computer| computer.tools().into_iter().map(|tool| tool.name).collect::<Vec<_>>();
    assert!(names(&computer).contains(&"click".to_owned()) && names(&computer).contains(&"point_at".to_owned()));
    computer.only_shows(true);
    let shown = names(&computer);
    for acts in ["click", "type_text", "press_keys"] {
        assert!(!shown.contains(&acts.to_owned()), "{acts}");
    }
    assert!(shown.contains(&"point_at".to_owned()) && shown.contains(&"read_window".to_owned()));
}

#[tokio::test]
async fn things_get_larger_in_the_way_of_each_program_and_back() {
    let (computer, hands) = computer();
    let plus = "keys [Ctrl, Letter('+')]";
    assert!(!computer.zoom(Size::Larger, false, None).await.failed);
    assert_eq!(hands.done(), [plus, plus]);
    computer.zoom(Size::Larger, false, Some(1)).await;
    hands.done();
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!(hands.done(), ["keys [Ctrl, Letter('-')]"; 3], "back to where it was, whatever that is");
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!(hands.done(), ["keys [Ctrl, Letter('0')]"]);

    // Two pages of the same site are one size to a browser: what each was made larger does not tell how much.
    (hands.room().program, hands.room().title) = ("chrome", "Lista - Loja");
    let output = computer.zoom(Size::Larger, false, None).await;
    assert!(!output.text.contains("Loja"), "nobody said that the model may know where they are: {}", output.text);
    hands.room().title = "Sapato - Loja";
    computer.zoom(Size::Larger, false, None).await;
    hands.done();
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!(hands.done(), ["keys [Ctrl, Letter('0')]"]);
    // And in another page, nobody knows how it was.
    computer.zoom(Size::Larger, false, None).await;
    hands.room().title = "Notícias";
    hands.done();
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!(hands.done(), ["keys [Ctrl, Letter('0')]"]);

    // A document that got a name is the same one.
    (hands.room().program, hands.room().title) = ("WINWORD", "Documento1 - Word");
    hands.room().window = (2, 2);
    computer.zoom(Size::Larger, false, Some(3)).await;
    hands.room().title = "Carta - Word";
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!(hands.done(), ["wheel true", "wheel true", "wheel true", "wheel false", "wheel false", "wheel false"]);

    // Only what was changed goes back: the page they like at 125% stays so.
    hands.room().program = "chrome";
    computer.zoom(Size::Larger, true, None).await;
    computer.zoom(Size::Normal, false, None).await;
    assert!(hands.done().is_empty() && hands.room().magnified == 1.0);

    // Theirs stays on when what goes back is the page.
    hands.room().magnified = 2.0;
    computer.zoom(Size::Larger, false, Some(1)).await;
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!((hands.done().len(), hands.room().magnified), (2, 2.0));
    hands.room().magnified = 1.0;

    // One that does not do it by itself: the whole screen.
    hands.room().program = "sistema-antigo";
    hands.room().window = (3, 3);
    let output = computer.zoom(Size::Larger, false, None).await;
    assert!(output.text.contains("200%") && hands.done().is_empty(), "{}", output.text);
    computer.zoom(Size::Normal, false, None).await;
    assert_eq!(hands.room().magnified, 1.0);
    assert!(computer.zoom(Size::Larger, true, Some(2)).await.text.contains("300%"), "asked for by name");
}

#[tokio::test]
async fn only_waiting_and_pointing_are_free() {
    let (computer, _) = computer();
    for tool in computer.tools() {
        let is_free = ["wait", "point_at"].contains(&tool.name.as_str());
        let wanted = if is_free { Permission::Free } else { Permission::AskEachConversation };
        assert_eq!(tool.permission, wanted, "{}", tool.name);
    }
    let context = computer.context().await.expect("a context");
    assert_eq!((context.window.app.as_str(), context.selection), ("notepad", None));

    let broken = Computer::with(|| Err::<FakeHands, _>("sem mãos".to_owned()));
    assert_eq!(call(&broken, "read_window", json!({})).await.text, "sem mãos");
    assert!(broken.context().await.is_none());
}
