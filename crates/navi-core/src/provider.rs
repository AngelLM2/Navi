//! Who answers. The person picks one and brings a key (or runs Ollama). Which of its models answers is
//! chosen here, from the provider's own list: a light one for most things, a strong one for what is hard.

use genai::adapter::AdapterKind;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Claude,
    OpenAi,
    Gemini,
    Ollama,
}

/// The two that answer when the person leaves the choice to Navi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub light: String,
    pub strong: String,
}

/// Names that say what a model is for: these do not hold a conversation.
const OTHER_USES: &[&str] = &[
    "image",
    "audio",
    "tts",
    "live",
    "realtime",
    "transcribe",
    "embedding",
    "search",
    "codex",
    "robotics",
    "computer",
    "moderation",
    "instruct",
];

impl Provider {
    pub const ALL: [Provider; 4] = [Provider::Claude, Provider::OpenAi, Provider::Gemini, Provider::Ollama];

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Gemini",
            Self::Ollama => "Ollama",
        }
    }

    /// Ollama runs on this computer and asks for no key.
    pub fn needs_key(self) -> bool {
        self != Self::Ollama
    }

    /// Where the person makes a key.
    pub fn key_page(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("https://platform.claude.com/keys/api-keys"),
            Self::OpenAi => Some("https://platform.openai.com/api-keys"),
            Self::Gemini => Some("https://aistudio.google.com/apikey"),
            Self::Ollama => None,
        }
    }

    /// Where a developer usually has the key already.
    pub fn key_variable(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("ANTHROPIC_API_KEY"),
            Self::OpenAi => Some("OPENAI_API_KEY"),
            Self::Gemini => Some("GEMINI_API_KEY"),
            Self::Ollama => None,
        }
    }

    /// What it costs and what happens to what is sent, for the person to know before choosing.
    pub fn terms(self) -> &'static str {
        match self {
            Self::Claude | Self::OpenAi => "Paga pelo uso, direto na sua conta deles.",
            Self::Gemini => {
                "Tem uso grátis, com limite por dia. No grátis, o Google pode usar o que você envia para melhorar os produtos dele: não mande nada sigiloso."
            }
            Self::Ollama => {
                "Grátis, sem limite e privado: roda neste computador. Pede bastante memória e responde mais devagar."
            }
        }
    }

    /// The families of its models, the best for each use first.
    fn families(self) -> Option<[&'static [&'static str]; 2]> {
        match self {
            Self::Claude => Some([&["haiku"], &["sonnet", "opus"]]),
            Self::OpenAi => Some([&["luna", "nano", "mini"], &["terra", "sol", "gpt"]]),
            // Only families with free use: that is what most people come to Gemini for.
            Self::Gemini => Some([&["flash-lite", "flash"], &["helium", "flash"]]),
            // What is installed is what the person chose to install.
            Self::Ollama => None,
        }
    }

    /// The pair among `models`, the newest of each family. Without a list yet, the ones known when this
    /// was written.
    pub fn pair(self, models: &[String]) -> Option<Pair> {
        let [light, strong] = self.families()?;
        let best = |families: &[&str]| {
            families.iter().find_map(|family| {
                models.iter().filter(|name| talks(name) && in_family(name, family)).max_by_key(|name| newness(name))
            })
        };
        let known = match self {
            Self::Claude => ["claude-haiku-5-5", "claude-sonnet-5-6"],
            Self::OpenAi => ["gpt-6-luna", "gpt-6.1-terra"],
            Self::Gemini => ["gemini-3.5-flash-lite", "gemini-helium"],
            Self::Ollama => return None,
        };
        let or_known = |found: Option<&String>, known: &str| found.cloned().unwrap_or_else(|| known.to_owned());
        if !models.is_empty() && best(light).is_none() && best(strong).is_none() {
            return None;
        }
        Some(Pair { light: or_known(best(light), known[0]), strong: or_known(best(strong), known[1]) })
    }

    pub(crate) fn adapter(self) -> AdapterKind {
        match self {
            Self::Claude => AdapterKind::Anthropic,
            Self::OpenAi => AdapterKind::OpenAI,
            Self::Gemini => AdapterKind::Gemini,
            Self::Ollama => AdapterKind::Ollama,
        }
    }
}

fn talks(name: &str) -> bool {
    let name = name.to_lowercase();
    !OTHER_USES.iter().any(|other| name.split(['-', '/', '_']).any(|part| part.starts_with(other)))
}

/// "flash" is not "flash-lite", nor "gpt" a "gpt-mini".
fn in_family(name: &str, family: &str) -> bool {
    let name = name.to_lowercase();
    let smaller = ["lite", "mini", "nano", "luna"];
    let is_smaller = |name: &str| name.split(['-', '/', '_', '.']).any(|part| smaller.contains(&part));
    name.contains(family) && (is_smaller(family) || !is_smaller(&name))
}

/// Compares two of a family: a finished one before a preview, then the version, then the shorter name
/// (without a date, it is the one the provider keeps up to date).
fn newness(name: &str) -> (bool, Vec<u32>, std::cmp::Reverse<usize>) {
    let finished = !["preview", "exp", "beta"].iter().any(|word| name.contains(word));
    let version = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map_while(|part| part.parse::<u32>().ok().filter(|number| *number < 1000))
        .take(2)
        .collect();
    (finished, version, std::cmp::Reverse(name.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(provider: Provider, models: &[&str]) -> Option<(String, String)> {
        let models: Vec<String> = models.iter().map(|name| (*name).to_owned()).collect();
        provider.pair(&models).map(|pair| (pair.light, pair.strong))
    }

    fn two(light: &str, strong: &str) -> Option<(String, String)> {
        Some((light.to_owned(), strong.to_owned()))
    }

    #[test]
    fn the_newest_of_each_family_answers() {
        let claude = [
            "claude-fable-5-2",
            "claude-haiku-4-5-20251001",
            "claude-haiku-5-5",
            "claude-opus-5-6",
            "claude-sonnet-5",
            "claude-sonnet-5-6",
        ];
        assert_eq!(pair(Provider::Claude, &claude), two("claude-haiku-5-5", "claude-sonnet-5-6"));
        let openai = [
            "gpt-5.6-luna",
            "gpt-6-luna",
            "gpt-6-luna-audio",
            "gpt-6-sol",
            "gpt-6-terra",
            "gpt-6.1-terra",
            "gpt-image-2",
            "text-embedding-4",
        ];
        assert_eq!(pair(Provider::OpenAi, &openai), two("gpt-6-luna", "gpt-6.1-terra"));
        let gemini = [
            "gemini-2.5-flash-lite",
            "gemini-3.5-flash-lite",
            "gemini-3.8-flash",
            "gemini-4-flash-lite-preview",
            "gemini-helium",
            "gemini-helium-live",
        ];
        assert_eq!(pair(Provider::Gemini, &gemini), two("gemini-3.5-flash-lite", "gemini-helium"));
    }

    #[test]
    fn a_provider_that_changed_its_names_still_has_someone() {
        assert_eq!(
            pair(Provider::Gemini, &["gemini-9-flash", "gemini-9-pro"]),
            two("gemini-9-flash", "gemini-9-flash")
        );
        assert_eq!(pair(Provider::Claude, &[]), two("claude-haiku-5-5", "claude-sonnet-5-6"), "before the list comes");
        assert_eq!(pair(Provider::Claude, &["another-thing"]), None);
        assert_eq!(pair(Provider::Ollama, &["qwen3:8b"]), None, "the person picks among the installed ones");
    }
}
