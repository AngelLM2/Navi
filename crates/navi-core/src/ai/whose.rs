//! Whose key is this? What a person pastes is read here, on this computer. A key goes only to the company
//! it is from: when several give keys that look alike, the person is asked, because trying it with each
//! would hand it to the others.

use crate::ai::provider::Provider;

/// Shorter than this it was not copied whole.
const SHORTEST: usize = 16;
/// Every key of OpenAI's older kind has this in the middle.
const OPENAI_INSIDE: &str = "T3BlbkFJ";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pasted {
    Key(Provider, String),
    /// It may be of any of these, the likeliest first.
    OneOf(Vec<Provider>, String),
    /// Somewhere that answers as OpenAI does, or an Ollama.
    Place(Provider, String),
    /// It is none of that; for the person to read.
    Not(&'static str),
}

const NOT_A_KEY: &str = "Isso não parece uma chave. Confira se ela foi copiada inteira, sem espaços.";
const CUT: &str = "A chave veio cortada: a página esconde o meio dela. Use o botão de copiar de lá, ou crie outra.";
const OF_A_PLAN: &str = "Isso é o acesso do Claude Code à sua conta, e não uma chave. Para usar o seu plano, escolha “Meu plano do Claude”.";
const OF_THE_BOSS: &str = "Essa é uma chave de administração: ela não conversa. Crie uma chave de API comum.";
const OF_GITHUB: &str = "Isso é uma chave do GitHub, que encerrou o serviço de IA dele em julho de 2026.";
const OF_NOBODY: &str = "Essa chave da Together é da organização e não conversa. Crie uma chave de projeto.";

/// What the person pasted: a key alone, or the line of a file where it is.
pub fn read(text: &str) -> Pasted {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let (name, value) = named(line);
    if let Some(place) = place(value) {
        return place;
    }
    if value.contains('…') || value.contains("...") || value.contains("***") || value.contains("••") {
        return Pasted::Not(CUT);
    }
    if value.chars().count() < SHORTEST || !value.chars().all(|c| c.is_ascii_graphic()) {
        return Pasted::Not(NOT_A_KEY);
    }
    let key = value.to_owned();
    for (begins, why) in [
        ("sk-ant-oat", OF_A_PLAN),
        ("sk-ant-admin", OF_THE_BOSS),
        ("sk-admin-", OF_THE_BOSS),
        ("ghp_", OF_GITHUB),
        ("github_pat_", OF_GITHUB),
        ("tgo_v1_", OF_NOBODY),
    ] {
        if value.starts_with(begins) {
            return Pasted::Not(why);
        }
    }
    let by_the_beginning = Provider::ALL
        .into_iter()
        .flat_map(|provider| provider.key_begins().iter().map(move |begins| (provider, *begins)))
        .filter(|(_, begins)| value.starts_with(begins))
        .max_by_key(|(_, begins)| begins.len());
    if let Some((provider, _)) = by_the_beginning {
        return Pasted::Key(provider, key);
    }
    if value.contains(OPENAI_INSIDE) {
        return Pasted::Key(Provider::OpenAi, key);
    }
    // The name of the line says whose it is.
    if let Some(provider) = name.and_then(of_the_variable) {
        return Pasted::Key(provider, key);
    }
    by_the_shape(key)
}

fn by_the_shape(key: String) -> Pasted {
    use Provider::{Cohere, DeepSeek, Kimi, MiniMax, Mistral, OpenAi, Together, Zai};
    let all = |text: &str, fits: fn(&char) -> bool| text.chars().all(|c| fits(&c));
    let hex = |text: &str| all(text, |c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
    if let Some(rest) = key.strip_prefix("sk-") {
        let likeliest = match rest.len() {
            32 if hex(rest) => vec![DeepSeek, OpenAi, Kimi, MiniMax],
            48 => vec![Kimi, OpenAi, DeepSeek, MiniMax],
            _ => vec![OpenAi, DeepSeek, Kimi, MiniMax],
        };
        return Pasted::OneOf(likeliest, key);
    }
    if let Some((id, secret)) = key.split_once('.')
        && id.len() == 32
        && hex(id)
        && secret.len() >= 12
    {
        return Pasted::Key(Zai, key);
    }
    let others = if key.len() == 40 { [Cohere, Mistral, Together, Zai] } else { [Mistral, Cohere, Together, Zai] };
    Pasted::OneOf(others.to_vec(), key)
}

/// `export NAME="value"`, `$env:NAME = 'value'`, `"name": "value",`, `Bearer value`, or only the value.
fn named(line: &str) -> (Option<&str>, &str) {
    let is_a_key =
        Provider::ALL.iter().flat_map(|provider| provider.key_begins()).any(|begins| line.starts_with(begins));
    let split = line.split_once('=').or_else(|| line.split_once(": ")).or_else(|| line.split_once("\":"));
    let (name, value) = match split {
        // A key may have a `=` of its own.
        Some((name, value)) if !is_a_key && !value.trim().is_empty() && is_a_name(name) => (Some(name), value),
        _ => (None, line),
    };
    let value = value.trim_matches(|c: char| c.is_whitespace() || "\"'`,;".contains(c));
    (name, value.strip_prefix("Bearer ").unwrap_or(value).trim())
}

fn is_a_name(text: &str) -> bool {
    let words = text.trim().trim_start_matches("export ").trim_start_matches("set ").trim_start_matches("$env:");
    let words = words.trim().trim_matches(['"', '\'']);
    !words.is_empty()
        && words.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
        && !words.starts_with("sk-")
}

/// `AZURE_OPENAI_API_KEY` is not of OpenAI, nor `NGROK_AUTHTOKEN` of Grok: the name has to be the company's own,
/// or to begin with it.
fn of_the_variable(name: &str) -> Option<Provider> {
    let name = name.trim().trim_matches(['"', '\'']).to_ascii_uppercase();
    let name = ["EXPORT ", "SET ", "$ENV:"]
        .iter()
        .fold(name.as_str(), |name, start| name.strip_prefix(start).unwrap_or(name).trim());
    let first = name.split(['_', '-', '.', ' ']).next().unwrap_or_default();
    let asked =
        |provider: &Provider| provider.key_variable() == Some(name) || first == provider.id().to_ascii_uppercase();
    Provider::ALL.into_iter().filter(|provider| provider.needs_key()).find(asked)
}

/// An address, whole or as people say it: `localhost:1234`.
fn place(text: &str) -> Option<Pasted> {
    let lower = text.to_ascii_lowercase();
    let whole = if lower.starts_with("http://") || lower.starts_with("https://") {
        text.to_owned()
    } else {
        let (host, rest) = text.split_once(':')?;
        let port = rest.split('/').next().unwrap_or_default();
        let is_host =
            host == "localhost" || host.split('.').count() == 4 && host.split('.').all(|n| n.parse::<u8>().is_ok());
        if !is_host || port.parse::<u16>().is_err() {
            return None;
        }
        format!("http://{text}")
    };
    if whole.contains(char::is_whitespace) {
        return Some(Pasted::Not("Esse endereço tem um espaço no meio. Confira e cole de novo."));
    }
    let whole = whole.trim_end_matches('/').to_owned();
    let after = whole.split_once("://").map_or("", |(_, after)| after);
    if after.is_empty() || after.starts_with('/') {
        return Some(Pasted::Not("Esse endereço está incompleto."));
    }
    // What people copy from an example is the address of one question.
    let whole = whole.trim_end_matches("/chat/completions").trim_end_matches("/models").to_owned();
    if after.split('/').next().is_some_and(|host| host.ends_with(":11434")) {
        return Some(Pasted::Place(Provider::Ollama, whole));
    }
    let has_path = whole.split_once("://").is_some_and(|(_, after)| after.contains('/'));
    let whole = if has_path { whole } else { format!("{whole}/v1") };
    Some(Pasted::Place(Provider::Address, whole))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made up, with the shape of the real ones.
    fn key(begins: &str, length: usize) -> String {
        format!("{begins}{}", "a1b2c3d4".repeat(20).chars().take(length).collect::<String>())
    }

    #[test]
    fn each_key_is_known_by_its_beginning() {
        for (begins, provider) in [
            ("sk-ant-api03-", Provider::Claude),
            ("sk-proj-", Provider::OpenAi),
            ("sk-svcacct-", Provider::OpenAi),
            ("AQ.Ab8RN6", Provider::Gemini),
            ("AIza", Provider::Gemini),
            ("gsk_", Provider::Groq),
            ("sk-or-v1-", Provider::OpenRouter),
            ("xai-", Provider::Grok),
            ("csk-", Provider::Cerebras),
            ("nvapi-", Provider::Nvidia),
            ("hf_", Provider::HuggingFace),
            ("tgp_v1_", Provider::Together),
            ("fw_", Provider::Fireworks),
            ("pplx-", Provider::Perplexity),
            ("sk-api-", Provider::MiniMax),
        ] {
            let key = key(begins, 44);
            assert_eq!(read(&key), Pasted::Key(provider, key.clone()), "{begins}");
        }
        let older = format!("sk-{}T3BlbkFJ{}", key("", 20), key("", 20));
        assert_eq!(read(&older), Pasted::Key(Provider::OpenAi, older.clone()));
        let zai = format!("{}.{}", key("", 32), "AbCdEfGh12345678");
        assert_eq!(read(&zai), Pasted::Key(Provider::Zai, zai.clone()));
    }

    #[test]
    fn what_may_be_of_several_is_asked_and_not_tried() {
        let first = |text: &str| match read(text) {
            Pasted::OneOf(who, _) => {
                assert!(who.len() > 2, "there is a choice");
                who[0]
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(first(&key("sk-", 32)), Provider::DeepSeek);
        assert_eq!(first(&key("sk-", 48)), Provider::Kimi);
        assert_eq!(first(&key("sk-", 40)), Provider::OpenAi);
        assert_eq!(first("AbCdEfGhIjKlMnOpQrStUvWxYz012345"), Provider::Mistral);
        assert_eq!(first(&key("", 40)), Provider::Cohere);
    }

    #[test]
    fn a_line_of_a_file_says_whose_it_is() {
        let (plain, groq) = (key("sk-", 32), key("gsk_", 52));
        for line in [
            format!("DEEPSEEK_API_KEY={plain}"),
            format!("export DEEPSEEK_API_KEY=\"{plain}\""),
            format!("$env:DEEPSEEK_API_KEY = '{plain}'"),
            format!("  \"deepseek_key\": \"{plain}\","),
            format!("\n\nset DEEPSEEK_API_KEY={plain}\r\n"),
        ] {
            assert_eq!(read(&line), Pasted::Key(Provider::DeepSeek, plain.clone()), "{line}");
        }
        assert_eq!(read(&format!("API_KEY={groq}")), Pasted::Key(Provider::Groq, groq.clone()));
        assert_eq!(read(&format!("Bearer {groq}")), Pasted::Key(Provider::Groq, groq.clone()));
        assert_eq!(read(&format!("“{groq}”")), Pasted::Not(NOT_A_KEY), "marks of a text editor are not of the key");
        assert_eq!(read(&format!("OPENAI_API_KEY={groq}")), Pasted::Key(Provider::Groq, groq), "the key knows best");
        // Another company's name inside the line's is not whose it is.
        let odd = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6";
        for (name, whose) in [("export MISTRAL_API_KEY", Provider::Mistral), ("DEEPSEEK_TOKEN", Provider::DeepSeek)] {
            assert_eq!(read(&format!("{name}={odd}")), Pasted::Key(whose, odd.to_owned()), "{name}");
        }
        for name in ["AZURE_OPENAI_API_KEY", "NGROK_AUTHTOKEN", "MEU_OPENAI"] {
            assert!(matches!(read(&format!("{name}={odd}")), Pasted::OneOf(..)), "{name}");
        }
    }

    #[test]
    fn an_address_is_not_a_key() {
        let place = |provider, address: &str| Pasted::Place(provider, address.to_owned());
        assert_eq!(read("http://localhost:1234"), place(Provider::Address, "http://localhost:1234/v1"));
        assert_eq!(read("localhost:1234/v1/"), place(Provider::Address, "http://localhost:1234/v1"));
        assert_eq!(read("192.168.0.9:8000"), place(Provider::Address, "http://192.168.0.9:8000/v1"));
        assert_eq!(read("192.168.0.9:11434"), place(Provider::Ollama, "http://192.168.0.9:11434"));
        assert_eq!(
            read("https://ia.empresa.com/openai/v1/chat/completions"),
            place(Provider::Address, "https://ia.empresa.com/openai/v1")
        );
        assert!(matches!(read("https://"), Pasted::Not(_)));
    }

    #[test]
    fn what_does_not_work_says_why() {
        for (text, why) in [
            ("", NOT_A_KEY),
            ("oi navi", NOT_A_KEY),
            ("sk-proj-...a1b2", CUT),
            ("sk-ant-api03-…xyz", CUT),
            ("sk-ant-oat01-abcdefghijklmnopqrstuvwxyz", OF_A_PLAN),
            ("sk-ant-admin01-abcdefghijklmnopqrstuvwxyz", OF_THE_BOSS),
            ("ghp_abcdefghijklmnopqrstuvwxyz0123456789", OF_GITHUB),
        ] {
            assert_eq!(read(text), Pasted::Not(why), "{text}");
        }
    }
}
