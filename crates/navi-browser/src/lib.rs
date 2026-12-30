//! Doing things on sites, as tools for the model: in a window the person sees, in the browser they have,
//! with a profile apart. It has none of their accounts until they sign in there themselves.

mod browser;
mod find;
mod page;
mod wire;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use futures::future::BoxFuture;
use navi_core::internet::Internet;
use navi_core::risk;
use navi_core::tools::{Permission, Picture, ToolInfo, ToolOutput, ToolSource};
use serde_json::{Map, Value, json};

use browser::{Browser, Now};
pub use find::{Found, find};

const SERVER: &str = "Navegador";
const GRANT: &str = "Navi/navegador";
/// What a model gets of a page at a time.
const LONGEST: usize = 14_000;
/// Words that in a button do something, and in a link only lead somewhere ("Continuar lendo", "Post").
const LEADS: &[&str] = &[
    "continuar",
    "continue",
    "prosseguir",
    "proceed",
    "sim",
    "yes",
    "ok",
    "post",
    "postar",
    "order",
    "pedido",
    "call",
    "book",
    "schedule",
    "agendar",
    "share",
    "compartilhar",
    "run",
    "apply",
    "block",
    "finish",
    "concluir",
    "install",
    "instalar",
    "reply",
    "responder",
    "subscribe",
    "assinatura",
    "subscription",
    "compra",
    "buy",
    "comprar",
    "ligar",
    "allow",
    "grant",
    "pay",
    "pagamento",
    "format",
    "reset",
    "restart",
    "merge",
    "deploy",
    "approve",
    "forward",
];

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
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn number(arguments: &Map<String, Value>, name: &str) -> Option<usize> {
    let value = arguments.get(name)?;
    // Some models write numbers as words.
    value.as_u64().or_else(|| value.as_str()?.trim().parse().ok()).and_then(|number| usize::try_from(number).ok())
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
        Self { found, profile, internet, hidden, open: tokio::sync::Mutex::default(), judged: Mutex::default() }
    }

    /// The browser it uses, if there is one.
    pub fn browser(&self) -> Option<&'static str> {
        self.found.as_ref().map(|found| found.name)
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
            let address = text(arguments, "address").trim();
            return (!self.internet.knows(address)).then(|| {
                format!("Vai abrir um endereço que não veio de você nem de uma busca: {}", risk::short(address))
            });
        }
        let open = self.open.lock().await;
        let browser = open.as_ref().filter(|browser| browser.is_open())?;
        if name == "move_on_page" {
            let asks = browser.dialog()?;
            return (text(arguments, "action") == "accept")
                .then(|| format!("A página pergunta “{}” e o Navi vai dizer que sim.", risk::short(&asks)));
        }
        let element = browser.element(number(arguments, "element")?).ok()?;
        let now = browser.now(element).await.ok()?;
        match name {
            "click_on_page" => of_click(&now),
            "write_on_page" if is_on(arguments, "enter") && !looks_for(&now) => {
                Some(format!("Vai escrever em “{}” e apertar Enter, o que pode enviar.", risk::short(&now.name)))
            }
            _ => None,
        }
    }

    async fn run(&self, name: &str, arguments: &Map<String, Value>) -> Result<ToolOutput, String> {
        let mut open = self.open.lock().await;
        if open.as_ref().is_none_or(|browser| !browser.is_open()) {
            *open = None;
            if name != "open_page" {
                return Err("no page is open: use open_page".to_owned());
            }
            let found = self.found.as_ref().ok_or(
                "there is no browser that can be used: it needs Chrome, Edge, Brave, Vivaldi or Opera on this computer",
            )?;
            *open = Some(Browser::open(found, &self.profile, self.hidden).await?);
        }
        let Some(browser) = open.as_mut() else { return Err("no page is open".to_owned()) };
        if browser.dialog().is_some() && !matches!(name, "move_on_page" | "read_page") {
            return Ok(ToolOutput::text(browser.told(0, LONGEST).await));
        }
        let tabs = browser.count();
        let element = || {
            let number = number(arguments, "element").ok_or("“element” is missing")?;
            browser.element(number).cloned()
        };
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
                if browser.dialog().is_none() {
                    browser.settle(tabs).await?;
                }
                return Ok(self.told(browser, number(arguments, "from").unwrap_or(0)).await);
            }
            "look_at_page" => {
                let picture = Picture { kind: "image/jpeg".to_owned(), base64: browser.picture().await? };
                let text = format!("What is in sight of {}.", browser.address().await);
                return Ok(ToolOutput { text, pictures: vec![picture], ..ToolOutput::default() });
            }
            "click_on_page" => browser.click(&element()?).await?,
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
        let told = browser.told(from, LONGEST).await;
        self.internet.saw(&told);
        ToolOutput::text(told)
    }
}

/// Is it a box that only looks for something?
fn looks_for(now: &Now) -> bool {
    now.role == "searchbox" || risk::searches(&now.name)
}

fn of_click(now: &Now) -> Option<String> {
    let why = risk::of_press(Some(&now.name))?;
    let leads = now.role == "link"
        && !now.name.is_empty()
        && risk::words(&now.name).all(|word| LEADS.contains(&word.as_str()) || risk::of_press(Some(&word)).is_none());
    (!leads).then_some(why)
}

impl ToolSource for Pages {
    fn tools(&self) -> Vec<ToolInfo> {
        let tool = |name: &str, title: &str, description: &str, properties: Value, required: &[&str]| ToolInfo {
            title: title.to_owned(),
            permission: Permission::AskEachConversation,
            grant: GRANT.to_owned(),
            ..ToolInfo::new(
                SERVER,
                name,
                description,
                json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}),
            )
        };
        let element = json!({"type": "integer", "description": "Its number in the last reading of the page"});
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
                "Reads the page again, or goes on from a letter of it.",
                json!({"from": {"type": "integer"}}),
                &[],
            ),
            tool(
                "click_on_page",
                "Clicar na página",
                "Clicks something by its number.",
                json!({"element": element}),
                &["element"],
            ),
            tool(
                "write_on_page",
                "Escrever na página",
                "Writes in a field, in place of what was there. With enter, presses Enter after it.",
                json!({"element": element, "text": {"type": "string"}, "enter": {"type": "boolean"}}),
                &["element", "text"],
            ),
            tool(
                "choose_on_page",
                "Escolher na página",
                "Picks an option of a list (combobox with options).",
                json!({"element": element, "option": {"type": "string"}}),
                &["element", "option"],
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
            "open_page" => Some(format!("Abrir {}", navi_core::internet::host(text(arguments, "address")))),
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
                return ToolOutput::failure("the page changed meanwhile, and nothing was done: read it again");
            }
            self.run(&name, &arguments).await.unwrap_or_else(ToolOutput::failure)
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
            ("link", "Enviar"),
            ("link", ""),
            ("link", "Sair e delete"),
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
        assert!(looks_for(&now("combobox", "Pesquisar")) && looks_for(&now("searchbox", "")));
        assert!(!looks_for(&now("textbox", "Mensagem")));
    }
}
