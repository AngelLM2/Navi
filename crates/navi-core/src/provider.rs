//! Who answers. The person picks one, brings a key (or runs Ollama) and picks a model from the
//! provider's own list, so no list of models gets old in here.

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

    /// Where a developer usually has the key already.
    pub fn key_variable(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("ANTHROPIC_API_KEY"),
            Self::OpenAi => Some("OPENAI_API_KEY"),
            Self::Gemini => Some("GEMINI_API_KEY"),
            Self::Ollama => None,
        }
    }

    /// The model to start with, where one is known for sure; the others are picked from the list.
    pub fn first_model(self) -> &'static str {
        match self {
            Self::Claude => "claude-sonnet-5-6",
            _ => "",
        }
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
