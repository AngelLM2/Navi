//! Doing things on sites, as tools for the model: in a window the person sees, in the browser they have,
//! with a profile apart. It has none of their accounts until they sign in there themselves.

mod browser;
mod find;
mod page;
mod wire;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use navi_core::tools::internet::{self, Internet};
use navi_core::tools::risk;
use navi_core::tools::{Permission, Picture, ToolInfo, ToolOutput, ToolSource, called, kits};
use serde_json::{Map, Value, json};

use browser::{Browser, Now};
pub use find::{Found, find};
use page::Element;

pub const SERVER: &str = "Navegador";
const CHANGED: &str = "the page changed meanwhile, and nothing was done: read it again";
const GRANT: &str = "Navi/navegador";
/// What a model gets of a page at a time.
const LONGEST: usize = 14_000;
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// Words that in a button do something, and in a longer link only lead somewhere ("Continuar lendo",
/// "Read the post").
const LEADS: &[&str] = &["continuar", "continue", "post"];

/// What was judged, and may have been shown to the person: only this is done.
struct Judged {
    name: String,
    arguments: Map<String, Value>,
    danger: Option<String>,
}

pub struct Pages {
    found: Option<Found>,
    profile: PathBuf,
    internet: Arc<Internet>,
    hidden: bool,
    open: tokio::sync::Mutex<Option<Browser>>,
    judged: Mutex<Option<Judged>>,
    /// Where its window goes: left, top, width and height.
    place: Mutex<Option<[i32; 4]>>,
    /// The sites where the person has let it write, in this conversation.
    writes_on: Mutex<HashSet<String>>,
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn number(arguments: &Map<String, Value>, name: &str) -> Option<usize> {
    let value = arguments.get(name)?;
    // Some models write numbers as words.
    value.as_u64().or_else(|| value.as_str()?.trim().parse().ok()).and_then(|number| usize::try_from(number).ok())
}

/// By its number in the last reading, or by its name.
fn pick(browser: &Browser, arguments: &Map<String, Value>) -> Result<Element, String> {
    let name = text(arguments, "name");
    if name.trim().is_empty() {
        let number = number(arguments, "element").ok_or("say which with “element” or “name”")?;
        return browser.element(number).cloned();
    }
    let elements = browser.elements();
    let all: Vec<(&str, &str)> =
        elements.iter().map(|element| (element.role.as_str(), element.name.as_str())).collect();
    called(&all, name, text(arguments, "role"), number(arguments, "nth")).map(|at| elements[at].clone())
}

fn is_on(arguments: &Map<String, Value>, name: &str) -> bool {
    arguments.get(name).and_then(Value::as_bool).unwrap_or(false)
}

impl Pages {
    pub fn new(profile: PathBuf, internet: Arc<Internet>) -> Self {
        Self::with(find(), profile, internet, false)
    }

    /// `hidden`: without a window, for the tests.
    pub fn with(found: Option<Found>, profile: PathBuf, internet: Arc<Internet>, hidden: bool) -> Self {
        Self {
            found,
            profile,
            internet,
            hidden,
            open: tokio::sync::Mutex::default(),
            judged: Mutex::default(),
            place: Mutex::default(),
            writes_on: Mutex::default(),
        }
    }

    /// The browser it uses, if there is one.
    pub fn browser(&self) -> Option<&'static str> {
        self.found.as_ref().map(|found| found.name)
    }

    /// Another conversation: what was allowed in the one before is not in this one.
    pub fn begin(&self) {
        self.writes_on.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Where the window will open, if there is a place for it.
    pub fn place(&self, place: Option<[i32; 4]>) {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = place;
    }

    /// Is its window there? While it is being used, it is.
    pub fn is_open(&self) -> bool {
        self.open.try_lock().map_or(true, |open| open.as_ref().is_some_and(Browser::is_open))
    }

    /// Before Navi ends.
    pub async fn close(&self) {
        if let Some(browser) = self.open.lock().await.take() {
            browser.close().await;
        }
    }

    /// Judged by what is on the page now, not by what the model says.
    async fn judge(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        if name == "open_page" {
            return self.internet.doubt(text(arguments, "address").trim(), true);
        }
        let open = self.open.lock().await;
        let browser = open.as_ref().filter(|browser| browser.is_open())?;
        if name == "move_on_page" {
            let asks = browser.dialog()?;
            return (text(arguments, "action") == "accept")
                .then(|| format!("A página pergunta “{}” e o Navi vai dizer que sim.", risk::short(&asks)));
        }
        let now = browser.now(&pick(browser, arguments).ok()?).await.ok()?;
        match name {
            "click_on_page" => {
                let why = of_click(&now)?;
                Some(risk::in_place(why, internet::host(&browser.address().await)))
            }
            "write_on_page" => self.of_write(browser, &now, arguments).await,
            _ => None,
        }
    }

    /// Every letter written in a page is the page's already, sent or not.
    async fn of_write(&self, browser: &Browser, now: &Now, arguments: &Map<String, Value>) -> Option<String> {
        if is_on(arguments, "enter") && !looks_for(now) {
            return Some(format!("Vai escrever em “{}” e apertar Enter, o que pode enviar.", risk::short(&now.name)));
        }
        let address = browser.address().await;
        let site = internet::host(&address);
        let known = self.writes_on.lock().unwrap_or_else(PoisonError::into_inner).contains(site);
        let only_looks = looks_for(now) && internet::is_famous(&address);
        (!known && !only_looks)
            .then(|| format!("Vai escrever em {}. Veja se o texto pode ir para esse site.", risk::short(site)))
    }

    /// `cleared`: the person was asked about this very use, and let it.
    async fn run(&self, name: &str, arguments: &Map<String, Value>, cleared: bool) -> Result<ToolOutput, String> {
        let mut open = self.open.lock().await;
        if open.as_ref().is_none_or(|browser| !browser.is_open()) {
            *open = None;
            if name != "open_page" {
                return Err("no page is open: use open_page".to_owned());
            }
            let place = *self.place.lock().unwrap_or_else(PoisonError::into_inner);
            let found = self.found.as_ref().ok_or(
                "there is no browser that can be used: it needs Chrome, Edge, Brave, Vivaldi or Opera on this computer",
            )?;
            *open = Some(Browser::open(found, &self.profile, self.hidden, place).await?);
        }
        let Some(browser) = open.as_mut() else { return Err("no page is open".to_owned()) };
        if browser.dialog().is_some() && !matches!(name, "move_on_page" | "read_page") {
            return Ok(ToolOutput::text(browser.told(0, LONGEST).await));
        }
        let tabs = browser.count();
        let element = || pick(browser, arguments);
        match name {
            "open_page" => {
                let address = text(arguments, "address").trim();
                let lower = address.to_ascii_lowercase();
                if !(lower.starts_with("https://") || lower.starts_with("http://")) {
                    return Err("only addresses that begin with https:// or http://".to_owned());
                }
                browser.go(address).await?;
            }
            "read_page" => {
                let until = text(arguments, "until").to_lowercase();
                let begun = Instant::now();
                while browser.dialog().is_none() {
                    browser.settle(tabs).await?;
                    if until.is_empty() || browser.has(&until) {
                        break;
                    }
                    if begun.elapsed() > LONGEST_WAIT {
                        let page = self.told(browser, 0).await.text;
                        return Err(format!("“{until}” did not show up. The page now:\n{page}"));
                    }
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                return Ok(self.told(browser, number(arguments, "from").unwrap_or(0)).await);
            }
            "look_at_page" => {
                let picture = Picture { kind: "image/jpeg".to_owned(), base64: browser.picture().await? };
                let text = format!("What is in sight of {}.", browser.address().await);
                return Ok(ToolOutput { text, pictures: vec![picture], ..ToolOutput::default() });
            }
            "click_on_page" => {
                let element = element()?;
                if !cleared && of_click(&browser.now(&element).await?).is_some() {
                    return Err(CHANGED.to_owned());
                }
                browser.click(&element).await?;
            }
            "write_on_page" => {
                let element = element()?;
                let now = browser.now(&element).await?;
                if now.password || now.card {
                    return Err("only the person writes passwords, cards and codes: ask them to do it in the window, and to tell you when it is done".to_owned());
                }
                browser.write(&element, text(arguments, "text")).await?;
                if is_on(arguments, "enter") {
                    browser.press(&element.session, "Enter").await?;
                }
            }
            "choose_on_page" => browser.choose(&element()?, text(arguments, "option")).await?,
            "move_on_page" => match text(arguments, "action") {
                "accept" => browser.answer_dialog(true).await?,
                "refuse" => browser.answer_dialog(false).await?,
                _ if browser.dialog().is_some() => {}
                "down" => browser.scroll(true).await?,
                "up" => browser.scroll(false).await?,
                "back" => browser.back().await?,
                "tab" => browser.switch(number(arguments, "tab").ok_or("“tab” is missing")?).await?,
                _ => return Err("“action” is one of: down, up, back, tab, accept, refuse".to_owned()),
            },
            _ => return Err("there is no such tool".to_owned()),
        }
        browser.settle(tabs).await?;
        Ok(self.told(browser, 0).await)
    }

    async fn told(&self, browser: &Browser, from: usize) -> ToolOutput {
        let place = internet::host(&browser.address().await).to_owned();
        ToolOutput { place: Some(place), ..ToolOutput::text(browser.told(from, LONGEST).await) }
    }
}

/// Is it a box that only looks for something?
fn looks_for(now: &Now) -> bool {
    now.role == "searchbox" || risk::searches(&now.name)
}

fn of_click(now: &Now) -> Option<String> {
    // What comes to the computer is the person's choice.
    if risk::words(&now.name).any(|word| matches!(word.as_str(), "baixar" | "baixe" | "download" | "descargar")) {
        return Some(format!("Vai baixar um arquivo: “{}”.", risk::short(&now.name)));
    }
    let why = risk::of_press(Some(&now.name));
    if why.is_none() && now.sends && !risk::searches(&now.name) {
        return Some(format!("Vai enviar um formulário, em “{}”.", risk::short(&now.name)));
    }
    let words: Vec<String> = risk::words(&now.name).collect();
    let leads = now.role == "link"
        && words.len() > 1
        && words.iter().all(|word| LEADS.contains(&word.as_str()) || risk::of_press(Some(word)).is_none());
    why.filter(|_| !leads)
}

impl ToolSource for Pages {
    fn tools(&self) -> Vec<ToolInfo> {
        let tool = |name: &str, title: &str, description: &str, properties: Value, required: &[&str]| ToolInfo {
            title: title.to_owned(),
            permission: Permission::AskEachConversation,
            grant: GRANT.to_owned(),
            kits: &[kits::SITES],
            judged: true,
            ..ToolInfo::new(
                SERVER,
                name,
                description,
                json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}),
            )
        };
        let which = |more: Value| {
            let mut properties = json!({
                "element": {"type": "integer", "description": "Its number in the last reading of the page"},
                "name": {"type": "string", "description": "In place of the number, for steps that repeat: what it is called"},
                "role": {"type": "string", "description": "With name, if several share it: button, link, textbox..."},
                "nth": {"type": "integer", "description": "With name, which of the ones alike, from 0"},
            });
            for (name, value) in more.as_object().into_iter().flatten() {
                properties[name] = value.clone();
            }
            properties
        };
        vec![
            tool(
                "open_page",
                "Abrir uma página",
                "Opens a site in Navi's own browser window, which the person sees, and reads it. To do something on a site; \
                 only to know something, search_web and read_pages are faster. Every tool of the page answers with the page as it is after it: \
                 its text, and what can be used with a number. The window has none of the person's accounts until they sign in there: \
                 if a site asks for it, ask them to do it and to tell you.",
                json!({"address": {"type": "string"}}),
                &["address"],
            ),
            tool(
                "read_page",
                "Ler a página",
                "Reads the page again, or goes on from a letter of it. With until, waits for a text to show up first.",
                json!({"from": {"type": "integer"}, "until": {"type": "string"}}),
                &[],
            ),
            tool(
                "click_on_page",
                "Clicar na página",
                "Clicks something by its number, or by its name.",
                which(json!({})),
                &[],
            ),
            tool(
                "write_on_page",
                "Escrever na página",
                "Writes in a field, in place of what was there. With enter, presses Enter after it.",
                which(json!({"text": {"type": "string"}, "enter": {"type": "boolean"}})),
                &["text"],
            ),
            tool(
                "choose_on_page",
                "Escolher na página",
                "Picks an option of a list (combobox with options).",
                which(json!({"option": {"type": "string"}})),
                &["option"],
            ),
            tool(
                "move_on_page",
                "Andar na página",
                "down and up: scrolls, for pages that bring more as they go (a reading already gives all that is loaded). \
                 back: the page before. tab: goes to another tab. accept and refuse: answer a question that the page opened over itself.",
                json!({
                    "action": {"type": "string", "enum": ["down", "up", "back", "tab", "accept", "refuse"]},
                    "tab": {"type": "integer", "description": "Which tab, for the action tab"},
                }),
                &["action"],
            ),
            ToolInfo {
                pictures: true,
                ..tool(
                    "look_at_page",
                    "Olhar a página",
                    "A picture of what is in sight of the page: images, maps, charts, layout.",
                    json!({}),
                    &[],
                )
            },
        ]
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        match name {
            "click_on_page" if !text(arguments, "name").is_empty() => {
                Some(format!("Clicar em “{}”", text(arguments, "name")))
            }
            "open_page" => Some(format!("Abrir {}", navi_core::tools::internet::host(text(arguments, "address")))),
            "write_on_page" => Some(format!("Escrever na página: {}", text(arguments, "text"))),
            "choose_on_page" => Some(format!("Escolher na página: {}", text(arguments, "option"))),
            _ => None,
        }
    }

    fn danger(&self, name: &str, arguments: &Map<String, Value>) -> BoxFuture<'_, Option<String>> {
        let (name, arguments) = (name.to_owned(), arguments.clone());
        Box::pin(async move {
            let danger = self.judge(&name, &arguments).await;
            let judged = Judged { name, arguments, danger: danger.clone() };
            *self.judged.lock().unwrap_or_else(PoisonError::into_inner) = Some(judged);
            danger
        })
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let name = name.to_owned();
        Box::pin(async move {
            // While the person decided, the page may have put another thing in that place.
            let judged = self.judged.lock().unwrap_or_else(PoisonError::into_inner).take();
            let same = judged.filter(|judged| judged.name == name && judged.arguments == arguments);
            let Some(judged) = same else { return ToolOutput::failure("it was not judged first") };
            if self.judge(&name, &arguments).await != judged.danger {
                return ToolOutput::failure(CHANGED);
            }
            let output = self.run(&name, &arguments, judged.danger.is_some()).await.unwrap_or_else(ToolOutput::failure);
            if name == "write_on_page" && !output.failed {
                let open = self.open.lock().await;
                if let Some(browser) = open.as_ref() {
                    let site = internet::host(&browser.address().await).to_owned();
                    self.writes_on.lock().unwrap_or_else(PoisonError::into_inner).insert(site);
                }
            }
            output
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_that_send_are_asked_about_and_links_that_lead_are_not() {
        let now = |role: &str, name: &str| Now { role: role.into(), name: name.into(), ..Now::default() };
        for (role, name) in [
            ("button", "Comprar agora"),
            ("button", "Continuar"),
            ("link", "Excluir conta"),
            ("link", "Baixar o PDF"),
            ("link", "Enviar"),
            ("link", ""),
            ("link", "Sair e delete"),
            ("link", "Comprar agora"),
            ("link", "Pay now"),
            ("link", "Continuar"),
            ("button", "Contratar"),
        ] {
            assert!(of_click(&now(role, name)).is_some(), "{role} {name}");
        }
        for (role, name) in [
            ("link", "Continuar lendo"),
            ("link", "Read the post"),
            ("button", "Buscar"),
            ("link", "Notebooks"),
            ("tab", "Preço"),
        ] {
            assert!(of_click(&now(role, name)).is_none(), "{role} {name}");
        }
        let post = Now { sends: true, ..now("button", "Entrar") };
        assert!(of_click(&post).is_some_and(|why| why.contains("formulário")));
        assert!(of_click(&Now { sends: true, ..now("button", "Buscar") }).is_none());
        assert!(looks_for(&now("combobox", "Pesquisar")) && looks_for(&now("searchbox", "")));
        assert!(!looks_for(&now("textbox", "Mensagem")));
    }
}
