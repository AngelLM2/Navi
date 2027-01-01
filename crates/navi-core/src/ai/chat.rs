//! One request to a provider, and its answer piece by piece. `agent` makes a whole answer of these.

use std::time::Duration;

use futures::StreamExt;
use genai::adapter::AdapterKind;
use genai::chat::{
    CacheControl, ChatMessage, ChatOptions, ChatRequest, ChatRole, ChatStreamEvent, ContentPart, MessageContent,
    ReasoningEffort, StopReason, Tool, ToolCall,
};
use genai::resolver::{AuthData, Endpoint, ProviderConfig, ServiceTargetResolver};
use genai::{Client, Headers, ServiceTarget};
use serde_json::{Value, json};

use crate::ai::companies::Proof;
use crate::ai::pace::Pace;
use crate::ai::program::{Plan, Program};
use crate::ai::provider::Provider;

/// No sign of life for this long is a lost connection (a model may think for a while, but not in silence
/// for longer than this).
const SILENCE: Duration = Duration::from_secs(120);
/// For a page, and not an answer.
const PATIENCE: Duration = Duration::from_secs(20);
const NEW_KEY_TRIES: usize = 7;
const NEW_KEY_WAIT: Duration = Duration::from_secs(10);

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
    /// By the person's plan, in the program for it, and not by a key.
    pub plan: Option<Plan>,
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
    /// What it cost, in tokens: read and written.
    pub tokens: [u64; 2],
}

/// What went wrong, in what the person can do about it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChatError {
    #[error("Falta a chave de {}.", .0.name())]
    NoKey(Provider),
    #[error("Escolha um modelo.")]
    NoModel,
    #[error("Falta o endereço.")]
    NoPlace,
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
    #[error("{0}")]
    Wait(Pace),
    #[error("O modelo “{0}” não vê imagens. Pergunte sem a imagem, ou escolha outro nos ajustes.")]
    Blind(String),
    #[error("{} está com problemas agora. Tente de novo.", .0.name())]
    ProviderDown(Provider),
    #[error("{} não respondeu. Confira a sua internet.", .0.name())]
    Offline(Provider),
    #[error("O Ollama não está rodando neste computador.")]
    OllamaOff,
    #[error("Sua conta de API de {} está sem créditos.", .0.name())]
    NoCredit(Provider),
    #[error("O limite do seu {} acabou.{said}", .program.plan())]
    PlanOver { program: Program, said: String },
    #[error("Entre na sua conta no {}: abra um terminal e rode “{}”. Depois tente de novo.", .0.name(), .0.sign_in())]
    SignedOut(Program),
    #[error("Não achei o {} neste computador. Instale e entre na sua conta nele, e o Navi usa o seu {}.", .0.name(), .0.plan())]
    NoProgram(Program),
    #[error("{0}")]
    Other(String),
}

impl ChatError {
    /// It will not answer again so soon, but another AI may. One that is only busy is not over.
    pub fn is_over(&self) -> bool {
        let is_long = |pace: &Pace| pace.wait > Duration::from_secs(300);
        matches!(self, Self::FreeDayOver | Self::PlanOver { .. } | Self::NoCredit(_))
            || matches!(self, Self::Wait(pace) if is_long(pace))
    }

    /// Another model of the same provider may still answer.
    pub(crate) fn is_of_the_model(&self) -> bool {
        matches!(
            self,
            Self::Busy
                | Self::FreeDayOver
                | Self::FreeMinuteOver
                | Self::Wait(_)
                | Self::UnknownModel(_)
                | Self::ProviderDown(_)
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
        if self.provider == Provider::Address && self.endpoint.is_none() {
            return Err(ChatError::NoPlace);
        }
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
        let address = self.endpoint.as_deref().or(self.provider.address())?.trim().trim_end_matches('/');
        Some(Endpoint::from_owned(format!("{address}/")))
    }

    /// OpenAI's newer models take tools only in its newer API; the servers that imitate it (LM Studio,
    /// OpenRouter) all know the older one.
    fn adapter(&self) -> AdapterKind {
        if self.provider == Provider::OpenAi && self.endpoint.is_none() {
            AdapterKind::OpenAIResp
        } else {
            self.provider.adapter()
        }
    }

    /// The models this key can use, from the provider itself. That there is a list says that the key works.
    pub async fn models(&self) -> Result<Vec<String>, ChatError> {
        let client = self.any_client()?;
        let mut models = match self.provider.proof() {
            Proof::Page(page) if self.endpoint.is_none() => {
                let about_the_key = self.page(page, None).await?;
                let list = self.page(&self.at("models"), None).await?;
                with_tools(self.provider, &list, about_the_key["data"]["is_free_tier"] == true)
            }
            Proof::Answer if self.endpoint.is_none() => {
                let list = self.page(&self.at("models"), None).await?;
                self.is_answered().await?;
                with_tools(self.provider, &list, false)
            }
            _ => {
                let auth = AuthData::Key(self.key.clone().unwrap_or_else(|| "none".to_owned()));
                let config = match self.address() {
                    Some(address) => ProviderConfig::from((address, auth)),
                    None => ProviderConfig::from(auth),
                };
                client.all_model_names(self.adapter(), config).await.map_err(|error| self.explain(&error))?
            }
        };
        models.sort_unstable();
        models.dedup();
        Ok(models)
    }

    /// The same, for a key that may have been made just now: Google's take up to a minute to begin to work,
    /// and until then they are refused.
    pub async fn try_out(&self) -> Result<Vec<String>, ChatError> {
        let new = self.provider == Provider::Gemini && self.key.as_ref().is_some_and(|key| key.starts_with("AQ."));
        for _ in 0..if new { NEW_KEY_TRIES } else { 0 } {
            match self.models().await {
                Err(ChatError::BadKey(_)) => tokio::time::sleep(NEW_KEY_WAIT).await,
                answer => return answer,
            }
        }
        self.models().await
    }

    fn at(&self, what: &str) -> String {
        format!("{}{what}", self.address().map(|address| address.base_url().to_owned()).unwrap_or_default())
    }

    /// What is at a page of the provider's own, with the key; `asked` is sent to it.
    async fn page(&self, page: &str, asked: Option<Value>) -> Result<Value, ChatError> {
        let web = reqwest::Client::new();
        let request = match asked {
            Some(asked) => web.post(page).header("content-type", "application/json").body(asked.to_string()),
            None => web.get(page),
        };
        let key = self.key.as_deref().unwrap_or("none");
        let sent = request.header("authorization", format!("Bearer {key}")).timeout(PATIENCE).send();
        let answer = sent.await.map_err(|_| self.means(None, ""))?;
        let status = answer.status();
        let body = answer.text().await.map_err(|_| self.means(None, ""))?;
        if !status.is_success() {
            return Err(self.means(Some(status.as_u16()), &body));
        }
        serde_json::from_str(&body).map_err(|_| self.means(Some(status.as_u16()), &body))
    }

    /// The smallest question there is. Only a refused key counts: the model may be sleeping, or gone.
    async fn is_answered(&self) -> Result<(), ChatError> {
        let model = self.provider.pair(&[]).map(|pair| pair.light).unwrap_or_default();
        let asked = json!({"model": model, "messages": [{"role": "user", "content": "1"}], "max_tokens": 1});
        match self.page(&self.at("chat/completions"), Some(asked)).await {
            Err(error @ ChatError::BadKey(_)) => Err(error),
            _ => Ok(()),
        }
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
            .with_capture_reasoning_content(true)
            .with_capture_usage(true);
        // The light one answers small questions: thinking long about them costs more than all the rest.
        if self.model.contains("gpt-oss") && self.strong.as_ref() != Some(&self.model) {
            options = options.with_reasoning_effort(ReasoningEffort::Low);
        }
        if self.adapter() == AdapterKind::OpenAIResp {
            options = for_openai(options);
        }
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
                    let tokens = |count: Option<i32>| count.and_then(|count| u64::try_from(count).ok()).unwrap_or(0);
                    let tokens = end
                        .captured_usage
                        .map_or([0; 2], |usage| [tokens(usage.prompt_tokens), tokens(usage.completion_tokens)]);
                    return Ok(Step { ending, message: ChatMessage::assistant(content), calls, tokens });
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
        let after = error.headers().and_then(|headers| headers.get("retry-after")?.to_str().ok()?.parse().ok());
        let pace = Pace::read(&body, after.map(Duration::from_secs));
        match (self.means(status, &body), pace) {
            (ChatError::Busy | ChatError::FreeMinuteOver, Some(pace)) => ChatError::Wait(pace),
            (_, Some(pace)) if status == Some(413) => ChatError::Wait(pace),
            (told, _) => told,
        }
    }

    /// What an error of the provider's means for the person; without a number, it was not reached.
    fn means(&self, status: Option<u16>, body: &str) -> ChatError {
        match status {
            None if self.provider == Provider::Ollama => ChatError::OllamaOff,
            None => ChatError::Offline(self.provider),
            // Each says it in its own way, and not all of them with the same number.
            Some(400..=429)
                if ["insufficient_quota", "credit balance is too low"].iter().any(|it| body.contains(it)) =>
            {
                ChatError::NoCredit(self.provider)
            }
            Some(401 | 403) => ChatError::BadKey(self.provider),
            // Gemini and Grok answer 400 to a wrong key.
            Some(400) if ["API_KEY_INVALID", "Incorrect API key"].iter().any(|it| body.contains(it)) => {
                ChatError::BadKey(self.provider)
            }
            Some(404) => ChatError::UnknownModel(self.model.clone()),
            Some(429) if body.contains("FreeTier") || body.contains("free_tier") => {
                if body.contains("PerDay") {
                    ChatError::FreeDayOver
                } else {
                    ChatError::FreeMinuteOver
                }
            }
            Some(429) => ChatError::Busy,
            Some(400..500) if says_blind(body) => ChatError::Blind(self.model.clone()),
            Some(500..) => ChatError::ProviderDown(self.provider),
            Some(code) => {
                ChatError::Other(format!("{} respondeu com erro {code}: {}", self.provider.name(), message_in(body)))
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
        let json: Value = serde_json::from_str(&answer).unwrap_or_default();
        // An older Ollama does not say: then it is found out by trying.
        let Some(able) = json.get("capabilities").and_then(Value::as_array) else {
            return Abilities::default();
        };
        let has = |what: &str| able.iter().any(|ability| ability == what);
        Abilities { pictures: has("vision"), tools: has("tools") }
    }
}

/// The names in a list that says what each model takes. Of the hundreds that some gather, only what can use
/// tools; and at OpenRouter, the names that always lead to the newest, and the free ones.
fn with_tools(provider: Provider, list: &Value, only_free: bool) -> Vec<String> {
    let name = |model: &Value| model["id"].as_str().map(str::to_owned);
    let every = |list: &Value| list["data"].as_array().cloned().unwrap_or_default();
    let fits = |model: &Value| match provider {
        Provider::OpenRouter => {
            let name = model["id"].as_str().unwrap_or_default();
            let tools = model["supported_parameters"].as_array().is_some_and(|all| all.iter().any(|it| it == "tools"));
            let free = name.ends_with(":free");
            tools && (free || !only_free && name.starts_with('~') && !name.contains(':'))
        }
        Provider::HuggingFace => {
            model["providers"].as_array().is_some_and(|all| all.iter().any(|it| it["supports_tools"] == true))
        }
        _ => true,
    };
    every(list).iter().filter(|model| fits(model)).filter_map(name).collect()
}

fn says_blind(body: &str) -> bool {
    let body = body.to_lowercase();
    ["image", "vision", "multimodal"].iter().any(|word| body.contains(word))
        && ["not support", "unsupported", "does not accept", "missing"].iter().any(|word| body.contains(word))
}

/// Without a name for the cache, the library turns OpenAI's own off. And a summary of what it thought,
/// which nobody reads here, is refused to accounts that were not verified.
fn for_openai(options: ChatOptions) -> ChatOptions {
    options.with_prompt_cache_key("navi").with_extra_body(json!({"reasoning": {"summary": null}}))
}

/// Takes out what a model thought, which is only for that model: another provider refuses it.
pub(crate) fn without_thoughts(message: &ChatMessage) -> ChatMessage {
    let mut message = message.clone();
    let parts = std::mem::take(&mut message.content).into_parts().into_iter().filter_map(|part| match part {
        ContentPart::ThoughtSignature(_) | ContentPart::ReasoningContent(_) | ContentPart::Custom(_) => None,
        ContentPart::ToolCall(mut call) => {
            call.thought_signatures = None;
            Some(ContentPart::ToolCall(call))
        }
        part => Some(part),
    });
    message.content = parts.collect();
    message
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
    let json: Option<Value> = serde_json::from_str(body).ok();
    let message = json.as_ref().and_then(|json| {
        json.pointer("/error/message").or_else(|| json.pointer("/message")).or_else(|| json.pointer("/error"))
    });
    short(message.and_then(Value::as_str).unwrap_or(body))
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 200 { line } else { line.chars().take(200).chain(['…']).collect() }
}

#[cfg(test)]
mod tests {
    use genai::chat::ToolResponse;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    /// OpenAI's newer API, on this computer: one answer for each request.
    async fn openai(answers: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<(String, Value)>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = format!("http://{}/v1/", listener.local_addr().expect("its address"));
        let asked = tokio::spawn(async move {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut socket, _) = listener.accept().await.expect("a request");
                let mut request = Vec::new();
                let mut buffer = [0; 65_536];
                let whole = loop {
                    let read = socket.read(&mut buffer).await.expect("read");
                    request.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n")
                        && let Ok(body) = serde_json::from_str::<Value>(body)
                    {
                        break (head.to_owned(), body);
                    }
                    assert!(read > 0, "the request was cut");
                };
                asked.push(whole);
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
                socket.write_all(format!("{head}{answer}").as_bytes()).await.expect("answered");
                socket.shutdown().await.expect("closed");
            }
            asked
        });
        (address, asked)
    }

    fn events(events: &[Value]) -> String {
        events
            .iter()
            .map(|event| format!("event: {}\ndata: {event}\n\n", event["type"].as_str().unwrap_or("")))
            .collect()
    }

    #[test]
    fn of_a_list_of_hundreds_only_what_serves_is_shown() {
        let model = |id: &str, takes: &[&str]| json!({"id": id, "supported_parameters": takes});
        let list = json!({"data": [
            model("~z-ai/glm-latest", &["tools"]), model("~z-ai/glm-latest:free", &["tools"]), model("a/b:free", &[]),
            model("~z-ai/glm-latest:tee", &["tools"]), model("~x/sem-ferramenta-latest", &["seed"]), model("a/antigo-1", &["tools"]),
        ]});
        assert_eq!(with_tools(Provider::OpenRouter, &list, false), ["~z-ai/glm-latest", "~z-ai/glm-latest:free"]);
        assert_eq!(with_tools(Provider::OpenRouter, &list, true), ["~z-ai/glm-latest:free"]);
        let list = json!({"data": [
            {"id": "a", "providers": [{"supports_tools": false}, {"supports_tools": true}]}, {"id": "b", "providers": [{}]},
        ]});
        assert_eq!(with_tools(Provider::HuggingFace, &list, false), ["a"]);
    }

    #[tokio::test]
    async fn openai_uses_tools_in_its_newer_api() {
        let done = |output: Value| json!({"type": "response.completed", "response": {"id": "r", "model": "m", "status": "completed", "output": output}});
        let thought = json!({"type": "reasoning", "id": "rs", "encrypted_content": "cifrado", "summary": []});
        let call =
            json!({"type": "function_call", "id": "fc", "call_id": "c1", "name": "casa__olhar", "arguments": "{}"});
        let first = events(&[
            json!({"type": "response.output_item.done", "output_index": 0, "item": thought}),
            json!({"type": "response.output_item.added", "output_index": 1, "item": call}),
            json!({"type": "response.output_item.done", "output_index": 1, "item": call}),
            done(json!([thought, call])),
        ]);
        let second = events(&[
            json!({"type": "response.output_text.delta", "output_index": 0, "content_index": 0, "delta": "Vi."}),
            done(json!([])),
        ]);
        let (address, asked) = openai(vec![first, second]).await;
        let target = Target {
            provider: Provider::OpenAi,
            model: "gpt-6-luna".into(),
            key: Some("k".into()),
            ..Target::default()
        };
        assert_eq!(target.adapter(), AdapterKind::OpenAIResp);
        let imitation = Target { endpoint: Some("http://localhost:1234/v1".into()), ..target.clone() };
        assert_eq!(imitation.adapter(), AdapterKind::OpenAI, "the ones that imitate it know the older one");

        let resolver = ServiceTargetResolver::from_resolver_fn(
            move |mut target: ServiceTarget| -> Result<ServiceTarget, genai::resolver::Error> {
                target.endpoint = Endpoint::from_owned(address.clone());
                target.auth = AuthData::Key("k".into());
                Ok(target)
            },
        );
        let client = Client::builder()
            .with_adapter_kind(target.adapter())
            .with_service_target_resolver(resolver)
            .build()
            .expect("a client");
        let mut messages = vec![ChatMessage::user("olhe")];
        let tools = [Tool::new("casa__olhar").with_schema(json!({"type": "object", "properties": {}}))];
        let step = target.step(&client, &messages, "Você é o Navi", &tools, &mut false, |_| {}).await;
        let step = step.map_err(|error| error.to_string()).unwrap_or_else(|why| panic!("{why}"));
        assert_eq!(step.calls.len(), 1);
        messages.push(step.message);
        messages.push(ChatMessage::tool(MessageContent::from(ToolResponse::new("c1", "um gato"))));
        let step = target.step(&client, &messages, "Você é o Navi", &tools, &mut false, |_| {}).await;
        assert!(step.is_ok_and(|step| step.calls.is_empty()));

        let asked = asked.await.expect("asked");
        assert!(asked[0].0.starts_with("POST /v1/responses "), "{}", asked[0].0);
        let body = &asked[1].1;
        assert_eq!((&body["prompt_cache_key"], &body["store"]), (&json!("navi"), &json!(false)), "{body}");
        assert_eq!(body["reasoning"], json!({"summary": null}));
        let input = body["input"].to_string();
        for part in ["cifrado", "function_call_output", "um gato", "c1"] {
            assert!(input.contains(part), "{part}: {input}");
        }
        assert!(!serde_json::to_string(&without_thoughts(&messages[1])).expect("json").contains("cifrado"));
    }
}
