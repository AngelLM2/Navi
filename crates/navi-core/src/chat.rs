//! Asks a provider and hands over the answer piece by piece.

use std::time::Duration;

use futures::StreamExt;
use genai::adapter::AdapterKind;
use genai::chat::{ChatMessage, ChatOptions, ChatRequest, ChatStreamEvent, StopReason};
use genai::resolver::{AuthData, Endpoint, ProviderConfig, ServiceTargetResolver};
use genai::{Client, ServiceTarget};

use crate::conversation::{Role, Turn};
use crate::provider::Provider;

/// No sign of life for this long is a lost connection (a model may think for a while, but not in silence
/// for longer than this).
const SILENCE: Duration = Duration::from_secs(120);

const SYSTEM: &str = "You are Navi, an assistant in a small floating window on the person's computer. \
Answer in the language of the question. Be brief and direct: the window is small. \
Use markdown only when it helps, and put code and commands in fenced blocks. \
You cannot see the screen, open apps or change anything on this computer yet; say so when asked to.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub provider: Provider,
    pub model: String,
    pub key: Option<String>,
    /// Another address for the provider, up to its version (`http://localhost:1234/v1/`).
    pub endpoint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Whole,
    /// It reached the model's limit.
    Cut,
    /// The provider's safety stopped it.
    Filtered,
}

/// What went wrong, in what the person can do about it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    #[error("Falta a chave de {}.", .0.name())]
    NoKey(Provider),
    #[error("Escolha um modelo.")]
    NoModel,
    #[error("{} recusou a chave.", .0.name())]
    BadKey(Provider),
    #[error("O modelo “{0}” não existe ou sua conta não tem acesso a ele.")]
    UnknownModel(String),
    #[error("Limite de uso atingido. Espere um pouco e tente de novo.")]
    Busy,
    #[error("{} está com problemas agora. Tente de novo.", .0.name())]
    ProviderDown(Provider),
    #[error("Não consegui falar com {}. Confira a internet.", .0.name())]
    Offline(Provider),
    #[error("O Ollama não está rodando neste computador.")]
    OllamaOff,
    #[error("{0}")]
    Other(String),
}

impl Target {
    fn client(&self) -> Result<Client, ChatError> {
        let auth = match (&self.key, self.provider.needs_key()) {
            (Some(key), _) => AuthData::Key(key.clone()),
            // A server of the person's own (LM Studio) usually wants none.
            (None, true) if self.endpoint.is_none() => return Err(ChatError::NoKey(self.provider)),
            (None, _) => AuthData::Key("none".to_owned()),
        };
        let endpoint = self.address();
        let resolver = ServiceTargetResolver::from_resolver_fn(
            move |mut target: ServiceTarget| -> Result<ServiceTarget, genai::resolver::Error> {
                target.auth = auth.clone();
                if let Some(endpoint) = &endpoint {
                    target.endpoint = endpoint.clone();
                }
                Ok(target)
            },
        );
        Client::builder()
            .with_adapter_kind(self.adapter())
            .with_service_target_resolver(resolver)
            .build()
            .map_err(|error| self.explain(&error))
    }

    fn address(&self) -> Option<Endpoint> {
        let address = self.endpoint.as_deref()?.trim().trim_end_matches('/');
        Some(Endpoint::from_owned(format!("{address}/")))
    }

    fn adapter(&self) -> AdapterKind {
        self.provider.adapter()
    }

    /// The models this key can use, from the provider itself.
    pub async fn models(&self) -> Result<Vec<String>, ChatError> {
        let client = self.client()?;
        let auth = AuthData::Key(self.key.clone().unwrap_or_else(|| "none".to_owned()));
        let config = match self.address() {
            Some(address) => ProviderConfig::from((address, auth)),
            None => ProviderConfig::from(auth),
        };
        let mut models = client.all_model_names(self.adapter(), config).await.map_err(|error| self.explain(&error))?;
        models.sort_unstable();
        models.dedup();
        Ok(models)
    }

    /// Asks, and calls `piece` with each piece of the answer. Dropping the future stops the request.
    pub async fn ask(&self, history: &[Turn], mut piece: impl FnMut(String)) -> Result<Ending, ChatError> {
        if self.model.trim().is_empty() {
            return Err(ChatError::NoModel);
        }
        let client = self.client()?;
        let messages = history
            .iter()
            .map(|turn| match turn.role {
                Role::Person => ChatMessage::user(turn.text.clone()),
                Role::Navi => ChatMessage::assistant(turn.text.clone()),
            })
            .collect();
        let request = ChatRequest::from_messages(messages).with_system(SYSTEM);
        let options = ChatOptions::default();
        let opening = client.exec_chat_stream(self.model.trim(), request, Some(&options));
        let mut stream = within_silence(self.provider, opening).await?.map_err(|error| self.explain(&error))?.stream;

        while let Some(event) = within_silence(self.provider, stream.next()).await? {
            match event.map_err(|error| self.explain(&error))? {
                ChatStreamEvent::Chunk(chunk) => piece(chunk.content),
                ChatStreamEvent::End(end) => {
                    return Ok(match end.captured_stop_reason {
                        Some(StopReason::MaxTokens(_)) => Ending::Cut,
                        Some(StopReason::ContentFilter(_)) => Ending::Filtered,
                        _ => Ending::Whole,
                    });
                }
                _ => {}
            }
        }
        // The connection closed before the provider said it had finished.
        Err(ChatError::Offline(self.provider))
    }

    fn explain(&self, error: &genai::Error) -> ChatError {
        let (status, body) = match error {
            genai::Error::HttpError { status, body, .. } => (Some(status.as_u16()), body.clone()),
            genai::Error::WebAdapterCall { webc_error, .. } | genai::Error::WebModelCall { webc_error, .. } => {
                match webc_error {
                    genai::webc::Error::ResponseFailedStatus { status, body, .. } => {
                        (Some(status.as_u16()), body.clone())
                    }
                    genai::webc::Error::Reqwest(_) => (None, String::new()),
                    other => return ChatError::Other(short(&other.to_string())),
                }
            }
            // While streaming, what the provider answered comes inside this one.
            genai::Error::WebStream { error, .. } => match error.downcast_ref::<genai::Error>() {
                Some(inner) => return self.explain(inner),
                None => (None, String::new()),
            },
            // The answer had begun, and the provider sent an error in it.
            genai::Error::ChatResponse { body, .. } if body.to_string().contains("overloaded") => {
                return ChatError::ProviderDown(self.provider);
            }
            genai::Error::ChatResponse { body, .. } => return ChatError::Other(message_in(&body.to_string())),
            other => return ChatError::Other(short(&other.to_string())),
        };
        match status {
            None if self.provider == Provider::Ollama => ChatError::OllamaOff,
            None => ChatError::Offline(self.provider),
            Some(401 | 403) => ChatError::BadKey(self.provider),
            // Gemini answers 400 to a wrong key.
            Some(400) if body.contains("API_KEY_INVALID") => ChatError::BadKey(self.provider),
            Some(404) => ChatError::UnknownModel(self.model.clone()),
            Some(429) => ChatError::Busy,
            Some(500..) => ChatError::ProviderDown(self.provider),
            Some(code) => {
                ChatError::Other(format!("{} respondeu com erro {code}: {}", self.provider.name(), message_in(&body)))
            }
        }
    }
}

async fn within_silence<T>(provider: Provider, wait: impl Future<Output = T>) -> Result<T, ChatError> {
    tokio::time::timeout(SILENCE, wait).await.map_err(|_| ChatError::Offline(provider))
}

/// The provider's own words in an error's JSON, or the beginning of whatever it sent.
fn message_in(body: &str) -> String {
    let json: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let message = json.as_ref().and_then(|json| json.pointer("/error/message").or_else(|| json.pointer("/message")));
    short(message.and_then(serde_json::Value::as_str).unwrap_or(body))
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 200 { line } else { line.chars().take(200).chain(['…']).collect() }
}
