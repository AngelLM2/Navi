//! The guard for real: what it sees in the browsers of this Windows, and what it costs them. It opens windows, so it
//! runs only when asked: `cargo test -p navi-computer --test guard -- --ignored --nocapture chrome`.
#![cfg(windows)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use navi_computer::guard::{Guard, News};
use navi_core::data::guard::Danger;
use navi_core::data::settings::Guarding;

/// Thousands of things in it, and always something changing: what a browser has most trouble telling others about.
const HEAVY: &str = r##"<!doctype html><meta charset=utf-8><title>Muita coisa</title><body><h1>Muita coisa</h1><div id=t></div><script>
const t = document.getElementById("t");
for (let i = 0; i < 6000; i++) { const p = document.createElement("p"); p.innerHTML = `<a href="#${i}">Item ${i}</a> <button>Comprar</button> <span>R$ ${i}</span>`; t.append(p); }
let n = 0; setInterval(() => { n++; for (let i = 0; i < 40; i++) t.children[(n * 40 + i) % 6000].lastChild.textContent = "R$ " + (n + i); if (n % 20 == 0) document.title = "Muita coisa " + n / 20; }, 100);
</script>"##;

const MEASURES: Duration = Duration::from_secs(14);

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("its address").port();
    std::thread::spawn(move || {
        for mut socket in listener.incoming().map_while(Result::ok) {
            std::thread::spawn(move || {
                let mut asked = [0; 2048];
                let read = socket.read(&mut asked).unwrap_or(0);
                let is_heavy = String::from_utf8_lossy(&asked[..read]).starts_with("GET /muito");
                let page = if is_heavy {
                    HEAVY
                } else {
                    "<!doctype html><meta charset=utf-8><title>Acesse sua conta</title><h1>Acesse sua conta</h1><input>"
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    page.len()
                );
                let _ = socket.write_all(head.as_bytes()).and_then(|()| socket.write_all(page.as_bytes()));
            });
        }
    });
    port
}

fn browser(name: &str, address: &str) -> Child {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
    let profile = std::env::temp_dir().join(format!("navi-guarda-{name}"));
    std::fs::create_dir_all(&profile).expect("a profile");
    let program = match name {
        "chrome" => folder("ProgramFiles").join(r"Google\Chrome\Application\chrome.exe"),
        "msedge" => folder("ProgramFiles(x86)").join(r"Microsoft\Edge\Application\msedge.exe"),
        _ => folder("ProgramFiles").join(r"Mozilla Firefox\firefox.exe"),
    };
    let mut command = Command::new(program);
    if name == "firefox" {
        let quiet = "user_pref(\"browser.preonboarding.enabled\", false);\nuser_pref(\"termsofuse.bypassNotification\", true);\n\
                     user_pref(\"browser.aboutwelcome.enabled\", false);\nuser_pref(\"browser.shell.checkDefaultBrowser\", false);\n";
        std::fs::write(profile.join("user.js"), quiet).expect("its settings");
        command.arg("-profile").arg(&profile);
    } else {
        command.arg(format!("--user-data-dir={}", profile.display())).args([
            "--no-first-run",
            "--no-default-browser-check",
            "--start-maximized",
        ]);
    }
    command.arg(address).spawn().expect("a browser")
}

/// In the browser that is open already: this one only tells it, and leaves.
fn goes_to(name: &str, address: &str) {
    let mut other = browser(name, address);
    std::thread::spawn(move || other.wait());
}

/// Seconds of processor that all of its processes used, and the megabytes that are only theirs.
fn cost(name: &str) -> (f64, f64) {
    let ask = format!(
        "$p = Get-Process {name} -ErrorAction SilentlyContinue; [string]::Format([cultureinfo]::InvariantCulture, '{{0}} {{1}}', ($p | Measure-Object CPU -Sum).Sum, ($p | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)"
    );
    let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output().expect("PowerShell");
    let said = String::from_utf8_lossy(&said.stdout).trim().to_owned();
    let (cpu, memory) = said.split_once(' ').unwrap_or_else(|| panic!("{said:?}"));
    (cpu.parse().expect("seconds"), memory.parse().expect("megabytes"))
}

/// And of this very program: the guard and little else.
fn own_seconds() -> f64 {
    let ask = format!(
        "[string]::Format([cultureinfo]::InvariantCulture, '{{0}}', (Get-Process -Id {}).CPU)",
        std::process::id()
    );
    let said = Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output().expect("PowerShell");
    String::from_utf8_lossy(&said.stdout).trim().parse().expect("seconds")
}

fn on() -> Guarding {
    Guarding { firefox: true, ..Guarding::default() }
}

fn guard() -> (Guard, Receiver<News>) {
    let (tell, news) = mpsc::channel();
    (Guard::new(move |news| drop(tell.send(news))).expect("a guard"), news)
}

fn looks_after(name: &str) {
    let port = serve();
    let (guard, news) = guard();
    let mut open = browser(name, &format!("http://minhaloja.localhost:{port}/"));
    std::thread::sleep(Duration::from_secs(8));
    guard.set(on());
    assert!(news.recv_timeout(Duration::from_secs(5)).is_err(), "a common page has no warning");

    // One that pretends to be a bank.
    let began = Instant::now();
    goes_to(name, &format!("http://itau-seguranca.localhost:{port}/entrar"));
    let told = news.recv_timeout(Duration::from_secs(20)).expect("it is seen");
    println!("  {name}: seen {:.1} s after it was opened: {told:?}", began.elapsed().as_secs_f32());
    assert!(matches!(&told, News::Beware(Danger::Page { host, .. }) if host == "itau-seguranca.localhost"), "{told:?}");
    goes_to(name, &format!("http://minhaloja.localhost:{port}/"));
    assert_eq!(news.recv_timeout(Duration::from_secs(20)).expect("they left"), News::Over);
    guard.set(Guarding { on: false, ..on() });

    // And what it costs, in the heaviest of pages: before it, with it, and after.
    let _ = Command::new("taskkill").args(["/f", "/im", &format!("{name}.exe")]).status();
    let _ = open.wait();
    std::thread::sleep(Duration::from_secs(3));
    open = browser(name, &format!("http://minhaloja.localhost:{port}/muito"));
    std::thread::sleep(Duration::from_secs(14));
    let measure = |what: &str| {
        let (before, _) = cost(name);
        let began = Instant::now();
        std::thread::sleep(MEASURES);
        let (after, memory) = cost(name);
        let cpu = 100.0 * (after - before) / began.elapsed().as_secs_f64();
        println!("  {name}, {what}: {cpu:.1}% of a core, {memory:.0} MB");
        (cpu, memory)
    };
    let without = measure("without");
    guard.set(on());
    std::thread::sleep(Duration::from_secs(3));
    let own = own_seconds();
    let with = [measure("with"), measure("with")];
    let own = 100.0 * (own_seconds() - own) / (2.0 * MEASURES.as_secs_f64());
    let (cpu, memory) = (with[1].0 - without.0, with[1].1 - without.1);
    println!("  {name}: {cpu:+.1}% of a core and {memory:+.0} MB; the guard itself, {own:.2}% of a core");
    // Asked the wrong way, they pay 27% and 65 MB. These machines go up and down by a few by themselves.
    if name != "firefox" {
        assert!(cpu < 10.0 && memory < 40.0, "{name} feels it");
        assert!(own < 1.0, "the guard is heavy");
    }
    let _ = Command::new("taskkill").args(["/f", "/im", &format!("{name}.exe")]).status();
    let _ = open.wait();
}

#[test]
#[ignore = "opens a browser"]
fn chrome() {
    looks_after("chrome");
}

#[test]
#[ignore = "opens a browser"]
fn edge() {
    looks_after("msedge");
}

#[test]
#[ignore = "opens a browser"]
fn firefox() {
    looks_after("firefox");
}

/// Browsers go up and down by themselves, so it takes longer to see a small difference: many measures, one after the
/// other, and the guard comes in the middle. With `NAVI_GUARDA=nunca` it never comes: that is how much time alone
/// changes. `NAVI_NAVEGADOR` says which one, and `NAVI_PAGINA=conta` is a common page.
#[test]
#[ignore = "opens a browser for minutes"]
fn slowly() {
    let name = std::env::var("NAVI_NAVEGADOR").unwrap_or_else(|_| "chrome".to_owned());
    let port = serve();
    let page = std::env::var("NAVI_PAGINA").unwrap_or_else(|_| "muito".to_owned());
    let (guard, _news) = guard();
    let mut open = browser(&name, &format!("http://minhaloja.localhost:{port}/{page}"));
    std::thread::sleep(Duration::from_secs(45));
    let mut halves = Vec::new();
    for half in 0..2 {
        if half == 1 && std::env::var("NAVI_GUARDA").is_err() {
            guard.set(on());
        }
        std::thread::sleep(Duration::from_secs(4));
        let mut measures: Vec<(f64, f64)> = (0..7)
            .map(|_| {
                let (before, _) = cost(&name);
                let began = Instant::now();
                std::thread::sleep(Duration::from_secs(9));
                let (after, memory) = cost(&name);
                (100.0 * (after - before) / began.elapsed().as_secs_f64(), memory)
            })
            .collect();
        println!("  half {half} without/with: {measures:.0?}");
        let middle = |measures: &mut Vec<(f64, f64)>, of: fn(&(f64, f64)) -> f64| {
            measures.sort_by(|one, other| of(one).total_cmp(&of(other)));
            of(&measures[measures.len() / 2])
        };
        halves.push((middle(&mut measures, |one| one.0), middle(&mut measures, |one| one.1)));
    }
    println!(
        "  {name}, {page}: {:.1}% to {:.1}% of a core, {:.0} to {:.0} MB",
        halves[0].0, halves[1].0, halves[0].1, halves[1].1
    );
    let _ = Command::new("taskkill").args(["/f", "/im", &format!("{name}.exe")]).status();
    let _ = open.wait();
}
