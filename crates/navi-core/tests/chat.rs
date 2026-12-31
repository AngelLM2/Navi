//! The whole way to a provider and back, against a small server on this computer.

use navi_core::ai::agent::{self, Event, Work};
use navi_core::ai::chat::{ChatError, Ending, Target};
use navi_core::ai::conversation::Conversation;
use navi_core::ai::provider::Provider;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Answers one request with `status` and `body`, and gives back what was asked.
async fn server(status: &'static str, kind: &'static str, body: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = format!("http://{}/v1", listener.local_addr().expect("its address"));
    let asked = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("a request");
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let read = socket.read(&mut buffer).await.expect("read");
            request.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&request);
            let length = text
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse::<usize>())
                })
                .and_then(Result::ok)
                .unwrap_or(0);
            if read == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, body)| body.len() >= length) {
                break;
            }
        }
        let head = format!("HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n");
        socket.write_all(head.as_bytes()).await.expect("head");
        socket.write_all(body.as_bytes()).await.expect("body");
        socket.shutdown().await.expect("closed");
        String::from_utf8_lossy(&request).into_owned()
    });
    (address, asked)
}

fn target(provider: Provider, address: &str) -> Target {
    Target {
        provider,
        model: "um-modelo".into(),
        key: Some("chave-de-teste".into()),
        endpoint: Some(address.into()),
        ..Target::default()
    }
}

async fn ask(target: &Target) -> (Result<Ending, ChatError>, String) {
    let mut conversation = Conversation::default();
    conversation.ask("oi?", Vec::new());
    let (events, mut news) = mpsc::unbounded_channel();
    let work = Work { target: target.clone(), messages: conversation.messages("m"), ..Work::default() };
    let answering = agent::answer(work, events).await;
    let mut answer = String::new();
    while let Some(event) = news.recv().await {
        if let Event::Piece(piece) = event {
            answer.push_str(&piece);
        }
    }
    (answering.map(|report| report.ending), answer)
}

const OPENAI: &str = concat!(
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"Olá\"}}]}\n\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\", tudo bem?\"}}]}\n\n",
    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
    "data: [DONE]\n\n",
);

const CLAUDE_CUT: &str = concat!(
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m\",\"type\":\"message\",\"role\":\"assistant\",\"content\":[],\"model\":\"x\",\"usage\":{\"input_tokens\":1,\"output_tokens\":1}}}\n\n",
    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Era uma vez\"}}\n\n",
    "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"},\"usage\":{\"output_tokens\":9}}\n\n",
    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
);

#[tokio::test]
async fn openai_streams_an_answer() {
    let (address, asked) = server("200 OK", "text/event-stream", OPENAI).await;
    let (ending, answer) = ask(&target(Provider::OpenAi, &address)).await;
    assert_eq!(ending, Ok(Ending::Whole));
    assert_eq!(answer, "Olá, tudo bem?");
    let asked = asked.await.expect("the request");
    assert!(asked.starts_with("POST /v1/chat/completions "), "{asked}");
    assert!(asked.to_lowercase().contains("authorization: bearer chave-de-teste"), "{asked}");
    assert!(asked.contains("um-modelo") && asked.contains("oi?"), "{asked}");
}

#[tokio::test]
async fn claude_streams_and_says_it_was_cut() {
    let (address, asked) = server("200 OK", "text/event-stream", CLAUDE_CUT).await;
    let (ending, answer) = ask(&target(Provider::Claude, &address)).await;
    assert_eq!(ending, Ok(Ending::Cut));
    assert_eq!(answer, "Era uma vez");
    let asked = asked.await.expect("the request");
    assert!(asked.starts_with("POST /v1/messages "), "{asked}");
    assert!(asked.to_lowercase().contains("x-api-key: chave-de-teste"), "{asked}");
}

#[tokio::test]
async fn an_answer_that_stops_halfway_is_an_error() {
    const HALF: &str = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Olá\"}}]}\n\n";
    let (address, _asked) = server("200 OK", "text/event-stream", HALF).await;
    let (ending, answer) = ask(&target(Provider::OpenAi, &address)).await;
    assert_eq!(answer, "Olá", "what came is kept");
    assert_eq!(ending, Err(ChatError::Offline(Provider::OpenAi)));
}

#[tokio::test]
async fn errors_say_what_to_do() {
    const JSON: &str = "application/json";
    const WHY: &str = "{\"error\":{\"message\":\"porque \\\"sim\\\"\"}}";
    let cases = [
        ("401 Unauthorized", WHY, ChatError::BadKey(Provider::OpenAi)),
        ("404 Not Found", WHY, ChatError::UnknownModel("um-modelo".into())),
        ("429 Too Many Requests", WHY, ChatError::Busy),
        ("503 Service Unavailable", "fora", ChatError::ProviderDown(Provider::OpenAi)),
        ("400 Bad Request", "{\"error\":{\"message\":\"API_KEY_INVALID\"}}", ChatError::BadKey(Provider::OpenAi)),
        ("400 Bad Request", "{\"error\":\"Incorrect API key provided\"}", ChatError::BadKey(Provider::OpenAi)),
        ("422 Unprocessable Entity", WHY, ChatError::Other("OpenAI respondeu com erro 422: porque \"sim\"".into())),
    ];
    for (status, body, expected) in cases {
        let (address, _asked) = server(status, JSON, body).await;
        assert_eq!(ask(&target(Provider::OpenAi, &address)).await.0, Err(expected), "{status}");
    }
}

#[tokio::test]
async fn nobody_listening_is_offline() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = format!("http://{}/v1/", listener.local_addr().expect("its address"));
    drop(listener);
    assert_eq!(ask(&target(Provider::Gemini, &address)).await.0, Err(ChatError::Offline(Provider::Gemini)));
    assert_eq!(ask(&target(Provider::Ollama, &address)).await.0, Err(ChatError::OllamaOff));
}

#[tokio::test]
async fn nothing_is_sent_without_a_key_or_a_model() {
    let mut target = Target { provider: Provider::Claude, model: "um-modelo".into(), ..Target::default() };
    assert_eq!(ask(&target).await.0, Err(ChatError::NoKey(Provider::Claude)));
    target.model = " ".into();
    assert_eq!(ask(&target).await.0, Err(ChatError::NoModel));
}

#[tokio::test]
async fn lists_the_models_of_the_provider() {
    const MODELS: &str =
        "{\"object\":\"list\",\"data\":[{\"id\":\"b\",\"object\":\"model\"},{\"id\":\"a\",\"object\":\"model\"}]}";
    let (address, asked) = server("200 OK", "application/json", MODELS).await;
    assert_eq!(target(Provider::OpenAi, &address).models().await, Ok(vec!["a".to_owned(), "b".to_owned()]));
    assert!(asked.await.expect("the request").starts_with("GET /v1/models "));
}

/// The real providers, with a key that is not one: `cargo test -p navi-core --test chat -- --ignored`.
#[tokio::test]
#[ignore = "it goes to the providers"]
async fn the_real_providers_are_where_they_should_be() {
    let all = Provider::ALL.into_iter().filter(|provider| provider.needs_key()).map(|provider| async move {
        let light = provider.pair(&[]).expect("known models").light;
        let target = Target { provider, model: light, key: Some("sk-nao-e-uma-chave".into()), ..Target::default() };
        ((ask(&target).await).0, target.models().await, provider)
    });
    let mut wrong = Vec::new();
    for (asked, listed, provider) in futures::future::join_all(all).await {
        let refused = ChatError::BadKey(provider);
        if asked.as_ref() != Err(&refused) || listed.as_ref() != Err(&refused) {
            wrong.push(format!("{provider:?}: asking {asked:?}, listing {listed:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
