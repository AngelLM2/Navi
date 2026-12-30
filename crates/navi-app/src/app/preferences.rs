//! Who answers, how it looks, how it is called.

use std::rc::Rc;
use std::time::Duration;

use navi_core::chat::Target;
use navi_core::provider::Provider;
use navi_core::secrets;
use slint::{ModelRc, SharedString, TimerMode, VecModel};

use super::App;
use crate::ui::SettingsView;
use crate::view;

impl App {
    pub(super) fn listen_to_preferences(self: &Rc<Self>) {
        let window = &self.window;
        window.set_providers(view::providers());
        window.set_rices(view::rices());
        window.on_settings_opened(self.then(App::load_models));
        window.on_pick_provider(self.with(|app, index: i32| app.pick_provider(index)));
        window.on_save_key(self.with(|app, key: SharedString| app.save_key(&key)));
        window.on_pick_model(self.with(|app, model: SharedString| {
            app.settings.borrow_mut().set_model(&model);
            app.settings_changed();
        }));
        window.on_pick_rice(self.with(|app, rice: SharedString| {
            app.settings.borrow_mut().rice = rice.into();
            app.settings_changed();
            app.wear();
        }));
        window.on_save_hotkey(self.with(|app, keys: SharedString| app.save_hotkey(&keys)));
        window.on_quit(self.then(App::quit));
    }

    pub(super) fn target(&self) -> Target {
        let settings = self.settings.borrow();
        Target {
            provider: settings.provider,
            model: settings.model().to_owned(),
            key: self.key.borrow().clone(),
            endpoint: settings.endpoint().map(str::to_owned),
        }
    }

    pub(super) fn load_key(&self) {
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
        self.later(async move { target.models().await }, move |app, answer| {
            if app.models_asked.get() != id {
                return;
            }
            let note = match answer {
                Ok(models) => {
                    let note = if models.is_empty() { "Nenhum modelo instalado." } else { "" };
                    app.models.replace(models);
                    note.to_owned()
                }
                Err(error) => error.to_string(),
            };
            app.models_note.replace(note);
            app.show_settings();
        });
    }

    pub(super) fn settings_changed(self: &Rc<Self>) {
        self.show_settings();
        // Once, after the last of a burst of changes (a model's name being typed).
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
