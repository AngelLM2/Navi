//! A piece of work in a project, from the plan to what changed.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use navi_core::ai::agent::{Decision, Event};
use navi_core::ai::chat::{ChatError, Target};
use navi_core::ai::conversation::UseState;
use navi_core::ai::team::Member;
use navi_core::code::job::{self, Before, Done, End, Order};
use navi_core::code::projects::Project;
use navi_core::code::snapshot::{Changes, How};
use navi_core::code::worker::Worker;
use navi_core::tools::Trust;
use serde_json::json;
use tokio::sync::mpsc;

mod scripted;
use scripted::{calls, provider, says};

const CHECK: &str = if cfg!(windows) { "findstr certo conta.txt" } else { "grep certo conta.txt" };

fn worker(id: &str, name: &str, target: Target) -> Worker {
    Worker::new(Member { id: id.into(), name: name.into(), target })
}

struct Room {
    whole: tempfile::TempDir,
}

impl Room {
    fn new() -> Self {
        let whole = tempfile::tempdir().expect("a folder");
        fs::create_dir(whole.path().join("contas")).expect("made");
        fs::write(whole.path().join("contas/conta.txt"), "2 + 2 = 5, errado\n").expect("written");
        Self { whole }
    }

    fn folder(&self) -> std::path::PathBuf {
        self.whole.path().join("contas")
    }

    fn text(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.folder().join(name)).ok()
    }

    fn order(&self, maker: Worker, reviewer: Option<Worker>) -> Order {
        let project = Project { name: "contas".into(), folder: self.folder(), check: CHECK.into(), used: 0 };
        Order {
            project,
            task: "arrume a conta".into(),
            until_now: String::new(),
            maker,
            reviewer,
            plan_first: true,
            trust: Trust::Ask,
            granted: BTreeSet::new(),
            lessons: "- Nunca apague linhas.".into(),
            searches: false,
            tools: Vec::new(),
            store: self.whole.path().join("navi/1"),
            copy: None,
            before: Before::default(),
        }
    }
}

#[derive(Default)]
struct Seen {
    lines: Vec<String>,
    questions: Vec<(String, String)>,
    text: String,
    said: Vec<(String, String)>,
    changes: Option<Changes>,
}

async fn go(order: Order, mut decisions: Vec<Decision>) -> (Result<Done, ChatError>, Seen) {
    let (events, mut news) = mpsc::unbounded_channel();
    let working = tokio::spawn(job::run(order, events));
    let mut seen = Seen::default();
    while let Some(event) = news.recv().await {
        match event {
            Event::Piece(piece) => seen.text.push_str(&piece),
            Event::ToolStarted(line) => seen.lines.push(format!("{} ({})", line.title, line.server)),
            Event::ToolEnded(_, UseState::Failed) => seen.lines.push("falhou".into()),
            Event::Said { who, text } => seen.said.push((who, text)),
            Event::Changed(changes) => seen.changes = Some(changes),
            Event::Question(question) => {
                seen.questions.push((question.title.clone(), question.yes.to_owned()));
                let _ = question.answer.send(decisions.remove(0));
            }
            _ => {}
        }
    }
    (working.await.expect("no panic"), seen)
}

fn changes_the_account(from: &str, to: &str) -> (u16, String) {
    calls(&[("Projeto__edit_file", json!({"path": "conta.txt", "old": from, "new": to}))])
}

#[tokio::test]
async fn the_plan_the_work_the_check_and_the_review() {
    let room = Room::new();
    let (maker, made) = provider(vec![
        calls(&[("Projeto__read_file", json!({"path": "conta.txt"}))]),
        says("PLAN\n1. Trocar o 5 por 4 em conta.txt"),
        changes_the_account("5, errado", "4, quase"),
        says("Troquei o 5."),
        changes_the_account("quase", "certo"),
        says("Agora está certo."),
        calls(&[("Projeto__write_file", json!({"path": "docs/leia.txt", "text": "aviso\n"}))]),
        says("Pus o aviso."),
    ])
    .await;
    let (reviewer, read) =
        provider(vec![says("VERDICT: fix\n- leia.txt: falta o aviso"), says("VERDICT: ok\nLi os dois.")]).await;
    let order = room.order(worker("um", "Um", maker), Some(worker("dois", "Dois", reviewer)));
    let (done, seen) = go(order, vec![Decision::Once, Decision::Always]).await;
    let done = done.expect("done");
    assert_eq!(done.end, End::Done);
    let check = format!("Conferir com {CHECK} (contas)");
    assert_eq!(
        seen.lines,
        [
            "Ler o projeto e planejar (Um)",
            "Fazer (Um)",
            &check,
            "falhou",
            "Consertar (Um)",
            &check,
            "Revisar (Dois)",
            "Consertar (Um)",
            &check,
            "Revisar (Dois)",
        ]
    );
    let asked: Vec<&str> = seen.questions.iter().map(|(_, yes)| yes.as_str()).collect();
    assert_eq!(asked, ["Fazer", "Conferir"], "{:?}", seen.questions);
    assert_eq!(seen.text, "1. Trocar o 5 por 4 em conta.txt\n\nPus o aviso.\n\n");
    assert_eq!(seen.said, [("Dois".into(), "- leia.txt: falta o aviso".into()), ("Dois".into(), "Li os dois.".into())]);

    let made = made.lock().expect("asked");
    let may_change = |asked: &serde_json::Value| asked["tools"].to_string().contains("Projeto__edit_file");
    let first = made[0]["messages"].to_string();
    assert!(first.contains("Nunca apague linhas") && first.contains("arrume a conta"), "{first}");
    assert!(!may_change(&made[0]) && !may_change(&made[1]), "to plan, it only looks");
    assert!(made[2..].iter().all(may_change));
    assert!(made[4]["messages"].to_string().contains("it failed"));
    let read = read.lock().expect("asked");
    let review = read[0]["messages"].to_string();
    assert!(review.contains("-2 + 2 = 5, errado") && review.contains("+2 + 2 = 4, certo"), "{review}");
    assert!(!read.iter().any(may_change), "who reviews changes nothing");
    assert!(read[1]["messages"].to_string().contains("falta o aviso"), "it remembers what it said");

    let mut changes = seen.changes.expect("what changed");
    let files: Vec<(&str, How)> = changes.files.iter().map(|file| (file.path.as_str(), file.how)).collect();
    assert_eq!(files, [("conta.txt", How::Edited), ("docs/leia.txt", How::New)]);
    assert_eq!(room.text("conta.txt").as_deref(), Some("2 + 2 = 4, certo\n"));
    assert_eq!(changes.undo(None), []);
    assert_eq!(room.text("conta.txt").as_deref(), Some("2 + 2 = 5, errado\n"));
    assert!(!room.folder().join("docs").exists());
}

#[tokio::test]
async fn a_question_is_only_answered_and_a_plan_may_be_refused() {
    let room = Room::new();
    let (maker, _) = provider(vec![says("É a conta da loja."), says("PLAN\n1. Apagar tudo")]).await;
    let order = room.order(worker("um", "Um", maker), None);
    let store = order.store.clone();
    let (done, seen) = go(order, Vec::new()).await;
    let done = done.expect("done");
    assert_eq!((done.end, seen.text.as_str()), (End::Done, "É a conta da loja.\n\n"));
    assert!(seen.changes.is_none() && !store.exists());

    // The same one goes on, and knows what was said.
    let (done, seen) = go(room.order(done.maker, None), vec![Decision::No]).await;
    assert_eq!(done.expect("done").end, End::NotWanted);
    assert_eq!(seen.lines.len(), 1, "nothing else was done: {:?}", seen.lines);
    assert_eq!(room.text("conta.txt").as_deref(), Some("2 + 2 = 5, errado\n"));
}

#[tokio::test]
async fn alone_it_asks_nothing_and_gives_up_in_the_end() {
    let room = Room::new();
    let (maker, asked) = provider(vec![
        says("PLAN\n1. Trocar"),
        changes_the_account("errado", "a"),
        says("Um."),
        changes_the_account("a", "b"),
        says("Dois."),
        changes_the_account("b", "c"),
        says("Três."),
    ])
    .await;
    let order = Order { trust: Trust::Full, ..room.order(worker("um", "Um", maker), None) };
    let (done, seen) = go(order, Vec::new()).await;
    done.expect("done");
    assert!(seen.text.contains("ainda falha"), "{}", seen.text);
    assert_eq!(seen.lines.iter().filter(|line| *line == "falhou").count(), 3);
    assert_eq!(asked.lock().expect("asked").len(), 7);
    assert!(seen.changes.is_some(), "and it can be put back");
}

#[tokio::test]
async fn what_changed_is_told_even_when_it_ends_badly() {
    let room = Room::new();
    let (maker, _) = provider(vec![
        changes_the_account("errado", "pela metade"),
        (401, "{\"error\":{\"message\":\"não\"}}".to_owned()),
    ])
    .await;
    let order = Order { plan_first: false, ..room.order(worker("um", "Um", maker), None) };
    let (done, seen) = go(order, vec![Decision::Once]).await;
    assert!(matches!(done, Err(ChatError::BadKey(_))), "{done:?}");
    assert_eq!(seen.changes.expect("what changed").files.len(), 1);
}

#[tokio::test]
async fn beside_another_work_it_is_done_in_a_copy() {
    let room = Room::new();
    let (maker, asked) =
        provider(vec![says("PLAN\n1. Trocar"), changes_the_account("5, errado", "4, certo"), says("Troquei.")]).await;
    let copy = Some(room.whole.path().join("copias/contas"));
    let order = Order { copy: copy.clone(), ..room.order(worker("um", "Um", maker), None) };
    let (done, seen) = go(order, vec![Decision::Once]).await;
    done.expect("done");
    assert_eq!(seen.lines, ["Ler o projeto e planejar (Um)", "Fazer (Um)"], "nothing to check it with in a copy");
    assert!(asked.lock().expect("asked")[1]["messages"].to_string().contains("1. Trocar"));
    let mut changes = seen.changes.expect("what changed");
    assert!(changes.is_out() && !copy.is_some_and(|copy| copy.exists()));
    assert_eq!(room.text("conta.txt").as_deref(), Some("2 + 2 = 5, errado\n"), "until the person wants it");
    assert_eq!(changes.redo(None), []);
    assert_eq!(room.text("conta.txt").as_deref(), Some("2 + 2 = 4, certo\n"));
}

#[tokio::test]
async fn stopped_halfway_it_can_be_put_back() {
    let room = Room::new();
    let wait = if cfg!(windows) { "ping -n 30 127.0.0.1" } else { "sleep 30" };
    let (maker, _) = provider(vec![
        changes_the_account("errado", "pela metade"),
        calls(&[("Projeto__run_command", json!({"command": wait}))]),
    ])
    .await;
    let order = Order { plan_first: false, trust: Trust::Full, ..room.order(worker("um", "Um", maker), None) };
    let (before, store) = (order.before.clone(), order.store.clone());
    let (events, _news) = mpsc::unbounded_channel();
    let working = tokio::spawn(job::run(order, events));
    let changed = || room.text("conta.txt").is_some_and(|text| text.contains("metade"));
    for _ in 0..500 {
        if changed() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(changed());
    working.abort();
    let _ = working.await;
    let mut changes = job::finish(&before, &store).expect("looked").expect("something changed");
    assert_eq!(changes.undo(None), []);
    assert_eq!(room.text("conta.txt").as_deref(), Some("2 + 2 = 5, errado\n"));
    assert!(job::finish(&before, Path::new("x")).expect("nothing").is_none(), "only once");
}
