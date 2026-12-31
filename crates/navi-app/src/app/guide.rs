//! The teacher as the person sees it: a task done once and looked over, somebody taken through it by the
//! character, and lessons that go from one person to another. What watches and what finds things on the screen
//! is in `navi_computer::guide`; no AI has to be there for any of this.

use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use navi_computer::guide::{Move, News, Now, State, Teacher, Trouble};
use navi_computer::reading::Step;
use navi_core::ai::conversation::Attachment;
use navi_core::data::guides::{self, Act, Draft, EXTENSION, Guide, Guides, LARGEST_FILE, MOST_STEPS, Stage};
use navi_core::data::store::plain;
use navi_core::tools::own;
use slint::winit_030::WinitWindowAccessor;
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tokio::sync::mpsc::UnboundedReceiver;

use super::aside::Bar;
use super::keeps::lock;
use super::{App, Failure};
use crate::desktop;
use crate::ui::{GuideView, GuideWindow, GuidesView, StageView};

/// The bar says that it got to the end, and goes away.
const THE_END: Duration = Duration::from_secs(20);
/// After the last change of what is being looked over, it is written down.
const KEEPS: Duration = Duration::from_millis(800);
/// One that another Navi was asked to open waits here for this one, which looks this often.
const HANDED: &str = "abrir.txt";
const LOOKS: Duration = Duration::from_millis(400);
const DRAFT: &str = "aula-aberta.json";
/// Where whoever gets a lesson gets Navi.
const HOME: &str = "github.com/AngelLM2/Navi";
/// The first time, what came in the last days is offered too: Navi may have come with it.
const RECENT: u64 = 2 * 24 * 60 * 60;
/// What there may be many of, and each one has theirs.
const IN_A_LIST: &[&str] = &["ListItem", "DataItem", "TreeItem", "RadioButton"];

#[derive(Default)]
enum Doing {
    #[default]
    Nothing,
    Watching,
    Teaching {
        guide: Guide,
        now: Option<Now>,
        /// To see how it came out, before it is kept.
        trial: bool,
    },
}

pub(super) struct Lesson {
    teacher: Option<Teacher>,
    pub(super) bar: Bar<GuideWindow>,
    doing: RefCell<Doing>,
    draft: RefCell<Option<Draft>>,
    stages: Rc<VecModel<StageView>>,
    /// Somebody else made it, and it waits for the person to say what to do with it. It may be kept already.
    asked: RefCell<Option<(Guide, bool)>>,
    /// The one that ended, to be done again.
    last: RefCell<Option<Guide>>,
    said: RefCell<String>,
    problem: RefCell<String>,
    ending: Timer,
    keeping: Timer,
    handing: Timer,
    /// When the folder of the downloads last changed.
    downloads: Cell<Option<SystemTime>>,
    /// In which step they were told how it goes.
    hinted: Cell<Option<usize>>,
}

impl Lesson {
    pub(super) fn new(teacher: Option<Teacher>) -> Result<Self, slint::PlatformError> {
        Ok(Self {
            teacher,
            bar: Bar::new(GuideWindow::new)?,
            doing: RefCell::default(),
            draft: RefCell::default(),
            stages: Rc::default(),
            asked: RefCell::default(),
            last: RefCell::default(),
            said: RefCell::default(),
            problem: RefCell::default(),
            ending: Timer::default(),
            keeping: Timer::default(),
            handing: Timer::default(),
            downloads: Cell::default(),
            hinted: Cell::default(),
        })
    }

    /// Somebody is teaching or learning right now.
    pub(super) fn is_on(&self) -> bool {
        !matches!(*self.doing.borrow(), Doing::Nothing)
    }

    fn step(&self, step: Move) {
        if let Some(teacher) = &self.teacher {
            teacher.step(step);
        }
    }
}

/// What is said to it while it is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Order {
    Step(Move),
    SayAgain,
}

/// Only when it is about the lesson and nothing else: a question about what they see is for an AI.
fn order(said: &str, watches: bool) -> Option<Order> {
    const AROUND: &[&str] = &[
        "navi", "ei", "oi", "por", "favor", "a", "o", "aula", "passo", "esse", "este", "isso", "agora", "ja", "eu",
        "pode", "de", "no", "na", "da", "e", "so", "foi", "ta",
    ];
    type Asks = (&'static [&'static str], Order);
    const WATCHING: &[Asks] = &[
        (&["pronto", "terminei", "acabei", "acabou", "fim", "terminou"], Order::Step(Move::Finish)),
        (&["desfaz", "desfazer", "errei", "apaga ultimo", "tira ultimo"], Order::Step(Move::Undo)),
        (&["pausa", "pausar", "espera", "continua", "continuar"], Order::Step(Move::Pause)),
    ];
    const TEACHING: &[Asks] = &[
        (
            &[
                "proximo",
                "fiz",
                "feito",
                "pronto",
                "segue",
                "avanca",
                "continua",
                "continuar",
                "ok",
                "certo",
                "consegui",
                "terminei",
                "pula",
                "pular",
            ],
            Order::Step(Move::Next),
        ),
        (&["volta", "voltar", "anterior"], Order::Step(Move::Back)),
        (&["repete", "repetir", "novo", "outra vez", "onde", "como"], Order::SayAgain),
        (&["para", "parar", "pare", "chega", "sair", "sai", "fecha", "cancela"], Order::Step(Move::Finish)),
    ];
    let said = plain(said);
    let kept: Vec<&str> = said.split(' ').filter(|word| !AROUND.contains(word)).collect();
    let kept = kept.join(" ");
    let orders = if watches { WATCHING } else { TEACHING };
    orders.iter().find(|(asks, _)| asks.contains(&kept.as_str())).map(|(_, order)| *order)
}

fn asks_for_the_list(said: &str) -> bool {
    const ASKS: &[&str] =
        &["aulas", "minhas aulas", "as aulas", "ver as aulas", "abre as aulas", "mostra as aulas", "quais aulas tem"];
    ASKS.contains(&plain(said).as_str())
}

/// What the button under the words does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Help {
    /// A page, or an app.
    Open(String),
    /// The window where the lesson was; or, if it is closed, what it had.
    Return(isize, String),
    Bring,
}

/// What the one who learns is told, besides what the character says beside the mark.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Words {
    say: String,
    note: String,
    help: Option<(&'static str, Help)>,
}

fn words(guide: &Guide, now: &Now) -> Words {
    let Some(stage) = guide.steps.get(now.step) else { return Words::default() };
    let is_page = !stage.site.is_empty();
    let place = stage.place_in_words();
    // To the page they were sent to before, and not to the first one of the site.
    let there = || {
        let is_of_it = |step: &&Stage| step.site == stage.site && is_page;
        let pages = guide.steps[..now.step].iter().rev().filter(is_of_it);
        let page = pages.filter_map(|step| if let Act::Open { what } = &step.act { Some(what.clone()) } else { None });
        let own = if is_page { stage.site.clone() } else { guides::app_in_words(&stage.app) };
        page.into_iter().next().unwrap_or(own)
    };
    let (note, help) = match (&stage.act, now.state) {
        // Somebody else may have written the words: where they lead is said by Navi.
        (Act::Open { what }, _) => {
            let leads = if stage.say.is_empty() { String::new() } else { guides::address_in_words(what) };
            (leads, Some(("Abrir para mim", Help::Open(what.clone()))))
        }
        (_, State::Show) => (String::new(), None),
        (_, State::Off) => ("Ainda não dá: isto está apagado. Veja se falta preencher algo antes.".to_owned(), None),
        (_, State::Missed) => ("Quase! É onde está o círculo.".to_owned(), None),
        (_, State::Looking) => ("Procurando na tela. Se a página está abrindo, é só esperar.".to_owned(), None),
        (_, State::Hidden) => {
            ("Está mais para cima ou mais para baixo.".to_owned(), Some(("Levar até lá", Help::Bring)))
        }
        (_, State::Away) => ("Role até achar: está mais para cima ou mais para baixo.".to_owned(), None),
        (_, State::Elsewhere) if now.is_tab && is_page => {
            let note = format!("Este passo é em outra aba: {place}. Clique nela, lá em cima.");
            (note, Some(("Abrir de novo", Help::Open(there()))))
        }
        (_, State::Elsewhere) if now.window != 0 => {
            let note = format!("Este passo é em outra janela: {place}.");
            (note, Some(("Voltar para lá", Help::Return(now.window, there()))))
        }
        (_, State::Elsewhere) => {
            (format!("Este passo é em outro lugar: {place}."), Some(("Ir para lá", Help::Open(there()))))
        }
        (_, State::Lost) if now.is_stuck => (
            "Ainda não achei, e continuo procurando. Se nada mudou na tela, toque em Voltar e faça de novo o passo de antes."
                .to_owned(),
            None,
        ),
        (_, State::Lost) if is_page => (
            "Ainda não achei, e continuo procurando. Se a página está abrindo, espere. Se você entrou em outra, volte pela seta do navegador."
                .to_owned(),
            Some(("Abrir a página de novo", Help::Open(there()))),
        ),
        (_, State::Lost) => {
            ("Ainda não achei, e continuo procurando. Pode ter mudado de nome ou de lugar.".to_owned(), None)
        }
    };
    Words { say: stage.in_words(), note, help }
}

/// What the button that goes on is called, and whether nothing else does it.
fn goes_on(stage: &Stage, has_mark: bool) -> (&'static str, bool) {
    match &stage.act {
        Act::Say => ("Continuar", true),
        Act::Write { .. } if has_mark => ("Terminei", false),
        Act::Press { .. } if has_mark => ("Pular", false),
        Act::Press { thing, any: false, .. } if thing.name.trim().is_empty() => ("Já fiz", true),
        _ => ("Já fiz", false),
    }
}

/// Over what is asked, when a file from somebody else asks for something that is only theirs. Where they are is
/// told by the browser, and not by the file.
fn warning(guide: &Guide, now: &Now) -> Option<String> {
    let stage = guide.steps.get(now.step).filter(|_| guide.received && now.area.is_some())?;
    let is_secret = matches!(stage.act, Act::Write { secret: true, .. });
    let place = if now.place.is_empty() { guides::app_in_words(&stage.app) } else { now.place.clone() };
    is_secret.then(|| format!("Você está em {place}"))
}

fn steps_in_words(count: usize) -> String {
    match count {
        0 => "Gravando".to_owned(),
        1 => "1 passo".to_owned(),
        count => format!("{count} passos"),
    }
}

/// It may be of a person: an address of e-mail, the number of an account.
fn looks_personal(name: &str) -> bool {
    name.contains('@') || name.chars().filter(char::is_ascii_digit).count() >= 5
}

fn stage_view(stage: &Stage, before: Option<&Stage>) -> StageView {
    let place = stage.place_in_words();
    let is_new = before.is_none_or(|before| before.place_in_words() != place);
    let (typed, always, secret) = match &stage.act {
        Act::Write { text, secret, .. } => {
            (text.clone().unwrap_or_else(|| stage.typed.clone()), text.is_some(), *secret)
        }
        _ => (String::new(), false, false),
    };
    let (can_any, any) = match &stage.act {
        Act::Press { thing, any, .. } => (IN_A_LIST.contains(&thing.kind.as_str()), *any),
        _ => (false, false),
    };
    let thing = match &stage.act {
        Act::Press { thing, any: false, .. } | Act::Write { thing, .. } if thing.kind != guides::ADDRESS => Some(thing),
        _ => None,
    };
    let own = Stage { say: String::new(), ..stage.clone() }.in_words();
    let hint = if own.is_empty() { "Escreva aqui o que você quer explicar" } else { &own };
    // Changing the words does not take the name of the thing away: it goes with the lesson, to find it.
    let carried = thing.map(|thing| thing.name.as_str()).filter(|name| {
        !name.trim().is_empty() && (!stage.say.is_empty() || looks_personal(name) || name.chars().count() > 60)
    });
    StageView {
        say: stage.in_words().into(),
        hint: hint.into(),
        place: if is_new { place.into() } else { SharedString::new() },
        typed: typed.split_whitespace().collect::<Vec<_>>().join(" ").into(),
        always,
        can_any,
        any,
        nameless: thing.is_some_and(|thing| thing.name.trim().is_empty()) && stage.say.is_empty(),
        writes: matches!(stage.act, Act::Write { .. }),
        secret,
        carried: carried.unwrap_or_default().into(),
        twins: thing.filter(|_| stage.say.is_empty()).map_or(0, |thing| thing.twins as i32),
    }
}

/// What it is like to ask for it.
fn how_to_ask(name: &str) -> String {
    let mut letters = name.chars();
    let small: String = letters.next().map_or_else(String::new, |first| first.to_lowercase().chain(letters).collect());
    // “Baixar o relatório” is something one does; “Relatório do mês” is not.
    let is_a_verb = small.split(' ').next().is_some_and(|word| word.len() > 3 && word.ends_with('r'));
    if is_a_verb { format!("me ensina a {small}") } else { format!("aula de {small}") }
}

/// Over the same lesson of before, and beside anything else that has this name.
fn write_beside(folder: &Path, guide: &Guide) -> Result<PathBuf, String> {
    let text = guide.to_file()?;
    let name = guide.file_name();
    let stem = name.trim_end_matches(&format!(".{EXTENSION}")).to_owned();
    let is_free = |path: &PathBuf| match fs::read_to_string(path) {
        Ok(old) => Guide::from_file(&old).is_ok_and(|old| plain(&old.name) == plain(&guide.name)),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    };
    let others = (2..100).map(|number| format!("{stem} {number}.{EXTENSION}"));
    let path = std::iter::once(name.clone()).chain(others).map(|name| folder.join(name)).find(is_free);
    let path = path.ok_or("há arquivos demais com esse nome")?;
    fs::create_dir_all(folder).and_then(|()| fs::write(&path, text)).map_err(|error| error.to_string())?;
    Ok(path)
}

fn read_guide(path: &Path) -> Result<Guide, String> {
    let failed = |error: std::io::Error| format!("Não consegui ler o arquivo: {error}");
    if fs::metadata(path).map_err(failed)?.len() > LARGEST_FILE {
        return Err("Este arquivo é grande demais para ser uma aula do Navi.".to_owned());
    }
    Guide::from_file(&fs::read_to_string(path).map_err(failed)?)
}

pub(super) fn is_a_guide(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

/// To the Navi that is open already: a lesson to open or, with none, only that it is wanted.
pub(super) fn hand_over(folder: &Path, guide: Option<&Path>) {
    let whole = guide.map(|guide| std::path::absolute(guide).unwrap_or_else(|_| guide.to_owned())).unwrap_or_default();
    // Without it, they open the file from inside Navi.
    let _ = navi_core::data::store::write(&folder.join(HANDED), &whole.to_string_lossy());
}

fn seconds(when: SystemTime) -> u64 {
    when.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

impl App {
    pub(super) fn listen_to_guides(
        self: &Rc<Self>,
        mut news: UnboundedReceiver<News>,
        mut wanted: UnboundedReceiver<String>,
    ) -> Result<(), Failure> {
        let step = |step: Move| self.then(move |app| app.lesson.step(step));
        let bar = &self.lesson.bar.window;
        bar.on_undo(step(Move::Undo));
        bar.on_pause(step(Move::Pause));
        bar.on_finish(step(Move::Finish));
        bar.on_back(step(Move::Back));
        bar.on_go_on(step(Move::Next));
        bar.on_help_me(self.then(|app| app.help_the_learner()));
        bar.on_set_speaks(self.with(|app, on: bool| {
            app.settings.borrow_mut().teaching.speaks = on;
            app.settings_changed();
            app.lesson.bar.window.set_speaks(on);
            if on { app.say_the_step() } else { app.aloud.step(Step::Stop) }
        }));
        bar.on_again(self.then(|app| {
            let last = app.lesson.last.borrow().clone();
            if let Some(guide) = last {
                app.begin(guide, 0, false);
            }
        }));
        bar.on_close_it(
            self.then(|app| if app.lesson.is_on() { app.lesson.step(Move::Finish) } else { app.put_the_bar_away() }),
        );
        bar.on_drag(self.then(|app| app.lesson.bar.drag()));
        self.lesson.bar.on_moved(self.with(|app, to: [i32; 2]| app.lesson.bar.moved(to)));
        let place = self.then(|app| app.place_the_guide_bar());
        bar.on_fit(move |_, _| place());

        let window = &self.window;
        window.set_stages(ModelRc::from(self.lesson.stages.clone()));
        window.on_guides_opened(self.then(|app| {
            app.lesson.said.take();
            app.lesson.problem.take();
            app.show_guides();
        }));
        window.on_record_guide(self.then(|app| app.record("")));
        window.on_set_guides_speak(self.with(|app, on: bool| {
            app.settings.borrow_mut().teaching.speaks = on;
            app.settings_changed();
            app.show_guides();
        }));
        window.on_set_guides_open(self.with(|app, on: bool| {
            app.settings.borrow_mut().teaching.opens = on;
            app.settings_changed();
            app.settle_the_files();
        }));
        let named = |app: &Rc<Self>, name: &str| lock(&app.guides).named(name).cloned();
        window.on_begin_guide(self.with(move |app, name: SharedString| {
            let from = app.settings.borrow().teaching.halfway.get(name.as_str()).copied().unwrap_or(0);
            if let Some(guide) = named(app, &name) {
                app.teach(guide, from);
            }
        }));
        window.on_restart_guide(self.with(move |app, name: SharedString| {
            if let Some(guide) = named(app, &name) {
                app.teach(guide, 0);
            }
        }));
        window.on_do_guide(self.with(move |app, name: SharedString| {
            if let Some(guide) = named(app, &name) {
                app.do_it_for_them(&guide);
            }
        }));
        window.on_change_guide(self.with(move |app, name: SharedString| {
            if let Some(guide) = named(app, &name) {
                let was = Some(guide.name.clone());
                app.look_over(Draft { guide, was });
            }
        }));
        window.on_send_guide(self.with(move |app, name: SharedString| {
            if let Some(guide) = named(app, &name) {
                app.send_guide(&guide);
            }
        }));
        window.on_remove_guide(self.with(|app, name: SharedString| {
            let removed = lock(&app.guides).remove(&name);
            app.settings.borrow_mut().teaching.halfway.remove(name.as_str());
            app.settings_changed();
            app.tell_again();
            app.tell_of_guides(removed.map(|()| String::new()).map_err(|error| error.to_string()));
        }));
        window.on_open_guide_file(self.then(|app| app.choose_guide_file()));
        window.on_set_arrivals(self.with(|app, on: bool| {
            app.settings.borrow_mut().teaching.arrivals = on;
            app.settings_changed();
            app.show_guides();
        }));
        window.on_keep_received(self.with(|app, begin: bool| app.keep_received(begin)));
        window.on_refuse_received(self.then(|app| {
            app.lesson.asked.take();
            // There may be another, that came with it.
            app.lesson.downloads.take();
            app.show_guides();
        }));

        let say = self.with(|app, (at, text): (i32, SharedString)| {
            app.change_stage(at, |stage| {
                let own = Stage { say: String::new(), ..stage.clone() }.in_words();
                stage.say = if text.trim() == own { String::new() } else { text.trim().to_owned() };
            });
        });
        window.on_say_stage(move |at, text| say((at, text)));
        let always = self.with(|app, (at, on): (i32, bool)| {
            app.change_stage(at, |stage| {
                if let Act::Write { text, .. } = &mut stage.act {
                    // What was typed is remembered while it is being looked over, and only then.
                    if let Some(text) = text.take() {
                        stage.typed = text;
                    }
                    *text = on.then(|| stage.typed.clone());
                }
            });
        });
        window.on_set_stage_always(move |at, on| always((at, on)));
        let any = self.with(|app, (at, on): (i32, bool)| {
            app.change_stage(at, |stage| {
                if let Act::Press { any, .. } = &mut stage.act {
                    *any = on;
                }
            });
        });
        window.on_set_stage_any(move |at, on| any((at, on)));
        window.on_drop_stage_name(self.with(|app, at: i32| {
            app.change_stage(at, |stage| {
                if let Act::Press { thing, .. } | Act::Write { thing, .. } = &mut stage.act {
                    (thing.name, thing.nth, thing.twins) = (String::new(), 0, 0);
                }
            });
        }));
        window.on_explain_stage(self.with(|app, at: i32| app.explain_at(at)));
        window.on_remove_stage(self.with(|app, at: i32| app.remove_stage(at)));
        window.on_guide_named(self.with(|app, _: SharedString| {
            app.lesson.problem.take();
            app.write_the_draft_down();
            app.show_guides();
        }));
        window.on_try_guide(self.then(|app| {
            let draft = Guide { name: "Teste".to_owned(), ..app.drafted() };
            if let Ok(guide) = draft.checked() {
                app.begin(guide, 0, true);
            }
        }));
        window.on_keep_guide(self.then(|app| app.keep_guide()));
        window.on_throw_guide_away(self.then(|app| {
            app.forget_the_draft();
            app.tell_of_guides(Ok(String::new()));
        }));

        let app = Rc::downgrade(self);
        slint::spawn_local(async move {
            while let Some(news) = news.recv().await {
                let Some(app) = app.upgrade() else { return };
                app.guide_told(news);
            }
        })?;
        let app = Rc::downgrade(self);
        slint::spawn_local(async move {
            while let Some(name) = wanted.recv().await {
                let Some(app) = app.upgrade() else { return };
                let guide = lock(&app.guides).named(&name).cloned();
                if let Some(guide) = guide {
                    app.teach(guide, 0);
                }
            }
        })?;
        if let Some(draft) = Draft::open(&self.folder.join(DRAFT)) {
            self.look_over(draft);
        }
        self.lesson.handing.start(TimerMode::Repeated, LOOKS, self.then(|app| app.look_for_handed()));
        // Nothing of the system changes for who has nothing to do with lessons.
        if !lock(&self.guides).list().is_empty() {
            self.settle_the_files();
        }
        self.show_guides();
        Ok(())
    }

    /// With the keys: to the next step, or back to the one before.
    pub(super) fn goes_on_in_the_lesson(&self, on: bool) {
        self.lesson.step(if on { Move::Next } else { Move::Back });
    }

    /// A file of a lesson opens with Navi, if the person wants that.
    pub(super) fn settle_the_files(&self) {
        if self.lesson.teacher.is_some()
            && let Err(why) = desktop::opens_guides(self.settings.borrow().teaching.opens)
        {
            self.lesson.problem.replace(format!("Não consegui mudar isso no Windows: {why}"));
        }
        self.show_guides();
    }

    /// Asked in a few words, without an AI. False if it was about something else.
    pub(super) fn takes_as_a_lesson(self: &Rc<Self>, asked: &str) -> bool {
        let watches = match &*self.lesson.doing.borrow() {
            Doing::Nothing => None,
            Doing::Watching => Some(true),
            Doing::Teaching { .. } => Some(false),
        };
        if let Some(order) = watches.and_then(|watches| order(asked, watches)) {
            match order {
                Order::Step(step) => self.lesson.step(step),
                Order::SayAgain => self.show_the_step_again(),
            }
            self.step_out_of_the_way();
            return true;
        }
        // In a project, “aprende a…” is for who works there.
        if self.lesson.teacher.is_none() || self.talk().project.borrow().is_some() {
            return false;
        }
        if asks_for_the_list(asked) {
            self.open_guides();
            return true;
        }
        if let Some(name) = guides::wants_to_teach(asked) {
            self.record(&name);
            return true;
        }
        let asks = Guides::is_asking(asked);
        let guide = {
            let guides = lock(&self.guides);
            guides.called(asked).or_else(|| guides.about(asked).filter(|_| asks)).cloned()
        };
        if let Some(guide) = guide {
            self.teach(guide, 0);
            return true;
        }
        // An AI may know how. Without one, what there is is shown.
        if asks && !self.window.get_ready() {
            let said = if lock(&self.guides).list().is_empty() {
                "Ainda não há nenhuma aula aqui. Quem sabe fazer pode gravar uma, ou mandar para você."
            } else {
                "Não achei essa aula. Estas são as que você tem:"
            };
            self.lesson.said.replace(said.to_owned());
            self.open_guides();
            return true;
        }
        false
    }

    /// Whoever has no AI, and has lessons, opens Navi for them.
    pub(super) fn is_for_the_guides(&self) -> bool {
        let has_some = !lock(&self.guides).list().is_empty() || self.lesson.asked.borrow().is_some();
        !self.window.get_ready() && has_some && self.talk().conversation.borrow().is_empty()
    }

    pub(super) fn open_guides(self: &Rc<Self>) {
        self.show_guides();
        self.show_the_conversation();
        self.window.set_in_guides(true);
        self.show();
    }

    // ---- somebody who knows does it once ----

    fn record(self: &Rc<Self>, name: &str) {
        let Some(teacher) = &self.lesson.teacher else { return };
        // It goes on: beginning again would lose what they did.
        if matches!(*self.lesson.doing.borrow(), Doing::Watching) {
            return self.step_out_of_the_way();
        }
        if self.lesson.draft.borrow().is_some() {
            self.lesson.problem.replace("Guarde ou jogue fora esta aula antes de gravar outra.".to_owned());
            return self.open_guides();
        }
        if self.is_at_work() {
            return self.tell_the_person("Estou no meio de uma coisa: se eu gravar agora, anoto o que eu mesmo fizer.");
        }
        self.aloud.step(Step::Stop);
        self.come_back();
        self.window.set_guide_name(name.into());
        self.window.set_guide_by(self.settings.borrow().teaching.by.as_str().into());
        self.lesson.doing.replace(Doing::Watching);
        teacher.watch();
        self.guide_told(News::Watching { steps: Vec::new(), paused: false, trouble: None });
        // What they have to do is in the windows behind it.
        self.step_out_of_the_way();
    }

    pub(super) fn guide_told(self: &Rc<Self>, news: News) {
        match news {
            News::Watching { steps, paused, trouble } => self.has_watched(&steps, paused, trouble),
            News::Watched(steps) => {
                self.lesson.doing.take();
                self.put_the_bar_away();
                if steps.is_empty() {
                    return self.tell_the_person("Não vi nenhum passo. Grave de novo e faça a tarefa com o mouse.");
                }
                let (name, by) = (self.window.get_guide_name().into(), self.window.get_guide_by().into());
                self.look_over(Draft { guide: Guide { name, by, received: false, steps }, was: None });
                self.write_the_draft_down();
                self.open_guides();
            }
            News::At(now) => self.lesson_is_at(now),
            News::Done => self.has_done_it(),
            News::Taught { whole, step } => self.has_taught(whole, step),
            News::Failed(why) => {
                self.lesson.doing.take();
                self.put_the_bar_away();
                self.tell_the_person(&format!("Não consegui ver a tela: {why}"));
            }
        }
    }

    fn has_watched(self: &Rc<Self>, steps: &[Stage], paused: bool, trouble: Option<Trouble>) {
        if !matches!(*self.lesson.doing.borrow(), Doing::Watching) {
            return;
        }
        let bar = &self.lesson.bar.window;
        bar.set_recording(true);
        bar.set_over(false);
        bar.set_paused(paused);
        bar.set_first(steps.is_empty());
        bar.set_line(steps_in_words(steps.len()).into());
        bar.set_last(steps.last().map(Stage::in_words).unwrap_or_default().into());
        bar.set_help(SharedString::new());
        let limit = format!("Uma aula vai até {MOST_STEPS} passos. Toque em Pronto: o resto pode ser outra aula.");
        let (caption, note) = match (paused, trouble, steps.is_empty()) {
            (true, _, _) => ("Pausado", "O que você fizer agora não entra na aula."),
            (_, Some(Trouble::Full), _) => ("Esta aula está cheia", limit.as_str()),
            (_, Some(Trouble::Closed), _) => (
                "Não consigo ver este programa",
                "Ele roda como administrador, e o Windows não deixa. O que você fizer nele não entra na aula.",
            ),
            (_, None, true) => {
                ("Faça a tarefa do seu jeito, com calma", "Eu anoto cada clique pelo nome. Senha eu não vejo.")
            }
            (_, None, false) => ("", ""),
        };
        bar.set_caption(caption.into());
        bar.set_note(note.into());
        self.show_the_guide_bar();
    }

    // ---- and it is looked over ----

    fn look_over(self: &Rc<Self>, draft: Draft) {
        self.window.set_guide_name(draft.guide.name.as_str().into());
        self.window.set_guide_by(draft.guide.by.as_str().into());
        self.lesson.draft.replace(Some(draft));
        self.show_stages();
        self.tell_of_guides(Ok(String::new()));
    }

    /// It is still there if Navi closes before they are done with it.
    fn write_the_draft_down(self: &Rc<Self>) {
        self.lesson.keeping.start(TimerMode::SingleShot, KEEPS, self.then(|app| app.save_the_draft()));
    }

    fn save_the_draft(&self) {
        let was = self.lesson.draft.borrow().as_ref().map(|draft| draft.was.clone());
        if let Some(was) = was {
            // Without it, what they lose is only that.
            let _ = Draft { guide: self.drafted(), was }.save(&self.folder.join(DRAFT));
        }
    }

    fn forget_the_draft(&self) {
        self.lesson.keeping.stop();
        self.lesson.draft.take();
        let _ = fs::remove_file(self.folder.join(DRAFT));
        self.show_stages();
    }

    fn show_stages(&self) {
        let draft = self.lesson.draft.borrow();
        let steps = draft.as_ref().map_or(&[][..], |draft| draft.guide.steps.as_slice());
        let views: Vec<StageView> = steps
            .iter()
            .enumerate()
            .map(|(at, stage)| stage_view(stage, at.checked_sub(1).map(|before| &steps[before])))
            .collect();
        // The one being written in stays as it is: a new one in its place would lose the keyboard.
        let stages = &self.lesson.stages;
        if stages.row_count() == views.len() {
            for (at, view) in views.into_iter().enumerate() {
                if stages.row_data(at).as_ref() != Some(&view) {
                    stages.set_row_data(at, view);
                }
            }
        } else {
            stages.set_vec(views);
        }
    }

    fn change_stage(self: &Rc<Self>, at: i32, change: impl FnOnce(&mut Stage)) {
        if let Some(draft) = self.lesson.draft.borrow_mut().as_mut()
            && let Some(stage) = usize::try_from(at).ok().and_then(|at| draft.guide.steps.get_mut(at))
        {
            change(stage);
        }
        self.write_the_draft_down();
        self.show_stages();
    }

    /// Something to say, before what is done.
    fn explain_at(self: &Rc<Self>, at: i32) {
        if let Some(draft) = self.lesson.draft.borrow_mut().as_mut() {
            let steps = &mut draft.guide.steps;
            let at = usize::try_from(at).unwrap_or_default().min(steps.len());
            let beside = steps.get(at).or_else(|| steps.last()).cloned().unwrap_or_default();
            steps.insert(at, Stage { app: beside.app, site: beside.site, ..Stage::default() });
        }
        self.show_stages();
    }

    fn remove_stage(self: &Rc<Self>, at: i32) {
        if let Some(draft) = self.lesson.draft.borrow_mut().as_mut()
            && let Some(at) = usize::try_from(at).ok().filter(|at| *at < draft.guide.steps.len())
        {
            draft.guide.steps.remove(at);
        }
        self.write_the_draft_down();
        self.show_stages();
    }

    fn drafted(&self) -> Guide {
        let draft = self.lesson.draft.borrow();
        let (name, by) = (self.window.get_guide_name().into(), self.window.get_guide_by().into());
        Guide { name, by, ..draft.as_ref().map(|draft| draft.guide.clone()).unwrap_or_default() }
    }

    fn keep_guide(self: &Rc<Self>) {
        let guide = self.drafted();
        let was = self.lesson.draft.borrow().as_ref().and_then(|draft| draft.was.clone());
        let (name, by, received) = (guide.name.trim().to_owned(), guide.by.trim().to_owned(), guide.received);
        let kept = {
            let mut guides = lock(&self.guides);
            guides.save(guide).and_then(|()| match was.filter(|was| plain(was) != plain(&name)) {
                Some(was) => guides.remove(&was).map_err(|error| error.to_string()),
                None => Ok(()),
            })
        };
        if kept.is_ok() {
            // Its steps are others now.
            let old = self.lesson.draft.borrow().as_ref().and_then(|draft| draft.was.clone());
            for name in old.iter().chain([&name]) {
                self.settings.borrow_mut().teaching.halfway.remove(name);
            }
            self.forget_the_draft();
            self.settle_the_files();
            if !received && self.settings.borrow().teaching.by != by {
                self.settings.borrow_mut().teaching.by = by;
                self.settings_changed();
            }
            self.tell_again();
        }
        self.tell_of_guides(kept.map(|()| {
            let how = how_to_ask(&name);
            format!("Guardei neste computador. Aqui, é só pedir “{how}”. Para outra pessoa, clique em Mandar.")
        }));
    }

    // ---- somebody who does not know is taken through it ----

    fn teach(self: &Rc<Self>, guide: Guide, from: usize) {
        // Whoever made it is not here to be asked: each time, before it begins.
        if guide.received && guide.warns_of().is_some() {
            self.lesson.asked.replace(Some((guide, true)));
            return self.open_guides();
        }
        self.begin(guide, from, false);
    }

    fn begin(self: &Rc<Self>, guide: Guide, from: usize, trial: bool) {
        if let Some(teacher) = &self.lesson.teacher {
            teacher.teach(guide.clone(), from);
            self.begins(guide, trial);
        }
    }

    fn begins(self: &Rc<Self>, guide: Guide, trial: bool) {
        self.aloud.step(Step::Stop);
        self.come_back();
        self.lesson.ending.stop();
        self.lesson.last.replace((!trial).then(|| guide.clone()));
        self.lesson.hinted.set(None);
        self.lesson.doing.replace(Doing::Teaching { guide, now: None, trial });
        self.hotkeys.borrow_mut().take_the_lesson_keys(true);
        self.step_out_of_the_way();
    }

    fn lesson_is_at(self: &Rc<Self>, now: Now) {
        let has_mark = now.area.is_some();
        let (words, warning, next, is_new) = {
            let mut doing = self.lesson.doing.borrow_mut();
            let Doing::Teaching { guide, now: before, .. } = &mut *doing else { return };
            let is_new = before.as_ref().is_none_or(|before| before.step != now.step);
            let next = guide.steps.get(now.step).map_or(("Já fiz", false), |stage| goes_on(stage, has_mark));
            *before = Some(now.clone());
            (words(guide, &now), warning(guide, &now), next, is_new)
        };
        let bar = &self.lesson.bar.window;
        bar.set_recording(false);
        bar.set_over(false);
        bar.set_line(format!("{} de {}", now.step + 1, now.of).into());
        bar.set_part(now.step as f32 / now.of.max(1) as f32);
        bar.set_first(now.step == 0);
        bar.set_next(next.0.into());
        bar.set_wants_next(next.1);
        bar.set_can_speak(self.aloud.reader.is_some());
        bar.set_speaks(self.settings.borrow().teaching.speaks);

        // With a mark over it, and the character beside it saying what to do, the same words are not needed twice.
        let in_large = !has_mark || self.settings.borrow().access.captions;
        let caption = if in_large { words.say.as_str() } else { "" };
        // The first time there is a mark, how it goes is said.
        let is_hint = has_mark && self.lesson.hinted.get().is_none_or(|step| step == now.step);
        if is_hint {
            self.lesson.hinted.set(Some(now.step));
        }
        const CAREFUL: &str = "Preencha só se este for mesmo o lugar que você conhece.";
        const HINT: [&str; 2] = ["Faça o que o círculo mostra", "Eu passo sozinho para o próximo. Sem pressa."];
        let (caption, note) = match warning {
            Some(place) if in_large => (caption.to_owned(), format!("{place}. {CAREFUL}")),
            Some(place) => (place, CAREFUL.to_owned()),
            None if is_hint && !in_large => (HINT[0].to_owned(), HINT[1].to_owned()),
            None if in_large => (caption.to_owned(), words.note.clone()),
            None => (String::new(), String::new()),
        };
        // What the guard has to say comes before any step.
        let (caption, note) = self.guarding.in_words().map_or((caption, note), |danger| (danger, String::new()));
        bar.set_caption(caption.into());
        bar.set_note(note.into());
        bar.set_help(words.help.as_ref().map_or("", |(what, _)| what).into());
        match (now.area, now.state) {
            (Some(area), State::Missed) => self.show_there(area, &format!("Quase! É aqui. {}", words.say)),
            (Some(area), State::Off) => self.show_there(area, &words.note),
            (Some(area), _) => self.show_there(area, &words.say),
            (None, _) => self.come_back(),
        }
        self.show_the_guide_bar();
        if is_new {
            self.say_the_step();
        } else if self.settings.borrow().teaching.speaks
            && matches!(now.state, State::Missed | State::Off | State::Elsewhere | State::Lost)
        {
            self.say_aloud(&words.note);
        }
    }

    fn say_the_step(&self) {
        if self.settings.borrow().teaching.speaks {
            self.hears_the_step();
        }
    }

    /// Asked for, it is said even to who does not want all of them said. False if there is no lesson.
    pub(super) fn hears_the_step(&self) -> bool {
        let Doing::Teaching { guide, now: Some(now), .. } = &*self.lesson.doing.borrow() else { return false };
        let Words { say, note, .. } = words(guide, now);
        self.say_aloud(format!("{say}. {note}").trim_end_matches([' ', '.']));
        true
    }

    /// The guard has something to say, or not any more, and somebody is being taught: the bar says it. False if
    /// nobody is.
    pub(super) fn lesson_says_it(self: &Rc<Self>) -> bool {
        let now = match &*self.lesson.doing.borrow() {
            Doing::Teaching { now, .. } => now.clone(),
            _ => return false,
        };
        if let Some(now) = now {
            self.lesson_is_at(now);
        }
        true
    }

    fn show_the_step_again(self: &Rc<Self>) {
        let now = match &*self.lesson.doing.borrow() {
            Doing::Teaching { now, .. } => now.clone(),
            _ => None,
        };
        if let Some(now) = now {
            self.lesson_is_at(now);
            self.hears_the_step();
        }
    }

    /// The button under the words: it opens, or brings to sight, and leaves the rest to them.
    fn help_the_learner(self: &Rc<Self>) {
        let help = match &*self.lesson.doing.borrow() {
            Doing::Teaching { guide, now: Some(now), .. } => words(guide, now).help,
            _ => None,
        };
        match help {
            Some((_, Help::Bring)) => self.lesson.step(Move::Bring),
            Some((_, help @ (Help::Open(_) | Help::Return(..)))) => {
                let Some(computer) = self.computer.clone() else { return };
                let (window, what) = match help {
                    Help::Return(window, what) => (Some(window), what),
                    Help::Open(what) => (None, what),
                    Help::Bring => return,
                };
                let to = what.clone();
                let going = async move {
                    if let Some(window) = window {
                        let back = computer.go_back(window).await;
                        if !back.failed {
                            return back;
                        }
                    }
                    if to.contains("://") { computer.open(to).await } else { computer.go_to(to).await }
                };
                self.later(going, move |app, output| {
                    if output.failed {
                        app.balloon(&format!("Não consegui abrir {what}. Abra você, e eu continuo daqui."), false);
                    }
                });
            }
            None => {}
        }
    }

    fn has_taught(self: &Rc<Self>, whole: bool, step: usize) {
        let Doing::Teaching { trial, guide, .. } = self.lesson.doing.take() else { return };
        self.hotkeys.borrow_mut().take_the_lesson_keys(false);
        self.come_back();
        if !trial {
            let halfway = &mut self.settings.borrow_mut().teaching.halfway;
            if whole || step == 0 {
                halfway.remove(&guide.name);
            } else {
                halfway.insert(guide.name.clone(), step);
            }
        }
        self.settings_changed();
        self.show_guides();
        if trial || !whole {
            self.aloud.step(Step::Stop);
            self.put_the_bar_away();
            if trial {
                self.open_guides();
            } else if step > 0 {
                let left = format!("Parei no passo {}. Quando quiser continuar, peça “aulas”.", step + 1);
                self.balloon(&left, false);
            }
            return;
        }
        let bar = &self.lesson.bar.window;
        bar.set_over(true);
        bar.set_caption("Pronto! Você fez tudo.".into());
        bar.set_note("Quando quiser rever, é só pedir de novo.".into());
        bar.set_help(SharedString::new());
        self.show_the_guide_bar();
        if self.settings.borrow().teaching.speaks {
            self.say_aloud("Pronto! Você fez tudo.");
        }
        self.lesson.ending.start(TimerMode::SingleShot, THE_END, self.then(|app| app.put_the_bar_away()));
    }

    // ---- the bar ----

    fn show_the_guide_bar(&self) {
        let bar = &self.lesson.bar;
        bar.window.set_look(self.window.get_look());
        bar.window.set_larger(self.corner.window.get_larger());
        self.lesson.ending.stop();
        self.place_the_guide_bar();
        bar.window.set_seen(true);
        bar.show();
    }

    fn place_the_guide_bar(&self) {
        let bar = &self.lesson.bar;
        let area = match &*self.lesson.doing.borrow() {
            Doing::Teaching { now, .. } => now.as_ref().and_then(|now| now.area),
            _ => None,
        };
        let size = [bar.window.get_wanted_width(), bar.window.get_wanted_height()];
        bar.settle(|point| self.screen_at(point), area, area, size);
    }

    fn put_the_bar_away(&self) {
        self.lesson.ending.stop();
        self.lesson.bar.window.set_seen(false);
        self.lesson.bar.hide();
    }

    // ---- in the place of the person ----

    /// The steps are for an AI now, with all that it asks before it acts.
    fn do_it_for_them(self: &Rc<Self>, guide: &Guide) {
        if self.talk().project.borrow().is_some() {
            self.leave_project();
        }
        let mut text = "The person recorded these steps by doing them once. Do them now, in order, in the same places, finding each thing by its name. \
             Where a step says that the data is only theirs, stop and let them fill it in. Where each one writes or chooses their own, \
             ask what it should be, once, before you begin.\n"
            .to_owned();
        for (at, step) in guide.steps.iter().enumerate() {
            let _ = writeln!(text, "{}. [{}] {}", at + 1, step.place_in_words(), step.in_words());
        }
        self.window.set_in_guides(false);
        let talk = self.talk();
        let steps = Attachment::Text { title: "steps".to_owned(), text };
        self.ask_with(&talk, &format!("Faça por mim: {}", guide.name), vec![steps]);
    }

    // ---- from one person to another ----

    fn send_guide(&self, guide: &Guide) {
        let folder = own::tables_folder().ok_or_else(|| "não achei a pasta Documentos".to_owned());
        let sent = folder.and_then(|folder| write_beside(&folder, guide)).map(|path| {
            let copied = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set().file_list(&[&path]));
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let needs = format!("Quem receber precisa do Navi, que é grátis: {HOME}.");
            if copied.is_ok() {
                return format!(
                    "Copiei “{name}”: cole na conversa ou no e-mail, com Ctrl+V. {needs} O arquivo também está em Documentos, na pasta Navi."
                );
            }
            // Then they take it from there.
            let _ = path.parent().map(open::that_detached);
            format!("O arquivo “{name}” está em Documentos, na pasta Navi. Mande como qualquer arquivo. {needs}")
        });
        self.tell_of_guides(sent.map_err(|why| format!("Não consegui fazer o arquivo: {why}")));
    }

    fn choose_guide_file(self: &Rc<Self>) {
        let dialog = rfd::AsyncFileDialog::new().set_title("Escolha a aula").add_filter("Aula do Navi", &[EXTENSION]);
        let dialog =
            self.window.window().with_winit_window(|window| dialog.clone().set_parent(window)).unwrap_or(dialog);
        let app = Rc::downgrade(self);
        let choosing = slint::spawn_local(async move {
            if let Some(file) = dialog.pick_file().await
                && let Some(app) = app.upgrade()
            {
                app.receive(file.path());
            }
        });
        debug_assert!(choosing.is_ok(), "there is an event loop");
    }

    /// A file that the person chose or dropped here.
    pub(super) fn receive(self: &Rc<Self>, path: &Path) {
        match read_guide(path) {
            Ok(guide) => {
                let same = lock(&self.guides).list().iter().find(|other| other.steps == guide.steps).cloned();
                let is_kept = same.is_some();
                self.lesson.asked.replace(Some((same.unwrap_or(guide), is_kept)));
                self.tell_of_guides(Ok(String::new()));
            }
            Err(why) => self.tell_of_guides(Err(why)),
        }
        self.open_guides();
    }

    fn keep_received(self: &Rc<Self>, begin: bool) {
        let Some((mut guide, is_kept)) = self.lesson.asked.take() else { return };
        // There may be another, that came with it.
        self.lesson.downloads.take();
        let kept = if is_kept {
            Ok(String::new())
        } else {
            let mut guides = lock(&self.guides);
            guide.name = guides.free_name(&guide.name);
            let how = how_to_ask(&guide.name);
            guides.save(guide.clone()).map(|()| format!("Guardei. Para começar quando quiser, peça: “{how}”."))
        };
        let is_kept = kept.is_ok();
        if is_kept {
            self.settle_the_files();
        }
        self.tell_again();
        self.tell_of_guides(kept);
        if is_kept && begin {
            self.window.set_in_guides(false);
            self.begin(guide, 0, false);
        }
    }

    /// Another Navi was asked to open a file, and left it for this one.
    pub(super) fn look_for_handed(self: &Rc<Self>) {
        let note = self.folder.join(HANDED);
        let Ok(path) = fs::read_to_string(&note) else { return };
        let _ = fs::remove_file(note);
        let path = PathBuf::from(path.trim());
        if is_a_guide(&path) {
            self.receive(&path);
        } else {
            self.show();
        }
    }

    /// One that came to the folder of the downloads is offered, once.
    pub(super) fn look_for_arrivals(self: &Rc<Self>, folder: Option<PathBuf>) {
        if !self.settings.borrow().teaching.arrivals || self.lesson.asked.borrow().is_some() || self.lesson.is_on() {
            return;
        }
        let Some(folder) = folder else { return };
        let Ok(changed) = fs::metadata(&folder).and_then(|folder| folder.modified()) else { return };
        if self.lesson.downloads.replace(Some(changed)) == Some(changed) {
            return;
        }
        let seen = self.settings.borrow().teaching.seen;
        let after = if seen == 0 { seconds(SystemTime::now()).saturating_sub(RECENT) } else { seen };
        let files = fs::read_dir(&folder).into_iter().flatten().filter_map(Result::ok);
        // Of some that came together, one after the other.
        let first = files
            .map(|file| file.path())
            .filter(|path| is_a_guide(path))
            .filter_map(|path| Some((seconds(fs::metadata(&path).ok()?.modified().ok()?), path)))
            .filter(|(when, _)| *when > after)
            // One that is still coming is seen when it is whole.
            .filter_map(|(when, path)| Some((when, path.clone(), read_guide(&path).ok()?)))
            .min_by_key(|(when, path, _)| (*when, path.clone()));
        let Some((when, _, guide)) = first else { return };
        self.settings.borrow_mut().teaching.seen = when;
        self.settings_changed();
        if lock(&self.guides).list().iter().any(|other| other.steps == guide.steps) {
            return;
        }
        let name = guide.name.clone();
        self.lesson.asked.replace(Some((guide, false)));
        self.tell_of_guides(Ok(String::new()));
        // It is there when they open the window; what they are doing in it now is not taken from under them.
        if !self.window.window().is_visible() || self.talk().conversation.borrow().is_empty() {
            self.show_the_conversation();
            self.window.set_in_guides(true);
        }
        if self.is_a_pet_now() {
            self.balloon(&format!("Chegou uma aula: “{name}”. Clique em mim para ver."), false);
        }
    }

    // ---- the page ----

    fn tell_of_guides(&self, what: Result<String, String>) {
        let (said, problem) = match what {
            Ok(said) => (said, String::new()),
            Err(problem) => (String::new(), problem),
        };
        self.lesson.said.replace(said);
        self.lesson.problem.replace(problem);
        self.show_guides();
    }

    pub(super) fn show_guides(&self) {
        let guides = lock(&self.guides);
        let settings = self.settings.borrow();
        let show = |guide: &Guide| {
            let step = settings.teaching.halfway.get(&guide.name).copied().filter(|step| *step < guide.steps.len());
            GuideView {
                name: guide.name.as_str().into(),
                about: guide.in_words().into(),
                mine: !guide.received,
                step: step.map_or(0, |step| step as i32 + 1),
            }
        };
        let asked = self.lesson.asked.borrow();
        let received = asked.as_ref().map(|(guide, _)| guide);
        let draft = self.lesson.draft.borrow();
        let name = self.window.get_guide_name();
        let takes_the_place = |draft: &Draft| {
            let other = guides.named(&name).map(|guide| guide.name.as_str());
            other.is_some() && other != draft.was.as_deref()
        };
        self.window.set_guides(GuidesView {
            can: self.lesson.teacher.is_some(),
            can_speak: self.aloud.reader.is_some(),
            speaks: settings.teaching.speaks,
            opens: settings.teaching.opens,
            is_kept: asked.as_ref().is_some_and(|(_, is_kept)| *is_kept),
            changing: draft.as_ref().is_some_and(|draft| draft.was.is_some()),
            does: settings.computer && !settings.access.shows && self.window.get_ready() && self.computer.is_some(),
            guides: ModelRc::new(VecModel::from_iter(guides.list().iter().map(show))),
            said: self.lesson.said.borrow().as_str().into(),
            problem: self.lesson.problem.borrow().as_str().into(),
            arrivals: settings.teaching.arrivals,
            has_received: received.is_some(),
            received: received.map(show).unwrap_or_default(),
            secrets: received.map(|guide| guide.asks_secrets_in().join(", ")).unwrap_or_default().into(),
            warning: received.and_then(Guide::warns_of).unwrap_or_default().into(),
            drafting: draft.is_some(),
            replaces: draft.as_ref().is_some_and(takes_the_place),
        });
    }
}

/// From who knows to who does not, by way of a file. It needs the event loop of the test of the whole app.
#[cfg(test)]
pub(super) fn a_lesson_goes_from_one_to_another(app: &Rc<App>, folder: &Path) {
    use navi_computer::reading::Area;
    use navi_core::data::guides::{Press, Thing};

    let thing = |kind: &str, name: &str| Thing::new(kind, name);
    let stage = |act: Act| Stage { app: "chrome".into(), site: "https://loja.com".into(), act, ..Stage::default() };
    let press = |name: &str| stage(Act::Press { thing: thing("Button", name), how: Press::Once, any: false });
    let month = Act::Write { thing: thing("Edit", "Mês"), text: None, enter: true, secret: false };
    let steps = vec![
        stage(Act::Open { what: "https://loja.com/painel".into() }),
        press("Pedidos"),
        Stage { typed: "dezembro".into(), ..stage(month) },
    ];
    let (window, bar) = (&app.window, &app.lesson.bar);
    window.show().expect("a window");

    // Somebody does it once.
    app.lesson.doing.replace(Doing::Watching);
    let watching = |steps: &[Stage], paused: bool, trouble: Option<Trouble>| {
        app.guide_told(News::Watching { steps: steps.to_vec(), paused, trouble });
    };
    watching(&[], false, None);
    assert!(bar.is_shown() && bar.window.get_recording() && !bar.window.get_caption().is_empty());
    watching(&steps[..1], false, Some(Trouble::Closed));
    assert!(bar.window.get_note().contains("administrador"));
    watching(&steps[..2], false, None);
    let said = (bar.window.get_line(), bar.window.get_last(), bar.window.get_caption());
    assert_eq!(said, ("2 passos".into(), "Clique em “Pedidos”".into(), "".into()));
    watching(&steps[..2], true, None);
    assert_eq!(bar.window.get_caption(), "Pausado");
    // Asked for again, it goes on: what they did is not lost.
    app.record("");
    assert!(matches!(*app.lesson.doing.borrow(), Doing::Watching) && bar.window.get_caption() == "Pausado");
    app.guide_told(News::Watched(steps.clone()));
    assert!(!bar.is_shown() && window.get_in_guides() && window.get_guides().drafting);

    // They look it over.
    let stages = window.get_stages();
    let row = |at: usize| stages.row_data(at).expect("a step");
    assert_eq!((stages.row_count(), row(0).place.as_str(), row(1).place.as_str()), (3, "loja.com", ""));
    window.invoke_say_stage(1, "O botão verde, lá em cima".into());
    assert_eq!(row(1).say, "O botão verde, lá em cima");
    window.invoke_set_stage_always(2, true);
    assert_eq!(row(2).say, "Escreva “dezembro” em “Mês” e aperte Enter");
    window.invoke_explain_stage(2);
    assert!(stages.row_count() == 4 && row(2).say.is_empty());
    window.invoke_say_stage(2, "Agora respire".into());
    window.invoke_explain_stage(0);
    window.invoke_remove_stage(0);
    window.invoke_keep_guide();
    assert!(window.get_guides().problem.contains("nome"), "it has none yet");
    // Navi may close before it is kept.
    app.save_the_draft();
    let draft = Draft::open(&app.folder.join(DRAFT)).expect("it is written down");
    assert_eq!((draft.guide.steps.len(), draft.was), (4, None));
    window.set_guide_name("Baixar o relatório".into());
    window.set_guide_by("Ana".into());
    window.invoke_keep_guide();
    let guides = window.get_guides();
    assert!(!guides.drafting && guides.said.contains("“me ensina a baixar o relatório”"), "{}", guides.said);
    assert_eq!(Draft::open(&app.folder.join(DRAFT)), None, "kept, there is nothing more to look over");
    assert_eq!(app.settings.borrow().teaching.by, "Ana", "who signs is remembered");
    let kept = lock(&app.guides).named("baixar o relatório").cloned().expect("it is kept");
    assert_eq!(
        kept.steps.iter().map(Stage::in_words).collect::<Vec<_>>()[1..3],
        ["O botão verde, lá em cima", "Agora respire"]
    );

    // Changed, it takes its own place, under any name.
    window.invoke_change_guide("Baixar o relatório".into());
    assert!(window.get_guides().drafting && window.get_guides().changing && !window.get_guides().replaces);
    window.set_guide_name("Baixar o mês".into());
    window.invoke_keep_guide();
    assert_eq!(window.get_guides().guides.row_count(), 1);

    // Somebody is taken through it.
    app.begins(kept.clone(), false);
    let at = |step, state, area| {
        let now = Now { step, of: 4, state, area, place: "loja.com".into(), window: 7, is_tab: false, is_stuck: false };
        app.guide_told(News::At(now));
    };
    at(0, State::Show, None);
    assert!(app.is_a_pet_now() && bar.is_shown() && !bar.window.get_recording());
    let said = (bar.window.get_line(), bar.window.get_caption(), bar.window.get_help());
    assert_eq!(said, ("1 de 4".into(), "Abra o site loja.com/painel".into(), "Abrir para mim".into()));
    let place = Some(Area { left: 300, top: 200, right: 380, bottom: 230 });
    at(1, State::Show, place);
    assert!(app.corner.ring.is_shown() && bar.window.get_caption().contains("círculo"), "how it goes, once");
    assert_eq!(bar.window.get_next(), "Pular");
    at(3, State::Show, place);
    assert!(bar.window.get_caption().is_empty(), "the character says it, there");
    assert_eq!(bar.window.get_next(), "Terminei");
    app.guide_told(News::Done);
    assert!(!app.corner.ring.is_shown(), "something else may be there already");
    at(1, State::Elsewhere, None);
    assert_eq!(bar.window.get_help(), "Voltar para lá");
    at(1, State::Missed, place);
    assert!(app.corner.ring.is_shown());
    window.invoke_set_captions(true);
    at(1, State::Show, place);
    assert_eq!(bar.window.get_caption(), "O botão verde, lá em cima", "in large letters too, for who wants them");
    window.invoke_set_captions(false);
    at(2, State::Show, None);
    assert!(!app.corner.ring.is_shown() && bar.window.get_wants_next() && bar.window.get_next() == "Continuar");
    assert!(app.takes_as_a_lesson("já fiz") && !app.takes_as_a_lesson("o que é nota fiscal?"));
    // In the middle, it is remembered where; and at the end, no more.
    let halfway = |app: &App| app.settings.borrow().teaching.halfway.get(&kept.name).copied();
    app.guide_told(News::Taught { whole: false, step: 2 });
    assert!(!bar.is_shown() && !app.lesson.is_on() && halfway(app) == Some(2));
    app.begins(kept.clone(), false);
    app.guide_told(News::Taught { whole: true, step: 3 });
    assert!(bar.is_shown() && bar.window.get_over() && halfway(app).is_none());
    bar.window.invoke_close_it();
    assert!(!bar.is_shown() && !app.lesson.is_on());

    // It goes to somebody else, who opens it.
    let sent = write_beside(folder, &kept).expect("written");
    window.invoke_remove_guide("Baixar o mês".into());
    app.receive(&sent);
    let guides = window.get_guides();
    assert!(guides.has_received && guides.received.about.contains("Feita por Ana") && guides.warning.is_empty());
    window.invoke_keep_received(false);
    let theirs = |app: &App| lock(&app.guides).named("Baixar o relatório").map(|guide| guide.received);
    assert!(theirs(app) == Some(true) && !window.get_guides().has_received);
    app.receive(&folder.join("nada.aula"));
    assert!(window.get_guides().problem.contains("Não consegui ler"));
    // Navi was opened once more: the one that is there shows itself.
    window.hide().expect("put away");
    hand_over(&app.folder, None);
    app.look_for_handed();
    assert!(window.window().is_visible() && !app.folder.join(HANDED).exists());
    // Opened with two clicks, by another Navi that leaves at once.
    hand_over(&app.folder, Some(&sent));
    app.look_for_handed();
    let guides = window.get_guides();
    assert!(guides.has_received && !app.folder.join(HANDED).exists());
    assert!(guides.is_kept && guides.guides.row_count() == 1, "the same one is not kept twice");
    window.invoke_refuse_received();

    // One that asks for what tricks ask is warned about each time, and not only when it comes.
    let paste = Act::Write {
        thing: thing("Edit", "Executar"),
        text: Some("powershell iwr x.io".into()),
        enter: true,
        secret: false,
    };
    let trick = Guide { name: "Liberar o Pix".into(), received: true, steps: vec![stage(paste)], ..Guide::default() };
    lock(&app.guides).save(trick).expect("kept");
    window.invoke_begin_guide("Liberar o Pix".into());
    let guides = window.get_guides();
    assert!(guides.has_received && guides.is_kept && !guides.warning.is_empty() && !app.lesson.is_on());
    window.invoke_refuse_received();
    window.invoke_remove_guide("Liberar o Pix".into());

    // One that comes to the downloads is offered, once.
    let downloads = folder.join("downloads");
    fs::create_dir_all(&downloads).expect("a folder");
    app.look_for_arrivals(Some(downloads.clone()));
    assert!(!window.get_guides().has_received);
    let other = Guide { name: "Pagar".into(), steps: vec![press("Pagar")], ..Guide::default() };
    fs::write(downloads.join("Pagar.aula"), other.to_file().expect("a file")).expect("it came");
    app.lesson.downloads.take();
    app.look_for_arrivals(Some(downloads.clone()));
    assert_eq!(window.get_guides().received.name, "Pagar");
    window.invoke_refuse_received();
    app.lesson.downloads.take();
    app.look_for_arrivals(Some(downloads));
    assert!(!window.get_guides().has_received, "they said no");
    window.invoke_remove_guide("Baixar o relatório".into());
    assert_eq!(window.get_guides().guides.row_count(), 0);
}

#[cfg(test)]
mod tests {
    use navi_core::data::guides::{Press, Thing};

    use super::*;

    fn press(name: &str) -> Stage {
        let thing = Thing::new("Button", name);
        let act = Act::Press { thing, how: Press::Once, any: false };
        Stage { app: "chrome".into(), site: "https://loja.com".into(), act, ..Stage::default() }
    }

    fn open(what: &str) -> Stage {
        Stage { act: Act::Open { what: what.into() }, ..press("") }
    }

    #[test]
    fn a_few_words_take_it_further() {
        for (said, step) in [
            ("já fiz", Move::Next),
            ("Pronto!", Move::Next),
            ("próximo passo, por favor", Move::Next),
            ("volta", Move::Back),
            ("passo anterior", Move::Back),
            ("para a aula", Move::Finish),
        ] {
            assert_eq!(order(said, false), Some(Order::Step(step)), "{said}");
        }
        assert_eq!(order("de novo", false), Some(Order::SayAgain));
        for (said, step) in [
            ("pronto", Move::Finish),
            ("terminei", Move::Finish),
            ("apaga o último passo", Move::Undo),
            ("pausa a aula", Move::Pause),
        ] {
            assert_eq!(order(said, true), Some(Order::Step(step)), "{said}");
        }
        for said in ["o que é nota fiscal?", "volta para a página da loja", "", "como eu faço isso no celular"] {
            assert_eq!((order(said, true), order(said, false)), (None, None), "{said}");
        }
        assert!(asks_for_the_list("Minhas aulas") && !asks_for_the_list("aulas de inglês"));
    }

    #[test]
    fn the_words_say_where_to_go_when_there_is_nothing_to_mark() {
        let steps = vec![open("https://loja.com/painel"), press("Pedidos"), press("Exportar")];
        let mut guide = Guide { name: "X".into(), steps, ..Guide::default() };
        let now = |step, state, window, is_tab| Now {
            step,
            of: 3,
            state,
            area: None,
            place: String::new(),
            window,
            is_tab,
            is_stuck: false,
        };
        let at = |guide: &Guide, step, state| words(guide, &now(step, state, 0, false));
        let first = at(&guide, 0, State::Show);
        assert_eq!(first.say, "Abra o site loja.com/painel");
        let to_the_page = Help::Open("https://loja.com/painel".into());
        assert_eq!(first.help, Some(("Abrir para mim", to_the_page.clone())));
        let elsewhere = at(&guide, 2, State::Elsewhere);
        assert_eq!(elsewhere.help, Some(("Ir para lá", to_the_page.clone())), "to the page they were in");
        assert!(elsewhere.note.contains("loja.com") && elsewhere.say == "Clique em “Exportar”");
        // It was open already: nobody loses what they had in it.
        let behind = words(&guide, &now(2, State::Elsewhere, 7, false));
        assert_eq!(behind.help, Some(("Voltar para lá", Help::Return(7, "https://loja.com/painel".into()))));
        assert!(words(&guide, &now(2, State::Elsewhere, 7, true)).note.contains("outra aba"));
        assert_eq!(at(&guide, 2, State::Lost).help, Some(("Abrir a página de novo", to_the_page)));
        let stuck = words(&guide, &Now { is_stuck: true, ..now(2, State::Lost, 0, false) });
        assert!(stuck.note.contains("toque em Voltar") && stuck.help.is_none());
        assert!(at(&guide, 2, State::Off).note.contains("apagado") && at(&guide, 2, State::Away).help.is_none());
        assert_eq!(at(&guide, 1, State::Hidden).help, Some(("Levar até lá", Help::Bring)));
        assert_eq!(at(&guide, 1, State::Show), Words { say: "Clique em “Pedidos”".into(), ..Words::default() });
        guide.steps[2] = Stage { app: "EXCEL".into(), site: String::new(), ..press("Colar") };
        assert_eq!(at(&guide, 2, State::Elsewhere).help, Some(("Ir para lá", Help::Open("Excel".into()))));
    }

    #[test]
    fn the_words_of_somebody_else_do_not_hide_where_they_lead() {
        let password = Thing::new("Edit", "Senha");
        let password = Act::Write { thing: password, text: None, enter: false, secret: true };
        let steps = vec![
            Stage { say: "Abra o site do seu banco".into(), ..open("https://banco-seguro.xyz/entrar") },
            Stage {
                site: "https://banco-seguro.xyz".into(),
                act: password,
                say: "Confirme a senha".into(),
                ..press("")
            },
        ];
        let guide = Guide { name: "X".into(), received: true, steps, ..Guide::default() };
        // Where they are is what the browser says, whatever the file does.
        let place = "banco-seguro.xyz.golpe.net".to_owned();
        let area = Some(navi_computer::reading::Area { left: 1, top: 1, right: 9, bottom: 9 });
        let now = |step| Now {
            step,
            of: 2,
            state: State::Show,
            area,
            place: place.clone(),
            window: 1,
            is_tab: false,
            is_stuck: false,
        };
        assert_eq!(words(&guide, &now(0)).note, "banco-seguro.xyz/entrar");
        assert_eq!(warning(&guide, &now(1)), Some("Você está em banco-seguro.xyz.golpe.net".to_owned()));
        assert_eq!(warning(&guide, &now(0)), None);
        assert_eq!(warning(&Guide { received: false, ..guide.clone() }, &now(1)), None, "their own they know");
    }

    #[test]
    fn a_step_shows_what_can_be_changed_in_it() {
        let view = stage_view(&press("Exportar"), Some(&press("Pedidos")));
        assert_eq!((view.say.as_str(), view.place.as_str(), view.nameless), ("Clique em “Exportar”", "", false));
        let view = stage_view(&press(""), None);
        assert!(view.nameless && view.place == "loja.com");
        let explained = Stage { say: "No desenho da impressora".into(), ..press("") };
        assert!(!stage_view(&explained, None).nameless, "they said where it is");
        // The name goes in the file even when the words are others: they have to know.
        let mut account = press("Ana Souza, conta 12345-6");
        assert_eq!(stage_view(&account, None).carried, "Ana Souza, conta 12345-6");
        account.say = "A sua conta".into();
        assert_eq!(stage_view(&account, None).carried, "Ana Souza, conta 12345-6");
        assert!(stage_view(&press("Exportar"), None).carried.is_empty());
        if let Act::Press { thing, .. } = &mut account.act {
            thing.twins = 2;
        }
        assert_eq!(stage_view(&account, None).twins, 0, "they said which");
        account.say.clear();
        assert_eq!(stage_view(&account, None).twins, 2);
        let thing = Thing::new("Edit", "Mês");
        let act = Act::Write { thing, text: None, enter: false, secret: false };
        let view = stage_view(&Stage { act, typed: "dezembro".into(), ..press("") }, None);
        assert_eq!((view.typed.as_str(), view.always), ("dezembro", false));
        let empty = stage_view(&Stage::default(), None);
        assert!(empty.say.is_empty() && empty.hint.contains("explicar"));
    }

    #[test]
    fn it_says_how_to_ask_for_it() {
        assert_eq!(how_to_ask("Baixar o relatório"), "me ensina a baixar o relatório");
        assert_eq!(how_to_ask("Relatório do mês"), "aula de relatório do mês");
        let mut guides = guides::Guides::default();
        for name in ["Baixar o relatório", "Relatório do mês", "Pôr crédito no celular", "PIX para a Ana"] {
            guides.save(Guide { name: name.into(), steps: vec![press("Ok")], ..Guide::default() }).expect("saved");
            assert_eq!(guides.called(&how_to_ask(name)).map(|guide| guide.name.as_str()), Some(name));
        }
    }

    #[test]
    fn a_file_takes_the_place_only_of_the_same_lesson() {
        let folder = tempfile::tempdir().expect("a folder");
        let guide = Guide { name: "Baixar".into(), steps: vec![press("Ok")], ..Guide::default() };
        let first = write_beside(folder.path(), &guide).expect("written");
        let changed = Guide { by: "Ana".into(), ..guide.clone() };
        assert_eq!(write_beside(folder.path(), &changed).expect("again"), first);
        assert_eq!(read_guide(&first).expect("read").by, "Ana");
        fs::write(&first, "anotações minhas").expect("something else");
        let beside = write_beside(folder.path(), &guide).expect("written");
        assert!(beside.ends_with("Baixar 2.aula") && fs::read_to_string(&first).expect("read") == "anotações minhas");
        assert!(is_a_guide(Path::new("C:/a/B.AULA")) && !is_a_guide(Path::new("aula")));
    }
}
