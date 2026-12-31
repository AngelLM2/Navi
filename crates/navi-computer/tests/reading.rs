//! Reading aloud for real: a page in each browser that is here, with the voice of this Windows. It opens
//! windows and speaks, so it runs only when asked:
//! `cargo test -p navi-computer --test reading -- --ignored --nocapture --test-threads=1`.
#![cfg(windows)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use navi_computer::reading::{Area, Manner, News, Now, Reader, Step, What};
use navi_computer::{Computer, Size};
use navi_core::tools::ToolSource;
use serde_json::json;

const PAGE: &str = include_str!("feira.html");

/// The page, from an address of this computer.
fn serve(page: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = format!("http://{}/", listener.local_addr().expect("its address"));
    let page = page.to_owned();
    std::thread::spawn(move || {
        for mut socket in listener.incoming().map_while(Result::ok) {
            let mut asked = [0; 2048];
            let _ = socket.read(&mut asked);
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                page.len()
            );
            let _ = socket.write_all(head.as_bytes()).and_then(|()| socket.write_all(page.as_bytes()));
        }
    });
    address
}

fn browser(name: &str, address: &str) -> Option<Child> {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
    let profile = std::env::temp_dir().join(format!("navi-leitura-{name}"));
    std::fs::create_dir_all(&profile).expect("a profile");
    let program = match name {
        "chrome" => folder("ProgramFiles").join(r"Google\Chrome\Application\chrome.exe"),
        "msedge" => folder("ProgramFiles(x86)").join(r"Microsoft\Edge\Application\msedge.exe"),
        _ => folder("ProgramFiles").join(r"Mozilla Firefox\firefox.exe"),
    };
    if !program.exists() {
        return None;
    }
    let mut command = Command::new(program);
    if name == "firefox" {
        let quiet = "user_pref(\"browser.preonboarding.enabled\", false);\nuser_pref(\"termsofuse.bypassNotification\", true);\n\
                     user_pref(\"browser.aboutwelcome.enabled\", false);\nuser_pref(\"browser.shell.checkDefaultBrowser\", false);\n";
        std::fs::write(profile.join("user.js"), quiet).expect("its settings");
        command.arg("-no-remote").arg("-profile").arg(&profile);
    } else {
        command
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--no-first-run", "--no-default-browser-check"]);
    }
    command.arg(address).spawn().ok()
}

fn wait_for_window(computer: &Computer, title: &str) -> Option<isize> {
    let began = Instant::now();
    while began.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(400));
        let window = json!({"window": title}).as_object().expect("an object").clone();
        let moved = futures::executor::block_on(async {
            computer.danger("switch_to_window", &window).await;
            computer.call("switch_to_window", window).await
        });
        if !moved.failed {
            let context = futures::executor::block_on(computer.context());
            return context.map(|context| context.window.id);
        }
    }
    None
}

fn in_short(now: &Now) -> String {
    let area = |area: &Area| format!("{},{} {}x{}", area.left, area.top, area.width(), area.height());
    let lines: Vec<String> = now.lines.iter().map(area).collect();
    let sentence: String = now.sentence.chars().take(44).collect();
    format!("“{sentence}” lines [{}] word {:?} {}x", lines.join("; "), now.word.as_ref().map(area), now.speed)
}

/// Reads until it ends, and tells all that happened.
fn listen(told: &mpsc::Receiver<News>, longest: Duration) -> (Vec<(Duration, Now)>, News) {
    let began = Instant::now();
    let mut seen = Vec::new();
    loop {
        let left = longest.checked_sub(began.elapsed()).expect("it ended in time");
        match told.recv_timeout(left).expect("news") {
            News::Began { .. } => {}
            News::At(now) => {
                println!("  {:5.2} s {}", began.elapsed().as_secs_f32(), in_short(&now));
                seen.push((began.elapsed(), now));
            }
            end => {
                println!("  {:5.2} s {end:?}", began.elapsed().as_secs_f32());
                return (seen, end);
            }
        }
    }
}

fn reads_a_page_in(name: &str) {
    let Some(mut open) = browser(name, &serve(PAGE)) else {
        println!("{name} is not here");
        return;
    };
    println!("===== {name}");
    let computer = Computer::new().expect("hands");
    let window = wait_for_window(&computer, "A feira de").expect("the page");
    let (tell, told) = mpsc::channel();
    let reader = Reader::new(move |news| drop(tell.send(news))).expect("a reader");
    let voices = futures::executor::block_on(reader.voices());
    println!("  voices: {voices:?}");
    // The voice of here speaks English: what matters is where it says it is.
    let voice = voices.first().expect("a voice").id.clone();
    reader.set_manner(Manner { voice, speed: 3.0, ..Manner::default() });

    let began = Instant::now();
    let first = futures::executor::block_on(reader.read(What::Window { window, from: None }, None));
    println!("  it began in {:.2} s: {first:?}", began.elapsed().as_secs_f32());
    assert!(first.is_ok_and(|first| first.starts_with("A feira de sábado voltou")), "it begins after the menu");
    let (seen, end) = listen(&told, Duration::from_secs(100));
    assert_eq!(end, News::Over { whole: true });

    let mut sentences: Vec<&str> = seen.iter().map(|(_, now)| now.sentence.as_str()).collect();
    sentences.dedup();
    println!("  {} sentences", sentences.len());
    assert!(sentences.iter().any(|said| said.starts_with("Imagem: Foto: barracas")), "it says what the picture shows");
    assert!(sentences.iter().any(|said| said.starts_with("Se chover")), "it got to the end");
    assert!(!sentences.iter().any(|said| said.contains("Privacidade")), "and not to the foot of the page");
    let marked = seen.iter().filter(|(_, now)| now.word.is_some()).count();
    println!("  marked in {marked} of {}", seen.len());
    assert!(marked * 10 > seen.len() * 7, "the words are marked nearly all the time");
    let lowest = seen.iter().filter_map(|(_, now)| now.word).map(|word| word.bottom).max().expect("a word");
    println!("  the lowest word was at {lowest}");

    // From some words on, a pause, back, and a stop.
    let from = What::Window { window, from: Some("Quem vai de carro precisa".to_owned()) };
    let first = futures::executor::block_on(reader.read(from, Some(1)));
    assert!(first.is_ok_and(|first| first.starts_with("Quem vai de carro")));
    std::thread::sleep(Duration::from_millis(900));
    reader.step(Step::Pause);
    std::thread::sleep(Duration::from_millis(500));
    reader.step(Step::Slower);
    reader.step(Step::GoOn);
    let (seen, end) = listen(&told, Duration::from_secs(40));
    assert_eq!(end, News::Over { whole: true });
    assert!(seen.iter().any(|(_, now)| now.paused) && seen.iter().any(|(_, now)| now.speed == 2.5));
    assert!(seen.iter().any(|(_, now)| now.word.is_some()), "it went back up to them");

    // Larger, it is read larger; and back.
    let height = |seen: &[(Duration, Now)]| seen.iter().filter_map(|(_, now)| now.word).map(|word| word.height()).max();
    let read_again = || {
        let from = What::Window { window, from: Some("Se chover, ela passa".to_owned()) };
        assert!(futures::executor::block_on(reader.read(from, Some(1))).is_ok());
        height(&listen(&told, Duration::from_secs(30)).0).expect("a word")
    };
    let normal = read_again();
    println!("  {}", futures::executor::block_on(computer.zoom(Size::Larger, false, None)).text);
    std::thread::sleep(Duration::from_millis(800));
    let larger = read_again();
    println!("  {}", futures::executor::block_on(computer.zoom(Size::Normal, false, None)).text);
    std::thread::sleep(Duration::from_millis(800));
    println!("  the words were {normal} pixels high, then {larger}");
    assert!(larger > normal + 2 && read_again() == normal);
    let _ = Command::new("taskkill").args(["/f", "/t", "/pid", &open.id().to_string()]).status();
    let _ = open.wait();
}

/// A page that is only a picture of a text: Windows reads the picture.
#[test]
#[ignore = "opens a browser and speaks"]
fn picture() {
    let page = "<!doctype html><title>A foto da carta</title><body style='margin:0'><canvas id=c width=1000 height=520></canvas><script>\
                const c = document.getElementById('c').getContext('2d'); c.fillStyle = '#fff'; c.fillRect(0, 0, 1000, 520); c.fillStyle = '#222';\
                c.font = 'bold 34px Arial'; c.fillText('Town market', 60, 80); c.font = '22px Georgia';\
                c.fillText('The market opens at seven in the morning, and closes', 60, 150);\
                c.fillText('at noon. Bring your own bag.', 60, 182);\
                c.fillText('Ask for Anthony if something is broken.', 60, 270);</script>";
    let mut open = browser("chrome", &serve(page)).expect("a browser");
    let computer = Computer::new().expect("hands");
    let window = wait_for_window(&computer, "A foto da carta").expect("its window");
    let (tell, told) = mpsc::channel();
    let reader = Reader::new(move |news| drop(tell.send(news))).expect("a reader");
    reader.set_manner(Manner { speed: 3.0, ..Manner::default() });
    let first = futures::executor::block_on(reader.read(What::Window { window, from: None }, None));
    assert_eq!(first.as_deref(), Ok("Town market"), "and not the address over it");
    let (seen, _) = listen(&told, Duration::from_secs(60));
    let said: Vec<&str> = seen.iter().map(|(_, now)| now.sentence.as_str()).collect();
    assert!(said.contains(&"Bring your own bag.") && said.iter().any(|said| said.starts_with("Ask for Anthony")));
    let place = seen.iter().find(|(_, now)| now.sentence.starts_with("Bring")).and_then(|(_, now)| now.word);
    println!("“Bring” is at {place:?}");
    assert!(place.is_some());
    let _ = Command::new("taskkill").args(["/f", "/t", "/pid", &open.id().to_string()]).status();
    let _ = open.wait();
}

/// The old Notepad does not tell its text as a document does: what is in its box is read all the same.
#[test]
#[ignore = "opens Notepad and speaks"]
fn notepad() {
    let file = std::env::temp_dir().join("leitura-navi.txt");
    std::fs::write(
        &file,
        "Lista da feira.\r\n\r\nPão, leite e café. Se der, uma dúzia de laranjas para o suco de amanhã cedo.",
    )
    .expect("a file");
    let mut open = Command::new("notepad.exe").arg(&file).spawn().expect("Notepad");
    let computer = Computer::new().expect("hands");
    let window = wait_for_window(&computer, "leitura-navi").expect("its window");
    let (tell, told) = mpsc::channel();
    let reader = Reader::new(move |news| drop(tell.send(news))).expect("a reader");
    let voices = futures::executor::block_on(reader.voices());
    reader.set_manner(Manner { voice: voices.first().expect("a voice").id.clone(), speed: 3.0, ..Manner::default() });
    println!("{:?}", futures::executor::block_on(reader.read(What::Window { window, from: None }, None)));
    let (seen, _) = listen(&told, Duration::from_secs(60));
    assert!(seen.iter().any(|(_, now)| now.sentence.starts_with("Se der, uma dúzia") && now.view.is_some()));
    assert!(!seen.iter().any(|(_, now)| now.sentence.contains("Minimize") || now.sentence.contains("Menu")));

    // Stopped while it was paused, it stops all the same, and the next time it speaks.
    futures::executor::block_on(reader.read(What::Window { window, from: None }, None)).expect("it reads again");
    std::thread::sleep(Duration::from_millis(700));
    reader.step(Step::Pause);
    std::thread::sleep(Duration::from_millis(400));
    let began = Instant::now();
    reader.step(Step::Stop);
    let (_, end) = listen(&told, Duration::from_secs(5));
    println!("it stopped in {:.2} s", began.elapsed().as_secs_f32());
    assert_eq!(end, News::Over { whole: false });

    // The Magnifier takes a moment to open, and tells how much it magnifies.
    let zoomed = futures::executor::block_on(computer.zoom(Size::Larger, true, None)).text;
    println!("{zoomed}");
    assert!(zoomed.contains("200%"), "{zoomed}");
    // What is read is brought to the part of the screen that shows.
    futures::executor::block_on(reader.read(What::Window { window, from: None }, None)).expect("it reads again");
    let (seen, _) = listen(&told, Duration::from_secs(60));
    assert!(seen.iter().any(|(_, now)| now.word.is_some()));
    println!("{}", futures::executor::block_on(computer.zoom(Size::Normal, false, None)).text);
    let _ = open.kill();
    let _ = open.wait();
}

#[test]
#[ignore = "opens a browser and speaks"]
fn chrome() {
    reads_a_page_in("chrome");
}

#[test]
#[ignore = "opens a browser and speaks"]
fn edge() {
    reads_a_page_in("msedge");
}

#[test]
#[ignore = "opens a browser and speaks"]
fn firefox() {
    reads_a_page_in("firefox");
}
