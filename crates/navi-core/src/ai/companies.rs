//! All that Navi knows of each company whose AI may answer, in one table: to add another is to add a row
//! here and a name in [`Provider`](super::provider::Provider).

use genai::adapter::AdapterKind;

/// How to know that a key works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Proof {
    /// It gives the list of models only to who has a key.
    List,
    /// The list is for anyone; this page is not.
    Page(&'static str),
    /// The list is for anyone: it has to be asked something.
    Answer,
}

pub(crate) struct Company {
    /// In the settings' file, and the name of its key in the system's safe.
    pub id: &'static str,
    pub name: &'static str,
    /// Where the person makes a key.
    pub page: Option<&'static str>,
    /// Where a developer usually has it already.
    pub variable: Option<&'static str>,
    /// What it costs and what happens to what is sent, for the person to know before choosing.
    pub terms: &'static str,
    /// What its keys begin with, and no other company's do.
    pub begins: &'static [&'static str],
    pub speaks: AdapterKind,
    /// Where it is, when the library does not know, or knows an older place.
    pub address: Option<&'static str>,
    pub proof: Proof,
    /// The models for each use, the best first: a light one for most things, a strong one for what is
    /// hard. All the words have to be in the name, and none of those with a `!`.
    pub light: &'static [&'static str],
    pub strong: &'static [&'static str],
    /// The two that were there when this was written, until the list comes.
    pub known: [&'static str; 2],
}

const PAID: &str = "Você paga à empresa pelo que usar, na sua conta com ela.";

const PLAIN: Company = Company {
    id: "",
    name: "",
    page: None,
    variable: None,
    terms: PAID,
    begins: &[],
    speaks: AdapterKind::OpenAI,
    address: None,
    proof: Proof::List,
    light: &[],
    strong: &[],
    known: ["", ""],
};

pub(crate) static CLAUDE: Company = Company {
    id: "claude",
    name: "Claude",
    page: Some("https://platform.claude.com/keys/api-keys"),
    variable: Some("ANTHROPIC_API_KEY"),
    begins: &["sk-ant-"],
    speaks: AdapterKind::Anthropic,
    light: &["haiku"],
    strong: &["sonnet", "opus"],
    known: ["claude-haiku-5-5", "claude-sonnet-5-6"],
    ..PLAIN
};

pub(crate) static OPENAI: Company = Company {
    id: "openai",
    name: "OpenAI",
    page: Some("https://platform.openai.com/api-keys"),
    variable: Some("OPENAI_API_KEY"),
    begins: &["sk-proj-", "sk-svcacct-"],
    light: &["luna", "nano", "mini"],
    strong: &["terra", "sol", "gpt"],
    known: ["gpt-6-luna", "gpt-6.1-terra"],
    ..PLAIN
};

pub(crate) static GEMINI: Company = Company {
    id: "gemini",
    name: "Gemini",
    page: Some("https://aistudio.google.com/apikey"),
    variable: Some("GEMINI_API_KEY"),
    terms: "Tem uso grátis, com limite por dia. No grátis, o Google pode usar o que você envia para melhorar os produtos dele: não mande nada sigiloso.",
    begins: &["AQ.", "AIza"],
    speaks: AdapterKind::Gemini,
    // Only families with free use: that is what most people come to Gemini for.
    light: &["flash-lite", "flash"],
    strong: &["helium", "flash"],
    known: ["gemini-3.5-flash-lite", "gemini-helium"],
    ..PLAIN
};

pub(crate) static GROQ: Company = Company {
    id: "groq",
    name: "Groq",
    page: Some("https://console.groq.com/keys"),
    variable: Some("GROQ_API_KEY"),
    terms: "Responde muito rápido. Tem uso grátis, com limite, e não treina com o que você envia.",
    begins: &["gsk_"],
    speaks: AdapterKind::Groq,
    address: Some("https://api.groq.com/openai/v1"),
    light: &["gpt-oss-20b", "qwen", "llama"],
    strong: &["gpt-oss-120b", "qwen", "llama"],
    known: ["openai/gpt-oss-20b", "openai/gpt-oss-120b"],
    ..PLAIN
};

pub(crate) static OPENROUTER: Company = Company {
    id: "openrouter",
    name: "OpenRouter",
    page: Some("https://openrouter.ai/settings/keys"),
    variable: Some("OPENROUTER_API_KEY"),
    terms: "Uma chave só, IAs de várias empresas. Sem crédito na conta, usa as grátis: 50 perguntas por dia. Cada empresa tem sua regra sobre o que você envia.",
    begins: &["sk-or-"],
    speaks: AdapterKind::OpenRouter,
    address: Some("https://openrouter.ai/api/v1"),
    proof: Proof::Page("https://openrouter.ai/api/v1/key"),
    // These names always lead to the newest of each family.
    light: &["~google/gemini-flash-latest", "~openai/gpt-luna-latest", "glm-latest:free", "glm :free", ":free"],
    strong: &["~anthropic/claude-sonnet-latest", "~openai/gpt-terra-latest", "glm-latest:free", "glm :free", ":free"],
    known: ["~z-ai/glm-latest:free", "~z-ai/glm-latest:free"],
};

pub(crate) static GROK: Company = Company {
    id: "grok",
    name: "Grok",
    page: Some("https://console.x.ai"),
    variable: Some("XAI_API_KEY"),
    begins: &["xai-"],
    speaks: AdapterKind::Xai,
    address: Some("https://api.x.ai/v1"),
    light: &["grok fast", "grok mini", "grok-4.3", "grok"],
    strong: &["grok !fast !mini", "grok"],
    known: ["grok-4.3", "grok-4.7"],
    ..PLAIN
};

pub(crate) static DEEPSEEK: Company = Company {
    id: "deepseek",
    name: "DeepSeek",
    page: Some("https://platform.deepseek.com/api_keys"),
    variable: Some("DEEPSEEK_API_KEY"),
    terms: "Paga pelo uso, e custa pouco. A política deles permite treinar com o que você envia: não mande nada sigiloso.",
    speaks: AdapterKind::DeepSeek,
    address: Some("https://api.deepseek.com/v1"),
    light: &["flash", "chat"],
    strong: &["pro", "reasoner"],
    known: ["deepseek-flash", "deepseek-v4-pro"],
    ..PLAIN
};

pub(crate) static MISTRAL: Company = Company {
    id: "mistral",
    name: "Mistral",
    page: Some("https://console.mistral.ai/api-keys"),
    variable: Some("MISTRAL_API_KEY"),
    terms: "Tem uso grátis, com limite. No grátis, treinam com o que você envia, a não ser que você desligue isso na sua conta lá.",
    speaks: AdapterKind::Mistral,
    address: Some("https://api.mistral.ai/v1"),
    light: &["mistral-small-latest", "small"],
    strong: &["mistral-large-latest", "large"],
    known: ["mistral-small-latest", "mistral-large-latest"],
    ..PLAIN
};

pub(crate) static KIMI: Company = Company {
    id: "kimi",
    name: "Kimi",
    page: Some("https://platform.kimi.ai/console/api-keys"),
    variable: Some("MOONSHOT_API_KEY"),
    terms: "Paga pelo uso. Os termos deles permitem treinar com o que você envia: não mande nada sigiloso.",
    speaks: AdapterKind::Moonshot,
    address: Some("https://api.moonshot.ai/v1"),
    light: &["kimi flash", "kimi"],
    strong: &["kimi pro !highspeed", "kimi !flash !highspeed"],
    known: ["kimi-k3.2-flash", "kimi-k3.1-pro"],
    ..PLAIN
};

pub(crate) static ZAI: Company = Company {
    id: "zai",
    name: "Z.ai",
    page: Some("https://z.ai/manage-apikey/apikey-list"),
    variable: Some("ZAI_API_KEY"),
    terms: "Paga pelo uso, com alguns modelos grátis.",
    speaks: AdapterKind::Zai,
    address: Some("https://api.z.ai/api/paas/v4"),
    light: &["glm flash", "glm air"],
    strong: &["glm !flash !air"],
    known: ["glm-5.3-flash", "glm-5.4"],
    ..PLAIN
};

pub(crate) static CEREBRAS: Company = Company {
    id: "cerebras",
    name: "Cerebras",
    page: Some("https://cloud.cerebras.ai"),
    variable: Some("CEREBRAS_API_KEY"),
    terms: "Responde muito rápido. Começa com um crédito de teste, que vence em 30 dias.",
    begins: &["csk-"],
    address: Some("https://api.cerebras.ai/v1"),
    light: &["qwen", "gpt-oss"],
    strong: &["gpt-oss-120b", "glm", "qwen"],
    known: ["qwen-3.8-27b", "gpt-oss-120b"],
    ..PLAIN
};

pub(crate) static NVIDIA: Company = Company {
    id: "nvidia",
    name: "NVIDIA",
    page: Some("https://build.nvidia.com/settings/api-keys"),
    variable: Some("NVIDIA_API_KEY"),
    terms: "Grátis para testar, com limite por minuto. O que você envia pode melhorar os produtos deles: não mande nada sigiloso.",
    begins: &["nvapi-"],
    address: Some("https://integrate.api.nvidia.com/v1"),
    proof: Proof::Answer,
    light: &["nemotron lightning", "nemotron nano", "flash"],
    strong: &["kimi pro", "nemotron ultra", "nemotron super"],
    known: ["nvidia/nemotron-3.5-lightning-30b-a3b", "moonshotai/kimi-k3.1-pro"],
    ..PLAIN
};

pub(crate) static HUGGING_FACE: Company = Company {
    id: "huggingface",
    name: "Hugging Face",
    page: Some("https://huggingface.co/settings/tokens"),
    variable: Some("HF_TOKEN"),
    terms: "Uma chave só, IAs abertas de várias empresas. Paga pelo uso, e cada empresa tem sua regra sobre o que você envia.",
    begins: &["hf_"],
    address: Some("https://router.huggingface.co/v1"),
    proof: Proof::Page("https://huggingface.co/api/whoami-v2"),
    light: &["qwen4-35b", "glm flash", "flash"],
    strong: &["kimi pro", "glm !flash !air", "qwen"],
    known: ["Qwen/Qwen4-35B-A3B", "moonshotai/Kimi-K3.1-Pro"],
    ..PLAIN
};

pub(crate) static TOGETHER: Company = Company {
    id: "together",
    name: "Together",
    page: Some("https://api.together.ai/settings/api-keys"),
    variable: Some("TOGETHER_API_KEY"),
    terms: "Paga pelo uso, com IAs abertas de várias empresas.",
    begins: &["tgp_v1_"],
    speaks: AdapterKind::Together,
    address: Some("https://api.together.ai/v1"),
    light: &["glm flash !spot", "flash !spot", "qwen3.5-9b", "qwen !spot"],
    strong: &["kimi pro !spot", "glm !flash !spot", "qwen !spot"],
    known: ["Qwen/Qwen3.5-9B", "moonshotai/Kimi-K3.1-Pro"],
    ..PLAIN
};

pub(crate) static FIREWORKS: Company = Company {
    id: "fireworks",
    name: "Fireworks",
    page: Some("https://app.fireworks.ai/settings/users/api-keys"),
    variable: Some("FIREWORKS_API_KEY"),
    terms: "Paga pelo uso, com IAs abertas de várias empresas.",
    begins: &["fw_"],
    address: Some("https://api.fireworks.ai/inference/v1"),
    light: &["glm flash", "flash", "gpt-oss-20b"],
    strong: &["kimi pro", "glm !flash", "deepseek pro"],
    known: ["accounts/fireworks/models/glm-5p3-flash", "accounts/fireworks/models/kimi-k3p1-pro"],
    ..PLAIN
};

pub(crate) static PERPLEXITY: Company = Company {
    id: "perplexity",
    name: "Perplexity",
    page: Some("https://www.perplexity.ai/account/api/keys"),
    variable: Some("PERPLEXITY_API_KEY"),
    terms: "Paga pelo uso, com IAs de várias empresas.",
    begins: &["pplx-"],
    address: Some("https://api.perplexity.ai/orchestrator/v1"),
    light: &["gemini flash !lite", "flash"],
    strong: &["grok !fast !mini", "glm !flash"],
    known: ["google/gemini-3.8-flash", "xai/grok-4.7"],
    ..PLAIN
};

pub(crate) static MINIMAX: Company = Company {
    id: "minimax",
    name: "MiniMax",
    page: Some("https://platform.minimax.io"),
    variable: Some("MINIMAX_API_KEY"),
    begins: &["sk-api-", "sk-cp-"],
    address: Some("https://api.minimax.io/v1"),
    light: &["minimax flash", "minimax"],
    strong: &["minimax !flash !highspeed"],
    known: ["MiniMax-M3.1-Flash", "MiniMax-M4"],
    ..PLAIN
};

pub(crate) static COHERE: Company = Company {
    id: "cohere",
    name: "Cohere",
    page: Some("https://dashboard.cohere.com/api-keys"),
    variable: Some("COHERE_API_KEY"),
    terms: "Tem chave de teste grátis, com 1.000 pedidos por mês. No teste, podem usar o que você envia: não mande nada sigiloso.",
    address: Some("https://api.cohere.ai/compatibility/v1"),
    light: &["command r7b", "command-r"],
    strong: &["command-a-plus", "command-a"],
    known: ["command-r7b-12-2024", "command-a-plus-05-2026"],
    ..PLAIN
};

pub(crate) static OLLAMA: Company = Company {
    id: "ollama",
    name: "Ollama",
    terms: "Grátis, sem limite e privado: roda neste computador. Pede bastante memória e responde mais devagar.",
    speaks: AdapterKind::Ollama,
    ..PLAIN
};

pub(crate) static ADDRESS: Company = Company {
    id: "address",
    name: "Seu endereço",
    terms: "Um servidor que você escolheu (LM Studio, vLLM, um da empresa). O que você envia vai para esse endereço.",
    ..PLAIN
};
