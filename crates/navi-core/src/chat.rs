//! One request to a provider, and its answer piece by piece. `agent` makes a whole answer of these.

use std::time::Duration;

use futures::StreamExt;
use genai::adapter::AdapterKind;
use genai::chat::{
    CacheControl, ChatMessage, ChatOptions, ChatRequest, ChatRole, ChatStreamEvent, MessageContent, StopReason, Tool,
    ToolCall,
};
use genai::resolver::{AuthData, Endpoint, ProviderConfig, ServiceTargetResolver};
use genai::{Client, Headers, ServiceTarget};
use serde_json::json;

use crate::provider::Provider;

/// No sign of life for this long is a lost connection (a model may think for a while, but not in silence
/// for longer than this).
const SILENCE: Duration = Duration::from_secs(120);

/// Claude's newer models tie what they thought to all that came before it, and refuse the conversation
/// with these words once that changes (a search brought new tools, a server connected).
const STALE_THOUGHTS: &str = "The block is bound to a different conversation";
const FORGET_THEM: &str = "thinking-binding-controls-2026-08-01";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    pub provider: Provider,
    pub model: String,
    /// Who takes over when it is hard, or when the first one cannot answer now.
    pub strong: Option<String>,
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
    /// It kept using tools without getting to an end.
    TooManyRounds,
    /// The person made a sign to stop while a tool ran.
    Stopped,
}

/// One answer of the model: words, tools it wants used, or both.
pub(crate) struct Step {
    pub ending: Ending,
    /// All of it, as the provider needs it back.
    pub message: ChatMessage,
    pub calls: Vec<ToolCall>,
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
    #[error("O uso grátis desta IA acabou por hoje e volta amanhã. Até lá, dá para escolher outra nos ajustes.")]
    FreeDayOver,
    #[error("O uso grátis tem limite por minuto. Espere um minuto e tente de novo.")]
    FreeMinuteOver,
    #[error("O modelo “{0}” não vê imagens. Pergunte sem a imagem, ou escolha outro nos ajustes.")]
    Blind(String),
    #[error("{} está com problemas agora. Tente de novo.", .0.name())]
    ProviderDown(Provider),
    #[error("Não consegui falar com {}. Confira a internet.", .0.name())]
    Offline(Provider),
    #[error("O Ollama não está rodando neste computador.")]
    OllamaOff,
    #[error("{0}")]
    Other(String),
}

impl ChatError {
    /// Another model of the same provider may still answer.
    pub(crate) fn is_of_the_model(&self) -> bool {
        matches!(
            self,
            Self::Busy | Self::FreeDayOver | Self::FreeMinuteOver | Self::UnknownModel(_) | Self::ProviderDown(_)
        )
    }
}

impl Target {
    pub(crate) fn client(&self) -> Result<Client, ChatError> {
        if self.model.trim().is_empty() {
            return Err(ChatError::NoModel);
        }
        self.any_client()
    }

    fn any_client(&self) -> Result<Client, ChatError> {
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
        let client = self.any_client()?;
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

    /// Asks, and calls `piece` with each piece of the words. Dropping the future stops the request.
    /// `forgetful` is kept for the next step: the thoughts that no longer fit are left out from then on.
    pub(crate) async fn step(
        &self,
        client: &Client,
        messages: &[ChatMessage],
        system: &str,
        tools: &[Tool],
        forgetful: &mut bool,
        piece: impl Fn(String),
    ) -> Result<Step, ChatError> {
        let first = self.attempt(client, messages, system, tools, *forgetful, &piece).await;
        match first {
            Err(Failed::StaleThoughts(_)) if !*forgetful => {
                *forgetful = true;
                self.attempt(client, messages, system, tools, true, &piece).await
            }
            first => first,
        }
        .map_err(Failed::told)
    }

    async fn attempt(
        &self,
        client: &Client,
        messages: &[ChatMessage],
        system: &str,
        tools: &[Tool],
        forgetful: bool,
        piece: &impl Fn(String),
    ) -> Result<Step, Failed> {
        let mut messages = messages.to_vec();
        let mut request = if self.provider == Provider::Claude {
            keep_for_later(&mut messages);
            messages.insert(0, ChatMessage::system(system).with_options(CacheControl::Ephemeral));
            ChatRequest::from_messages(messages)
        } else {
            ChatRequest::from_messages(messages).with_system(system)
        };
        if !tools.is_empty() {
            request = request.with_tools(tools.to_vec());
        }
        // What it thought goes back with the tools' answers: some providers ask for it.
        let mut options = ChatOptions::default()
            .with_capture_content(true)
            .with_capture_tool_calls(true)
            .with_capture_reasoning_content(true);
        if forgetful {
            options =
                options.with_extra_headers(Headers::from(("anthropic-beta", FORGET_THEM))).with_extra_body(json!({
                    "thinking": { "type": "adaptive", "block_binding": { "prefix_mismatch_behavior": "drop_block" } }
                }));
        }
        let opening = client.exec_chat_stream(self.model.trim(), request, Some(&options));
        let mut stream = within_silence(self.provider, opening).await?.map_err(|error| self.failed(&error))?.stream;

        while let Some(event) = within_silence(self.provider, stream.next()).await? {
            match event.map_err(|error| self.failed(&error))? {
                ChatStreamEvent::Chunk(chunk) => piece(chunk.content),
                ChatStreamEvent::End(end) => {
                    let ending = match end.captured_stop_reason {
                        Some(StopReason::MaxTokens(_)) => Ending::Cut,
                        Some(StopReason::ContentFilter(_)) => Ending::Filtered,
                        _ => Ending::Whole,
                    };
                    let content = end.captured_content.unwrap_or_else(|| MessageContent::from_text(""));
                    let calls = content.tool_calls().into_iter().cloned().collect();
                    return Ok(Step { ending, message: ChatMessage::assistant(content), calls });
                }
                _ => {}
            }
        }
        // The connection closed before the provider said it had finished.
        Err(ChatError::Offline(self.provider).into())
    }

    fn failed(&self, error: &genai::Error) -> Failed {
        let told = self.explain(error);
        if self.provider == Provider::Claude && error.to_string().contains(STALE_THOUGHTS) {
            Failed::StaleThoughts(told)
        } else {
            Failed::Told(told)
        }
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
            Some(429) if body.contains("FreeTier") || body.contains("free_tier") => {
                if body.contains("PerDay") {
                    ChatError::FreeDayOver
                } else {
                    ChatError::FreeMinuteOver
                }
            }
            Some(429) => ChatError::Busy,
            Some(400..500) if says_blind(&body) => ChatError::Blind(self.model.clone()),
            Some(500..) => ChatError::ProviderDown(self.provider),
            Some(code) => {
                ChatError::Other(format!("{} respondeu com erro {code}: {}", self.provider.name(), message_in(&body)))
            }
        }
    }
}

/// What a model can take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Abilities {
    pub pictures: bool,
    pub tools: bool,
}

impl Default for Abilities {
    fn default() -> Self {
        Self { pictures: true, tools: true }
    }
}

impl Target {
    /// What the model can take, as far as its provider says. The three in the cloud take both.
    pub async fn abilities(&self) -> Abilities {
        if self.provider != Provider::Ollama || self.model.is_empty() {
            return Abilities::default();
        }
        let place = self.endpoint.as_deref().unwrap_or("http://localhost:11434").trim().trim_end_matches('/');
        let place = place.trim_end_matches("/v1");
        let asked = reqwest::Client::new()
            .post(format!("{place}/api/show"))
            .timeout(Duration::from_secs(5))
            .header("content-type", "application/json")
            .body(json!({"model": self.model.trim()}).to_string());
        let answer = async { asked.send().await?.text().await }.await.unwrap_or_default();
        let json: serde_json::Value = serde_json::from_str(&answer).unwrap_or_default();
        // An older Ollama does not say: then it is found out by trying.
        let Some(able) = json.get("capabilities").and_then(serde_json::Value::as_array) else {
            return Abilities::default();
        };
        let has = |what: &str| able.iter().any(|ability| ability == what);
        Abilities { pictures: has("vision"), tools: has("tools") }
    }
}

fn says_blind(body: &str) -> bool {
    let body = body.to_lowercase();
    ["image", "vision", "multimodal"].iter().any(|word| body.contains(word))
        && ["not support", "unsupported", "does not accept", "missing"].iter().any(|word| body.contains(word))
}

/// Why an attempt did not work.
enum Failed {
    /// Another one, without the old thoughts, will.
    StaleThoughts(ChatError),
    Told(ChatError),
}

impl Failed {
    fn told(self) -> ChatError {
        match self {
            Self::StaleThoughts(error) | Self::Told(error) => error,
        }
    }
}

impl From<ChatError> for Failed {
    fn from(error: ChatError) -> Self {
        Self::Told(error)
    }
}

/// Claude keeps what it has read up to each mark for five minutes, and reading it again costs a
/// twentieth. The marks: where the last request ended, which is there to be read, and where this one does.
fn keep_for_later(messages: &mut [ChatMessage]) {
    let before =
        messages.iter().rposition(|message| message.role == ChatRole::Assistant).and_then(|at| at.checked_sub(1));
    for at in [before, messages.len().checked_sub(1)].into_iter().flatten() {
        messages[at].options = Some(CacheControl::Ephemeral.into());
    }
}

async fn within_silence<T>(provider: Provider, wait: impl Future<Output = T>) -> Result<T, ChatError> {
    tokio::time::timeout(SILENCE, wait).await.map_err(|_| ChatError::Offline(provider))
}

/// The provider's own words in an error's JSON, or the beginning of whatever it sent.
fn message_in(body: &str) -> String {
    let json: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let message = json.as_ref().and_then(|json| {
        json.pointer("/error/message").or_else(|| json.pointer("/message")).or_else(|| json.pointer("/error"))
    });
    short(message.and_then(serde_json::Value::as_str).unwrap_or(body))
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 200 { line } else { line.chars().take(200).chain(['…']).collect() }
}
