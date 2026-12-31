//! The key of any company, in one field: whose it is, whether it works, and who is asked when it cannot be
//! told.

use std::rc::Rc;

use navi_core::ai::chat::{ChatError, Target};
use navi_core::ai::provider::Provider;
use navi_core::ai::whose::{self, Pasted};
use navi_core::data::secrets;
use slint::{ModelRc, SharedString, VecModel};

use super::App;
use crate::ui::OfferView;

/// What waits for something else of the person's.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Held {
    /// A key, until it is known whose it is.
    Key(String),
    /// An address that asks for a key.
    Address(String),
}

#[derive(Debug, Default)]
pub(super) struct Pasting {
    pub said: String,
    pub trouble: bool,
    pub testing: bool,
    held: Option<Held>,
    candidates: Vec<Provider>,
    /// What comes back of an earlier one is not about this one.
    turn: u64,
}

/// In the place of a company, the way to all the others.
const ANOTHER: &str = "outra";

impl Pasting {
    pub fn candidates(&self) -> ModelRc<OfferView> {
        let mut offers: Vec<OfferView> = self
            .candidates
            .iter()
            .map(|provider| OfferView { id: provider.id().into(), name: provider.name().into() })
            .collect();
        if !offers.is_empty() && offers.len() < 5 {
            offers.push(OfferView { id: ANOTHER.into(), name: "Outra".into() });
        }
        ModelRc::new(VecModel::from(offers))
    }
}

impl App {
    fn say_of_key(&self, said: impl Into<String>, trouble: bool) {
        {
            let mut pasting = self.minds.pasting.borrow_mut();
            pasting.said = said.into();
            pasting.trouble = trouble;
            pasting.testing = false;
            pasting.candidates.clear();
        }
        self.show_minds();
    }

    /// Nothing is being tried, and nothing is said of it.
    pub(super) fn forget_pasted(&self) {
        let turn = self.minds.pasting.borrow().turn + 1;
        self.minds.pasting.replace(Pasting { turn, ..Pasting::default() });
        self.window.set_pasted_key(SharedString::new());
    }

    pub(super) fn paste(self: &Rc<Self>, text: &str) {
        let held = self.minds.pasting.borrow().held.clone();
        self.forget_pasted();
        match (whose::read(text), held) {
            // The key of an address may be any word; but one that is surely of a company goes only there.
            (Pasted::OneOf(..) | Pasted::Not(_), Some(Held::Address(address))) if !text.trim().is_empty() => {
                self.try_out(Provider::Address, Some(text.trim().to_owned()), Some(address));
            }
            (Pasted::Not(why), _) => self.say_of_key(why, true),
            (Pasted::Key(provider, key), _) => self.try_out(provider, Some(key), None),
            (Pasted::Place(provider, address), _) => self.try_out(provider, None, Some(address)),
            (Pasted::OneOf(who, key), _) => {
                self.say_of_key("De qual empresa é essa chave? Mais de uma usa chaves com essa cara, e eu só envio a sua para a dona dela.", false);
                {
                    let mut pasting = self.minds.pasting.borrow_mut();
                    pasting.held = Some(Held::Key(key));
                    pasting.candidates = who;
                }
                self.show_minds();
            }
        }
    }

    /// The person says whose the key is.
    pub(super) fn choose_company(self: &Rc<Self>, id: &str) {
        if id == ANOTHER {
            self.minds.pasting.borrow_mut().candidates =
                Provider::ALL.into_iter().filter(|provider| provider.needs_key()).collect();
            return self.show_minds();
        }
        let held = self.minds.pasting.borrow().held.clone();
        if let (Some(provider), Some(Held::Key(key))) = (Provider::from_id(id), held) {
            self.forget_pasted();
            self.try_out(provider, Some(key), None);
        }
    }

    /// Asks the owner of the key whether it works, and nobody else.
    pub(super) fn try_out(self: &Rc<Self>, provider: Provider, key: Option<String>, address: Option<String>) {
        let name = provider.name();
        let saying = match (&address, &key) {
            (Some(address), _) => format!("Procurando uma IA em {address}…"),
            (None, None) => format!("Procurando o {name}…"),
            (None, Some(key)) if key.starts_with("AQ.") => {
                "É do Google. Chave nova pode levar até um minuto para valer: se ela não responder, tento de novo sozinho."
                    .to_owned()
            }
            (None, Some(_)) => format!("É uma chave {name}. Testando só lá…"),
        };
        self.say_of_key(saying, false);
        let turn = {
            let mut pasting = self.minds.pasting.borrow_mut();
            pasting.testing = true;
            pasting.turn += 1;
            pasting.turn
        };
        self.show_minds();
        let target = Target { provider, key: key.clone(), endpoint: address.clone(), ..Target::default() };
        self.later(async move { target.try_out().await }, move |app, tried| {
            if app.minds.pasting.borrow().turn == turn {
                app.tried(provider, key, address, tried);
            }
        });
    }

    pub(super) fn tried(
        self: &Rc<Self>,
        provider: Provider,
        key: Option<String>,
        address: Option<String>,
        tried: Result<Vec<String>, ChatError>,
    ) {
        let name = provider.name();
        let (models, but) = match tried {
            Ok(models) => (models, String::new()),
            Err(ChatError::BadKey(_)) => {
                let Some(address) = address.filter(|_| key.is_none()) else {
                    return self
                        .say_of_key(format!("{name} recusou essa chave. Confira se ela foi copiada inteira."), true);
                };
                self.say_of_key("Esse endereço pede uma chave. Cole a chave dele aqui em cima.", false);
                self.minds.pasting.borrow_mut().held = Some(Held::Address(address));
                return;
            }
            Err(ChatError::OllamaOff) => {
                return self.say_of_key(
                    "O Ollama não está rodando aqui. Instale pela página dele, abra, e tente de novo.",
                    true,
                );
            }
            Err(error) => match address {
                Some(address) => {
                    let said = format!("Nada respondeu em {address}. O programa de lá está aberto?");
                    return self.say_of_key(said, true);
                }
                // The key may be good: it stays, and the first question will tell.
                None => (Vec::new(), format!(" Mas não consegui testar agora: {error}")),
            },
        };
        let picks = provider.pair(&models).is_none();
        if picks && models.is_empty() {
            return self.say_of_key(format!("Achei: {name}. Mas não tem nenhum modelo lá ainda."), true);
        }
        // An address that answers without a key gets none: the one kept, if any, was of another place.
        let to_keep = key.as_deref().or(address.as_ref().map(|_| ""));
        if let Some(key) = to_keep
            && let Err(error) = secrets::save_key(provider, key)
        {
            return self.say_of_key(format!("Não consegui guardar a chave: {error}"), true);
        }
        {
            let mut settings = self.settings.borrow_mut();
            // It was tried at the company's own place, or at this address: it goes to no other.
            match &address {
                Some(address) => settings.endpoints.insert(provider, address.clone()),
                None => settings.endpoints.remove(&provider),
            };
            if picks {
                let model = settings.models.entry(provider).or_default();
                if !models.contains(model) {
                    model.clone_from(&models[0]);
                }
            } else if let Some(pair) = provider.pair(&models).filter(|_| !models.is_empty()) {
                settings.models.remove(&provider);
                settings.pairs.insert(provider, pair);
            }
            settings.team.insert(provider.id().to_owned());
        }
        self.minds.keys.borrow_mut().remove(&provider);
        self.minds.listed.replace((!models.is_empty()).then_some((provider, models)));
        let answers = !self.can_answer(self.answering()) || self.answering() == provider.id();
        if answers {
            self.answers_by(provider.id());
        } else {
            self.settings_changed();
        }
        let next = if answers { "Já é ela que responde." } else { "Clique em “Usar esta” para ela responder." };
        self.say_of_key(format!("{name}: ligada. {next}{but}"), false);
    }
}
