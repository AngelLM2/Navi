//! A lesson for real: somebody does a task in a browser, or in Notepad, and somebody else is taken through it,
//! with the mouse and the keyboard of this Windows. It opens windows, so it runs only when asked:
//! `cargo test -p navi-computer --test guide -- --ignored --nocapture chrome`.
#![cfg(windows)]
#![allow(unsafe_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use navi_computer::guide::{Move, News, Now, State, Teacher};
use navi_computer::reading::Area;
use navi_core::data::guides::{Act, Guide, Press, Stage};
use uiautomation::inputs::Keyboard;
use uiautomation::types::{Handle, TreeScope, UIProperty};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, SW_MINIMIZE, SetCursorPos, ShowWindow,
};
use windows::core::BOOL;

const PAGE: &str = include_str!("loja.html");

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = format!("http://{}/", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        for mut socket in listener.incoming().map_while(Result::ok) {
            // One at a time would hold all behind a connection that a browser opens and leaves.
            std::thread::spawn(move || {
                let mut asked = [0; 2048];
                let _ = socket.read(&mut asked);
                std::thread::sleep(Duration::from_millis(250));
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    PAGE.len()
                );
                let _ = socket.write_all(head.as_bytes()).and_then(|()| socket.write_all(PAGE.as_bytes()));
            });
        }
    });
    address
}

fn browser(name: &str, address: &str) -> Option<Child> {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
    let profile = std::env::temp_dir().join(format!("navi-aula-{name}"));
    std::fs::create_dir_all(&profile).expect("a profile");
    let program = match name {
        "chrome" => folder("ProgramFiles").join(r"Google\Chrome\Application\chrome.exe"),
        "msedge" => folder("ProgramFiles(x86)").join(r"Microsoft\Edge\Application\msedge.exe"),
        _ => folder("ProgramFiles").join(r"Mozilla Firefox\firefox.exe"),
    };
    let mut command = Command::new(program);
    if name == "firefox" {
        let quiet = "user_pref(\"browser.preonboarding.enabled\", false);\nuser_pref(\"termsofuse.bypassNotification\", true);\n\
                     user_pref(\"browser.aboutwelcome.enabled\", false);\nuser_pref(\"browser.shell.checkDefaultBrowser\", false);\n\
                     user_pref(\"signon.rememberSignons\", false);\n";
        std::fs::write(profile.join("user.js"), quiet).expect("its settings");
        command.arg("-profile").arg(&profile);
    } else {
        command.arg(format!("--user-data-dir={}", profile.display())).args([
            "--no-first-run",
            "--no-default-browser-check",
            "--start-maximized",
        ]);
    }
    command.arg(address).spawn().ok()
}

/// What somebody sees in front of them. Firefox, when another program opens a page in it, leaves there a window
/// that nobody can see.
fn front() -> HWND {
    unsafe extern "system" fn is_seen(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: plain questions; and `found` is the variable below, which nobody else has during the call.
        unsafe {
            if !IsWindowVisible(window).as_bool() || GetWindowTextLengthW(window) == 0 {
                return true.into();
            }
            *(found.0 as *mut HWND) = window;
        }
        false.into()
    }
    // SAFETY: plain questions about windows, from the one on top down; and `seen` lives through the call.
    unsafe {
        let mut seen = GetForegroundWindow();
        if !IsWindowVisible(seen).as_bool() {
            let _ = EnumWindows(Some(is_seen), LPARAM(&raw mut seen as isize));
        }
        seen
    }
}

/// Somebody: what they see, by its name, and their hands.
struct Person {
    automation: UIAutomation,
}

impl Person {
    fn new() -> Self {
        Self { automation: UIAutomation::new().expect("eyes") }
    }

    fn all(&self, name: &str) -> Vec<UIElement> {
        let front = front();
        let look = || -> uiautomation::Result<Vec<UIElement>> {
            let named = self.automation.create_property_condition(UIProperty::Name, Variant::from(name), None)?;
            let front = self.automation.element_from_handle(Handle::from(front))?;
            let mut all = front.find_all(TreeScope::Descendants, &named)?;
            if all.is_empty() {
                // A list that opened is a window of its own.
                let everything = self.automation.create_true_condition()?;
                let same = |window: &UIElement| window.get_process_id().ok() == front.get_process_id().ok();
                let windows = self.automation.get_root_element()?.find_all(TreeScope::Children, &everything)?;
                for window in windows.iter().filter(|window| same(window)) {
                    all.extend(window.find_all(TreeScope::Descendants, &named)?);
                }
            }
            Ok(all)
        };
        let mut all = look().unwrap_or_default();
        // The words inside a button are called like it.
        all.retain(|element| {
            !element.is_offscreen().unwrap_or(true)
                && element.get_control_type().is_ok_and(|kind| format!("{kind:?}") != "Text")
        });
        all
    }

    /// The middle of the one with this name, when it is there.
    fn sees(&self, name: &str, nth: usize) -> (i32, i32) {
        let began = Instant::now();
        loop {
            let place = self.all(name).get(nth).and_then(|element| element.get_bounding_rectangle().ok());
            if let Some(place) = place.filter(|place| place.get_width() > 1) {
                return (place.get_left() + place.get_width() / 2, place.get_top() + place.get_height() / 2);
            }
            assert!(began.elapsed() < Duration::from_secs(15), "“{name}” is not there: {:?}", self.names());
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    /// Everything that has a name in front of them.
    fn names(&self) -> Vec<String> {
        let all = || {
            let everything = self.automation.create_true_condition()?;
            self.automation.element_from_handle(Handle::from(front()))?.find_all(TreeScope::Subtree, &everything)
        };
        let name = |element: UIElement| {
            let kind = element.get_control_type().map(|kind| format!("{kind:?}")).unwrap_or_default();
            element
                .get_name()
                .ok()
                .filter(|name| !name.is_empty() && kind != "Text")
                .map(|name| format!("{kind} {name}"))
        };
        all().unwrap_or_default().into_iter().filter_map(name).take(80).collect()
    }

    /// Each browser calls it something else, and a tab may be called like the button.
    fn presses_the_new_tab(&self) {
        let is_button = |element: &UIElement| {
            element
                .get_control_type()
                .is_ok_and(|kind| matches!(format!("{kind:?}").as_str(), "Button" | "SplitButton"))
        };
        let there = ["New Tab", "New tab", "Open a new tab (Ctrl+T)"]
            .iter()
            .flat_map(|name| self.all(name))
            .find(is_button)
            .and_then(|button| button.get_bounding_rectangle().ok());
        let Some(place) = there else { panic!("no button for a new tab: {:?}", self.names()) };
        self.presses((place.get_left() + place.get_width() / 2, place.get_top() + place.get_height() / 2), 1);
        std::thread::sleep(Duration::from_millis(500));
    }

    fn in_front(&self) -> Option<String> {
        self.automation.element_from_handle(Handle::from(front())).and_then(|window| window.get_name()).ok()
    }

    /// As a hand does it: it gets there, presses, and lets go a moment later.
    fn presses(&self, place: (i32, i32), times: usize) {
        self.presses_after(place, times, Duration::from_millis(120));
    }

    /// Resting there for as long before.
    fn presses_after(&self, (x, y): (i32, i32), times: usize, rests: Duration) {
        let button = |flags: MOUSE_EVENT_FLAGS| {
            let mouse = MOUSEINPUT { dwFlags: flags, ..MOUSEINPUT::default() };
            let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: mouse } };
            // SAFETY: the list holds one whole event, and its size is given.
            unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        };
        // SAFETY: it only moves the pointer.
        unsafe { SetCursorPos(x - 3, y - 2) }.expect("a pointer");
        std::thread::sleep(Duration::from_millis(120));
        unsafe { SetCursorPos(x, y) }.expect("a pointer");
        std::thread::sleep(rests);
        println!("  {} presses {x},{y}", clock());
        for _ in 0..times {
            button(MOUSEEVENTF_LEFTDOWN);
            std::thread::sleep(Duration::from_millis(75));
            button(MOUSEEVENTF_LEFTUP);
            std::thread::sleep(Duration::from_millis(90));
        }
    }

    fn presses_on(&self, name: &str, nth: usize) {
        self.presses(self.sees(name, nth), 1);
        std::thread::sleep(Duration::from_millis(500));
    }

    fn types(&self, keys: &str) {
        Keyboard::new().interval(45).send_keys(keys).expect("a keyboard");
        std::thread::sleep(Duration::from_millis(400));
    }

    /// Somebody who does it every day: they know where it is, and wait for nothing.
    fn is_quick_on(&self, name: &str) {
        self.presses_after(self.sees(name, 0), 1, Duration::from_millis(45));
    }
}

/// Since the first time it is asked for.
fn clock() -> String {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    format!("{:6.2} s", BEGAN.get_or_init(Instant::now).elapsed().as_secs_f32())
}

fn in_short(news: &News) -> String {
    match news {
        News::Watching { steps, paused, trouble } => {
            let last = steps.last().map(Stage::in_words).unwrap_or_default();
            format!("{} steps, paused {paused}, {trouble:?}. Last: {last}", steps.len())
        }
        News::At(Now { step, of, state, area, place, .. }) => {
            let area = area.map(|area| format!("{},{} {}x{}", area.left, area.top, area.width(), area.height()));
            format!("{} of {of}: {state:?} {} em {place}", step + 1, area.unwrap_or_default())
        }
        News::Watched(steps) => format!("it was all: {} steps", steps.len()),
        other => format!("{other:?}"),
    }
}

fn who_is_in_front() -> String {
    let (mut class, mut process) = ([0; 64], 0);
    // SAFETY: plain questions, with buffers that are written up to their size.
    let length = unsafe {
        let front = GetForegroundWindow();
        GetWindowThreadProcessId(front, Some(&raw mut process));
        GetClassNameW(front, &mut class)
    };
    let class = String::from_utf16_lossy(&class[..usize::try_from(length).unwrap_or(0)]);
    let program = Command::new("tasklist").args(["/nh", "/fi", &format!("pid eq {process}")]).output();
    let program = program.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned()).unwrap_or_default();
    format!("{:?}, class {class}, {program}", Person::new().in_front())
}

struct Told {
    /// With the time it was told, and not the one it is read at.
    news: Receiver<(String, News)>,
}

impl Told {
    fn next(&self, longest: Duration) -> Option<News> {
        let (when, news) = self.news.recv_timeout(longest).ok()?;
        println!("  {when} {}", in_short(&news));
        Some(news)
    }

    /// Until it says this; what came before is only shown.
    fn until(&self, what: &str, is_it: impl Fn(&News) -> bool) -> News {
        let began = Instant::now();
        while let Some(news) = self.next(Duration::from_secs(20).saturating_sub(began.elapsed())) {
            if is_it(&news) {
                return news;
            }
        }
        panic!("it never said: {what}. In front: {}", who_is_in_front());
    }

    /// Whoever presses a link while the page is still changing presses nothing, and is taken back to it.
    fn shows_after_a_link(&self, person: &Person, step: usize) -> Option<Area> {
        let shown = |news: &News, step: usize| match news {
            News::At(now) if now.step == step && now.state == State::Show => Some(now.area),
            _ => None,
        };
        let news = self.until(&format!("step {} is there, or the link before it", step + 1), |news| {
            shown(news, step).or_else(|| shown(news, step - 1)).is_some()
        });
        if let Some(area) = shown(&news, step) {
            return area;
        }
        println!("  the link was lost with its page: once more");
        person.presses(middle(shown(&news, step - 1).flatten().expect("a place")), 1);
        self.shows(step)
    }

    fn shows(&self, step: usize) -> Option<Area> {
        let news = self.until(
            &format!("step {} is there", step + 1),
            |news| matches!(news, News::At(now) if now.step == step && now.state == State::Show),
        );
        let News::At(now) = news else { unreachable!() };
        now.area
    }
}

fn teacher() -> (Teacher, Told) {
    let (tell, news) = mpsc::channel();
    let teacher = Teacher::new(move |news| drop(tell.send((clock(), news)))).expect("a teacher");
    (teacher, Told { news })
}

/// Where the mark is; a person takes a moment to see that it moved.
fn middle(area: Area) -> (i32, i32) {
    std::thread::sleep(Duration::from_millis(450));
    (i32::midpoint(area.left, area.right), i32::midpoint(area.top, area.bottom))
}

fn close(mut open: Child) {
    let _ = Command::new("taskkill").args(["/f", "/t", "/pid", &open.id().to_string()]).status();
    let _ = open.wait();
}

/// This computer has a window of its own over all the others, that no person has.
fn put_away_the_terminal() {
    unsafe extern "system" fn put_away(window: HWND, _: LPARAM) -> BOOL {
        let mut title = [0; 200];
        // SAFETY: plain questions about a window, with a buffer that is written up to its size.
        unsafe {
            let length = usize::try_from(GetWindowTextW(window, &mut title)).unwrap_or(0);
            if String::from_utf16_lossy(&title[..length]).contains("hosted-compute-agent") {
                let _ = ShowWindow(window, SW_MINIMIZE);
            }
        }
        true.into()
    }
    // SAFETY: the function above lives as long as the program, and keeps nothing.
    let _ = unsafe { EnumWindows(Some(put_away), LPARAM(0)) };
}

fn a_lesson_in(name: &str) {
    println!("===== {name}");
    put_away_the_terminal();
    let address = serve();
    let open = browser(name, &address).expect("a browser");
    let person = Person::new();
    let (teacher, told) = teacher();
    person.sees("Pedidos", 0);
    std::thread::sleep(Duration::from_secs(2));

    println!("--- who knows does it once");
    teacher.watch();
    told.until("it watches", |news| matches!(news, News::Watching { .. }));
    person.presses_on("Minha conta", 0);
    person.presses_on("E-mail", 0);
    person.types("bia");
    person.presses_on("Senha", 0);
    person.types("segredo123");
    person.presses_on("Entrar", 0);
    std::thread::sleep(Duration::from_millis(1200));
    person.presses_on("Pedidos", 0);
    std::thread::sleep(Duration::from_millis(1200));
    person.presses_on("Buscar", 0);
    person.types("bro{enter}");
    std::thread::sleep(Duration::from_millis(600));
    // “Novembro” is the second of three with the same button.
    person.presses_on("Baixar", 1);
    std::thread::sleep(Duration::from_millis(500));
    person.types("{end}");
    person.presses_on("Exportar tudo", 0);
    teacher.step(Move::Finish);
    let News::Watched(steps) = told.until("it was all", |news| matches!(news, News::Watched(_))) else {
        unreachable!()
    };
    let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
    println!("{words:#?}");
    let host = address.trim_start_matches("http://").trim_end_matches('/');
    assert_eq!(
        words,
        [
            format!("Abra o site {host}").as_str(),
            "Clique em “Minha conta”",
            "Escreva em “E-mail”",
            "Preencha “Senha”. O Navi não vê o que você escreve aí",
            "Clique em “Entrar”",
            "Clique em “Pedidos”",
            "Escreva em “Buscar” e aperte Enter",
            "Clique em “Baixar”",
            "Clique em “Exportar tudo”",
        ]
    );
    assert!(steps.iter().any(|step| step.typed == "bia") && steps.iter().all(|step| !step.typed.contains("segredo")));
    let Act::Press { thing, .. } = &steps[7].act else { panic!("a press") };
    assert_eq!(thing.nth, 1, "which of the three");

    println!("--- who does not know is taken through it");
    let guide = Guide { name: "Baixar o relatório".into(), steps, ..Guide::default() };
    // They are somewhere else.
    let _ = browser(name, "about:blank");
    std::thread::sleep(Duration::from_millis(1500));
    teacher.teach(guide.clone(), 0);
    assert_eq!(told.shows(0), None, "it asks for the page");
    let _ = browser(name, &address);
    let account = told.shows(1).expect("a place");
    let theirs = person.sees("Minha conta", 0);
    println!("  it marks {account:?}; it is at {theirs:?}");
    assert!(account.holds(theirs.0, theirs.1, 0));
    // They press something else first.
    person.presses_on("Início", 0);
    told.until("that was not it", |news| matches!(news, News::At(now) if now.state == State::Missed));
    std::thread::sleep(Duration::from_millis(900));
    person.presses(person.sees("Minha conta", 0), 1);
    person.presses(middle(told.shows(2).expect("a place")), 1);
    person.types("ana");
    let secret = told.shows(3).expect("a place");
    person.presses(middle(secret), 1);
    person.types("outrosegredo");
    person.presses(middle(told.shows(4).expect("a place")), 1);
    person.presses(middle(told.shows(5).expect("a place")), 1);
    person.presses(middle(told.shows_after_a_link(&person, 6).expect("a place")), 1);
    person.types("bro{enter}");
    let second = told.shows(7).expect("a place");
    let theirs = person.sees("Baixar", 1);
    println!("  it marks {second:?}; the second is at {theirs:?}");
    assert!(second.holds(theirs.0, theirs.1, 0));
    person.presses(middle(second), 1);
    // It is far below: it comes by itself.
    let last = told.shows(8).expect("it was brought to sight");
    person.presses(middle(last), 1);
    told.until("the end", |news| matches!(news, News::Taught { whole: true, .. }));
    std::thread::sleep(Duration::from_millis(400));
    println!("  in the end: {:?}", person.in_front());
    assert!(person.in_front().is_some_and(|title| title.starts_with("Exportado")));

    println!("--- somebody who is signed in already does not go through that again");
    let _ = browser(name, &format!("{address}pedidos"));
    std::thread::sleep(Duration::from_millis(1500));
    let short = Guide { steps: guide.steps.iter().skip(3).cloned().collect(), ..guide };
    teacher.teach(short, 0);
    told.shows(2);
    teacher.step(Move::Finish);
    told.until("no more", |news| matches!(news, News::Taught { whole: false, .. }));

    println!("--- a new tab and what is written in the address are told by where they lead");
    let _ = browser(name, "about:blank");
    std::thread::sleep(Duration::from_millis(1500));
    teacher.watch();
    told.until("it watches", |news| matches!(news, News::Watching { .. }));
    person.presses_the_new_tab();
    std::thread::sleep(Duration::from_millis(900));
    person.types(&format!("{address}pedidos{{enter}}"));
    std::thread::sleep(Duration::from_millis(2500));
    person.presses_on("Minha conta", 0);
    std::thread::sleep(Duration::from_millis(600));
    teacher.step(Move::Finish);
    let News::Watched(steps) = told.until("it was all", |news| matches!(news, News::Watched(_))) else {
        unreachable!()
    };
    let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
    println!("{words:#?}");
    assert_eq!(words, [format!("Abra o site {host}/pedidos").as_str(), "Clique em “Minha conta”"]);

    println!("--- a list with a choice in it");
    let _ = browser(name, &format!("{address}pedidos"));
    std::thread::sleep(Duration::from_millis(1800));
    teacher.watch();
    told.until("it watches", |news| matches!(news, News::Watching { .. }));
    person.presses_on("Ano", 0);
    std::thread::sleep(Duration::from_millis(500));
    person.presses_on("2025", 0);
    std::thread::sleep(Duration::from_millis(500));
    println!("  in the end: {:?}", person.in_front());
    teacher.step(Move::Finish);
    let News::Watched(steps) = told.until("it was all", |news| matches!(news, News::Watched(_))) else {
        unreachable!()
    };
    let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
    println!("{words:#?}\n{steps:#?}");
    let _ = browser(name, &format!("{address}pedidos"));
    std::thread::sleep(Duration::from_millis(1800));
    teacher.teach(Guide { name: "Ano".into(), steps: steps[1..].to_vec(), ..Guide::default() }, 0);
    person.presses(middle(told.shows(0).expect("the list")), 1);
    person.presses(middle(told.shows(1).expect("the choice")), 1);
    told.until("the end", |news| matches!(news, News::Taught { whole: true, .. }));
    std::thread::sleep(Duration::from_millis(400));
    assert!(person.in_front().is_some_and(|title| title.starts_with("Ano 2025")), "{:?}", person.in_front());
    assert_eq!(words[1..], ["Abra a lista “Ano”", "Clique em “2025”"]);

    println!("--- somebody quick, with the keyboard");
    let _ = browser(name, &format!("{address}entrar"));
    std::thread::sleep(Duration::from_millis(1800));
    teacher.watch();
    told.until("it watches", |news| matches!(news, News::Watching { .. }));
    let quickly = |keys: &str| Keyboard::new().interval(15).send_keys(keys).expect("a keyboard");
    person.is_quick_on("E-mail");
    quickly("bia{tab}segredo123{enter}");
    std::thread::sleep(Duration::from_millis(1500));
    person.is_quick_on("Pedidos");
    std::thread::sleep(Duration::from_millis(1500));
    person.is_quick_on("Baixar");
    std::thread::sleep(Duration::from_millis(400));
    person.is_quick_on("Início");
    std::thread::sleep(Duration::from_millis(600));
    teacher.step(Move::Finish);
    let News::Watched(steps) = told.until("it was all", |news| matches!(news, News::Watched(_))) else {
        unreachable!()
    };
    let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
    println!("{words:#?}");
    assert_eq!(
        words,
        [
            format!("Abra o site {host}/entrar").as_str(),
            "Escreva em “E-mail”",
            "Preencha “Senha” e aperte Enter. O Navi não vê o que você escreve aí",
            "Clique em “Pedidos”",
            "Clique em “Baixar”",
            "Clique em “Início”",
        ]
    );
    println!("--- and who learns uses the keyboard too");
    let _ = browser(name, &format!("{address}entrar"));
    std::thread::sleep(Duration::from_millis(1800));
    teacher.teach(Guide { name: "Entrar".into(), steps: steps[1..4].to_vec(), ..Guide::default() }, 0);
    person.presses(middle(told.shows(0).expect("the e-mail")), 1);
    person.types("ana{tab}");
    told.shows(1);
    person.types("outrosegredo{enter}");
    person.presses(middle(told.shows(2).expect("the orders")), 1);
    told.until("the end", |news| matches!(news, News::Taught { whole: true, .. }));
    close(open);
}

#[test]
#[ignore = "opens a browser and uses the mouse"]
fn chrome() {
    a_lesson_in("chrome");
}

#[test]
#[ignore = "opens a browser and uses the mouse"]
fn edge() {
    a_lesson_in("msedge");
}

#[test]
#[ignore = "opens a browser and uses the mouse"]
fn firefox() {
    a_lesson_in("firefox");
}

/// A program with menus and questions of its own.
#[test]
#[ignore = "opens Notepad and uses the mouse"]
fn notepad() {
    let open = Command::new("notepad.exe").spawn().expect("Notepad");
    let person = Person::new();
    let (teacher, told) = teacher();
    person.sees("File", 0);
    std::thread::sleep(Duration::from_secs(1));
    teacher.watch();
    told.until("it watches", |news| matches!(news, News::Watching { .. }));
    person.types("Oi, Bia{enter}Tudo bem?");
    person.presses_on("File", 0);
    println!("  in front, with the menu open: {:?}", person.in_front());
    // The menu is a window of its own: it is found by the keys, as people do too.
    person.types("u");
    std::thread::sleep(Duration::from_millis(900));
    println!("  in front, after the menu: {:?}", person.in_front());
    person.presses_on("Cancel", 0);
    person.types("{ctrl}s");
    std::thread::sleep(Duration::from_millis(900));
    person.presses_on("Cancel", 0);
    teacher.step(Move::Finish);
    let News::Watched(steps) = told.until("it was all", |news| matches!(news, News::Watched(_))) else {
        unreachable!()
    };
    let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
    println!("{words:#?}");
    assert!(words.contains(&"Aperte Ctrl+S".to_owned()) && words.contains(&"Clique em “File”".to_owned()), "{words:?}");
    assert!(steps.iter().any(|step| step.typed.contains("Tudo bem?")));
    assert!(steps.iter().all(|step| !matches!(step.act, Act::Press { how: Press::Twice, .. })));

    // Only the part with the menu: it is there, and what it opens is a window of its own.
    let at = words.iter().position(|said| said.contains("File")).expect("the menu");
    let menu = steps[at].clone();
    let name = |name: &str| {
        let mut stage = menu.clone();
        if let Act::Press { thing, .. } = &mut stage.act {
            (thing.kind, thing.name) = ("MenuItem".to_owned(), name.to_owned());
        }
        stage
    };
    let steps = vec![menu.clone(), name("Page Setup..."), name("Cancel")];
    teacher.teach(Guide { name: "Página".into(), steps, ..Guide::default() }, 0);
    for step in 0..3 {
        person.presses(middle(told.shows(step).expect("a place")), 1);
    }
    told.until("the end", |news| matches!(news, News::Taught { whole: true, .. }));
    close(open);
}

/// A program of the Store: the window is of one program, and what is in it of another.
#[test]
#[ignore = "opens the settings of Windows and uses the mouse"]
fn settings() {
    Command::new("explorer.exe").arg("ms-settings:").status().expect("the settings");
    let person = Person::new();
    let (teacher, told) = teacher();
    person.sees("Bluetooth & devices", 0);
    std::thread::sleep(Duration::from_secs(2));
    teacher.watch();
    told.until("it watches", |news| matches!(news, News::Watching { .. }));
    person.presses_on("Bluetooth & devices", 0);
    std::thread::sleep(Duration::from_secs(1));
    teacher.step(Move::Finish);
    let News::Watched(steps) = told.until("it was all", |news| matches!(news, News::Watched(_))) else {
        unreachable!()
    };
    let words: Vec<String> = steps.iter().map(Stage::in_words).collect();
    println!("{words:#?}\n{steps:#?}");
    assert_eq!(words, ["Abra: Configurações", "Clique em “Bluetooth & devices”"]);
    teacher.teach(Guide { name: "Bluetooth".into(), steps, ..Guide::default() }, 0);
    person.presses(middle(told.shows(1).expect("a place")), 1);
    told.until("the end", |news| matches!(news, News::Taught { whole: true, .. }));
    let _ = Command::new("taskkill").args(["/f", "/im", "SystemSettings.exe"]).status();
}
