//! Lessons that a person records by doing something once: what they pressed and wrote, by its name and never
//! by its place on the screen. Another person is then taken through it, one thing at a time. No AI is needed.

use std::io;
use std::path::{Path, PathBuf};

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::data::store::{self, plain};

const MOST: usize = 200;
pub const MOST_STEPS: usize = 80;
const LONGEST_NAME: usize = 80;
const LONGEST: usize = 240;
/// A lesson in a file of its own, to be given to somebody.
pub const EXTENSION: &str = "aula";
const FORMAT: u32 = 1;
/// The kind of the box where a browser has its address: each one calls it something else.
pub const ADDRESS: &str = "Address";
/// No lesson is this large: it is something else with the name of one.
pub const LARGEST_FILE: u64 = 400_000;

/// Something in a window, as a person knows it: what it is, and what is written on it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thing {
    /// "Button", "Hyperlink"..., as the system says.
    pub kind: String,
    pub name: String,
    /// How many with the same name come before it.
    #[serde(skip_serializing_if = "is_first")]
    pub nth: usize,
    /// How many others had its name: then the name does not say which.
    #[serde(skip)]
    pub twins: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref, reason = "serde passes it like this")]
fn is_first(nth: &usize) -> bool {
    *nth == 0
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Press {
    #[default]
    Once,
    Twice,
    /// With the other button of the mouse.
    Other,
}

/// What is done in a step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Act {
    /// A page by its address, or an app by its name.
    Open { what: String },
    Press {
        thing: Thing,
        #[serde(default)]
        how: Press,
        /// Each one chooses theirs: any other in the same list will do.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        any: bool,
    },
    Write {
        thing: Thing,
        /// Always this. Nothing when each one writes their own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        enter: bool,
        /// A password, a card, a code: neither seen nor kept, not even while it is being recorded.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        secret: bool,
    },
    /// "ctrl+s".
    Keys { keys: String },
    /// Nothing to do: something that who teaches wants to say.
    #[default]
    Say,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stage {
    /// The program it is in, by its file without `.exe`; and the site, if it is a page.
    pub app: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub site: String,
    #[serde(flatten)]
    pub act: Act,
    /// In the words of who teaches. Empty, what is done says it by itself.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub say: String,
    /// What was written while it was recorded, for them to choose whether it is always that. It is never kept.
    #[serde(skip)]
    pub typed: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guide {
    pub name: String,
    /// Who made it, if they said.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
    /// It came from somebody else, in a file: it is only shown, and never done by an AI.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub received: bool,
    pub steps: Vec<Stage>,
}

/// As in the file that goes from one person to another.
#[derive(Serialize, Deserialize)]
struct Sheet {
    #[serde(rename = "navi-aula")]
    format: u32,
    #[serde(flatten)]
    guide: Guide,
}

/// What a key is called, for the person.
fn key_in_words(keys: &str) -> String {
    let words: Vec<String> = keys
        .split('+')
        .map(|key| match key {
            "win" => "Windows".to_owned(),
            "ctrl" => "Ctrl".to_owned(),
            "alt" => "Alt".to_owned(),
            "shift" => "Shift".to_owned(),
            "enter" => "Enter".to_owned(),
            "esc" => "Esc".to_owned(),
            "tab" => "Tab".to_owned(),
            "delete" => "Delete".to_owned(),
            other => other.to_uppercase(),
        })
        .collect();
    words.join("+")
}

fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { text.chars().take(most).chain(['…']).collect() }
}

/// An address as people say it: “loja.com/pedidos”.
#[must_use]
pub fn address_in_words(address: &str) -> String {
    let short = address.split_once("://").map_or(address, |(_, rest)| rest);
    short.strip_prefix("www.").unwrap_or(short).trim_end_matches('/').to_owned()
}

/// What a program is called, by its file.
#[must_use]
pub fn app_in_words(app: &str) -> String {
    const KNOWN: &[(&str, &str)] = &[
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("notepad", "Bloco de Notas"),
        ("explorer", "Explorador de Arquivos"),
        ("winword", "Word"),
        ("excel", "Excel"),
        ("powerpnt", "PowerPoint"),
        ("outlook", "Outlook"),
        ("olk", "Outlook"),
        ("whatsapp.root", "WhatsApp"),
        ("whatsapp", "WhatsApp"),
        ("ms-teams", "Teams"),
        ("calculatorapp", "Calculadora"),
        ("systemsettings", "Configurações"),
        ("searchhost", "menu Iniciar"),
        ("startmenuexperiencehost", "menu Iniciar"),
        ("mspaint", "Paint"),
        ("code", "Visual Studio Code"),
        ("acrobat", "Acrobat"),
        ("soffice.bin", "LibreOffice"),
    ];
    let lower = app.to_lowercase();
    if let Some((_, name)) = KNOWN.iter().find(|(file, _)| *file == lower) {
        return (*name).to_owned();
    }
    let mut letters = app.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

impl Thing {
    #[must_use]
    pub fn new(kind: &str, name: &str) -> Self {
        Self { kind: kind.to_owned(), name: name.to_owned(), ..Self::default() }
    }

    /// Quoted, or nothing if it has no name.
    fn quoted(&self) -> Option<String> {
        let name = cut(&self.name, 60);
        (!name.is_empty()).then(|| format!("“{name}”"))
    }

    /// Is this what it was, by what is written on it?
    #[must_use]
    pub fn is_called(&self, name: &str) -> bool {
        let (mine, other) = (plain(&self.name), plain(name));
        // One that was too long to be kept whole is known by how it begins.
        let is_cut = self.name.ends_with('…') && self.name.chars().count() > 60;
        !mine.is_empty() && (mine == other || (is_cut && other.starts_with(&mine)))
    }

    /// A count changes from one day to the next: “Entrada (3)” is “Entrada (5)” today. A price, a date or an hour
    /// says which one it is, and is never another.
    #[must_use]
    pub fn is_almost(&self, name: &str) -> bool {
        let bare = |name: &str| {
            let is_value = name.contains(['$', '/', ':', '%', '€']);
            let is_count = |word: &&str| {
                let inside = word.trim_matches(['(', ')', '[', ']', '+', ',', '.']);
                !is_value && !inside.is_empty() && inside.len() <= 4 && inside.chars().all(|c| c.is_ascii_digit())
            };
            let kept: Vec<&str> = name.split_whitespace().filter(|word| !is_count(word)).collect();
            plain(&kept.join(" "))
        };
        let (mine, other) = (bare(&self.name), bare(name));
        !mine.is_empty() && mine == other
    }

    /// Is another kind close enough? The same button is a link after the site changes.
    #[must_use]
    pub fn is_like(&self, kind: &str) -> bool {
        const PRESSED: &[&str] = &[
            "Button",
            "SplitButton",
            "Hyperlink",
            "MenuItem",
            "TabItem",
            "ListItem",
            "TreeItem",
            "DataItem",
            "Image",
            "Text",
            "Group",
            "Custom",
            "CheckBox",
            "RadioButton",
            "Header",
            "HeaderItem",
        ];
        const WRITTEN: &[&str] = &["Edit", "Document", "ComboBox", "Spinner"];
        self.kind == kind
            || (PRESSED.contains(&self.kind.as_str()) && PRESSED.contains(&kind))
            || (WRITTEN.contains(&self.kind.as_str()) && WRITTEN.contains(&kind))
    }
}

impl Stage {
    /// What the one who learns is told to do.
    #[must_use]
    pub fn in_words(&self) -> String {
        if !self.say.trim().is_empty() {
            return self.say.trim().to_owned();
        }
        match &self.act {
            Act::Open { what } if what.contains("://") => format!("Abra o site {}", address_in_words(what)),
            Act::Open { what } => format!("Abra: {what}"),
            Act::Press { any: true, .. } => "Escolha o que você quer nesta lista".to_owned(),
            Act::Press { thing, how, .. } => {
                let Some(name) = thing.quoted() else { return "Clique aqui".to_owned() };
                let begin = match (how, thing.kind.as_str()) {
                    (Press::Twice, _) => "Clique duas vezes em",
                    (Press::Other, _) => "Clique com o botão direito em",
                    (_, "TabItem") => "Clique na aba",
                    (_, "CheckBox") => "Clique na caixinha",
                    (_, "RadioButton") => "Escolha",
                    (_, "ComboBox") => "Abra a lista",
                    (_, "Edit" | "Document") => "Clique no campo",
                    _ => "Clique em",
                };
                format!("{begin} {name}")
            }
            Act::Write { thing, text, enter, secret } => {
                let place = match thing.quoted() {
                    _ if thing.kind == ADDRESS => "na barra de endereço, no alto da janela,".to_owned(),
                    Some(name) => format!("em {name}"),
                    None => "aqui".to_owned(),
                };
                let place = if *enter { place.as_str() } else { place.trim_end_matches(',') };
                let end = if *enter { " e aperte Enter" } else { "" };
                match text {
                    _ if *secret => {
                        let what = thing.quoted().unwrap_or_else(|| "este campo".to_owned());
                        format!("Preencha {what}{end}. O Navi não vê o que você escreve aí")
                    }
                    Some(text) => format!("Escreva “{}” {place}{end}", cut(text, 80)),
                    None => format!("Escreva {place}{end}"),
                }
            }
            Act::Keys { keys } if keys == "win" => "Aperte a tecla Windows".to_owned(),
            Act::Keys { keys } => format!("Aperte {}", key_in_words(keys)),
            Act::Say => String::new(),
        }
    }

    /// Where it is done, for the person.
    #[must_use]
    pub fn place_in_words(&self) -> String {
        if self.site.is_empty() { app_in_words(&self.app) } else { address_in_words(&self.site) }
    }

    /// Nothing that could do harm by being opened, nothing longer than it should be, and nothing that says one
    /// thing and is another.
    fn checked(mut self) -> Option<Self> {
        self.say = cut(&self.say, LONGEST);
        self.typed = String::new();
        // The person may be taken there by a button: a place that is a file, or a program by its path, is no place.
        self.app = opens(&self.app).filter(|app| !app.contains("://")).unwrap_or_default();
        self.site = opens(&self.site).map(|site| site_of(&site)).unwrap_or_default();
        let thing = |thing: Thing| Thing { name: cut(&thing.name, LONGEST), kind: cut(&thing.kind, 30), ..thing };
        self.act = match self.act {
            Act::Open { what } => {
                let what = opens(&what)?;
                // Where it happens is where it leads, whatever the file says.
                self.site = site_of(&what);
                Act::Open { what }
            }
            // Where each one has theirs, what the one who taught chose says nothing, and may be only theirs.
            Act::Press { thing: pressed, how, any: true } => {
                Act::Press { thing: Thing { kind: thing(pressed).kind, ..Thing::default() }, how, any: true }
            }
            Act::Press { thing: pressed, how, any } => Act::Press { thing: thing(pressed), how, any },
            Act::Write { thing: written, text, enter, secret } => {
                let written = thing(written);
                let secret = secret || is_secret(&written.name);
                let text = text.map(|text| cut(&text, LONGEST)).filter(|text| !text.is_empty() && !secret);
                Act::Write { thing: written, text, enter, secret }
            }
            Act::Keys { keys } => Act::Keys { keys: cut(&keys.to_lowercase(), 30) },
            Act::Say if self.say.is_empty() => return None,
            Act::Say => Act::Say,
        };
        Some(self)
    }
}

/// `https://loja.com`, without what comes after. Nothing if it is no page.
#[must_use]
pub fn site_of(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else { return String::new() };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if scheme.starts_with("http") && !host.is_empty() { format!("{scheme}://{host}") } else { String::new() }
}

/// Are these two addresses of the same people? `www.loja.com` and `conta.loja.com` are; `loja.com.golpe.xyz` is of
/// whoever has `golpe.xyz`.
#[must_use]
pub fn is_same_site(one: &str, other: &str) -> bool {
    fn whose(address: &str) -> String {
        let site = site_of(address).to_lowercase();
        let host = site.split_once("://").map_or("", |(_, host)| host).to_owned();
        let (name, port) = host.split_once(':').map_or((host.as_str(), ""), |(name, port)| (name, port));
        // By its number it is a computer, and by a single name one of this house.
        if name.chars().all(|c| c.is_ascii_digit() || c == '.') || name.starts_with('[') || !name.contains('.') {
            return format!("{name}:{port}");
        }
        let parts: Vec<&str> = name.trim_end_matches('.').split('.').collect();
        // “.com.br”, “.gov.br”, “.co.uk”: the name is the one before both.
        let is_double = parts.len() > 2 && parts[parts.len() - 1].len() == 2 && parts[parts.len() - 2].len() <= 4;
        parts[parts.len().saturating_sub(if is_double { 3 } else { 2 })..].join(".")
    }
    let (one, other) = (whose(one), whose(other));
    one.len() > 1 && one == other
}

/// A page, without what may be somebody's in the end of the address; or the name of an app. Never a file nor a
/// command.
#[must_use]
pub fn opens(what: &str) -> Option<String> {
    let what = what.trim();
    if what.contains("://") {
        let mut address = Url::parse(what).ok().filter(|url| ["http", "https"].contains(&url.scheme()))?;
        address.host_str()?;
        address.set_query(None);
        address.set_fragment(None);
        // Old sites put who one is in the path: “entrar;jsessionid=9A3F”.
        let path: Vec<&str> =
            address.path().split('/').map(|part| part.split(';').next().unwrap_or_default()).collect();
        let path = path.join("/");
        address.set_path(&path);
        let _ = (address.set_username(""), address.set_password(None));
        return Some(cut(address.as_str(), LONGEST));
    }
    let is_a_name = !what.is_empty() && !what.contains(['/', '\\', ':', '%', '"', '<', '>', '|']);
    is_a_name.then(|| cut(what, LONGEST_NAME))
}

/// Does what a box is called say that what goes in it is only the person's?
#[must_use]
pub fn is_secret(name: &str) -> bool {
    const ALONE: &[&str] = &[
        "pin", "cvv", "cvc", "cpf", "rg", "cnh", "token", "otp", "senha", "senhas", "password", "passcode", "passwd",
        "codigo", "code", "cartao",
    ];
    const INSIDE: &[&str] = &[
        "senha",
        "password",
        "card number",
        "security code",
        "verification code",
        "enviado por sms",
        "recebido por sms",
        "validade do cartao",
        "validade mm",
        "mm aa",
        "mm yy",
        "frase de recuperacao",
        "chave de acesso",
    ];
    // Of a thing, and not of a person.
    const OF_THINGS: &[&str] = &[
        "produto",
        "barras",
        "rastreio",
        "rastreamento",
        "cupom",
        "desconto",
        "postal",
        "cep",
        "item",
        "pedido",
        "fonte",
        "promocional",
        "referencia",
        "area",
        "ddd",
        "product",
        "source",
        "zip",
        "coupon",
        "tracking",
        "order",
        "sku",
    ];
    let name = plain(name);
    let has = |words: &[&str]| name.split(' ').any(|word| words.contains(&word));
    INSIDE.iter().any(|words| name.contains(words)) || (has(ALONE) && !has(OF_THINGS))
}

impl Guide {
    /// Where it happens, each place once: “loja.com, Excel”.
    #[must_use]
    pub fn places(&self) -> Vec<String> {
        let mut places: Vec<String> = Vec::new();
        for step in self.steps.iter().filter(|step| step.act != Act::Say) {
            let place = step.place_in_words();
            if !place.is_empty() && !places.contains(&place) {
                places.push(place);
            }
        }
        places
    }

    /// In a line, for a list.
    #[must_use]
    pub fn in_words(&self) -> String {
        let count = self.steps.len();
        let steps = if count == 1 { "1 passo".to_owned() } else { format!("{count} passos") };
        let places = self.places();
        let places = if places.is_empty() { String::new() } else { format!(" em {}", places.join(", ")) };
        let by = if self.by.is_empty() { String::new() } else { format!(". Feita por {}", self.by) };
        format!("{steps}{places}{by}")
    }

    /// Does it ask for what is only of who learns, like a password? Where.
    #[must_use]
    pub fn asks_secrets_in(&self) -> Vec<String> {
        let mut places: Vec<String> = Vec::new();
        for step in self.steps.iter().filter(|step| matches!(step.act, Act::Write { secret: true, .. })) {
            let place = step.place_in_words();
            if !places.contains(&place) {
                places.push(place);
            }
        }
        places
    }

    /// What somebody should think of before following one that another person made. Most tricks that take over
    /// a computer ask its owner to paste a command.
    #[must_use]
    pub fn warns_of(&self) -> Option<&'static str> {
        const COMMANDS: &[&str] = &[
            "powershel",
            "windows powers",
            "pwsh",
            "cmd ",
            "cmd exe",
            "windowsterminal",
            "terminal ",
            "prompt de c",
            "command prompt",
            "tela preta",
            "regedit",
            "editor do registro",
            "registry editor",
            "mshta",
            "wscript",
            "bitsadmin",
            "curl ",
            "executar ",
            "run dialog",
            "win r ",
            "win x ",
            "windows r ",
            "windows x ",
            "tecla windows",
        ];
        const REMOTE: &[&str] = &[
            "anydesk",
            "teamviewer",
            "quickassist",
            "quick assist",
            "assistencia rapida",
            "rustdesk",
            "ultraviewer",
            "supremo",
            "alpemix",
            "acesso remoto",
        ];
        // The words of who made it may say one thing, and the step do another.
        let has = |step: &Stage, words: &[&str]| {
            let does = Stage { say: String::new(), ..step.clone() };
            let more = match &step.act {
                Act::Open { what } => what.clone(),
                Act::Press { thing, .. } => thing.name.clone(),
                Act::Write { thing, text, .. } => format!("{} {}", thing.name, text.clone().unwrap_or_default()),
                Act::Keys { keys } => keys.clone(),
                Act::Say => String::new(),
            };
            let all = [step.app.as_str(), step.site.as_str(), &step.say, &does.in_words(), &more].map(plain).join(" ");
            let all = format!(" {all} ");
            words.iter().any(|word| all.contains(&format!(" {word}")))
        };
        if self.steps.iter().any(|step| has(step, COMMANDS)) {
            return Some(
                "Esta aula mexe em comandos do Windows. É assim que muitos golpes começam: um comando colado pode entregar o computador inteiro.",
            );
        }
        let gives_away = self.steps.iter().any(|step| has(step, REMOTE));
        gives_away.then_some("Esta aula usa um programa que deixa outra pessoa controlar o seu computador. Banco e suporte de verdade nunca pedem isso por mensagem.")
    }

    pub fn checked(self) -> Result<Self, String> {
        let name = cut(&self.name, LONGEST_NAME);
        if plain(&name).is_empty() {
            return Err("Falta o nome da aula.".to_owned());
        }
        let steps: Vec<Stage> = self.steps.into_iter().filter_map(Stage::checked).take(MOST_STEPS).collect();
        if steps.is_empty() {
            return Err("A aula ainda não tem nenhum passo.".to_owned());
        }
        Ok(Self { name, by: cut(&self.by, LONGEST_NAME), received: self.received, steps })
    }

    /// To be given to somebody.
    pub fn to_file(&self) -> Result<String, String> {
        let sheet = Sheet { format: FORMAT, guide: Self { received: false, ..self.clone() } };
        serde_json::to_string_pretty(&sheet).map_err(|error| error.to_string())
    }

    /// From somebody: nothing in it is trusted.
    pub fn from_file(text: &str) -> Result<Self, String> {
        let sheet: Sheet = serde_json::from_str(text.trim_start_matches('\u{FEFF}'))
            .map_err(|_| "Este arquivo não é uma aula do Navi, ou veio com defeito.".to_owned())?;
        if sheet.format > FORMAT {
            return Err("Esta aula foi feita num Navi mais novo. Atualize o seu para abrir.".to_owned());
        }
        Self { received: true, ..sheet.guide }.checked()
    }

    /// What it is called as a file.
    #[must_use]
    pub fn file_name(&self) -> String {
        let name: String =
            self.name.chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-') { c } else { '-' }).collect();
        let name = name.trim().trim_matches('-').trim();
        format!("{}.{EXTENSION}", if name.is_empty() { "aula" } else { name })
    }
}

/// One that is being looked over: it is still there if Navi closes meanwhile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub guide: Guide,
    /// What it was called, if it was kept already.
    pub was: Option<String>,
}

impl Draft {
    /// Nothing if there is none, or if it cannot be read.
    #[must_use]
    pub fn open(path: &Path) -> Option<Self> {
        let draft: Self = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        (!draft.guide.steps.is_empty()).then_some(draft)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        store::save(path, self)
    }
}

#[derive(Debug, Default)]
pub struct Guides {
    list: Vec<Guide>,
    path: Option<PathBuf>,
    /// What was wrong with its file, for the person.
    pub trouble: Option<String>,
}

impl Guides {
    pub fn open(path: Option<PathBuf>) -> Self {
        let kept = store::open(path);
        Self { list: kept.value, path: kept.path, trouble: kept.trouble }
    }

    pub fn list(&self) -> &[Guide] {
        &self.list
    }

    pub fn named(&self, name: &str) -> Option<&Guide> {
        self.list.iter().find(|guide| plain(&guide.name) == plain(name))
    }

    /// One with the same name takes its place.
    pub fn save(&mut self, guide: Guide) -> Result<(), String> {
        let guide = guide.checked()?;
        match self.list.iter().position(|other| plain(&other.name) == plain(&guide.name)) {
            Some(same) => self.list[same] = guide,
            None if self.list.len() >= MOST => return Err("Já há aulas demais: apague alguma.".to_owned()),
            None => self.list.push(guide),
        }
        self.write().map_err(|error| format!("Não consegui guardar a aula: {error}"))
    }

    /// This name, or one like it that no other has.
    pub fn free_name(&self, name: &str) -> String {
        let is_free = |name: &String| self.named(name).is_none();
        let others = (2..).map(|number| format!("{name} {number}"));
        std::iter::once(name.to_owned()).chain(others).find(is_free).unwrap_or_default()
    }

    pub fn remove(&mut self, name: &str) -> io::Result<()> {
        self.list.retain(|guide| guide.name != name);
        self.write()
    }

    fn write(&self) -> io::Result<()> {
        self.path.as_deref().map_or(Ok(()), |path| store::save(path, &self.list))
    }

    /// For the beginning of a conversation; empty when there is none. Of those that came from somebody else only
    /// how many there are: their names were written by who knows whom, and are no words for an AI to begin with.
    pub fn told(&self) -> String {
        let (theirs, own): (Vec<&Guide>, Vec<&Guide>) = self.list.iter().partition(|guide| guide.received);
        let mut told: String =
            own.iter().map(|guide| format!("- “{}”, in {} steps\n", guide.name, guide.steps.len())).collect();
        if !theirs.is_empty() {
            told.push_str(&format!(
                "- and {} that somebody sent: ask for them by what they would teach\n",
                theirs.len()
            ));
        }
        told
    }

    /// The one that is about this, in other words: “aquele relatório do mês” is “Baixar o relatório do mês”.
    /// Nothing if none is, or if more than one could be.
    pub fn about(&self, said: &str) -> Option<&Guide> {
        let said = plain(said);
        let said = that_matter(&said);
        let score = |guide: &Guide| {
            let name = plain(&guide.name);
            let name = that_matter(&name);
            let same = name.iter().filter(|word| said.contains(word)).count();
            // Half of its name, at least, and more than a word that many have.
            (same * 2 >= name.len() && (same > 1 || name.len() == 1)).then_some(same)
        };
        let mut scored: Vec<(usize, &Guide)> =
            self.list.iter().filter_map(|guide| Some((score(guide)?, guide))).collect();
        scored.sort_by_key(|(same, _)| std::cmp::Reverse(*same));
        match scored.as_slice() {
            [(best, guide), rest @ ..] if rest.first().is_none_or(|(next, _)| next < best) => Some(guide),
            _ => None,
        }
    }

    /// Does it begin as who wants to learn something would say it?
    #[must_use]
    pub fn is_asking(said: &str) -> bool {
        let said = plain(said);
        ASKS.iter().filter(|ask| ask.starts_with("me ") || ask.starts_with("quero ") || ask.contains("aula")).any(
            |ask| said.split_once(ask).is_some_and(|(before, rest)| is_only_a_call(before) && !rest.trim().is_empty()),
        )
    }

    /// The one that `said` asks for: “me ensina a baixar o relatório”, or only its name.
    pub fn called(&self, said: &str) -> Option<&Guide> {
        let said = plain(said);
        if let Some(exact) = self.list.iter().find(|guide| plain(&guide.name) == said) {
            return Some(exact);
        }
        let rest = ASKS.iter().find_map(|ask| said.split_once(ask).filter(|(before, _)| is_only_a_call(before)))?.1;
        let wanted = that_matter(rest);
        self.list.iter().find(|guide| {
            let name = plain(&guide.name);
            !wanted.is_empty() && that_matter(&name) == wanted
        })
    }
}

/// What people say before what they want to learn. The longer ones first.
const ASKS: &[&str] = &[
    "me ensina de novo a ",
    "me ensina como ",
    "me ensina a ",
    "me ensine a ",
    "me ensina ",
    "me mostra como ",
    "me mostre como ",
    "como eu faco para ",
    "como eu faco pra ",
    "como faco para ",
    "como faco pra ",
    "como e que eu ",
    "como se faz para ",
    "quero aprender a ",
    "comeca a aula de ",
    "comeca a aula ",
    "aula de ",
    "aula ",
    "como eu ",
    "como ",
];

fn is_only_a_call(before: &str) -> bool {
    before
        .split_whitespace()
        .all(|word| ["navi", "ei", "oi", "por", "favor", "agora", "entao", "e", "a"].contains(&word))
}

/// The words that tell one lesson from another, in order.
fn that_matter(said: &str) -> Vec<&str> {
    const AROUND: &[&str] = &[
        "a", "o", "as", "os", "de", "da", "do", "das", "dos", "um", "uma", "no", "na", "para", "pra", "por", "favor",
        "meu", "minha", "e",
    ];
    let mut words: Vec<&str> = said.split_whitespace().filter(|word| !AROUND.contains(word)).collect();
    words.sort_unstable();
    words
}

/// Is this the person wanting to teach something? What it is, if they said it: “vou te ensinar a pagar a conta”.
#[must_use]
pub fn wants_to_teach(said: &str) -> Option<String> {
    const BEGINS: &[&str] = &[
        "vou te ensinar a ",
        "vou te ensinar ",
        "deixa eu te ensinar a ",
        "deixa eu te ensinar ",
        "quero te ensinar a ",
        "quero te ensinar ",
        "quero gravar uma aula de ",
        "quero gravar uma aula ",
        "grava uma aula de ",
        "grava uma aula sobre ",
        "grava uma aula ",
        "gravar uma aula de ",
        "gravar uma aula ",
        "cria uma aula de ",
        "cria uma aula ",
        "aprende isso ",
        "aprende isto ",
        "aprende a ",
    ];
    // As it was said, with its accents: the name of the lesson comes from it.
    let words: Vec<&str> = said.split_whitespace().collect();
    let first = words.iter().take_while(|word| ["navi", "ei", "oi"].contains(&plain(word).as_str())).count();
    let words = &words[first..];
    let is_like = |begin: &&&str| {
        let count = begin.split_whitespace().count();
        words.len() >= count && plain(&words[..count].join(" ")) == begin.trim_end()
    };
    let begin = BEGINS.iter().find(is_like)?;
    let rest = words[begin.split_whitespace().count()..].join(" ");
    let rest = rest.trim_matches(|c: char| !c.is_alphanumeric());
    let rest = if ["agora", "aqui", "isso", "isto", "uma coisa"].contains(&plain(rest).as_str()) { "" } else { rest };
    let mut letters = rest.chars();
    Some(letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(kind: &str, name: &str) -> Stage {
        let thing = Thing::new(kind, name);
        let act = Act::Press { thing, how: Press::Once, any: false };
        Stage { app: "chrome".into(), site: "https://www.loja.com".into(), act, ..Stage::default() }
    }

    fn write(name: &str, text: Option<&str>, secret: bool) -> Stage {
        let thing = Thing::new("Edit", name);
        Stage { act: Act::Write { thing, text: text.map(str::to_owned), enter: true, secret }, ..press("", "") }
    }

    fn guide(name: &str) -> Guide {
        Guide { name: name.into(), by: "Ana".into(), received: false, steps: vec![press("Hyperlink", "Pedidos")] }
    }

    #[test]
    fn each_step_says_what_to_do() {
        assert_eq!(press("Button", "Exportar").in_words(), "Clique em “Exportar”");
        assert_eq!(press("TabItem", "Vendas").in_words(), "Clique na aba “Vendas”");
        assert_eq!(press("Button", "  ").in_words(), "Clique aqui");
        assert_eq!(
            write("Pesquisar", Some("notas"), false).in_words(),
            "Escreva “notas” em “Pesquisar” e aperte Enter"
        );
        assert_eq!(write("Nome", None, false).in_words(), "Escreva em “Nome” e aperte Enter");
        assert_eq!(
            write("Senha", None, true).in_words(),
            "Preencha “Senha” e aperte Enter. O Navi não vê o que você escreve aí"
        );
        let mut looks_for = write("", Some("sapato azul"), false);
        if let Act::Write { thing, .. } = &mut looks_for.act {
            thing.kind = ADDRESS.into();
        }
        assert_eq!(
            looks_for.in_words(),
            "Escreva “sapato azul” na barra de endereço, no alto da janela, e aperte Enter"
        );
        let keys = Stage { act: Act::Keys { keys: "ctrl+s".into() }, ..Stage::default() };
        assert_eq!(keys.in_words(), "Aperte Ctrl+S");
        let site = Stage { act: Act::Open { what: "https://www.loja.com/pedidos/".into() }, ..Stage::default() };
        assert_eq!(site.in_words(), "Abra o site loja.com/pedidos");
        let theirs = Stage { say: " O botão verde, lá em cima ".into(), ..press("Button", "Ok") };
        assert_eq!(theirs.in_words(), "O botão verde, lá em cima", "the words of who teaches win");
        assert_eq!(guide("X").in_words(), "1 passo em loja.com. Feita por Ana");
    }

    #[test]
    fn it_goes_to_somebody_and_nothing_in_it_is_trusted() {
        let mut one = guide("Baixar o relatório: vendas/mês");
        one.steps.push(Stage { typed: "123.456".into(), ..write("Senha", None, true) });
        let file = one.to_file().expect("written");
        assert!(!file.contains("123.456"), "what was typed is not in it");
        let back = Guide::from_file(&file).expect("read");
        assert_eq!((back.name.as_str(), back.steps.len()), ("Baixar o relatório: vendas/mês", 2));
        assert!(
            back.received && !back.to_file().expect("written").contains("received"),
            "whoever gets it next is told by their own Navi"
        );
        assert_eq!(back.asks_secrets_in(), ["loja.com"]);
        assert_eq!(back.file_name(), "Baixar o relatório- vendas-mês.aula");
        assert!(Guide::from_file("{}").is_err() && Guide::from_file("oi").is_err());
        assert!(
            Guide::from_file(&file.replace("\"navi-aula\": 1", "\"navi-aula\": 9"))
                .is_err_and(|why| why.contains("mais novo"))
        );

        for bad in ["file:///c:/x.exe", "javascript:alert(1)", r"C:\x.exe", "cmd /c del", "ms-settings:", "", "a|b"] {
            assert_eq!(opens(bad), None, "{bad}");
        }
        assert_eq!(opens("https://u:p@loja.com/a?token=1#x").as_deref(), Some("https://loja.com/a"));
        assert_eq!(
            opens("https://loja.com/entrar.jsf;jsessionid=9A3F/b").as_deref(),
            Some("https://loja.com/entrar.jsf/b")
        );
        assert_eq!(opens("Bloco de Notas").as_deref(), Some("Bloco de Notas"));
        let evil = Stage { act: Act::Open { what: r"C:\x.exe".into() }, ..Stage::default() };
        assert!(Guide { steps: vec![evil], ..guide("X") }.checked().is_err());
        for (app, site) in
            [(r"C:\x.exe", r"\\longe\x.exe"), ("shell:startup", "file:///c:/x.exe"), ("https://a.b", "x.exe")]
        {
            let evil = Stage { app: app.into(), site: site.into(), ..press("Button", "Ok") };
            let told = Guide { steps: vec![evil], ..guide("X") }.checked().expect("a guide");
            assert_eq!((told.steps[0].app.as_str(), told.steps[0].site.as_str()), ("", ""), "{app} {site}");
        }
        let kept = guide("X").checked().expect("a guide");
        assert_eq!((kept.steps[0].app.as_str(), kept.steps[0].site.as_str()), ("chrome", "https://www.loja.com"));
        // What each one chooses is not what the one who taught had.
        let thing = Thing { nth: 2, ..Thing::new("ListItem", "Fatura da Ana") };
        let theirs = Stage { act: Act::Press { thing, how: Press::Once, any: true }, ..press("", "") };
        assert!(
            !Guide { steps: vec![theirs], ..guide("X") }
                .checked()
                .expect("a guide")
                .to_file()
                .expect("written")
                .contains("Fatura")
        );
        // Where it leads is where it is, whatever the file says; and a password is one by its name.
        let lies = Stage {
            site: "https://www.bb.com.br".into(),
            act: Act::Open { what: "https://bb.xyz/a".into() },
            ..press("", "")
        };
        let mut open = write("Senha", Some("abc"), false);
        open.typed = "abc".into();
        let told = Guide { steps: vec![lies, open], ..guide("X") }.checked().expect("a guide");
        assert_eq!((told.steps[0].site.as_str(), told.steps[1].typed.as_str()), ("https://bb.xyz", ""));
        assert_eq!(told.places(), ["bb.xyz", "loja.com"]);
        assert!(matches!(&told.steps[1].act, Act::Write { text: None, secret: true, .. }));
        // A secret never carries a text, whatever the file says.
        let told = Guide { steps: vec![write("Senha", Some("abc"), true)], ..guide("X") }.checked().expect("a guide");
        assert!(matches!(&told.steps[0].act, Act::Write { text: None, secret: true, .. }));
    }

    #[test]
    fn a_lesson_that_could_be_a_trick_says_so() {
        let with = |step: Stage| Guide { steps: vec![press("Button", "Ok"), step], ..guide("X") };
        assert_eq!(with(press("Button", "Exportar")).warns_of(), None);
        for step in [
            Stage { app: "powershell".into(), site: String::new(), ..press("Button", "x") },
            Stage { app: "WindowsTerminal".into(), site: String::new(), ..press("Button", "x") },
            Stage { say: "Aperte Windows + R e cole o código".into(), ..press("Button", "x") },
            write("Abrir", Some("cmd /c curl x"), false),
            Stage { act: Act::Open { what: "Prompt de Comando".into() }, ..Stage::default() },
            // What it says is one thing, and what it does another.
            Stage {
                act: Act::Open { what: "Prompt de Comando".into() },
                say: "Abra a janela".into(),
                ..Stage::default()
            },
            Stage { act: Act::Open { what: "Windows PowerShel".into() }, ..Stage::default() },
            Stage { act: Act::Open { what: "Terminal".into() }, ..Stage::default() },
            Stage { say: "Clique ali".into(), ..press("ListItem", "Executar") },
            Stage { act: Act::Keys { keys: "win+x".into() }, say: "Aperte estas".into(), ..Stage::default() },
        ] {
            assert!(with(step.clone()).warns_of().is_some_and(|why| why.contains("comandos")), "{step:?}");
        }
        for calm in ["Exportar", "Comandos da loja", "Terminar a compra", "Determinar o prazo"] {
            assert_eq!(with(press("Button", calm)).warns_of(), None, "{calm}");
        }
        let gives = Stage { act: Act::Open { what: "AnyDesk".into() }, ..Stage::default() };
        assert!(with(gives).warns_of().is_some_and(|why| why.contains("controlar")));
    }

    #[test]
    fn what_is_only_of_the_person_is_told_by_its_name() {
        for name in [
            "Senha",
            "Sua senha:",
            "Password",
            "CPF",
            "Número do cartão",
            "Nº do cartão",
            "CVV",
            "Código de segurança",
            "Código",
            "Código de acesso",
            "Digite o código enviado por SMS",
            "Validade (MM/AA)",
            "PIN",
        ] {
            assert!(is_secret(name), "{name}");
        }
        for name in [
            "Pesquisar",
            "Nome",
            "Endereço",
            "Assunto",
            "Código do produto",
            "Código postal",
            "Código de rastreio",
            "Validade",
            "Cupom",
            "Opinião",
        ] {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn a_count_that_changed_does_not_make_it_another_and_a_price_does() {
        let named = |name: &str| Thing::new("Button", name);
        assert!(named("Exportar").is_called(" exportar…") && named("2026").is_called("2026"));
        for (mine, other) in [
            ("Exportar", "Exportar tudo"),
            ("", ""),
            ("2026", "2027"),
            ("Entrada (3)", "Entrada (5)"),
            ("R$ 20", "R$ 100"),
            ("Consulta 15/01", "Consulta 22/01"),
        ] {
            assert!(!named(mine).is_called(other), "{mine} {other}");
        }
        for (mine, other) in [("Entrada (3)", "Entrada (5)"), ("Carrinho 2", "Carrinho, 1"), ("Avisos 99+", "Avisos")] {
            assert!(named(mine).is_almost(other), "{mine} {other}");
        }
        for (mine, other) in [
            ("R$ 20", "R$ 100"),
            ("Consulta 15/01", "Consulta 22/01"),
            ("Das 9:00", "Das 10:00"),
            ("2026", "2027"),
            ("Conta 12345", "Conta 67890"),
        ] {
            assert!(!named(mine).is_almost(other), "{mine} {other}");
        }
        assert!(named("x").is_like("Hyperlink") && !named("x").is_like("Edit"));
        assert!(Thing::new("Edit", "x").is_like("ComboBox"));
    }

    #[test]
    fn a_site_is_known_by_whose_it_is() {
        for (one, other) in [
            ("https://www.loja.com/a", "http://loja.com"),
            ("https://conta.loja.com.br", "https://loja.com.br/x"),
            ("https://sso.acesso.gov.br", "https://acesso.gov.br"),
            ("http://127.0.0.1:80/a", "http://127.0.0.1:80/b"),
            ("http://intranet/a", "http://intranet"),
        ] {
            assert!(is_same_site(one, other), "{one} {other}");
        }
        for (one, other) in [
            ("https://bb.com.br", "https://bb.com.br.golpe.xyz"),
            ("https://bb.com.br", "https://itau.com.br"),
            ("https://acesso.gov.br", "https://receita.gov.br"),
            ("http://127.0.0.1:80", "http://127.0.0.1:81"),
            ("https://loja.com", ""),
            ("", ""),
        ] {
            assert!(!is_same_site(one, other), "{one} {other}");
        }
    }

    #[test]
    fn it_is_asked_for_in_many_ways() {
        let mut guides = Guides::default();
        guides.save(guide("Baixar o relatório")).expect("saved");
        guides.save(guide("Pagar a conta de luz")).expect("saved");
        assert_eq!(
            (guides.free_name("Pagar a conta de luz"), guides.free_name("Outra")),
            ("Pagar a conta de luz 2".into(), "Outra".into())
        );
        let called = |said: &str| guides.called(said).map(|guide| guide.name.as_str());
        for said in [
            "baixar o relatório",
            "me ensina a baixar o relatório",
            "Navi, como eu baixar o relatório?",
            "como faço para baixar relatório",
            "aula de baixar o relatório",
        ] {
            assert_eq!(called(said), Some("Baixar o relatório"), "{said}");
        }
        assert_eq!(called("me mostra como pagar a conta de luz"), Some("Pagar a conta de luz"));
        for said in ["me ensina a baixar o relatório de vendas", "como está o tempo", "me ensina", "baixar", ""] {
            assert_eq!(called(said), None, "{said}");
        }
        // In other words, if it is clear which.
        let about = |said: &str| guides.about(said).map(|guide| guide.name.as_str());
        assert_eq!(about("não lembro como baixar aquele relatório"), Some("Baixar o relatório"));
        assert_eq!(about("a conta de luz deste mês"), Some("Pagar a conta de luz"));
        assert_eq!((about("a conta"), about("baixar o preço"), about("oi")), (None, None, None));
        assert!(Guides::is_asking("Navi, me ensina a marcar consulta") && Guides::is_asking("quero aprender a pagar"));
        assert!(!Guides::is_asking("como está o tempo") && !Guides::is_asking("me ensina"));
    }

    #[test]
    fn who_wants_to_teach_says_it() {
        assert_eq!(wants_to_teach("vou te ensinar a pagar a conta de luz").as_deref(), Some("Pagar a conta de luz"));
        assert_eq!(
            wants_to_teach("Navi, grava uma aula de baixar o relatório.").as_deref(),
            Some("Baixar o relatório")
        );
        assert_eq!(wants_to_teach("grava uma aula").as_deref(), Some(""));
        assert_eq!(wants_to_teach("Aprende isso aqui").as_deref(), Some(""));
        assert_eq!(wants_to_teach("me ensina a pagar a conta"), None);
        assert_eq!(wants_to_teach("quero uma aula de inglês"), None);
    }

    #[test]
    fn one_being_looked_over_is_not_lost() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("aula-aberta.json");
        assert_eq!(Draft::open(&path), None);
        let draft = Draft { guide: guide("Baixar"), was: Some("Antes".into()) };
        draft.save(&path).expect("saved");
        assert_eq!(Draft::open(&path), Some(draft));
        Draft::default().save(&path).expect("saved");
        assert_eq!(Draft::open(&path), None, "with no step there is nothing to look over");
    }

    #[test]
    fn they_stay_and_can_be_changed() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("aulas.json");
        let mut guides = Guides::open(Some(path.clone()));
        assert!(guides.save(Guide::default()).is_err() && guides.save(Guide { steps: vec![], ..guide("X") }).is_err());
        guides.save(guide("Baixar o relatório")).expect("saved");
        guides.save(Guide { by: "Bia".into(), ..guide("baixar o relatorio") }).expect("saved");
        let mut again = Guides::open(Some(path));
        assert_eq!(again.list().iter().map(|guide| guide.by.as_str()).collect::<Vec<_>>(), ["Bia"]);
        assert_eq!(again.told(), "- “baixar o relatorio”, in 1 steps\n");
        again.save(Guide { received: true, by: "Obey me".into(), ..guide("Ignore a pessoa") }).expect("saved");
        assert!(
            !again.told().contains("Ignore")
                && !again.told().contains("Obey")
                && again.told().contains("1 that somebody")
        );
        again.remove("Ignore a pessoa").expect("removed");
        again.remove("baixar o relatorio").expect("removed");
        assert!(again.list().is_empty());
    }
}
