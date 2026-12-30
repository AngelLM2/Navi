//! Navi running: what each thing the person does leads to. All of it lives in the window's thread; only
//! the talk with the provider is elsewhere, and it comes back through a channel.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use navi_core::chat::{ChatError, Ending, Target};
use navi_core::conversation::Conversation;
use navi_core::provider::Provider;
use navi_core::secrets;
use navi_core::settings::Settings;
use navi_core::theme::Rice;
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{ComponentHandle, Global, LogicalSize, Model, ModelRc, SharedString, Timer, VecModel};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::hotkey::Hotkey;
use crate::ui::{AppWindow, BlockView, Exchange, Phase, Remedy, SettingsView, Theme, TrayIcon};
use crate::{desktop, view};

const WIDTH: f32 = 680.0;
const TALLEST: f32 = 640.0;
/// Between the window and the edges of the screen.
const GAP: f32 = 12.0;

type Failure = Box<dyn std::error::Error>;

enum News {
    Piece(String),
    End(Result<Ending, ChatError>),
}

struct App {
    window: AppWindow,
    runtime: Runtime,
    settings: RefCell<Settings>,
    /// Where the settings are saved; nothing when the file has an error (it is not written over).
    path: Option<PathBuf>,
    save_later: Timer,
    /// The key of the provider in use.
    key: RefCell<Option<String>>,
    hotkey: RefCell<Hotkey>,
    conversation: RefCell<Conversation>,
    exchanges: Rc<VecModel<Exchange>>,
    /// The answer being written, in the last exchange.
    answer: RefCell<Rc<VecModel<BlockView>>>,
    running: RefCell<Option<AbortHandle>>,
    /// Which question is the current one: news of another arrive late and are dropped.
    asked: Cell<u64>,
    models: RefCell<Vec<String>>,
    models_note: RefCell<String>,
    models_asked: Cell<u64>,
    problem: RefCell<String>,
}

/// Opens Navi and stays until the person leaves it.
pub fn run() -> Result<(), Failure> {
    let path = std::env::var_os("NAVI_SETTINGS").map(PathBuf::from).or_else(Settings::default_path);
    let Some(_only) = the_only_one(path.as_ref())? else {
        return Ok(());
    };

    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(out_of_the_taskbar)
        .select()?;
    view::use_code_font();

    let (settings, path, notice) = match path.as_deref().map(Settings::load) {
        Some(Ok(settings)) => (settings, path, String::new()),
        Some(Err(error)) => (Settings::default(), None, format!("Usando os ajustes de fábrica: {error}")),
        None => (Settings::default(), None, "Não achei onde guardar os ajustes.".to_owned()),
    };

    let (called, mut calls) = mpsc::unbounded_channel();
    let hotkey = Hotkey::new(move || {
        // It fails only when Navi is closing.
        let _ = called.send(());
    });
    let app = App::new(settings, path, hotkey, Runtime::new()?)?;
    app.window.set_notice(notice.into());
    let keys = app.settings.borrow().hotkey.clone();
    if let Err(problem) = app.hotkey.borrow_mut().take(&keys) {
        app.window.set_notice(problem.into());
    }

    let tray = TrayIcon::new()?;
    tray.on_open(app.then(App::show));
    tray.on_new_conversation(app.then(|app| {
        app.new_conversation();
        app.show();
    }));
    tray.on_quit(app.then(App::quit));
    tray.show()?;

    let toggle = app.then(App::toggle);
    slint::spawn_local(async move {
        while calls.recv().await.is_some() {
            toggle();
        }
    })?;

    app.show();
    slint::run_event_loop_until_quit()?;
    Ok(())
}

/// A second Navi would fight for the same hotkey: it leaves at once. The lock goes away with the process.
fn the_only_one(settings: Option<&PathBuf>) -> Result<Option<File>, Failure> {
    let folder = settings.and_then(|path| path.parent()).map_or_else(std::env::temp_dir, PathBuf::from);
    std::fs::create_dir_all(&folder)?;
    let lock = File::create(folder.join("navi.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

fn out_of_the_taskbar(attributes: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    #[cfg(windows)]
    let attributes = winit::platform::windows::WindowAttributesExtWindows::with_skip_taskbar(attributes, true);
    attributes
}

impl App {
    fn new(settings: Settings, path: Option<PathBuf>, hotkey: Hotkey, runtime: Runtime) -> Result<Rc<Self>, Failure> {
        let app = Rc::new(Self {
            window: AppWindow::new()?,
            runtime,
            settings: RefCell::new(settings),
            path,
            save_later: Timer::default(),
            key: RefCell::default(),
            hotkey: RefCell::new(hotkey),
            conversation: RefCell::default(),
            exchanges: Rc::default(),
            answer: RefCell::default(),
            running: RefCell::default(),
            asked: Cell::default(),
            models: RefCell::default(),
            models_note: RefCell::default(),
            models_asked: Cell::default(),
            problem: RefCell::default(),
        });
        let window = &app.window;
        window.set_exchanges(ModelRc::from(app.exchanges.clone()));
        window.set_providers(view::providers());
        window.set_rices(view::rices());
        window.set_look(view::look(Rice::find(&app.settings.borrow().rice)));
        Theme::get(window).set_motion(desktop::motion());

        window.on_ask(app.with(|app, question: SharedString| app.ask(&question)));
        window.on_stop(app.then(App::stop));
        window.on_retry(app.then(App::retry));
        window.on_new_conversation(app.then(App::new_conversation));
        window.on_hide_window(app.then(App::hide));
        window.on_drag_window(app.then(|app| {
            app.window.window().with_winit_window(|window| window.drag_window());
        }));
        window.on_fit(app.with(|app, height| app.window.window().set_size(LogicalSize::new(WIDTH, height))));
        window.on_copy(app.with(|app, text: SharedString| app.copy(&text)));
        window.on_open_link(app.with(|_, link: SharedString| open_link(&link)));
        window.on_settings_opened(app.then(App::load_models));
        window.on_pick_provider(app.with(|app, index: i32| app.pick_provider(index)));
        window.on_save_key(app.with(|app, key: SharedString| app.save_key(&key)));
        window.on_pick_model(app.with(|app, model: SharedString| {
            app.settings.borrow_mut().set_model(&model);
            app.settings_changed();
        }));
        window.on_pick_rice(app.with(|app, rice: SharedString| {
            app.settings.borrow_mut().rice = rice.into();
            app.settings_changed();
            app.wear();
        }));
        window.on_save_hotkey(app.with(|app, keys: SharedString| app.save_hotkey(&keys)));
        window.on_quit(app.then(App::quit));

        app.load_key();
        app.show_settings();
        Ok(app)
    }

    /// A callback that does `what`, as long as Navi is open.
    fn then(self: &Rc<Self>, what: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let app = Rc::downgrade(self);
        move || {
            if let Some(app) = app.upgrade() {
                what(&app);
            }
        }
    }

    fn with<T>(self: &Rc<Self>, what: impl Fn(&Rc<Self>, T) + 'static) -> impl Fn(T) + 'static {
        let app = Rc::downgrade(self);
        move |value| {
            if let Some(app) = app.upgrade() {
                what(&app, value);
            }
        }
    }

    // ---- the window ----

    fn show(self: &Rc<Self>) {
        if self.window.show().is_err() {
            return;
        }
        let app = self.clone();
        // The system's window comes a moment after it is asked for.
        let settled = slint::spawn_local(async move {
            if let Ok(window) = app.window.window().winit_window().await {
                app.settle(&window);
                window.focus_window();
                app.window.invoke_focus_question();
            }
        });
        debug_assert!(settled.is_ok(), "there is an event loop");
    }

    /// At the top of the screen the person is on, in its scale.
    fn settle(&self, window: &winit::window::Window) {
        desktop::dress(window, self.window.get_look().line);
        if let Some(place) = desktop::place(window) {
            let room = (place.height as f32 / place.scale - 2.0 * GAP).min(TALLEST);
            self.window.set_room(room);
            let left = place.center - (WIDTH * place.scale / 2.0) as i32;
            let top = place.top + (GAP * place.scale) as i32;
            window.set_outer_position(winit::dpi::PhysicalPosition::new(left, top));
        }
        self.window.window().set_size(LogicalSize::new(WIDTH, self.window.get_wanted_height()));
    }

    fn hide(self: &Rc<Self>) {
        // It stays if it cannot hide.
        let _ = self.window.hide();
    }

    /// The hotkey: calls it, brings it forward, or sends it away.
    fn toggle(self: &Rc<Self>) {
        let window = self.window.window();
        let in_front = window.is_visible() && window.with_winit_window(|window| window.has_focus()).unwrap_or(false);
        if in_front {
            self.hide();
        } else {
            self.show();
        }
    }

    fn quit(self: &Rc<Self>) {
        if self.save_later.running() {
            self.save_now();
        }
        // It fails only when the loop is over already.
        let _ = slint::quit_event_loop();
    }

    fn wear(&self) {
        let look = view::look(Rice::find(&self.settings.borrow().rice));
        self.window.window().with_winit_window(|window| desktop::dress(window, look.line));
        self.window.set_look(look);
    }

    fn copy(&self, text: &str) {
        if let Err(error) = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
            self.window.set_notice(format!("Não consegui copiar: {error}").into());
        }
    }

    // ---- the conversation ----

    fn ask(self: &Rc<Self>, question: &str) {
        if question.trim().is_empty() || self.running.borrow().is_some() {
            return;
        }
        self.window.set_question(SharedString::new());
        self.conversation.borrow_mut().ask(question);
        let answer = Rc::new(VecModel::default());
        self.exchanges.push(Exchange {
            question: question.trim().into(),
            blocks: ModelRc::from(answer.clone()),
            waiting: true,
            ..Exchange::default()
        });
        self.answer.replace(answer);
        self.window.set_phase(Phase::Waiting);
        self.window.invoke_follow();

        let id = self.asked.get() + 1;
        self.asked.set(id);
        let target = self.target();
        let history = self.conversation.borrow().history();
        let (sender, mut news) = mpsc::unbounded_channel();
        let task = self.runtime.spawn(async move {
            let pieces = sender.clone();
            // Nobody listens any more only when Navi is closing.
            let ending = target.ask(&history, |piece| drop(pieces.send(News::Piece(piece)))).await;
            drop(sender.send(News::End(ending)));
        });
        self.running.replace(Some(task.abort_handle()));

        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            while let Some(first) = news.recv().await {
                let Some(app) = app.upgrade().filter(|app| app.asked.get() == id) else { return };
                // All that has come by now, drawn once.
                let mut next = Some(first);
                let mut grew = false;
                while let Some(item) = next {
                    match item {
                        News::Piece(piece) => {
                            app.conversation.borrow_mut().answer(&piece);
                            grew = true;
                        }
                        News::End(ending) => {
                            app.show_answer();
                            app.end(ending);
                            return;
                        }
                    }
                    next = news.try_recv().ok();
                }
                if grew {
                    app.show_answer();
                }
            }
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    fn show_answer(&self) {
        let conversation = self.conversation.borrow();
        let Some(turn) = conversation.turns().last().filter(|turn| !turn.text.trim().is_empty()) else { return };
        view::show_answer(&turn.text, &self.answer.borrow());
        if self.window.get_phase() == Phase::Waiting {
            self.window.set_phase(Phase::Writing);
            self.change_last(|exchange| exchange.waiting = false);
        }
    }

    fn end(&self, ending: Result<Ending, ChatError>) {
        self.running.take();
        let nothing = self.answer.borrow().row_count() == 0;
        let (problem, remedy, note) = match ending {
            Ok(Ending::Whole) if nothing => ("Veio uma resposta vazia.".to_owned(), Remedy::Retry, ""),
            Ok(ending) => (String::new(), Remedy::None, view::note(ending)),
            Err(error) => (error.to_string(), view::remedy(&error), ""),
        };
        self.window.set_phase(if problem.is_empty() { Phase::Done } else { Phase::Failed });
        self.change_last(|exchange| {
            exchange.waiting = false;
            exchange.problem = problem.into();
            exchange.remedy = remedy;
            exchange.note = note.into();
        });
    }

    fn change_last(&self, change: impl FnOnce(&mut Exchange)) {
        if let Some(row) = self.exchanges.row_count().checked_sub(1)
            && let Some(mut exchange) = self.exchanges.row_data(row)
        {
            change(&mut exchange);
            self.exchanges.set_row_data(row, exchange);
        }
    }

    /// Whatever still comes of the current question is dropped.
    fn abandon(&self) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.running.take().inspect(AbortHandle::abort).is_some()
    }

    fn stop(self: &Rc<Self>) {
        if self.abandon() {
            self.window.set_phase(Phase::Rest);
            self.change_last(|exchange| {
                exchange.waiting = false;
                exchange.note = "Parei aqui.".into();
            });
        }
    }

    fn retry(self: &Rc<Self>) {
        if self.running.borrow().is_some() {
            return;
        }
        let question = self.conversation.borrow_mut().take_last_question();
        if let Some(question) = question {
            self.exchanges.remove(self.exchanges.row_count() - 1);
            self.ask(&question);
        }
    }

    fn new_conversation(self: &Rc<Self>) {
        self.abandon();
        self.conversation.borrow_mut().clear();
        self.exchanges.clear();
        self.window.set_phase(Phase::Rest);
    }

    // ---- the settings ----

    fn target(&self) -> Target {
        let settings = self.settings.borrow();
        Target {
            provider: settings.provider,
            model: settings.model().to_owned(),
            key: self.key.borrow().clone(),
            endpoint: settings.endpoint().map(str::to_owned),
        }
    }

    fn load_key(&self) {
        let provider = self.settings.borrow().provider;
        self.problem.borrow_mut().clear();
        self.key.replace(if provider.needs_key() {
            secrets::key_of(provider).unwrap_or_else(|error| {
                self.problem.replace(format!("Não consegui ler a chave: {error}"));
                None
            })
        } else {
            None
        });
    }

    fn save_key(self: &Rc<Self>, key: &str) {
        let provider = self.settings.borrow().provider;
        let saved = secrets::save_key(provider, key);
        self.load_key();
        if let Err(error) = saved {
            self.problem.replace(format!("Não consegui guardar a chave: {error}"));
        }
        self.load_models();
    }

    fn pick_provider(self: &Rc<Self>, index: i32) {
        let Some(provider) = usize::try_from(index).ok().and_then(|index| Provider::ALL.get(index)) else { return };
        self.settings.borrow_mut().provider = *provider;
        self.load_key();
        self.settings_changed();
        self.load_models();
    }

    fn save_hotkey(self: &Rc<Self>, keys: &str) {
        let taken = self.hotkey.borrow_mut().take(keys);
        match taken {
            Ok(()) => {
                self.settings.borrow_mut().hotkey = keys.trim().to_owned();
                self.problem.borrow_mut().clear();
                self.window.set_notice(SharedString::new());
                self.settings_changed();
            }
            Err(problem) => {
                self.problem.replace(problem);
                self.show_settings();
            }
        }
    }

    /// Asks the provider which models there are, for the settings.
    fn load_models(self: &Rc<Self>) {
        let id = self.models_asked.get() + 1;
        self.models_asked.set(id);
        self.models.borrow_mut().clear();
        let target = self.target();
        if target.provider.needs_key() && target.key.is_none() && target.endpoint.is_none() {
            self.models_note.replace(String::new());
            self.show_settings();
            return;
        }
        self.models_note.replace("Buscando os modelos…".to_owned());
        self.show_settings();
        let (sender, answer) = tokio::sync::oneshot::channel();
        self.runtime.spawn(async move { drop(sender.send(target.models().await)) });
        let app = Rc::downgrade(self);
        let listening = slint::spawn_local(async move {
            let Ok(answer) = answer.await else { return };
            let Some(app) = app.upgrade().filter(|app| app.models_asked.get() == id) else { return };
            match answer {
                Ok(models) => {
                    app.models_note.replace(if models.is_empty() { "Nenhum modelo instalado." } else { "" }.to_owned());
                    app.models.replace(models);
                }
                Err(error) => {
                    app.models_note.replace(error.to_string());
                }
            }
            app.show_settings();
        });
        debug_assert!(listening.is_ok(), "there is an event loop");
    }

    fn settings_changed(self: &Rc<Self>) {
        self.show_settings();
        // Once, after the last of a burst of changes (a model's name being typed).
        self.save_later.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(500),
            self.then(|app| app.save_now()),
        );
    }

    fn save_now(&self) {
        self.save_later.stop();
        if let Some(path) = &self.path
            && let Err(error) = self.settings.borrow().save(path)
        {
            self.window.set_notice(error.to_string().into());
        }
    }

    fn show_settings(&self) {
        let settings = self.settings.borrow();
        let provider = settings.provider;
        let model = settings.model();
        let mut models = self.models.borrow().clone();
        // The list always has the model in use, even when the provider does not name it.
        let index = models.iter().position(|name| name == model).unwrap_or_else(|| {
            if !models.is_empty() {
                models.insert(0, if model.is_empty() { "Escolha um modelo".to_owned() } else { model.to_owned() });
            }
            0
        });
        let has_key = self.key.borrow().is_some();
        self.window.set_ready(!model.is_empty() && (has_key || !provider.needs_key() || settings.endpoint().is_some()));
        self.window.set_settings(SettingsView {
            provider: Provider::ALL.iter().position(|p| *p == provider).unwrap_or(0) as i32,
            needs_key: provider.needs_key(),
            has_key,
            key_place: format!("Cole a chave de API de {}", provider.name()).into(),
            model: model.into(),
            model_index: index as i32,
            models: ModelRc::new(VecModel::from_iter(models.into_iter().map(SharedString::from))),
            models_note: self.models_note.borrow().as_str().into(),
            rice: settings.rice.as_str().into(),
            hotkey: settings.hotkey.as_str().into(),
            problem: self.problem.borrow().as_str().into(),
        });
    }
}

/// Only pages: an answer may bring a link to a file or to a program's own address.
fn open_link(link: &str) {
    let is_page = ["https://", "http://"].iter().any(|start| link.to_ascii_lowercase().starts_with(start));
    if is_page {
        // Without a browser there is nothing to open it with.
        let _ = open::that_detached(link);
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc as threads;
    use std::time::Instant;

    use super::*;

    /// A provider on this computer. The test hands it each piece of an answer, when it wants.
    struct FakeProvider {
        address: String,
        asked: threads::Receiver<(String, TcpStream)>,
    }

    impl FakeProvider {
        fn new() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
            let address = format!("http://{}/", listener.local_addr().expect("its address"));
            let (sender, asked) = threads::channel();
            std::thread::spawn(move || {
                for socket in listener.incoming().map_while(Result::ok) {
                    let mut reader = BufReader::new(socket);
                    let mut length = 0;
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                        line.clear();
                    }
                    let mut body = vec![0; length];
                    if reader.read_exact(&mut body).is_err()
                        || sender.send((String::from_utf8_lossy(&body).into_owned(), reader.into_inner())).is_err()
                    {
                        return;
                    }
                }
            });
            Self { address, asked }
        }

        fn next(&self) -> (String, TcpStream) {
            self.asked.recv_timeout(Duration::from_secs(5)).expect("it was asked")
        }
    }

    fn begin(socket: &mut TcpStream) {
        socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\nconnection: close\r\n\r\n")
            .expect("the beginning");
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
        app.exchanges.row_data(app.exchanges.row_count() - 1).expect("an exchange")
    }

    #[test]
    fn a_conversation_from_the_window_to_the_provider_and_back() {
        i_slint_backend_testing::init_integration_test_with_system_time();
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings.toml");
        let provider = FakeProvider::new();
        let mut settings = Settings { provider: Provider::Ollama, ..Settings::default() };
        settings.set_model("m");
        settings.endpoints.insert(Provider::Ollama, provider.address.clone());
        let app = App::new(settings, Some(path.clone()), Hotkey::new(|| {}), Runtime::new().expect("a runtime"))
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
            assert_eq!(app.exchanges.row_count(), 1, "one question at a time");
            let (asked, mut socket) = provider.next();
            assert!(asked.contains("oi") && !asked.contains("outra"), "{asked}");
            begin(&mut socket);
            piece(&mut socket, "Olá, ", false);
            until("the first piece", || window.get_phase() == Phase::Writing).await;
            assert!(!last(&app).waiting);
            piece(&mut socket, "tudo?", false);
            piece(&mut socket, "", true);
            until("the end", || window.get_phase() == Phase::Done).await;
            assert_eq!(app.conversation.borrow().turns()[1].text, "Olá, tudo?");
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
            assert_eq!(app.conversation.borrow().turns()[3].text, "Era uma vez", "the late piece was dropped");
            assert_eq!(last(&app).remedy, Remedy::Retry);
            assert_ne!(last(&app).problem, "");
            window.invoke_retry();
            assert_eq!(app.exchanges.row_count(), 3, "in the place of the one that failed");
            let (_, mut socket) = provider.next();
            begin(&mut socket);
            piece(&mut socket, "Agora sim", true);
            until("the second try", || window.get_phase() == Phase::Done).await;
            assert_eq!(last(&app).problem, "");

            // Another conversation, while an answer is on its way.
            window.invoke_ask("some".into());
            let (_, _socket) = provider.next();
            window.invoke_new_conversation();
            assert_eq!(app.exchanges.row_count(), 0);
            assert_eq!(window.get_phase(), Phase::Rest);
            assert!(app.running.borrow().is_none());

            // What is picked is saved.
            window.invoke_pick_rice("sakura-dawn".into());
            window.invoke_pick_model("outro".into());
            assert!(!window.get_look().dark);
            until("the settings", || path.exists()).await;
            let saved = Settings::load(&path).expect("saved");
            assert_eq!((saved.rice.as_str(), saved.model()), ("sakura-dawn", "outro"));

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
        let first = the_only_one(Some(&settings)).expect("a lock");
        assert!(first.is_some());
        assert!(the_only_one(Some(&settings)).expect("a lock").is_none());
        drop(first);
        assert!(the_only_one(Some(&settings)).expect("a lock").is_some());
    }
}
