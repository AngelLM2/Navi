//! The guard against tricks as the person sees it: a few words of the character, only when the sign is strong, and
//! always with a way not to hear of it again. What looks after them is in `navi_computer::guard`, and what decides in
//! `navi_core::data::guard`; no AI has any part in it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use navi_computer::guard::{Guard, News};
use navi_core::data::guard::Danger;
use navi_core::data::settings::Rest;
use slint::{ModelRc, SharedString, Timer, TimerMode, VecModel};
use tokio::sync::mpsc::UnboundedReceiver;

use super::{App, Failure};
use crate::ui::{GuardView, Mood};

/// Whoever did not close it by then has read it, or does not want to.
const STAYS: Duration = Duration::from_secs(60);

pub(super) struct Guarding {
    guard: Option<Guard>,
    /// What is being said now.
    shown: RefCell<Option<Danger>>,
    /// The character came out only for it.
    came_out: Cell<bool>,
    ending: Timer,
}

impl Guarding {
    pub(super) fn new(guard: Option<Guard>) -> Self {
        Self { guard, shown: RefCell::default(), came_out: Cell::default(), ending: Timer::default() }
    }

    /// In the middle of a lesson the character is busy, and the bar says it.
    pub(super) fn in_words(&self) -> Option<String> {
        self.shown.borrow().as_ref().map(Danger::in_words)
    }

    pub(super) fn is_warning(&self) -> bool {
        self.shown.borrow().is_some()
    }
}

/// What it is called in the settings: “itau-acesso.xyz”, “AnyDesk”.
fn hush(danger: &Danger) -> &'static str {
    match danger {
        Danger::Page { .. } | Danger::Bait { .. } => "Não avisar aqui",
        Danger::Command => "Não avisar disso",
        Danger::Remote { .. } | Danger::Watched { .. } => "Eu uso, não avisar",
    }
}

impl App {
    pub(super) fn listen_to_guard(self: &Rc<Self>, mut news: UnboundedReceiver<News>) -> Result<(), Failure> {
        let pet = &self.corner.window;
        pet.on_do_it(self.then(|app| {
            if app.updates.is_asking() {
                return app.take_the_new_one();
            }
            let real = app.guarding.shown.borrow().as_ref().and_then(Danger::real);
            app.warning_is_over();
            if let Some(real) = real
                && open::that_detached(&real).is_err()
            {
                app.balloon(&format!("Não consegui abrir. O endereço é {real}."), false);
            }
        }));
        pet.on_hush_it(self.then(|app| {
            if app.updates.is_asking() {
                return app.not_now();
            }
            let key = app.guarding.shown.borrow().as_ref().map(Danger::key);
            app.warning_is_over();
            app.settings.borrow_mut().guard.quiet.extend(key);
            app.guard_changed();
        }));
        pet.on_close_it(self.then(|app| if app.updates.is_asking() { app.not_now() } else { app.warning_is_over() }));

        let window = &self.window;
        window.on_set_guard(self.with(|app, on: bool| {
            app.settings.borrow_mut().guard.on = on;
            app.guard_changed();
        }));
        window.on_set_guard_firefox(self.with(|app, on: bool| {
            app.settings.borrow_mut().guard.firefox = on;
            app.guard_changed();
        }));
        window.on_warn_again(self.with(|app, name: SharedString| {
            app.settings.borrow_mut().guard.quiet.remove(name.as_str());
            app.guard_changed();
        }));

        let app = Rc::downgrade(self);
        slint::spawn_local(async move {
            while let Some(news) = news.recv().await {
                let Some(app) = app.upgrade() else { return };
                app.guard_told(news);
            }
        })?;
        self.settle_the_guard();
        Ok(())
    }

    fn guard_changed(self: &Rc<Self>) {
        self.settings_changed();
        self.settle_the_guard();
    }

    fn settle_the_guard(&self) {
        let chosen = self.settings.borrow().guard.clone();
        self.window.set_guard(GuardView {
            can: self.guarding.guard.is_some(),
            on: chosen.on,
            firefox: chosen.firefox,
            quiet: ModelRc::new(VecModel::from_iter(chosen.quiet.iter().map(SharedString::from))),
        });
        if let Some(guard) = &self.guarding.guard {
            guard.set(chosen);
        }
    }

    pub(super) fn guard_told(self: &Rc<Self>, news: News) {
        match news {
            News::Beware(danger) => self.warn(danger),
            News::Over => self.warning_is_over(),
        }
    }

    fn warn(self: &Rc<Self>, danger: Danger) {
        let (words, real, hush) = (danger.in_words(), danger.real(), hush(&danger));
        self.guarding.shown.replace(Some(danger));
        self.guarding.ending.start(TimerMode::SingleShot, STAYS, self.then(|app| app.warning_is_over()));
        if self.lesson_says_it() {
            return;
        }
        // This matters more than what the other balloon asked.
        self.updates.asking.set(false);
        self.touched();
        if !self.is_a_pet_now() {
            self.guarding.came_out.set(true);
            self.show_pet();
        }
        let pet = &self.corner.window;
        pet.set_act(if real.is_some() { "Abrir o site oficial".into() } else { SharedString::new() });
        pet.set_hush(hush.into());
        pet.set_serious(true);
        pet.set_mood(Mood::Curious);
        self.balloon_of_the_guard(&words);
    }

    pub(super) fn warning_is_over(self: &Rc<Self>) {
        self.guarding.ending.stop();
        if self.guarding.shown.take().is_none() || self.lesson_says_it() {
            return;
        }
        let pet = &self.corner.window;
        pet.set_act(SharedString::new());
        pet.set_hush(SharedString::new());
        pet.set_serious(false);
        self.say_nothing();
        self.calm_down();
        // They may have put the character there meanwhile, and then it stays.
        let has_a_place = self.rests() == Rest::Pet && !self.is_in_sight();
        if self.guarding.came_out.replace(false) && !has_a_place {
            self.hide_pet();
        }
    }
}

/// It needs the event loop of the test of the whole app.
#[cfg(test)]
pub(super) fn it_warns_and_can_be_hushed(app: &Rc<App>) {
    use slint::{ComponentHandle, Model};

    let (window, pet) = (&app.window, &app.corner.window);
    let page = |host: &str| Danger::Page {
        host: host.into(),
        who: "o Itaú".into(),
        real: "itau.com.br".into(),
        is_government: false,
    };
    window.show().expect("a window");
    app.guard_told(News::Beware(page("itau-acesso.xyz")));
    assert!(app.is_a_pet_now() && pet.get_serious() && pet.get_balloon().contains("O de verdade é itau.com.br"));
    assert_eq!((pet.get_act(), pet.get_hush()), ("Abrir o site oficial".into(), "Não avisar aqui".into()));
    // What it had to say of something else waits: this matters more.
    app.say("Pronto!", false);
    assert!(pet.get_balloon().contains("Cuidado"));
    app.guard_told(News::Over);
    assert!(pet.get_balloon().is_empty() && !pet.get_serious() && pet.get_hush().is_empty());
    assert!(!app.is_a_pet_now(), "it came out only for that");
    app.guard_told(News::Over);

    // They know what they are doing.
    app.guard_told(News::Beware(page("itau-acesso.xyz")));
    pet.invoke_hush_it();
    let quiet = window.get_guard().quiet;
    assert_eq!((quiet.row_count(), quiet.row_data(0)), (1, Some("itau-acesso.xyz".into())));
    assert!(app.settings.borrow().guard.quiet.contains("itau-acesso.xyz") && pet.get_balloon().is_empty());
    window.invoke_warn_again("itau-acesso.xyz".into());
    assert_eq!(window.get_guard().quiet.row_count(), 0);

    // Somebody else in the computer has no other site to go to.
    app.guard_told(News::Beware(Danger::Remote { program: "AnyDesk".into() }));
    assert!(pet.get_act().is_empty() && pet.get_hush() == "Eu uso, não avisar");
    pet.invoke_close_it();
    assert!(app.settings.borrow().guard.quiet.is_empty() && !app.guarding.is_warning());
    assert!(window.get_guard().on && !window.get_guard().firefox, "there it has a cost: they ask for it");
    window.invoke_set_guard_firefox(true);
    assert!(app.settings.borrow().guard.firefox && window.get_guard().firefox);
    window.invoke_set_guard(false);
    assert!(!app.settings.borrow().guard.on && !window.get_guard().on);
    window.hide().expect("put away");
}
