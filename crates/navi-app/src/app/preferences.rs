//! Who answers, how it looks, how it is called.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use navi_core::ai::chat::{Abilities, ChatError, Target};
use navi_core::ai::program::Program;
use navi_core::ai::provider::Provider;
use navi_core::data::secrets;
use slint::{ModelRc, SharedString, TimerMode, VecModel};

use super::App;
use crate::ui::SettingsView;
use crate::view;

/// The first of the list of models: Navi chooses by what is asked.
const AUTOMATIC: &str = "Automático";

/// The same, for the models of a plan: the program chooses.
const OF_THE_PLAN: &str = "O padrão do plano";

/// What the person should know of who answers, before they find out the hard way.
fn about(provider: Provider, abilities: Abilities) -> String {
    let sees = match (provider, abilities.pictures) {
        (Provider::Ollama, true) => " Este modelo vê imagens.",
        (_, true) => " Vê imagens.",
        (_, false) => " Este modelo não vê imagens: no lugar do print, ele recebe o texto da janela.",
    };
    let uses = if abilities.tools { "" } else { " Também não usa ferramentas: ele só conversa." };
    format!("{}{sees}{uses}", provider.terms())
}

/// The notices of what others made and goes inside the program (`scripts/licenses.py`).
const LICENSES: &str = include_str!("../../licenses.txt");

/// In a file, for the person's own text editor: it is too long for a small window.
fn write_licenses(folder: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let file = folder.join("licencas.txt");
    std::fs::write(&file, LICENSES)?;
    Ok(file)
}

impl App {
    pub(super) fn listen_to_preferences(self: &Rc<Self>) {
        let window = &self.window;
        window.set_providers(view::providers());
        window.set_rices(view::rices());
        window.on_settings_opened(self.then(|app| {
            app.load_models();
            app.look_at_plans(true);
            app.show_pet_settings();
        }));
        window.on_pick_provider(self.with(|app, index: i32| app.pick_provider(index)));
        window.on_save_key(self.with(|app, key: SharedString| app.save_key(&key)));
        window.on_pick_model(self.with(|app, model: SharedString| {
            let model = if model == AUTOMATIC || model == OF_THE_PLAN { "" } else { model.as_str() };
            app.settings.borrow_mut().set_model(model);
            app.settings_changed();
            app.learn_abilities();
        }));
        window.on_pick_rice(self.with(|app, rice: SharedString| {
            app.settings.borrow_mut().rice = rice.into();
            app.settings_changed();
            app.wear();
        }));
        window.on_save_hotkey(self.with(|app, keys: SharedString| app.save_hotkey(&keys)));
        window.on_quit(self.then(App::quit));
        window.on_open_licenses(self.then(|app| {
            let opened = write_licenses(&app.folder).and_then(open::that_detached);
            if let Err(error) = opened {
                app.window.set_notice(format!("Não consegui abrir as licenças: {error}").into());
            }
        }));
        window.on_open_key_page(self.then(|app| {
            let settings = app.settings.borrow();
            let program = Program::of(settings.provider).filter(|_| settings.uses_plan());
            if let Some(page) = program.map(Program::page).or_else(|| settings.provider.key_page()) {
                super::open_link(page);
            }
        }));
        window.on_use_ollama(self.then(|app| {
            app.pick_provider(Provider::ALL.iter().position(|one| *one == Provider::Ollama).unwrap_or(0) as i32);
            app.window.set_in_settings(true);
        }));
    }

    pub(super) fn target(&self) -> Target {
        let settings = self.settings.borrow();
        if settings.uses_plan() {
            return Target {
                provider: settings.provider,
                model: settings.model().unwrap_or_default().to_owned(),
                plan: self.plan_of(settings.provider),
                ..Target::default()
            };
        }
        let (model, strong) = match (settings.model(), settings.provider.pair(&self.models.borrow())) {
            (Some(model), _) => (model.to_owned(), None),
            (None, Some(pair)) if pair.light == pair.strong => (pair.light, None),
            (None, Some(pair)) => (pair.light, Some(pair.strong)),
            (None, None) => (String::new(), None),
        };
        Target {
            provider: settings.provider,
            model,
            strong,
            key: self.key.borrow().clone(),
            endpoint: settings.endpoint().map(str::to_owned),
            plan: None,
        }
    }

    pub(super) fn load_key(&self) {
        let provider = self.settings.borrow().provider;
        self.problem.borrow_mut().clear();
        self.key_refused.set(false);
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
        self.teams.key_changed(provider);
        self.load_key();
        if let Err(error) = saved {
            self.problem.replace(format!("Não consegui guardar a chave: {error}"));
        }
        self.load_models();
    }

    fn pick_provider(self: &Rc<Self>, index: i32) {
        let Some(provider) = usize::try_from(index).ok().and_then(|index| Provider::ALL.get(index)) else { return };
        self.settings.borrow_mut().provider = *provider;
        self.answers_changed();
    }

    /// Another one answers from here on, or by another way.
    pub(super) fn answers_changed(self: &Rc<Self>) {
        self.load_key();
        self.settings_changed();
        self.load_models();
        self.look_at_plans(false);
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

    /// When Navi opens, if there is someone to meet.
    pub(super) fn meet_the_provider(self: &Rc<Self>) {
        if self.window.get_ready() || !self.settings.borrow().provider.needs_key() {
            self.load_models();
        }
    }

    /// What the model in use can take changes what is offered and sent to it.
    fn learn_abilities(self: &Rc<Self>) {
        let target = self.target();
        self.later(async move { target.abilities().await }, |app, abilities| {
            app.abilities.set(abilities);
            app.show_settings();
            app.show_chips();
        });
    }

    /// Asks the provider which models there are, for the settings and to choose among them.
    fn load_models(self: &Rc<Self>) {
        let id = self.models_asked.get() + 1;
        self.models_asked.set(id);
        self.models.borrow_mut().clear();
        let target = self.target();
        if target.plan.is_some() {
            self.models_note.replace(String::new());
            self.abilities.set(Abilities::default());
            return self.show_settings();
        }
        if target.provider.needs_key() && target.key.is_none() && target.endpoint.is_none() {
            self.models_note.replace(String::new());
            self.show_settings();
            return;
        }
        self.models_note.replace("Buscando os modelos…".to_owned());
        self.show_settings();
        self.later(async move { target.models().await }, move |app, answer| {
            if app.models_asked.get() != id {
                return;
            }
            let note = match answer {
                Ok(models) => {
                    let note = if models.is_empty() { "Nenhum modelo instalado." } else { "" };
                    let first = models.first().cloned();
                    app.models.replace(models);
                    // Of the ones installed here, any is better than none.
                    if let Some(first) = first.filter(|_| app.target().model.is_empty()) {
                        app.settings.borrow_mut().set_model(&first);
                        app.settings_changed();
                    }
                    app.learn_abilities();
                    note.to_owned()
                }
                Err(error) => {
                    if matches!(error, ChatError::BadKey(_)) {
                        app.key_refused.set(true);
                        let provider = app.settings.borrow().provider.name();
                        app.problem.replace(format!("{provider} recusou a chave. Confira se ela foi copiada inteira."));
                        String::new()
                    } else {
                        error.to_string()
                    }
                }
            };
            app.models_note.replace(note);
            app.show_settings();
        });
    }

    pub(super) fn settings_changed(self: &Rc<Self>) {
        self.show_settings();
        // Once, after the last of a burst of changes (a model's name being typed).
        self.show_team();
        self.save_later.start(TimerMode::SingleShot, Duration::from_millis(500), self.then(|app| app.save_now()));
    }

    pub(super) fn save_now(&self) {
        self.save_later.stop();
        if let Some(path) = &self.path
            && let Err(error) = self.settings.borrow().save(path)
        {
            self.window.set_notice(error.to_string().into());
        }
    }

    pub(super) fn show_settings(&self) {
        let settings = self.settings.borrow();
        let provider = settings.provider;
        let target = self.target();
        let mut models = self.models.borrow().clone();
        let chosen = settings.model().unwrap_or_default();
        if let Some(plan) = &target.plan {
            models = plan.program.models().iter().map(|model| (*model).to_owned()).collect();
        }
        // The list always has the model in use, even when the provider does not name it.
        if !chosen.is_empty() && !models.is_empty() && !models.iter().any(|name| name == chosen) {
            models.insert(0, chosen.to_owned());
        }
        if target.plan.is_some() {
            models.insert(0, OF_THE_PLAN.to_owned());
        } else if provider.pair(&models).is_some() {
            models.insert(0, AUTOMATIC.to_owned());
        }
        let index = models.iter().position(|name| name == chosen).unwrap_or(0);
        let mut note = self.models_note.borrow().clone();
        if note.is_empty()
            && let Some(strong) = &target.strong
        {
            note = format!(
                "{} responde no dia a dia e chama o {strong} no que é difícil. Ctrl+Enter vai direto para ele.",
                target.model
            );
        }
        let has_key = self.key.borrow().is_some();
        let may_ask = has_key || !provider.needs_key() || settings.endpoint().is_some();
        let ready = if target.plan.is_some() {
            self.plan_is_ready(provider)
        } else {
            !target.model.is_empty() && may_ask && !self.key_refused.get()
        };
        self.window.set_ready(ready);
        self.window.set_started(settings.started);
        self.window.set_settings(SettingsView {
            version: env!("CARGO_PKG_VERSION").into(),
            provider: Provider::ALL.iter().position(|p| *p == provider).unwrap_or(0) as i32,
            needs_key: provider.needs_key(),
            has_key,
            key_place: format!("Cole a chave de API de {}", provider.name()).into(),
            model: chosen.into(),
            model_index: index as i32,
            models: ModelRc::new(VecModel::from_iter(models.into_iter().map(SharedString::from))),
            models_note: note.into(),
            about: match &target.plan {
                Some(plan) => {
                    format!("Usa o limite do seu {}, sem cobrar por uso. Vê imagens.", plan.program.plan()).into()
                }
                None => about(provider, self.abilities.get()).into(),
            },
            plan: self.plan_view(),
            rice: settings.rice.as_str().into(),
            hotkey: settings.hotkey.as_str().into(),
            problem: self.problem.borrow().as_str().into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_go_with_the_program() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = write_licenses(&folder.path().join("new")).expect("written");
        let text = std::fs::read_to_string(file).expect("read");
        for part in ["Slint Royalty-free", "SIL OPEN FONT LICENSE", "Apache License", "Fonte: Onest"] {
            assert!(text.contains(part), "{part}");
        }
    }
}
