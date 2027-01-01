//! A newer Navi takes the place of this one: it is looked for a few times a day, brought, and checked. It goes in when
//! nobody is using the computer, or when the person says so. A single file is all there is to change, and the one that
//! is running can be renamed, but not written over: it steps aside, and is thrown away by the next one.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use navi_core::data::settings::{Rest, Updating};
use navi_core::data::store;
use navi_core::update::{self, Kept, Offer, Source};
use slint::{SharedString, Timer, TimerMode};

use super::App;
use crate::desktop;
use crate::ui::{Mood, UpdateView};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// For the tests: another place to look in, on this computer, or `nunca`.
const ELSEWHERE: &str = "NAVI_ATUALIZA";
/// Nobody is in the middle of anything.
const AWAY: Duration = Duration::from_secs(10 * 60);
const MINUTE: Duration = Duration::from_secs(60);
/// The new one says its version within this, or it does not run here.
const ANSWERS: Duration = Duration::from_secs(20);
/// Whoever did nothing with the balloon by then was not interested.
const STAYS: Duration = Duration::from_secs(40);

pub(super) struct Updates {
    folder: PathBuf,
    /// The program that is running, if it is one that may be changed.
    program: Option<PathBuf>,
    source: Option<Source>,
    kept: RefCell<Kept>,
    said: RefCell<String>,
    busy: Cell<bool>,
    /// The balloon is asking about it.
    pub asking: Cell<bool>,
    came_out: Cell<bool>,
    /// How many looks in a row did not work.
    failures: Cell<u32>,
    looking: Timer,
    waiting: Timer,
    ending: Timer,
    pub resting: Timer,
    /// What is opened when this one has closed.
    next: RefCell<Option<(PathBuf, bool)>>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The place where the one that was running waits to be thrown away.
fn before(program: &Path) -> PathBuf {
    program.with_file_name("navi-anterior.exe")
}

/// Not one that is being made, nor one in a place where only an administrator writes.
fn may_be_changed(program: &Path) -> bool {
    let Some(folder) = program.parent() else { return false };
    let is_being_made = folder.join("deps").is_dir() || folder.join(".cargo-lock").exists();
    let trial = folder.join(".navi-escreve");
    let writes = std::fs::write(&trial, "").is_ok() && std::fs::remove_file(&trial).is_ok();
    !is_being_made && writes
}

impl Updates {
    pub(super) fn new(folder: &Path) -> Self {
        let elsewhere = std::env::var(ELSEWHERE).ok();
        let source = match elsewhere.as_deref() {
            None => Some(Source::github()),
            Some(address) => Source::local(address),
        };
        let program = std::env::current_exe().ok();
        let program =
            program.filter(|program| cfg!(windows) && !cfg!(test) && source.is_some() && may_be_changed(program));
        let folder = folder.join("atualizacao");
        let kept = store::open::<Kept>(Some(folder.join("estado.json"))).value;
        Self {
            folder,
            program,
            source,
            kept: RefCell::new(kept),
            said: RefCell::default(),
            busy: Cell::default(),
            asking: Cell::default(),
            came_out: Cell::default(),
            failures: Cell::default(),
            looking: Timer::default(),
            waiting: Timer::default(),
            ending: Timer::default(),
            resting: Timer::default(),
            next: RefCell::default(),
        }
    }

    pub(super) fn is_asking(&self) -> bool {
        self.asking.get()
    }

    fn keep(&self) -> Result<(), String> {
        store::save(&self.folder.join("estado.json"), &*self.kept.borrow()).map_err(|error| error.to_string())
    }

    fn file(&self) -> PathBuf {
        self.folder.join(format!("navi-{}.exe", self.kept.borrow().version))
    }

    /// Puts the one that waits in the place of this one. If anything fails, this one is where it was.
    fn change(&self) -> Result<(), String> {
        let program = self.program.as_ref().ok_or("este Navi não pode se trocar sozinho")?;
        let (new, kept) = (self.file(), self.kept.borrow().clone());
        if !update::is_it(&new, &kept.sha256) {
            return Err("o arquivo que chegou mudou".to_owned());
        }
        if said_by(&new).as_deref() != Some(kept.version.as_str()) {
            return Err("a versão nova não abriu neste computador".to_owned());
        }
        // If this cannot be written down, a version that does not open would be tried forever.
        self.kept.borrow_mut().trying = kept.version;
        self.keep()?;
        let old = before(program);
        let _ = std::fs::remove_file(&old);
        std::fs::rename(program, &old).map_err(|error| error.to_string())?;
        std::fs::copy(&new, program).map(drop).map_err(|error| {
            // Back to where it was.
            let _ = std::fs::remove_file(program);
            let _ = std::fs::rename(&old, program);
            error.to_string()
        })
    }

    /// After everything was closed and kept.
    pub(super) fn begin_the_next(&self) {
        if let Some((program, quietly)) = self.next.take() {
            let mut command = Command::new(program);
            command.arg(crate::UPDATED).args(quietly.then_some(crate::QUIETLY));
            // There is nobody left to tell.
            let _ = command.spawn();
        }
    }
}

/// What this program says its version is.
fn said_by(program: &Path) -> Option<String> {
    let mut asked = Command::new(program)
        .arg(crate::TELLS)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let until = std::time::Instant::now() + ANSWERS;
    while asked.try_wait().ok()?.is_none() {
        if std::time::Instant::now() > until {
            let _ = asked.kill();
            let _ = asked.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let said = asked.wait_with_output().ok()?;
    said.status.success().then(|| String::from_utf8_lossy(&said.stdout).trim().to_owned())
}

impl App {
    pub(super) fn listen_to_updates(self: &Rc<Self>) {
        let window = &self.window;
        window.on_look_for_update(self.then(|app| app.look_for_a_new_one(true)));
        window.on_install_update(self.then(|app| app.take_the_new_one()));
        window.on_pick_update_mode(self.with(|app, index: i32| {
            let mode = usize::try_from(index).ok().and_then(|index| Updating::ALL.get(index)).copied();
            app.settings.borrow_mut().updates = mode.unwrap_or_default();
            app.settings_changed();
            app.show_update();
            app.look_later();
        }));
        self.show_update();
    }

    fn show_update(&self) {
        let (updates, mode) = (&self.updates, self.settings.borrow().updates);
        self.window.set_update(UpdateView {
            can: updates.program.is_some(),
            mode: Updating::ALL.iter().position(|one| *one == mode).unwrap_or(0) as i32,
            said: updates.said.borrow().as_str().into(),
            ready: updates.kept.borrow().is_waiting(),
            busy: updates.busy.get(),
        });
    }

    fn says_of_updates(&self, said: &str) {
        self.updates.said.replace(said.to_owned());
        self.show_update();
    }

    /// Once Navi is open.
    pub(super) fn look_after_updates(self: &Rc<Self>) {
        let updates = &self.updates;
        let Some(program) = updates.program.clone() else { return };
        // The one before may take a moment to go.
        Timer::single_shot(Duration::from_secs(5), move || drop(std::fs::remove_file(before(&program))));
        let arrived = updates.kept.borrow_mut().settle(VERSION, now());
        if updates.kept.borrow().is_waiting() && !updates.file().is_file() {
            *updates.kept.borrow_mut() = Kept { looked_at: 0, ..Kept::default() };
        }
        let waits = updates.kept.borrow().is_waiting().then(|| updates.file());
        for entry in std::fs::read_dir(&updates.folder).into_iter().flatten().flatten() {
            let is_old = entry.path().extension().is_some_and(|end| end == "exe" || end == "part")
                && Some(entry.path()) != waits;
            if is_old {
                // What is still in use goes the next time.
                let _ = std::fs::remove_file(entry.path());
            }
        }
        // Without the file, the worst is to bring it again.
        let _ = updates.keep();
        if arrived {
            self.says_of_updates("Acabou de ser atualizado.");
            self.say(&format!("Atualizei para a versão {VERSION}."), false);
        } else if let Some(version) = waits.map(|_| updates.kept.borrow().version.clone()) {
            self.says_of_updates(&format!("A {version} está pronta."));
        }
        // The computer has just been turned on: nobody is in the middle of anything.
        let has_just_begun = std::env::args().any(|word| word == crate::QUIETLY) && !arrived;
        let by_itself =
            self.settings.borrow().updates == Updating::Auto && updates.kept.borrow().may_go_by_itself(now());
        if has_just_begun && by_itself && self.window.get_ready() {
            return self.take_the_new_one();
        }
        updates.waiting.start(TimerMode::Repeated, MINUTE, self.then(App::change_if_nobody_is_here));
        self.look_later();
    }

    fn look_later(self: &Rc<Self>) {
        let updates = &self.updates;
        updates.looking.stop();
        if updates.program.is_none() || self.settings.borrow().updates == Updating::Off {
            return;
        }
        let chance =
            f64::from(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.subsec_micros())) / 1e6;
        let mut wait = updates.kept.borrow().next_look(now(), updates.failures.get(), chance);
        if std::env::var_os(ELSEWHERE).is_some() {
            wait = Duration::from_secs(5);
        }
        updates.looking.start(TimerMode::SingleShot, wait, self.then(|app| app.look_for_a_new_one(false)));
    }

    fn look_for_a_new_one(self: &Rc<Self>, asked: bool) {
        let updates = &self.updates;
        let Some(source) = updates.source.clone().filter(|_| updates.program.is_some() && !updates.busy.get()) else {
            return;
        };
        updates.busy.set(true);
        if asked {
            self.says_of_updates("Procurando…");
        }
        let looking = {
            let source = source.clone();
            async move { update::look(&source, VERSION).await }
        };
        self.later(looking, move |app, found| match found {
            Ok(Some(offer)) => app.bring_it(source, offer),
            Ok(None) => {
                // The one that was waiting may have been taken back.
                let mut kept = app.updates.kept.borrow_mut();
                (kept.version, kept.sha256, kept.looked_at) = (String::new(), String::new(), now());
                drop(kept);
                app.has_looked(0, "É a mais nova.");
            }
            Err(_) => {
                let said = if asked { "Não consegui procurar agora. Confira a internet." } else { "" };
                app.has_looked(app.updates.failures.get() + 1, said);
            }
        });
    }

    fn has_looked(self: &Rc<Self>, failures: u32, said: &str) {
        self.updates.failures.set(failures);
        self.updates.busy.set(false);
        // Without the file, it only looks again sooner.
        let _ = self.updates.keep();
        self.says_of_updates(said);
        self.look_later();
    }

    fn bring_it(self: &Rc<Self>, source: Source, offer: Offer) {
        self.says_of_updates(&format!("Baixando a {}…", offer.version));
        let (folder, version) = (self.updates.folder.clone(), offer.version.clone());
        let bringing = async move { offer.bring(&source, &folder).await.map(|path| (path, offer)) };
        self.later(bringing, move |app, brought| match brought {
            Ok((_, offer)) => {
                {
                    let mut kept = app.updates.kept.borrow_mut();
                    if kept.version != offer.version {
                        kept.told_at = 0;
                    }
                    (kept.version, kept.sha256, kept.looked_at) =
                        (offer.version.clone(), offer.sha256().to_owned(), now());
                }
                app.has_looked(0, &format!("A {version} está pronta."));
                app.tell_of_it();
            }
            Err(_) => app
                .has_looked(app.updates.failures.get() + 1, "O download não chegou inteiro. Tento de novo mais tarde."),
        });
    }

    /// In a balloon, once; and again another day.
    fn tell_of_it(self: &Rc<Self>) {
        let is_busy = self.guarding.is_warning() || self.lesson.is_on() || self.is_at_work() || self.is_in_front();
        if !self.updates.kept.borrow().is_to_be_told(now()) || is_busy || desktop::is_watching() || desktop::is_locked()
        {
            return;
        }
        self.updates.kept.borrow_mut().told_at = now();
        let _ = self.updates.keep();
        self.updates.asking.set(true);
        self.updates.came_out.set(!self.is_a_pet_now() && self.rests() != Rest::Pet);
        if !self.is_a_pet_now() {
            self.show_pet();
        }
        let pet = &self.corner.window;
        pet.set_act("Atualizar agora".into());
        pet.set_hush("Depois".into());
        pet.set_mood(Mood::Star);
        self.balloon("Chegou uma versão nova do Navi. Leva uns segundos, e as suas coisas ficam como estão.", true);
        self.updates.ending.start(TimerMode::SingleShot, STAYS, self.then(|app| app.not_now()));
    }

    pub(super) fn not_now(self: &Rc<Self>) {
        self.updates.ending.stop();
        if !self.updates.asking.replace(false) {
            return;
        }
        let pet = &self.corner.window;
        pet.set_act(SharedString::new());
        pet.set_hush(SharedString::new());
        self.say_nothing();
        self.calm_down();
        if self.updates.came_out.replace(false) || self.is_in_sight() {
            self.hide_pet();
        }
    }

    fn change_if_nobody_is_here(self: &Rc<Self>) {
        let is_wanted =
            self.settings.borrow().updates == Updating::Auto && self.updates.kept.borrow().may_go_by_itself(now());
        let is_used =
            self.is_at_work() || self.lesson.is_on() || self.is_in_sight() || !self.window.get_question().is_empty();
        if is_wanted && !is_used && !self.updates.busy.get() && desktop::away_for() >= AWAY && !desktop::is_watching() {
            self.take_the_new_one();
        } else if is_wanted
            || self.updates.kept.borrow().is_waiting() && self.settings.borrow().updates != Updating::Off
        {
            self.tell_of_it();
        }
    }

    /// It goes in now, and Navi opens again as it was.
    pub(super) fn take_the_new_one(self: &Rc<Self>) {
        self.not_now();
        if self.updates.busy.get() || !self.updates.kept.borrow().is_waiting() {
            return;
        }
        if self.is_at_work() {
            return self.says_of_updates("Espere o que está sendo feito terminar.");
        }
        self.updates.busy.set(true);
        self.says_of_updates("Atualizando…");
        // What was said is drawn first.
        Timer::single_shot(
            Duration::from_millis(120),
            self.then(|app| {
                let version = app.updates.kept.borrow().version.clone();
                match app.updates.change() {
                    Ok(()) => {
                        let quietly = !app.is_in_sight();
                        app.updates.next.replace(app.updates.program.clone().map(|program| (program, quietly)));
                        app.quit();
                    }
                    Err(why) => {
                        {
                            let mut kept = app.updates.kept.borrow_mut();
                            kept.trying.clear();
                            kept.fail(&version, now());
                        }
                        let _ = app.updates.keep();
                        app.updates.busy.set(false);
                        app.says_of_updates(&format!("Não consegui atualizar: {why}."));
                    }
                }
            }),
        );
    }
}
