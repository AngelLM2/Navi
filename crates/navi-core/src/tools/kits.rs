//! Most questions need no tool, or only a search. The other tools come in kits, brought when the request needs
//! them: sent with every question, what they say of themselves would cost more than the answer.

/// Brings a kit.
pub const MORE_TOOLS: &str = "more_tools";

pub const COMPUTER: &str = "computer";
pub const SITES: &str = "sites";
pub const ALOUD: &str = "aloud";
pub const ROUTINES: &str = "routines";
pub const SKILLS: &str = "skills";
pub const TEAM: &str = "team";
pub const PROJECTS: &str = "projects";

pub(super) struct Kit {
    pub id: &'static str,
    /// For the model to choose by.
    pub about: &'static str,
    /// Somebody who says one of these will need it: it is there from the beginning, and nobody has to ask. With a
    /// `*`, the word goes on. Without accents, and never a plural.
    words: &'static [&'static str],
}

pub(super) const KITS: &[Kit] = &[
    Kit {
        id: COMPUTER,
        about: "read and use the windows and apps on this computer, open things, take a picture of the screen, show where to click. \
                “This”, “here”, “this page” are of the window they were in: read it",
        words: &[
            "abre",
            "abrir",
            "abra",
            "abrindo",
            "fecha",
            "fechar",
            "feche",
            "janela",
            "tela",
            "clic*",
            "digit*",
            "programa",
            "app",
            "aplicativo",
            "pasta",
            "arquivo",
            "configurac*",
            "bluetooth",
            "wifi",
            "volume",
            "word",
            "excel",
            "powerpoint",
            "outlook",
            "atalho",
            "aperta",
            "apertar",
            "aperte",
            "minimiz*",
            "maximiz*",
            "mouse",
            "botao",
            "menu",
            "window",
            "screen",
            "click",
            "open",
            "desktop",
            "bloco",
        ],
    },
    Kit {
        id: SITES,
        about: "do something on a site, in a browser: fill in, choose, press",
        words: &["site", "navegador", "login", "cadastr*", "preench*", "formulario", "carrinho", "website"],
    },
    Kit {
        id: ALOUD,
        about: "read a window or a text aloud, make what they see larger or smaller",
        words: &[
            "le", "leia", "ler", "lendo", "leitura", "aument*", "diminu*", "zoom", "letra", "oculo", "enxerg*",
            "ouvir", "escutar", "aloud",
        ],
    },
    Kit {
        id: ROUTINES,
        about: "keep things they do together, or at a time of the day, as a routine",
        words: &["rotina", "automatic*", "automatiz*", "agend*", "routine"],
    },
    Kit {
        id: SKILLS,
        about: "how to do well what takes thought (choose between options, research, study, write, solve a problem), write a table \
                for Excel, forget something",
        words: &["planilha", "tabela", "csv", "compar*", "pesquis*", "estud*", "habilidade", "esquec*", "spreadsheet"],
    },
    Kit {
        id: TEAM,
        about: "ask the person's other AIs, or have them discuss",
        words: &["ia", "gpt", "chatgpt", "claude", "gemini", "grok", "codex", "opiniao", "discut*", "revis*"],
    },
    Kit {
        id: PROJECTS,
        about: "have files of one of their projects changed: a site, a program",
        words: &["projeto", "codigo", "site", "project"],
    },
];

impl Kit {
    /// `said`: words without accents, case or plural.
    pub(super) fn is_for(&self, said: &[String]) -> bool {
        let fits = |said: &str| {
            self.words.iter().any(|word| match word.strip_suffix('*') {
                Some(begins) => said.starts_with(begins),
                None => said == *word,
            })
        };
        said.iter().any(|word| fits(word))
    }
}

/// How one that was brought is kept among the tools that searches found.
pub(super) fn mark(kit: &str) -> String {
    format!("kit:{kit}")
}
