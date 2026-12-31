//! The plans the person pays for, used through the programs their makers give for that: whether each is
//! here and signed in, and how much of it is used.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use navi_core::ai::limits::{self, Meter};
use navi_core::ai::program::{Plan, Program};
use navi_core::ai::provider::Provider;
use slint::{ModelRc, VecModel};

use super::App;
use crate::ui::{MemberState, MeterView};
use crate::view;

/// How much is used is asked again after an answer, but not after each one.
const FRESH: Duration = Duration::from_secs(4 * 60);
/// From here on the person is told.
const ALMOST_OVER: f32 = 85.0;
/// How often it looks whether the person has signed in, and for how long.
const LOOKS_EACH: Duration = Duration::from_secs(3);
const LOOKS: usize = 100;

#[derive(Debug, Clone, Default)]
pub(super) struct Found {
    path: Option<PathBuf>,
    /// Nothing until the program says.
    signed_in: Option<bool>,
    meters: Vec<Meter>,
    asked: Option<Instant>,
}

pub(super) type AllFound = BTreeMap<Program, Found>;

fn meters(meters: &[Meter]) -> ModelRc<MeterView> {
    let views = meters.iter().map(|meter| {
        let back = meter.resets.map(|when| format!(", volta {}", view::until(when))).unwrap_or_default();
        MeterView {
            name: meter.name.as_str().into(),
            used: meter.used / 100.0,
            note: format!("{:.0}% usado{back}", meter.used).into(),
        }
    });
    ModelRc::new(VecModel::from_iter(views))
}

impl App {
    /// The programs that matter now: the one that answers and the others that are on.
    fn plans_in_use(&self) -> Vec<Program> {
        let settings = self.settings.borrow();
        let answers = Program::of(settings.provider).filter(|_| settings.uses_plan());
        let on = |program: &Program| answers == Some(*program) || settings.team.contains(program.id());
        Program::ALL.into_iter().filter(on).collect()
    }

    /// Is each program here, signed in, and how much of its plan is used? `all`: also the ones not in use,
    /// for the person to see.
    pub(super) fn look_at_plans(self: &Rc<Self>, all: bool) {
        let programs = if all { Program::ALL.to_vec() } else { self.plans_in_use() };
        for program in programs {
            let path = program.find();
            let mut found = self.minds.found.borrow_mut();
            let found = found.entry(program).or_default();
            found.path.clone_from(&path);
            found.asked = Some(Instant::now());
            let Some(path) = path else {
                found.signed_in = None;
                found.meters.clear();
                continue;
            };
            let plan = Plan { program, path, folder: self.plans_folder() };
            let asking = async move {
                match program.is_signed_in(&plan.path).await {
                    Some(true) => (Some(true), limits::of(&plan).await),
                    other => (other, Vec::new()),
                }
            };
            self.later(asking, move |app, (signed_in, meters)| {
                // One that did not answer, busy as computers are when they are turned on, is as it was.
                if signed_in.is_none() {
                    let known = |found: &Found| found.signed_in.is_some();
                    if !app.minds.found.borrow().get(&program).is_some_and(known) {
                        slint::Timer::single_shot(FRESH, app.then(|app| app.look_at_plans(false)));
                    }
                    return app.show_settings();
                }
                if let Some(found) = app.minds.found.borrow_mut().get_mut(&program) {
                    found.signed_in = signed_in;
                    found.meters = meters;
                }
                app.settle_who_answers();
                app.show_settings();
                app.warn_of_limits(program);
            });
        }
        self.show_settings();
    }

    /// After an answer by a plan.
    pub(super) fn plan_was_used(self: &Rc<Self>) {
        let old = |program: &Program| {
            let found = self.minds.found.borrow();
            found.get(program).and_then(|found| found.asked).is_none_or(|asked| asked.elapsed() > FRESH)
        };
        if self.plans_in_use().iter().any(old) {
            self.look_at_plans(false);
        }
    }

    /// Under the last answer, when there is little left.
    fn warn_of_limits(&self, program: Program) {
        let talk = self.talk();
        if self.answering() != program.id() || talk.is_running() {
            return;
        }
        let worst = self.minds.found.borrow().get(&program).and_then(|found| {
            let most = found.meters.iter().max_by(|a, b| a.used.total_cmp(&b.used));
            most.filter(|meter| meter.used >= ALMOST_OVER).cloned()
        });
        if let Some(meter) = worst {
            let back = meter.resets.map(|when| format!(" Volta {}.", view::until(when))).unwrap_or_default();
            let what = meter.name.to_lowercase();
            let note = format!("Seu {} está em {:.0}% do limite ({what}).{back}", program.plan(), meter.used);
            talk.change_last(|exchange| {
                if exchange.note.is_empty() && exchange.problem.is_empty() {
                    exchange.note = note.into();
                }
            });
        }
    }

    pub(super) fn plans_folder(&self) -> PathBuf {
        self.folder.join("equipe")
    }

    /// The program for this provider's plan. Where it is not found, whoever starts it says so.
    pub(super) fn plan_of(&self, provider: Provider) -> Option<Plan> {
        let program = Program::of(provider)?;
        let known = self.minds.found.borrow().get(&program).and_then(|found| found.path.clone());
        let path = known.or_else(|| program.find()).unwrap_or_else(|| PathBuf::from(program.id()));
        Some(Plan { program, path, folder: self.plans_folder() })
    }

    pub(super) fn plan_is_ready(&self, provider: Provider) -> bool {
        let found = self.minds.found.borrow();
        let found = Program::of(provider).and_then(|program| found.get(&program));
        found.is_some_and(|found| found.path.is_some() && found.signed_in != Some(false))
    }

    pub(super) fn state_of(&self, program: Program) -> (MemberState, String, ModelRc<MeterView>) {
        let found = self.minds.found.borrow().get(&program).cloned().unwrap_or_default();
        let name = program.name();
        let (state, note) = match (&found.path, found.signed_in) {
            (None, _) if found.asked.is_some() => {
                (MemberState::NeedsProgram, format!("Precisa do {name}, o programa deles. Não achei ele aqui."))
            }
            (_, None) => (MemberState::Looking, format!("Procurando o {name}…")),
            (_, Some(false)) => (MemberState::NeedsLogin, format!("O {name} está aqui. Falta entrar na sua conta.")),
            (_, Some(true)) => (MemberState::Ready, format!("Pronto, pelo {name}.")),
        };
        (state, note, meters(&found.meters))
    }

    /// Opens the program's sign-in and waits for the person to be done with it.
    pub(super) fn sign_in_to_plan(self: &Rc<Self>, program: Program) {
        let path = self.minds.found.borrow().get(&program).and_then(|found| found.path.clone());
        let Some(path) = path else { return self.look_at_plans(true) };
        #[cfg(windows)]
        if let Err(error) = program.open_sign_in(&path) {
            self.window.set_notice(format!("Não consegui abrir o {}: {error}", program.name()).into());
            return;
        }
        let waiting = async move {
            for _ in 0..LOOKS {
                tokio::time::sleep(LOOKS_EACH).await;
                if program.is_signed_in(&path).await == Some(true) {
                    return true;
                }
            }
            false
        };
        self.later(waiting, |app, signed_in| {
            if signed_in {
                app.look_at_plans(true);
            }
        });
    }
}
