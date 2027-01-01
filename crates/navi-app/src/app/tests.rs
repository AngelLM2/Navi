use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc as threads;
use std::time::Instant;

use navi_computer::reading::{Area, News, Now};
use navi_core::ai::provider::Provider;

use super::*;
use crate::ui::{BlockKind, Exchange, WorkState};

/// The keys of these tests do not go to the system's safe.
fn pretend_there_is_a_safe() {
    // The real one is found first: it would take the place of this one later.
    let _ = keyring::Entry::store_status();
    keyring_core::set_default_store(keyring_core::mock::Store::new().expect("a safe"));
}

/// A provider on this computer. The test hands it each piece of an answer, when it wants.
struct FakeProvider {
    address: String,
    asked: threads::Receiver<(String, TcpStream)>,
}

/// What was asked, whole, and where to answer; nothing if the other side hung up before.
fn hear(socket: TcpStream) -> Option<(String, TcpStream)> {
    let mut reader = BufReader::new(socket);
    let (mut length, mut has_begun) = (0, false);
    let mut line = String::new();
    while reader.read_line(&mut line).ok()? > 2 {
        has_begun = true;
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
        line.clear();
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    has_begun.then(|| (String::from_utf8_lossy(&body).into_owned(), reader.into_inner()))
}

impl FakeProvider {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = format!("http://{}/", listener.local_addr().expect("its address"));
        let (sender, asked) = threads::channel();
        std::thread::spawn(move || {
            for socket in listener.incoming().map_while(Result::ok) {
                let sender = sender.clone();
                // A client may open a connection to have one more at hand, and say nothing in it: it is no question,
                // and does not hold the others.
                std::thread::spawn(move || {
                    if let Some(asked) = hear(socket) {
                        let _ = sender.send(asked);
                    }
                });
            }
        });
        Self { address, asked }
    }

    /// The same, letting the window live meanwhile.
    async fn next_alive(&self) -> (String, TcpStream) {
        let came = RefCell::new(None);
        until("a question", || {
            // The others only want to know of its models.
            while let Ok(asked) = self.asked.try_recv() {
                if asked.0.contains("\"messages\"") {
                    came.replace(Some(asked));
                }
            }
            came.borrow().is_some()
        })
        .await;
        came.take().expect("it came")
    }

    fn next(&self) -> (String, TcpStream) {
        self.asked.recv_timeout(Duration::from_secs(5)).expect("it was asked")
    }
}

const HEAD: &str = "HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\nconnection: close\r\n\r\n";

fn begin(socket: &mut TcpStream) {
    socket.write_all(HEAD.as_bytes()).expect("the beginning");
}

fn piece(socket: &mut TcpStream, text: &str, done: bool) {
    let end = if done { ",\"done_reason\":\"stop\"" } else { "" };
    let line = format!(
        "{{\"model\":\"m\",\"message\":{{\"role\":\"assistant\",\"content\":\"{text}\"}},\"done\":{done}{end}}}\n"
    );
    // It may have hung up (the person stopped it).
    let _ = socket.write_all(line.as_bytes());
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "waited too long: {what}");
        let (sender, later) = tokio::sync::oneshot::channel();
        Timer::single_shot(Duration::from_millis(5), move || {
            let _ = sender.send(());
        });
        let _ = later.await;
    }
}

fn last(app: &App) -> Exchange {
    app.talk().exchanges.row_data(app.talk().exchanges.row_count() - 1).expect("an exchange")
}

#[test]
fn a_conversation_from_the_window_to_the_provider_and_back() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    pretend_there_is_a_safe();
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("settings.toml");
    let provider = FakeProvider::new();
    let mut settings = Settings { provider: Provider::Ollama, ..Settings::default() };
    settings.set_model("m");
    settings.endpoints.insert(Provider::Ollama, provider.address.clone());
    let app = App::new(settings, Some(path.clone()), Hotkeys::new(|_, _| {}), Runtime::new().expect("a runtime"), None)
        .expect("the window");
    assert!(app.window.get_ready());

    let finished = Rc::new(Cell::new(false));
    let done = finished.clone();
    slint::spawn_local(async move {
        let window = &app.window;

        // An answer that comes in pieces.
        window.set_question("oi".into());
        window.invoke_ask("  oi ".into());
        assert_eq!(window.get_question(), "", "the box is free for the next one");
        assert_eq!(window.get_phase(), Phase::Waiting);
        assert!(last(&app).waiting);
        window.invoke_ask("outra".into());
        assert_eq!(app.talk().exchanges.row_count(), 1, "one question at a time");
        let (asked, mut socket) = provider.next();
        assert!(asked.contains("oi") && !asked.contains("outra"), "{asked}");
        begin(&mut socket);
        piece(&mut socket, "Olá, ", false);
        until("the first piece", || window.get_phase() == Phase::Writing).await;
        assert!(!last(&app).waiting);
        piece(&mut socket, "tudo?", false);
        piece(&mut socket, "", true);
        until("the end", || window.get_phase() == Phase::Done).await;
        assert_eq!(app.talk().conversation.borrow().exchanges()[0].text(), "Olá, tudo?");
        assert_eq!(last(&app).blocks.row_count(), 1);
        assert_eq!(last(&app).problem, "");

        // Stopped halfway: what came stays, what comes later does not.
        window.invoke_ask("conte uma história".into());
        let (asked, mut socket) = provider.next();
        assert!(asked.contains("Olá, tudo?"), "it knows what was said: {asked}");
        begin(&mut socket);
        piece(&mut socket, "Era uma vez", false);
        until("the story", || window.get_phase() == Phase::Writing).await;
        window.invoke_stop();
        assert_eq!(window.get_phase(), Phase::Rest);
        assert_eq!(last(&app).note, "Parei aqui.");
        piece(&mut socket, " um dragão", true);

        // A failure, and once more.
        window.invoke_ask("e agora?".into());
        let (_, mut socket) = provider.next();
        socket
            .write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .expect("an error");
        drop(socket);
        until("the failure", || window.get_phase() == Phase::Failed).await;
        assert_eq!(app.talk().conversation.borrow().exchanges()[1].text(), "Era uma vez", "the late piece was dropped");
        assert_eq!(last(&app).remedy, Remedy::Retry);
        assert_ne!(last(&app).problem, "");
        window.invoke_retry();
        assert_eq!(app.talk().exchanges.row_count(), 3, "in the place of the one that failed");
        let (_, mut socket) = provider.next();
        begin(&mut socket);
        piece(&mut socket, "Agora sim", true);
        until("the second try", || window.get_phase() == Phase::Done).await;
        assert_eq!(last(&app).problem, "");

        // Another conversation, while an answer is on its way.
        window.invoke_ask("some".into());
        let (_, _socket) = provider.next();
        window.invoke_new_conversation();
        assert_eq!(app.talk().exchanges.row_count(), 0);
        assert_eq!(window.get_phase(), Phase::Rest);
        assert!(app.talk().running.borrow().is_none());

        // What is picked is saved.
        window.invoke_pick_rice("sakura-dawn".into());
        window.invoke_pick_model("outro".into());
        assert!(!window.get_look().dark);
        until("the settings", || path.exists()).await;
        let saved = Settings::load(&path).expect("saved");
        assert_eq!((saved.rice.as_str(), saved.model()), ("sakura-dawn", Some("outro")));

        let provider = FakeProvider::new();
        let hands = navi_computer::Computer::with(|| Ok(Empty));
        let mut settings = Settings { provider: Provider::Ollama, computer: true, ..Settings::default() };
        settings.set_model("m");
        settings.endpoints.insert(Provider::Ollama, provider.address.clone());
        let another = |settings: &Settings, name: &str| {
            let path = Some(folder.path().join(name).join("settings.toml"));
            App::new(settings.clone(), path, Hotkeys::new(|_, _| {}), Runtime::new().expect("a runtime"), None)
                .expect("the window")
        };
        let with_hands = App::new(
            settings.clone(),
            Some(folder.path().join("maos").join("s.toml")),
            Hotkeys::new(|_, _| {}),
            Runtime::new().expect("a runtime"),
            Some(hands),
        )
        .expect("the window");
        uses_the_computer(with_hands.clone(), provider).await;
        let provider = FakeProvider::new();
        with_hands.settings.borrow_mut().endpoints.insert(Provider::Ollama, provider.address.clone());
        sends_what_was_chosen(with_hands, provider).await;
        takes_servers(another(&settings, "servidores")).await;
        let provider = FakeProvider::new();
        settings.endpoints.insert(Provider::Ollama, provider.address.clone());
        keeps_things(another(&settings, "guarda"), provider, &|| another(&settings, "guarda")).await;
        begins_with_nobody(another(&Settings::default(), "comeco"));
        finds_what_is_at_an_address(another(&Settings::default(), "endereco"), FakeProvider::new()).await;
        let provider = FakeProvider::new();
        settings.endpoints.insert(Provider::Ollama, provider.address.clone());
        rests_as_a_character(another(&settings, "mascote"), provider).await;
        shows_what_it_reads(&another(&settings, "leitura"));
        shows_where_to_click(&another(&settings, "aponta")).await;
        guide::a_lesson_goes_from_one_to_another(&another(&settings, "aulas"), folder.path());
        guard::it_warns_and_can_be_hushed(&another(&settings, "guarda"));
        let (provider, other) = (FakeProvider::new(), FakeProvider::new());
        settings.endpoints.insert(Provider::Ollama, provider.address.clone());
        settings.endpoints.insert(Provider::OpenAi, format!("{}v1/", other.address));
        goes_on_with_another(another(&settings, "equipe"), provider, other).await;
        let provider = FakeProvider::new();
        let mut settings = Settings { provider: Provider::Ollama, ..Settings::default() };
        settings.set_model("m");
        settings.endpoints.insert(Provider::Ollama, provider.address.clone());
        works_in_a_project(another(&settings, "projetos"), provider, folder.path()).await;

        done.set(true);
        slint::quit_event_loop().expect("the end");
    })
    .expect("an event loop");
    slint::run_event_loop_until_quit().expect("it ran");
    assert!(finished.get());
}

#[test]
fn a_second_navi_finds_the_first() {
    let folder = tempfile::tempdir().expect("a folder");
    let settings = folder.path().join("settings.toml");
    let first = the_only_one(Some(&settings), false).expect("a lock");
    // The new one waits for the one it takes the place of.
    let waits = std::thread::spawn({
        let settings = settings.clone();
        move || the_only_one(Some(&settings), true).expect("a lock").is_some()
    });
    assert!(first.is_some());
    assert!(the_only_one(Some(&settings), false).expect("a lock").is_none());
    drop(first);
    assert!(waits.join().expect("no panic"));
    assert!(the_only_one(Some(&settings), false).expect("a lock").is_some());
}

/// Hands that find an empty desk.
struct Empty;

impl navi_computer::Hands for Empty {
    fn window(&mut self) -> Result<navi_computer::WindowInfo, String> {
        Ok(navi_computer::WindowInfo { id: 1, title: "Nota".into(), app: "notepad".into(), process: 1 })
    }
    fn windows(&mut self) -> Result<Vec<navi_computer::WindowInfo>, String> {
        Ok(Vec::new())
    }
    fn switch_to(&mut self, _: isize) -> Result<(), String> {
        Ok(())
    }
    fn elements(&mut self) -> Result<Vec<navi_computer::Element>, String> {
        Ok(vec![navi_computer::Element {
            kind: "Button".into(),
            name: "Enviar".into(),
            enabled: true,
            ..Default::default()
        }])
    }
    fn is_there(&mut self, _: isize) -> bool {
        true
    }
    fn name_of(&mut self, _: usize) -> Option<String> {
        Some("Enviar".into())
    }
    fn press(&mut self, _: usize, _: navi_computer::Button, _: u32) -> Result<(), String> {
        panic!("it was refused")
    }
    fn area_of(&mut self, _: usize) -> Option<Area> {
        Some(Area { left: 300, top: 200, right: 380, bottom: 230 })
    }
    fn pressed(&mut self) -> Option<(i32, i32)> {
        None
    }
    fn resize(&mut self, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn magnify(&mut self, _: Size) -> Result<f32, String> {
        Ok(1.0)
    }
    fn magnified(&mut self) -> f32 {
        1.0
    }
    fn shot(&mut self, _: bool) -> Result<navi_computer::Shot, String> {
        Err("no picture".into())
    }
    fn name_at(&mut self, _: i32, _: i32) -> Option<String> {
        None
    }
    fn click(&mut self, _: i32, _: i32, _: navi_computer::Button, _: u32) -> Result<(), String> {
        Ok(())
    }
    fn scroll(&mut self, _: Option<(i32, i32)>, _: i32, _: i32) -> Result<(), String> {
        Ok(())
    }
    fn focus(&mut self) -> navi_computer::Focus {
        navi_computer::Focus::default()
    }
    fn write(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn keys(&mut self, _: &[navi_computer::Key]) -> Result<(), String> {
        Ok(())
    }
    fn apps(&mut self) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }
    fn open(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn selection(&mut self) -> Option<String> {
        Some("texto marcado".into())
    }
    fn stopped(&mut self) -> bool {
        false
    }
    fn wait(&mut self, _: u64) {}
}

fn uses(socket: &mut TcpStream, tool: &str, arguments: &str) {
    let call = format!("{{\"function\":{{\"name\":\"{tool}\",\"arguments\":{arguments}}}}}");
    let answer = format!(
        "{HEAD}{{\"model\":\"m\",\"message\":{{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{call}]}},\"done\":true,\"done_reason\":\"stop\"}}\n"
    );
    socket.write_all(answer.as_bytes()).expect("the call");
}

fn states(app: &App) -> Vec<crate::ui::ToolState> {
    last(app).blocks.iter().filter(|block| block.kind == BlockKind::Tool).map(|block| block.state).collect()
}

async fn uses_the_computer(app: Rc<App>, provider: FakeProvider) {
    use crate::ui::ToolState;
    let window = &app.window;

    // Asked once for the conversation, and not again.
    window.invoke_ask("o que tem nesta janela?".into());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("Computador__read_window"), "{asked}");
    // What goes with every question, whatever it is. An AI that is free takes so little in a minute that more than
    // this would be all of it.
    let plain = app.toolbox(&app.talk()).weight(true) + app.told().len();
    assert!(plain < 6000, "{plain} letters");
    uses(&mut socket, "Computador__read_window", "{}");
    until("the question", || window.get_asking_permission()).await;
    let card = window.get_permission();
    assert_eq!((card.title.as_str(), card.server.as_str()), ("Ler a janela", "Computador"));
    assert_eq!((card.danger.as_str(), card.always.as_str()), ("", "Permitir nesta conversa"));
    assert!(states(&app).is_empty(), "nothing ran yet");
    window.invoke_allow_always();
    assert!(!window.get_asking_permission());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("Enviar"), "the window went back to the model: {asked}");
    until("the tool's end", || states(&app) == [ToolState::Done]).await;
    uses(&mut socket, "Computador__read_window", "{}");
    let (_, mut socket) = provider.next();
    assert!(!window.get_asking_permission());

    // What sends is asked about even so, and refused it does not run.
    app.talk().conversation.borrow_mut().granted.insert("Navi/usar".into());
    begin(&mut socket);
    piece(&mut socket, "Vi.", true);
    until("the end", || window.get_phase() == Phase::Done).await;
    window.invoke_ask("envie".into());
    // Each question looks for itself.
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Computador__read_window", "{}");
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Computador__click", "{\"element\":0}");
    until("the warning", || window.get_asking_permission()).await;
    let card = window.get_permission();
    assert_eq!((card.danger.as_str(), card.always.as_str()), ("Vai apertar “Enviar” em Nota.", ""));
    // Anybody in the room, or a video, can call it: that is not who says yes to this.
    app.heard_in_a_call("pode sim");
    assert!(window.get_asking_permission() && window.get_notice().contains("Para dizer sim"));
    window.invoke_refuse();
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("did not allow"), "{asked}");
    uses(&mut socket, "Computador__click", "{\"element\":0}");
    until("the warning again", || window.get_asking_permission()).await;
    window.invoke_stop();
    assert!(!window.get_asking_permission());
    assert_eq!(window.get_phase(), Phase::Rest);
    assert_eq!(states(&app), [ToolState::Done, ToolState::Refused]);
    assert!(app.settings.borrow().allowed.is_empty(), "this computer is never allowed for good");

    // Taking the computer away stops what was using it.
    window.invoke_ask("de novo".into());
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Computador__read_window", "{}");
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Computador__click", "{\"element\":0}");
    until("the warning once more", || window.get_asking_permission()).await;
    window.invoke_set_computer(false);
    assert!(app.talk().running.borrow().is_none() && !window.get_asking_permission());
    window.invoke_set_computer(true);

    // The next conversation asks again.
    window.invoke_new_conversation();
    assert!(app.talk().conversation.borrow().granted.is_empty());
}

async fn sends_what_was_chosen(app: Rc<App>, provider: FakeProvider) {
    let window = &app.window;
    let context = app.computer.as_ref().expect("a computer").context().await;
    app.context.replace(context);
    app.show_chips();
    assert_eq!(window.get_chips().row_count(), 2);
    window.invoke_ask("sem nada".into());
    let (asked, socket) = provider.next();
    assert!(!asked.contains("texto marcado"), "only what was chosen goes");
    drop(socket);
    window.invoke_stop();
    window.invoke_toggle_chip(0);
    assert!(window.get_chips().row_data(0).expect("a chip").on);
    window.invoke_ask("traduza".into());
    let (asked, _socket) = provider.next();
    assert!(asked.contains("texto marcado"), "{asked}");
    assert!(!window.get_chips().row_data(0).expect("a chip").on, "for one question only");
    window.invoke_new_conversation();

    // A picture that fails gives the question back.
    window.invoke_toggle_chip(1);
    window.invoke_ask("o que é isso?".into());
    until("the failure", || window.get_phase() == Phase::Rest).await;
    assert_eq!(window.get_question(), "o que é isso?");
    assert!(window.get_notice().contains("no picture"));
    window.set_question("".into());

    // Esc while it listens: what was said is thrown away, and the keyboard is still there.
    window.set_speech(Speech::Listening);
    window
        .window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: slint::platform::Key::Escape.into() });
    assert_eq!(window.get_speech(), Speech::None);
    window.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "z".into() });
    assert_eq!(window.get_question(), "z");
    window.set_question("".into());

    // What was said is asked, or left to be read.
    app.heard("bom dia");
    let (asked, _socket) = provider.next();
    assert!(asked.contains("bom dia"));
    window.invoke_new_conversation();
    window.invoke_set_ask_at_once(false);
    window.set_question("veja:".into());
    app.heard("bom dia");
    assert_eq!(window.get_question(), "veja: bom dia");
    assert_eq!(app.talk().exchanges.row_count(), 0);
}

async fn takes_servers(app: Rc<App>) {
    let window = &app.window;
    window.invoke_add_server("{ruim".into());
    assert!(!window.get_tools().problem.is_empty());
    window.set_pasted("nao-existe-mesmo --x".into());
    window.invoke_add_server("nao-existe-mesmo --x".into());
    assert_eq!((window.get_pasted().as_str(), window.get_tools().problem.as_str()), ("", ""));
    let server = || window.get_tools().servers.row_data(0).expect("a server");
    until("the failure", || server().state == crate::ui::ServerState::Failed).await;
    assert!(server().note.contains("nao-existe-mesmo"), "{}", server().note);
    window.invoke_set_server(server().name, false);
    assert_eq!(server().state, crate::ui::ServerState::Off);
    window.invoke_remove_server(server().name);
    assert_eq!(window.get_tools().servers.row_count(), 0);
    assert!(app.settings.borrow().servers.is_empty());
}

async fn keeps_things(app: Rc<App>, provider: FakeProvider, reopened: &dyn Fn() -> Rc<App>) {
    let window = &app.window;
    let answers = |text: &str| {
        let (asked, mut socket) = provider.next();
        begin(&mut socket);
        piece(&mut socket, text, true);
        asked
    };

    // What it was told once is there in the next conversation, and not in the middle of this one.
    window.invoke_ask("me chame de Bia".into());
    let (asked, mut socket) = provider.next();
    assert!(
        asked.contains("Navi__remember") && asked.contains("search_web") && asked.contains("more_tools"),
        "{asked}"
    );
    uses(&mut socket, "Navi__remember", "{\"fact\":\"Quer ser chamada de Bia\"}");
    let asked = answers("Combinado, Bia!");
    assert!(!asked.contains("- [1] Quer ser chamada de Bia"), "the beginning does not change halfway");
    until("the end", || window.get_phase() == Phase::Done).await;
    assert_eq!(window.get_memory().facts.row_count(), 1);
    window.invoke_new_conversation();
    window.invoke_ask("oi".into());
    assert!(answers("Oi, Bia!").contains("- [1] Quer ser chamada de Bia"));
    until("the end", || window.get_phase() == Phase::Done).await;

    // The conversations are found, opened and gone on with.
    window.invoke_history_opened();
    until("the conversations", || window.get_past().row_count() == 2).await;
    window.invoke_look_in_history("comb".into());
    window.invoke_look_in_history("combinado".into());
    until("the one with that", || window.get_past().row_count() == 1).await;
    let past = window.get_past().row_data(0).expect("the one with that");
    assert_eq!(
        (window.get_past().row_count(), past.title.as_str(), past.when.as_str()),
        (1, "me chame de Bia", "agora")
    );
    window.invoke_open_past(past.id.clone());
    assert_eq!(app.talk().exchanges.row_count(), 1);
    assert_eq!(last(&app).blocks.row_count(), 2, "the tool and the words");
    window.invoke_ask("e agora?".into());
    let asked = answers("Agora é tarde.");
    assert!(asked.contains("Combinado, Bia!"), "{asked}");
    until("the end", || window.get_phase() == Phase::Done).await;
    window.invoke_history_opened();
    until("still the same two", || window.get_past().row_count() == 2).await;

    // Deleted while it is open, it does not come back with the next answer.
    window.invoke_remove_past(past.id);
    until("one less", || window.get_past().row_count() == 1).await;
    window.invoke_ask("e depois?".into());
    assert!(answers("Depois, nada.").contains("Combinado, Bia!"), "it goes on knowing");
    until("the end", || window.get_phase() == Phase::Done).await;
    window.invoke_look_in_history("combinado".into());
    until("none with that", || window.get_past().row_count() == 0).await;

    // Forgotten, it is not told any more, not even here.
    let id = window.get_memory().facts.row_data(0).expect("the fact").id;
    window.invoke_forget(id);
    window.invoke_ask("quem sou eu?".into());
    assert!(!answers("Não sei.").contains("- [1] Quer ser chamada de Bia"));
    until("the end", || window.get_phase() == Phase::Done).await;
    navi_core::data::memory::Memory::add(&mut keeps::lock(&app.memory), "Quer ser chamada de Bia").expect("kept");

    // The day turned while the conversation was open.
    app.talk().day.replace("Monday, January 5, 2026".into());
    window.invoke_ask("que dia é hoje?".into());
    assert!(answers("Hoje.").contains("<today>"));
    until("the end", || window.get_phase() == Phase::Done).await;

    // A routine is only its name: nobody is asked for what is only opening.
    window.invoke_save_routine("Começar o dia".into(), "Nada Disso, ".into(), "o que tenho hoje?".into(), "".into());
    assert_eq!((window.get_routines().routines.row_count(), window.get_routines().problem.as_str()), (1, ""));
    window.invoke_save_routine("".into(), "x".into(), "".into(), "".into());
    assert_ne!(window.get_routines().problem, "");
    window.invoke_new_conversation();
    window.invoke_ask("Navi, começar o dia".into());
    until("what it asks after opening", || app.talk().exchanges.row_count() == 2).await;
    let asked = answers("Nada marcado.");
    assert!(asked.contains("o que tenho hoje?"), "{asked}");
    until("the end", || window.get_phase() == Phase::Done && app.talk().running.borrow().is_none()).await;
    assert_eq!(app.talk().exchanges.row_count(), 2);
    let first = app.talk().exchanges.row_data(0).expect("the routine");
    assert_eq!(first.blocks.row_data(0).expect("a line").plain, "Abrir Nada Disso");
    assert_eq!(first.blocks.row_count(), 2, "and that it could not");

    // What the voice wrote wrong and the person put right is learned; a change of mind is not.
    window.invoke_new_conversation();
    app.settings.borrow_mut().voice.ask_at_once = false;
    app.heard("abre o cloud code e o tracer na terça");
    assert_eq!(window.get_question(), "abre o Claude Code e o tracer na terça", "some it knew already");
    window.invoke_ask("abre o Claude Code e o Traycer na sexta".into());
    answers("Abri.");
    until("the end", || window.get_phase() == Phase::Done).await;
    let words = window.get_memory().words;
    assert_eq!(words.iter().map(|word| word.meant.to_string()).collect::<Vec<_>>(), ["Traycer"]);
    let line = last(&app).blocks.iter().last().expect("a line");
    assert_eq!((line.plain.as_str(), line.language.as_str()), ("Aprendi: “tracer” é “Traycer”", "Voz"));
    app.heard("o tracer");
    assert_eq!(window.get_question(), "o Traycer");
    window.set_question("".into());

    // Called by its name, it asks at once, does one thing at a time, and stops when it is told to.
    assert!(!Settings::default().voice.wake, "only if the person turns it on");
    app.settings.borrow_mut().voice.wake = true;
    app.settle_ears();
    assert!(!app.ears_are_open(), "nor before it knows how they call it");
    app.settings.borrow_mut().voice.wake = false;
    window.set_in_projects(true);
    app.heard_in_a_call("para");
    app.heard_in_a_call("conte uma história do cloud code");
    let (asked, _socket) = provider.next();
    assert!(asked.contains("conte uma história do Claude Code"), "{asked}");
    assert!(!window.get_in_projects(), "the answer is not behind a page");
    app.heard_in_a_call("abre o Spotify");
    assert!(window.get_notice().contains("outro pedido"), "{}", window.get_notice());
    app.heard_in_a_call("Para!");
    assert_eq!(window.get_phase(), Phase::Rest);
    app.settings.borrow_mut().voice.ask_at_once = true;

    // A question is answered out loud too.
    window.invoke_new_conversation();
    window.invoke_ask("crie uma rotina".into());
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Navi__save_routine", "{\"name\":\"foco\",\"open\":[\"https://a.b\"],\"ask\":\"\"}");
    until("the question", || window.get_asking_permission()).await;
    assert_eq!(window.get_permission().always, "", "each one is asked about");
    app.heard_in_a_call("pode sempre");
    assert!(window.get_asking_permission() && window.get_notice().contains("Para dizer sim"), "it could be a video");
    app.heard("hum, talvez");
    assert!(window.get_asking_permission() && window.get_notice().contains("sim ou não"));
    assert!(!super::is_doing_things(&app.talk()), "to a question, the key is for answering");
    app.heard("Pode sim.");
    assert!(!window.get_asking_permission());
    answers("Criada.");
    until("the end", || window.get_phase() == Phase::Done).await;
    assert_eq!(window.get_routines().routines.row_count(), 2);

    // A model that sees nothing and uses nothing is not offered what it cannot take.
    app.abilities.set(navi_core::ai::chat::Abilities { pictures: false, tools: false });
    app.show_settings();
    assert!(window.get_minds().about.contains("não vê imagens") && window.get_minds().about.contains("só conversa"));
    window.invoke_new_conversation();
    window.invoke_ask("oi".into());
    assert!(!answers("Oi.").contains("\"tools\""));
    until("the end", || window.get_phase() == Phase::Done).await;

    // A conversation that is open is not opened twice: one would write over the other.
    let (here, id) = (app.talk(), app.talk().conversation.borrow().id().expect("kept").to_owned());
    window.invoke_open_past(id.as_str().into());
    assert!(Rc::ptr_eq(&here, &app.talk()));

    // Turned off, nothing more is kept; and all of it is still there when Navi opens again.
    window.invoke_set_history(false);
    let kept = window.get_memory().past;
    window.invoke_new_conversation();
    window.invoke_ask("segredo".into());
    answers("Ok.");
    until("the end", || window.get_phase() == Phase::Done).await;
    app.show_keeps();
    assert_eq!(window.get_memory().past, kept);
    let again = reopened();
    assert_eq!(again.window.get_memory().facts.row_count(), 1);
    assert_eq!(again.window.get_routines().routines.row_count(), 2);
    again.window.invoke_forget_all();
    again.window.invoke_clear_history();
    assert_eq!((again.window.get_memory().facts.row_count(), again.window.get_memory().past), (0, 0));
}

/// Whose a key is is found out here; when it cannot be, the person is asked, and nobody else.
fn begins_with_nobody(app: Rc<App>) {
    let window = &app.window;
    assert!(!window.get_ready() || app.key.borrow().is_some(), "without a key nobody answers");
    let names =
        |offers: ModelRc<crate::ui::OfferView>| offers.iter().map(|one| one.name.to_string()).collect::<Vec<_>>();

    window.invoke_paste_key("oi navi".into());
    assert!(window.get_minds().trouble && window.get_minds().said.contains("não parece uma chave"));
    window.invoke_paste_key(format!("sk-{}", "a1B2".repeat(10)).into());
    let minds = window.get_minds();
    assert!(!minds.trouble && !minds.testing && minds.said.contains("De qual empresa é"), "{}", minds.said);
    assert_eq!(names(minds.candidates), ["OpenAI", "DeepSeek", "Kimi", "MiniMax", "Outra"]);
    window.invoke_choose_company("outra".into());
    assert_eq!(names(window.get_minds().candidates).len(), 18, "any of them");
    app.forget_pasted();

    // As if Groq had said yes to it.
    let models = ["openai/gpt-oss-120b", "openai/gpt-oss-20b", "whisper-large-v3"].map(str::to_owned).to_vec();
    app.settings.borrow_mut().endpoints.insert(Provider::Groq, "http://outro.lugar/v1".into());
    app.tried(Provider::Groq, Some("gsk_de-mentira-para-teste".into()), None, Ok(models));
    let minds = window.get_minds();
    assert!(minds.said.contains("Groq: ligada. Já é ela que responde."), "{}", minds.said);
    assert!(window.get_ready() && !window.get_started() && app.answering() == "groq");
    let target = app.target();
    assert_eq!((target.model.as_str(), target.strong.as_deref()), ("openai/gpt-oss-20b", Some("openai/gpt-oss-120b")));
    assert_eq!(target.key.as_deref(), Some("gsk_de-mentira-para-teste"));
    assert_eq!(target.endpoint, None, "it was tried at their own place, and goes to no other");
    let card = minds.members.row_data(0).expect("a card");
    assert_eq!((card.name.as_str(), card.how.as_str(), card.answers), ("Groq", "chave", true));
    assert!(minds.models_note.contains("gpt-oss-120b no que é difícil") && minds.about.contains("uso grátis"));
    // One picked by the person answers alone.
    window.invoke_pick_model("whisper-large-v3".into());
    assert_eq!((app.target().model.as_str(), app.target().strong), ("whisper-large-v3", None));

    // Another one is on too; the first goes on answering until the person says, and then the other way.
    let refused = Err(ChatError::BadKey(Provider::Gemini));
    app.tried(Provider::Gemini, Some("AIza-errada".into()), None, refused);
    assert!(window.get_minds().trouble && window.get_minds().said.contains("Gemini recusou essa chave"));
    app.tried(Provider::Gemini, Some("AIza-de-mentira".into()), None, Err(ChatError::Offline(Provider::Gemini)));
    let minds = window.get_minds();
    assert!(minds.said.contains("Usar esta") && minds.said.contains("não consegui testar agora"), "{}", minds.said);
    let on = |app: &Rc<App>| app.window.get_minds().members.iter().map(|card| card.id.to_string()).collect::<Vec<_>>();
    assert_eq!((app.answering(), on(&app)), ("groq", vec!["groq".to_owned(), "gemini".to_owned()]));
    app.minds.listed.replace(Some((Provider::Gemini, vec!["gemini-3.5-flash-lite".into(), "gemini-helium".into()])));
    window.invoke_use_member("gemini".into());
    assert_eq!((app.answering(), on(&app)), ("gemini", vec!["gemini".to_owned(), "groq".to_owned()]));
    app.minds.listed.replace(Some((Provider::Groq, vec!["openai/gpt-oss-20b".into()])));
    window.invoke_take_away_member("gemini".into());
    assert_eq!((app.answering(), on(&app)), ("groq", vec!["groq".to_owned()]), "the one left answers");
    assert_eq!(navi_core::data::secrets::key_of(Provider::Gemini).ok().flatten(), std::env::var("GEMINI_API_KEY").ok());
}

/// A server of the person's own, that asks for a key of its own.
async fn finds_what_is_at_an_address(app: Rc<App>, provider: FakeProvider) {
    let window = &app.window;
    let reply = |status: &str, body: &str| {
        let (_, mut socket) = provider.next();
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        socket.write_all(format!("{head}{body}").as_bytes()).expect("an answer");
    };
    let address = format!("{}v1", provider.address);
    window.invoke_paste_key(address.clone().into());
    assert!(window.get_minds().testing && window.get_minds().said.contains("Procurando uma IA"));
    reply("401 Unauthorized", "{\"error\":\"no\"}");
    until("the first answer", || !window.get_minds().testing).await;
    assert!(window.get_minds().said.contains("pede uma chave") && !window.get_minds().trouble);
    window.invoke_paste_key("senha da casa".into());
    reply("200 OK", "{\"object\":\"list\",\"data\":[{\"id\":\"qwen-local\",\"object\":\"model\"}]}");
    until("the list", || !window.get_minds().testing).await;
    assert!(window.get_minds().said.contains("Seu endereço: ligada"), "{}", window.get_minds().said);
    let target = app.target();
    assert_eq!((target.provider, target.model.as_str()), (Provider::Address, "qwen-local"));
    assert_eq!((target.endpoint.as_deref(), target.key.as_deref()), (Some(address.as_str()), Some("senha da casa")));
    let card = window.get_minds().members.row_data(0).expect("a card");
    assert!(address.contains(card.name.as_str()) && card.how == "seu endereço", "{card:?}");

    // Another place, which asks for no key, does not get the one of the first.
    let other = "http://127.0.0.1:9/v1".to_owned();
    app.tried(Provider::Address, None, Some(other.clone()), Ok(vec!["outro".into()]));
    let target = app.target();
    assert_eq!((target.endpoint, target.key), (Some(other), None));
}

/// Out of use it is the character; called, the window. What it does is told in the balloon.
async fn rests_as_a_character(app: Rc<App>, provider: FakeProvider) {
    let window = &app.window;
    let pet = &app.corner.window;
    let shown = || (window.window().is_visible(), app.is_a_pet_now());
    app.show();
    assert_eq!(shown(), (true, false));
    window.invoke_hide_window();
    assert_eq!(shown(), (false, true), "it becomes the character");
    app.show();
    window.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
    assert!(app.gone.take(), "Alt+F4, or its button in the taskbar, closes it");
    window.invoke_hide_window();

    // Asked by voice, it answers without its window.
    app.heard("quanto é 2 mais 2?");
    assert_eq!(pet.get_balloon(), "“quanto é 2 mais 2?”");
    let (_, mut socket) = provider.next();
    begin(&mut socket);
    // In the middle of something, it asks once.
    window.invoke_quit();
    assert!(!app.gone.get() && window.get_notice().contains("Feche de novo"));
    window.set_notice(SharedString::new());
    piece(&mut socket, "São **4**.", true);
    until("the end", || window.get_phase() == Phase::Done).await;
    assert_eq!((pet.get_balloon().as_str(), shown()), ("São 4.", (false, true)));

    // Forgotten, it sleeps; a click wakes it and opens the window.
    app.settings.borrow_mut().pet.sleeps_after = 1;
    app.forget_for(Duration::from_secs(61));
    assert!(pet.get_asleep());
    pet.invoke_open();
    assert_eq!((shown(), pet.get_asleep()), ((true, false), false));
    app.forget_for(Duration::from_secs(61));
    assert_eq!((shown(), pet.get_asleep()), ((false, true), true), "left open, the window goes away by itself");

    // What the person chose is kept, and followed.
    window.invoke_pick_size(2);
    window.invoke_set_on_top(false);
    window.invoke_set_talks(false);
    assert_eq!((pet.get_size(), pet.get_on_top(), window.get_on_top()), (128.0, false, false));
    app.say("oi", false);
    assert_eq!(pet.get_balloon(), "");
    window.invoke_pick_rest(2);
    app.show();
    window.invoke_hide_window();
    assert_eq!(shown(), (false, false), "nothing is seen, as it was asked");

    // Nothing is asked: it is in sight, and one click undoes it.
    window.invoke_pick_trust(2);
    assert!(pet.get_alone() && window.get_tools().trust == 2 && app.told().contains("nobody checks"));
    window.invoke_ask("crie uma rotina".into());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("nobody checks"), "the conversation that was open knows it too");
    uses(
        &mut socket,
        "Navi__save_routine",
        "{\"name\":\"foco\",\"open\":[\"https://a.b\"],\"ask\":\"\",\"when\":\"a cada 30 min\"}",
    );
    let (_, mut socket) = provider.next();
    assert!(!window.get_asking_permission());
    begin(&mut socket);
    piece(&mut socket, "Criada.", true);
    until("the end", || window.get_phase() == Phase::Done).await;
    window.invoke_pick_trust(0);
    assert!(!pet.get_alone() && !app.told().contains("nobody checks"));
    let does = window.get_routines().routines.row_data(0).expect("the routine").does;
    assert_eq!(does, "Roda sozinha: a cada 30 min. Abre https://a.b.");
}

/// Work in a project: the plan, going on beside another conversation, what changed and the way back.
/// The bar and the marks follow what the reading tells, whoever asked for it.
fn shows_what_it_reads(app: &Rc<App>) {
    let bar = &app.aloud.bar;
    app.window.show().expect("a window");
    app.window.set_question("lê para mim".into());
    app.reading_told(News::Began { on_screen: true });
    assert!(app.is_a_pet_now(), "its window is out of the way");
    assert_eq!(app.window.get_question(), "lê para mim", "what they were writing is still there");
    let view = Area { left: 100, top: 50, right: 900, bottom: 650 };
    let line = |top: i32| Area { left: 120, top, right: 700, bottom: top + 24 };
    let now = Now {
        sentence: "A feira voltou.".into(),
        view: Some(view),
        lines: vec![line(90), line(120)],
        word: Some(Area { right: 180, ..line(90) }),
        paused: false,
        speed: 1.25,
    };
    app.reading_told(News::At(now.clone()));
    assert!(bar.is_shown() && app.aloud.marks.is_shown());
    assert_eq!((bar.window.get_speed().as_str(), bar.window.get_caption().as_str()), ("1,25×", ""));
    assert_eq!((app.aloud.lines.row_count(), app.aloud.marks.window.get_has_word()), (2, true));
    assert_eq!(app.settings.borrow().access.speed, 125, "the speed of the buttons stays");

    // In large letters if the person wants it, or if it is nowhere to be seen.
    app.window.invoke_set_captions(true);
    assert_eq!(bar.window.get_caption(), "A feira voltou.");
    app.window.invoke_set_captions(false);
    assert_eq!(bar.window.get_caption(), "");
    app.reading_told(News::At(Now { view: None, lines: Vec::new(), word: None, paused: true, ..now.clone() }));
    assert!(!app.aloud.marks.is_shown() && bar.window.get_paused());
    assert_eq!(bar.window.get_caption(), "A feira voltou.");

    // Paused to hear them, it goes on if they let go of the key before there was anything to hear.
    app.reading_told(News::At(now));
    app.hush_the_reading();
    assert!(app.aloud.is_hushed());
    app.window.set_speech(Speech::Listening);
    app.stop_listening();
    assert!(!app.aloud.is_hushed() && app.window.get_speech() == Speech::None);
    app.window.invoke_pick_tone(2);
    assert_eq!(app.settings.borrow().access.tone, "blue");
    app.reading_told(News::Over { whole: false });
    assert!(!bar.is_shown() && !app.aloud.marks.is_shown() && !app.aloud.is_reading());
    app.reading_told(News::Failed("não achei alto-falante nem fone neste computador".into()));
    assert_eq!(app.window.get_notice(), "Não achei alto-falante nem fone neste computador.");
    // Hidden, with no character to say it, Navi comes to say it itself.
    app.settings.borrow_mut().pet.rest = Rest::Hidden;
    app.hide_pet();
    app.window.hide().expect("hidden");
    app.tell_the_person("Não há uma janela aberta para eu ler.");
    assert!(app.window.window().is_visible());
    app.settings.borrow_mut().pet.rest = Rest::Pet;

    app.window.invoke_save_reading_hotkey("banana".into());
    assert!(app.window.get_access().problem.contains("banana"));
    app.window.invoke_save_reading_hotkey("".into());
    let access = app.window.get_access();
    assert!(access.problem.is_empty() && access.hotkey.is_empty(), "none is a choice too");
    app.change_own_size(Size::Larger);
    app.change_own_size(Size::Larger);
    assert_eq!(app.settings.borrow().access.size, 130);
    app.change_own_size(Size::Smaller);
    assert_eq!(app.window.get_access().size, 2);
    app.change_own_size(Size::Normal);
    assert_eq!(app.settings.borrow().access.size, 0);
    let before = app.window.get_look();
    app.window.invoke_set_contrast(true);
    assert_eq!(app.window.get_look().bg, slint::Color::from_rgb_u8(0, 0, 0));
    app.window.invoke_set_contrast(false);
    assert_eq!(app.window.get_look(), before, "and the rice is back");
}

/// The character goes there with what to do, and comes back.
async fn shows_where_to_click(app: &Rc<App>) {
    app.window.show().expect("a window");
    assert!(!app.is_a_pet_now());
    app.show_there(Area { left: 300, top: 200, right: 380, bottom: 230 }, "Clique em Salvar");
    assert!(app.is_a_pet_now() && app.corner.ring.is_shown(), "it is out, and the ring is there");
    app.come_back();
    assert!(!app.corner.ring.is_shown());
    app.come_back();
    app.window.invoke_set_shows(true);
    app.settings.borrow_mut().computer = true;
    assert!(app.settings.borrow().access.shows && app.told().contains("their own hands"), "the AI knows it");
    app.window.invoke_set_shows(false);
    assert!(!app.told().contains("their own hands"));
}

async fn works_in_a_project(app: Rc<App>, provider: FakeProvider, folder: &std::path::Path) {
    let window = &app.window;
    let shop = folder.join("loja");
    std::fs::create_dir_all(&shop).expect("a folder");
    std::fs::write(shop.join("index.html"), "<h1>Oi</h1>\n").expect("a page");
    let page = || std::fs::read_to_string(shop.join("index.html")).expect("the page");
    app.add_project(&folder.join("nada"));
    assert!(window.get_projects().problem.contains("Não achei a pasta"));
    app.add_project(&shop);
    assert!(window.get_in_projects() && window.get_project() == "loja");
    assert_eq!(window.get_projects().who, "Ollama faz");
    window.invoke_open_project("loja".into());
    assert!(!window.get_in_projects());

    window.invoke_ask("troque a saudação".into());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("Projeto__read_file") && !asked.contains("Projeto__edit_file"), "it only looks: {asked}");
    begin(&mut socket);
    piece(&mut socket, "PLAN\\n1. Trocar o texto", true);
    until("the plan", || window.get_asking_permission()).await;
    let card = window.get_permission();
    assert_eq!((card.title.as_str(), card.yes.as_str(), card.always.as_str()), ("Fazer este plano?", "Fazer", ""));
    assert!(card.prose && card.arguments == "1. Trocar o texto", "it is read before it is answered");
    window.invoke_allow();
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("said yes to your plan"), "{asked}");
    uses(&mut socket, "Projeto__edit_file", "{\"path\":\"index.html\",\"old\":\"Oi\",\"new\":\"Olá\"}");

    // Meanwhile, another conversation: the work goes on beside it.
    let (_, mut socket) = provider.next();
    window.invoke_new_conversation();
    assert_eq!(app.talk().exchanges.row_count(), 0);
    let work = || window.get_works().row_data(0).expect("a work");
    assert_eq!((work().name.as_str(), work().state), ("loja", WorkState::Goes));
    begin(&mut socket);
    piece(&mut socket, "Troquei a saudação.", true);
    until("its end", || work().state == WorkState::Done).await;
    window.invoke_open_work(0);
    assert_eq!(window.get_works().row_count(), 0);
    let changes = || last(&app).blocks.iter().find(|block| block.kind == BlockKind::Changes).expect("what changed");
    let file = changes().files.row_data(0).expect("a file");
    assert_eq!((file.path.as_str(), file.added, file.removed, changes().undone), ("index.html", 1, 1, false));
    assert_eq!(window.invoke_changed_lines(0, changes().part, 0).row_count(), 2);
    window.invoke_put_back(0, changes().part, -1);
    assert_eq!((page().as_str(), changes().undone), ("<h1>Oi</h1>\n", true));
    window.invoke_put_again(0, changes().part, 0);
    assert_eq!((page().as_str(), changes().undone), ("<h1>Olá</h1>\n", false));

    // What was undone is told to the one that did it, with the next request; stopped, it says what it did.
    app.settings.borrow_mut().code.plan_first = false;
    app.settings.borrow_mut().trust = navi_core::tools::Trust::Full;
    window.invoke_ask("mais uma coisa".into());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("the person undid your change in index.html"), "{asked}");
    uses(&mut socket, "Projeto__write_file", "{\"path\":\"novo.txt\",\"text\":\"x\"}");
    let (_, _socket) = provider.next();
    window.invoke_stop();
    // Asked for something else at once, what was stopped is still told where it was.
    window.invoke_ask("e o que falta?".into());
    let has_changes = |at: usize| {
        let exchange = app.talk().exchanges.row_data(at).expect("an exchange");
        exchange.blocks.iter().find(|block| block.kind == BlockKind::Changes)
    };
    until("what it had done", || has_changes(1).is_some()).await;
    assert_eq!(has_changes(1).expect("changes").files.row_data(0).expect("a file").how, "novo");
    assert!(has_changes(2).is_none());
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Projeto__write_file", "{\"path\":\"menu.txt\",\"text\":\"x\"}");

    // It fails after having changed something: once more goes below, and the way back stays.
    let (_, socket) = provider.next();
    drop(socket);
    until("the failure", || window.get_phase() == Phase::Failed).await;
    assert!(has_changes(2).is_some() && last(&app).remedy != Remedy::None);
    window.invoke_retry();
    assert_eq!(app.talk().exchanges.row_count(), 4);
    assert!(has_changes(2).is_some() && has_changes(3).is_none());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("e o que falta?"), "{asked}");
    begin(&mut socket);
    piece(&mut socket, "Nada.", true);
    until("the end", || window.get_phase() == Phase::Done).await;

    // Corrected, it keeps the rule for the next times in this project.
    window.invoke_ask("sempre com aspas simples".into());
    let (_, mut socket) = provider.next();
    begin(&mut socket);
    piece(&mut socket, "Certo.\\nLEARNED: Use aspas simples", true);
    until("the end", || window.get_phase() == Phase::Done).await;
    let lesson = window.get_memory().lessons.row_data(0).expect("a lesson");
    assert_eq!((lesson.text.as_str(), lesson.about.as_str()), ("Use aspas simples", "loja"));
    let tool = last(&app).blocks.iter().find(|block| block.kind == BlockKind::Tool && block.plain.contains("Aprendi"));
    assert!(tool.is_some() && !app.talk().conversation.borrow().last().expect("it").text().contains("LEARNED"));
    window.invoke_new_conversation();
    window.invoke_ask("e agora?".into());
    let (asked, _socket) = provider.next();
    assert!(asked.contains("Use aspas simples") && asked.contains("smallest change"), "{asked}");
    window.invoke_stop();
    app.settings.borrow_mut().trust = navi_core::tools::Trust::Ask;

    // A question of what goes on beside does not come in the middle of what the person is saying.
    app.settings.borrow_mut().trust = navi_core::tools::Trust::Ask;
    app.settings.borrow_mut().code.plan_first = true;
    window.invoke_ask("mude o menu".into());
    let (_, mut socket) = provider.next();
    window.invoke_new_conversation();
    let here = app.talk();
    window.set_speech(crate::ui::Speech::Listening);
    begin(&mut socket);
    piece(&mut socket, "PLAN\\n1. Mudar o menu", true);
    until("its question", || work().state == WorkState::Asks).await;
    assert!(Rc::ptr_eq(&here, &app.talk()) && !window.get_asking_permission());
    window.set_speech(crate::ui::Speech::None);
    window.invoke_open_work(0);
    assert!(window.get_asking_permission());
    window.invoke_refuse();
    until("the end", || window.get_phase() == Phase::Done).await;
    app.settings.borrow_mut().code.plan_first = false;

    // Taking something away stops what goes on beside too: it has its own copy of it.
    window.invoke_ask("devagar".into());
    let (_, _held) = provider.next();
    window.invoke_new_conversation();
    assert_eq!(work().state, WorkState::Goes);
    app.brake(true);
    assert!(!app.is_at_work() && work().state == WorkState::Done);
    window.invoke_open_work(0);

    // The key shows and hides: it is not a brake for this.
    window.invoke_ask("com calma".into());
    let (_, mut socket) = provider.next();
    uses(&mut socket, "Projeto__write_file", "{\"path\":\"calma.txt\",\"text\":\"x\"}");
    let (_, _held) = provider.next_alive().await;
    app.pressed(Press::Down);
    app.pressed(Press::Up);
    assert!(app.is_at_work());
    window.invoke_stop();
    until("what it had done", || last(&app).blocks.iter().any(|block| block.kind == BlockKind::Changes)).await;

    // From a conversation about anything, work begins beside it.
    window.invoke_leave_project();
    assert_eq!((window.get_project().as_str(), app.talk().exchanges.row_count()), ("", 0));
    window.invoke_ask("arrume a loja".into());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("Projetos__work_on_project") && asked.contains("loja"), "{asked}");
    uses(&mut socket, "Projetos__work_on_project", "{\"project\":\"loja\",\"task\":\"arrume o rodapé\"}");
    until("the question", || window.get_asking_permission()).await;
    window.invoke_allow();
    // The conversation goes on, and so does the work, each asking for itself.
    let asked = RefCell::new(Vec::new());
    until("both", || {
        asked.borrow_mut().extend(provider.asked.try_iter());
        asked.borrow().len() == 2
    })
    .await;
    let of_the_work = |asked: &&(String, TcpStream)| asked.0.contains("Projeto__read_file");
    assert!(asked.borrow().iter().find(of_the_work).is_some_and(|(asked, _)| asked.contains("arrume o rodapé")));
    assert_eq!(work().state, WorkState::Goes);

    // Closed in the middle of it, what it had changed is there when Navi opens again, and can be undone.
    let mut sockets = asked.take();
    let at = sockets.iter().position(|(asked, _)| asked.contains("Projeto__read_file")).expect("the work");
    app.settings.borrow_mut().trust = navi_core::tools::Trust::Full;
    uses(&mut sockets[at].1, "Projeto__write_file", "{\"path\":\"rodape.txt\",\"text\":\"x\"}");
    let _answering = provider.next_alive().await;
    app.stop_all();
    assert!(!app.is_at_work() && window.get_works().row_count() == 1);
    assert!(shop.join("rodape.txt").exists());
    app.pick_up_works();
    until("the work that was cut", || window.get_works().iter().any(|work| work.state == WorkState::Done)).await;
    window.invoke_open_work(0);
    assert!(last(&app).question.contains("loja que parou no meio"), "{}", last(&app).question);
    assert_eq!(changes().files.row_data(0).expect("a file").path, "rodape.txt");
    window.invoke_put_back(0, changes().part, -1);
    assert!(!shop.join("rodape.txt").exists());

    // What was kept of it lives as long as the conversation.
    let kept = app.folder.join("trabalhos");
    let count = || std::fs::read_dir(&kept).map_or(0, Iterator::count);
    window.invoke_new_conversation();
    app.stop_all();
    assert!(count() > 0);
    window.invoke_clear_history();
    until("nothing is left", || count() == 0).await;
}

/// The one that answers is over its limit, and another of the person's is there.
async fn goes_on_with_another(app: Rc<App>, provider: FakeProvider, other: FakeProvider) {
    let window = &app.window;
    let over = |socket: &mut TcpStream| {
        let why = "{\"error\": \"PerDay FreeTier\"}";
        let head = format!("HTTP/1.1 429 X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", why.len());
        socket.write_all(format!("{head}{why}").as_bytes()).expect("an error");
    };
    assert!(app.team(&app.talk()).is_none(), "nobody is in it until the person says");
    app.settings.borrow_mut().team.insert("openai".into());
    app.settings_changed();
    let team = app.team(&app.talk()).expect("a team");
    let ids: Vec<&str> = team.members.iter().map(|member| member.id.as_str()).collect();
    assert_eq!(ids, ["openai", "ollama"], "the other, and the one that answers");

    window.invoke_ask("oi, o que o GPT acha?".into());
    let (asked, mut socket) = provider.next();
    assert!(asked.contains("Equipe__ask_teammate") && asked.contains("Equipe__discuss"), "{asked}");
    over(&mut socket);
    until("the limit", || window.get_phase() == Phase::Failed).await;
    assert_eq!((last(&app).remedy, window.get_other().as_str()), (Remedy::Other, "GPT"), "the person decides");
    window.invoke_go_on_with_other();
    assert_eq!(app.answering(), "openai");
    let (asked, socket) = other.next_alive().await;
    assert!(asked.contains("oi"), "{asked}");
    drop(socket);
    until("the failure", || window.get_phase() == Phase::Failed).await;

    // Told once that it may, it does not ask.
    window.invoke_use_member("ollama".into());
    window.invoke_set_relay(true);
    window.invoke_new_conversation();
    window.invoke_ask("e agora?".into());
    let (_, mut socket) = provider.next_alive().await;
    over(&mut socket);
    let (asked, socket) = other.next_alive().await;
    assert!(asked.contains("e agora?") && !asked.contains("\"oi\""), "{asked}");
    assert!(window.get_notice().contains("GPT"), "{}", window.get_notice());
    drop(socket);
    window.invoke_stop();

    // One that was over is left aside, until it answers again.
    let who = || app.other(app.answering()).map(|other| other.id);
    window.invoke_use_member("openai".into());
    app.settings.borrow_mut().relay = false;
    assert!(!app.is_over(&app.talk(), app.answering()));
    window.invoke_use_member("ollama".into());
    assert_eq!(who(), None, "it said so a moment ago");
    keeps::lock(&app.minds.usage).add("openai", [1, 1]);
    assert_eq!(who().as_deref(), Some("openai"));

    // In a project, the one over is the one that was working, and the button goes on with another.
    let shop = tempfile::tempdir().expect("a folder");
    window.invoke_use_member("ollama".into());
    app.minds.over.borrow_mut().clear();
    app.settings.borrow_mut().code.maker = "ollama".into();
    app.settings.borrow_mut().code.reviewer = "nobody".into();
    app.settings.borrow_mut().code.plan_first = false;
    app.add_project(shop.path());
    window.invoke_ask("arrume".into());
    let (_, mut socket) = provider.next_alive().await;
    over(&mut socket);
    until("the limit", || window.get_phase() == Phase::Failed).await;
    assert_eq!((last(&app).remedy, window.get_other().as_str()), (Remedy::Other, "GPT"));
    window.invoke_go_on_with_other();
    let (asked, _socket) = other.next_alive().await;
    assert!(asked.contains("arrume") && asked.contains("Projeto__write_file"), "{asked}");
    assert!(window.get_notice().contains("GPT"), "{}", window.get_notice());
    window.invoke_stop();
    window.invoke_leave_project();

    // By a plan, the key is left alone.
    app.answers_by("claude-code");
    assert!(app.target().plan.is_some() && app.target().key.is_none());
    let card = window.get_minds().plans.row_data(0).expect("a card");
    assert_eq!((card.name.as_str(), card.how.as_str(), card.answers), ("Claude", "seu plano", true));
}
