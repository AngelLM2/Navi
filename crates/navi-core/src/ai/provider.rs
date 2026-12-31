//! Who answers. The person brings the key of any company, an address, or runs Ollama. Which of its models
//! answers is chosen here, from the company's own list: a light one for most things, a strong one for what
//! is hard.

use genai::adapter::AdapterKind;
use serde::{Deserialize, Serialize};

use crate::ai::companies::{self as known, Company, Proof};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Claude,
    OpenAi,
    Gemini,
    Groq,
    OpenRouter,
    Grok,
    DeepSeek,
    Mistral,
    Kimi,
    Zai,
    Cerebras,
    Nvidia,
    HuggingFace,
    Together,
    Fireworks,
    Perplexity,
    MiniMax,
    Cohere,
    /// On this computer.
    Ollama,
    /// Another that speaks as OpenAI does, where the person says.
    Address,
}

/// The two that answer when the person leaves the choice to Navi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pair {
    pub light: String,
    pub strong: String,
}

/// Names that say what a model is for: these do not hold a conversation, or not for the usual price.
const OTHER_USES: &[&str] = &[
    "image",
    "imagine",
    "audio",
    "voice",
    "tts",
    "live",
    "realtime",
    "transcribe",
    "embed",
    "rerank",
    "ocr",
    "search",
    "codex",
    "robotics",
    "computer",
    "moderation",
    "guard",
    "safeguard",
    "safety",
    "instruct",
    "multi",
];

impl Provider {
    pub const ALL: [Provider; 20] = [
        Provider::Claude,
        Provider::OpenAi,
        Provider::Gemini,
        Provider::Groq,
        Provider::OpenRouter,
        Provider::Grok,
        Provider::DeepSeek,
        Provider::Mistral,
        Provider::Kimi,
        Provider::Zai,
        Provider::Cerebras,
        Provider::Nvidia,
        Provider::HuggingFace,
        Provider::Together,
        Provider::Fireworks,
        Provider::Perplexity,
        Provider::MiniMax,
        Provider::Cohere,
        Provider::Ollama,
        Provider::Address,
    ];

    fn company(self) -> &'static Company {
        match self {
            Self::Claude => &known::CLAUDE,
            Self::OpenAi => &known::OPENAI,
            Self::Gemini => &known::GEMINI,
            Self::Groq => &known::GROQ,
            Self::OpenRouter => &known::OPENROUTER,
            Self::Grok => &known::GROK,
            Self::DeepSeek => &known::DEEPSEEK,
            Self::Mistral => &known::MISTRAL,
            Self::Kimi => &known::KIMI,
            Self::Zai => &known::ZAI,
            Self::Cerebras => &known::CEREBRAS,
            Self::Nvidia => &known::NVIDIA,
            Self::HuggingFace => &known::HUGGING_FACE,
            Self::Together => &known::TOGETHER,
            Self::Fireworks => &known::FIREWORKS,
            Self::Perplexity => &known::PERPLEXITY,
            Self::MiniMax => &known::MINIMAX,
            Self::Cohere => &known::COHERE,
            Self::Ollama => &known::OLLAMA,
            Self::Address => &known::ADDRESS,
        }
    }

    pub fn id(self) -> &'static str {
        self.company().id
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.id() == id)
    }

    pub fn name(self) -> &'static str {
        self.company().name
    }

    /// Ollama runs on this computer and asks for no key; what is at an address may ask for one.
    pub fn needs_key(self) -> bool {
        !matches!(self, Self::Ollama | Self::Address)
    }

    /// Where the person makes a key.
    pub fn key_page(self) -> Option<&'static str> {
        self.company().page
    }

    /// Where a developer usually has the key already.
    pub fn key_variable(self) -> Option<&'static str> {
        self.company().variable
    }

    /// What it costs and what happens to what is sent, for the person to know before choosing.
    pub fn terms(self) -> &'static str {
        self.company().terms
    }

    /// What its keys begin with, when no other company's begin so.
    pub(crate) fn key_begins(self) -> &'static [&'static str] {
        self.company().begins
    }

    pub(crate) fn address(self) -> Option<&'static str> {
        self.company().address
    }

    pub(crate) fn proof(self) -> Proof {
        self.company().proof
    }

    /// The pair among `models`, the newest of each family. Without a list yet, the ones known when this
    /// was written. Nothing where the person has to pick: what is on their computer, or at their address.
    pub fn pair(self, models: &[String]) -> Option<Pair> {
        let Company { light, strong, known, .. } = self.company();
        if light.is_empty() {
            return None;
        }
        let best = |families: &[&str]| {
            families.iter().find_map(|family| {
                models.iter().filter(|name| talks(name) && in_family(name, family)).max_by_key(|name| newness(name))
            })
        };
        let or_known = |found: Option<&String>, known: &str| found.cloned().unwrap_or_else(|| known.to_owned());
        if !models.is_empty() && best(light).is_none() && best(strong).is_none() {
            return None;
        }
        Some(Pair { light: or_known(best(light), known[0]), strong: or_known(best(strong), known[1]) })
    }

    pub(crate) fn adapter(self) -> AdapterKind {
        self.company().speaks
    }
}

fn talks(name: &str) -> bool {
    let name = name.to_lowercase();
    !OTHER_USES.iter().any(|other| name.split(['-', '/', '_']).any(|part| part.starts_with(other)))
}

/// All the words of `family` are in the name, and none of those with a `!`. "flash" is not "flash-lite", nor
/// "gpt" a "gpt-mini", unless that is asked for.
fn in_family(name: &str, family: &str) -> bool {
    let name = name.to_lowercase();
    let smaller = ["lite", "mini", "nano", "luna"];
    let is_smaller = |name: &str| name.split(['-', '/', '_', '.', ' ']).any(|part| smaller.contains(&part));
    let fits = family.split(' ').all(|word| match word.strip_prefix('!') {
        Some(not) => !name.contains(not),
        None => name.contains(word),
    });
    fits && (is_smaller(family) || !is_smaller(&name))
}

/// Compares two of a family: a finished one before a preview, then the version, then the shorter name
/// (without a date, it is the one the company keeps up to date).
fn newness(name: &str) -> (bool, Vec<u32>, std::cmp::Reverse<usize>) {
    let finished = !["preview", "exp", "beta"].iter().any(|word| name.contains(word));
    let version = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        // A year, or a day ("0709"), is not a version.
        .map_while(|part| {
            part.parse::<u32>().ok().filter(|number| *number < 1000 && !(part.len() > 1 && part.starts_with('0')))
        })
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
    fn every_company_is_whole() {
        for provider in Provider::ALL {
            assert_eq!(Provider::from_id(provider.id()), Some(provider));
            let saved = serde_json::to_string(&provider).expect("saved");
            assert_eq!(saved, format!("\"{}\"", provider.id()), "the settings and the safe call it the same");
            assert!(!provider.name().is_empty() && !provider.terms().is_empty());
            if let Some(pair) = provider.pair(&[]) {
                assert!(provider.key_page().is_some_and(|page| page.starts_with("https://")), "{provider:?}");
                assert!(provider.key_variable().is_some(), "{provider:?}");
                // What was known then is what is picked from a list that has it.
                let list = [pair.light.clone(), pair.strong.clone()];
                assert_eq!(provider.pair(&list), Some(pair), "{provider:?}");
            }
        }
    }

    #[test]
    fn the_other_companies_have_their_two_as_well() {
        let grok = ["grok-4-0709", "grok-4.3", "grok-4.7", "grok-imagine-2", "grok-voice-3", "grok-4.7-multi-agent"];
        assert_eq!(pair(Provider::Grok, &grok), two("grok-4.3", "grok-4.7"));
        let glm = ["glm-5.4", "glm-5.5-flash", "glm-5.3-flash", "glm-4.6v-flash", "glm-ocr"];
        assert_eq!(pair(Provider::Zai, &glm), two("glm-5.5-flash", "glm-5.4"));
        let kimi = ["kimi-k3.1-pro", "kimi-k3.1-pro-highspeed", "kimi-k3.2-flash", "kimi-k3"];
        assert_eq!(pair(Provider::Kimi, &kimi), two("kimi-k3.2-flash", "kimi-k3.1-pro"));
        let fireworks = [
            "accounts/fireworks/models/glm-5p3-flash",
            "accounts/fireworks/models/glm-5p4-flash",
            "accounts/fireworks/models/kimi-k3p1-pro",
        ];
        assert_eq!(pair(Provider::Fireworks, &fireworks), two(fireworks[1], fireworks[2]));
        let free = ["liquid/lfm-3-1.7b:free", "~z-ai/glm-latest:free", "z-ai/glm-5.3:free"];
        assert_eq!(pair(Provider::OpenRouter, &free), two("~z-ai/glm-latest:free", "~z-ai/glm-latest:free"));
        let paid = ["~anthropic/claude-sonnet-latest", "~google/gemini-flash-latest", "~z-ai/glm-latest:free"];
        assert_eq!(pair(Provider::OpenRouter, &paid), two(paid[1], paid[0]));
        assert_eq!(pair(Provider::Address, &["qualquer"]), None, "the person picks");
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
