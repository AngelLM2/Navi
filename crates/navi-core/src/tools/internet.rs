//! Looking things up. The search is one made for assistants, free and without an account (Exa, and
//! Parallel when Exa does not answer), reached as any other MCP server. The pages are read by them too:
//! nothing of the person's computer or accounts goes along, only what is searched for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};

use crate::data::store::lock;
use crate::tools::mcp::{self, ConnectError, Connected, Server};
use crate::tools::{Permission, ToolInfo, ToolOutput, ToolSource};

const SERVER: &str = "Internet";
const RESULTS: usize = 8;
const MOST_PAGES: usize = 5;
/// Then the other one is asked.
const PATIENCE: Duration = Duration::from_secs(25);
/// What a model gets of one search or reading.
const LONGEST: usize = 24_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    pub exa: String,
    pub parallel: String,
}

impl Default for Places {
    fn default() -> Self {
        Self { exa: "https://mcp.exa.ai/mcp".to_owned(), parallel: "https://search.parallel.ai/mcp".to_owned() }
    }
}

/// A connection made when it is first needed, and again if it closed.
struct Line {
    name: &'static str,
    url: String,
    open: tokio::sync::Mutex<Option<Arc<Connected>>>,
}

impl Line {
    fn new(name: &'static str, url: String) -> Self {
        Self { name, url, open: tokio::sync::Mutex::default() }
    }

    async fn call(&self, tool: &str, arguments: Value) -> Result<String, String> {
        let called = tokio::time::timeout(PATIENCE, self.call_slowly(tool, arguments)).await;
        called.unwrap_or_else(|_| Err("it took too long".to_owned()))
    }

    async fn call_slowly(&self, tool: &str, arguments: Value) -> Result<String, String> {
        let connected = {
            let mut open = self.open.lock().await;
            match open.as_ref().filter(|connected| !connected.is_closed()) {
                Some(connected) => connected.clone(),
                None => {
                    let server = Server { url: Some(self.url.clone()), ..Server::default() };
                    let made =
                        mcp::connect(self.name, &server, BTreeMap::new()).await.map_err(|error| match error {
                            ConnectError::NeedsLogin => "it now asks for an account".to_owned(),
                            ConnectError::Failed(why) => why,
                        })?;
                    open.insert(Arc::new(made)).clone()
                }
            }
        };
        let Value::Object(arguments) = arguments else { return Err("wrong arguments".to_owned()) };
        let output = connected.call(tool, arguments).await;
        let refused = output.failed || (output.text.len() < 400 && output.text.to_lowercase().contains("rate limit"));
        if refused || output.text.trim().is_empty() { Err(first(&output.text, 300)) } else { Ok(output.text) }
    }
}

fn first(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.to_owned() } else { text.chars().take(most).chain(['…']).collect() }
}

pub struct Internet {
    exa: Line,
    parallel: Line,
    /// The addresses that a search, a page or the person brought. Others were made up by the model, and
    /// an address can carry away what it knows.
    seen: Mutex<BTreeSet<String>>,
    /// The ones the person wrote, whole or only the name of the site.
    said: Mutex<BTreeSet<String>>,
    /// Parallel counts its free use by this.
    session: String,
}

impl Default for Internet {
    fn default() -> Self {
        Self::at(Places::default())
    }
}

impl Internet {
    pub fn at(places: Places) -> Self {
        Self {
            exa: Line::new("exa", places.exa),
            parallel: Line::new("parallel", places.parallel),
            seen: Mutex::default(),
            said: Mutex::default(),
            session: format!("navi-{}", crate::data::history::new_id()),
        }
    }

    /// Notes the addresses that a search or a page brought.
    fn saw(&self, text: &str) {
        let mut seen = lock(&self.seen);
        for address in addresses(text) {
            seen.insert(same(address.split('#').next().unwrap_or(&address)));
            seen.insert(address);
        }
    }

    /// Notes the addresses in what the person wrote themselves.
    pub fn heard(&self, text: &str) {
        self.saw(text);
        let mut said = lock(&self.said);
        said.extend(addresses(text));
        // "abre o meusite.com.br": the site itself, not anything on it.
        let words = text.split(|c: char| c.is_whitespace() || "(),;\"'“”".contains(c));
        let sites = words.map(|word| word.trim_end_matches(['.', '!', '?', ':']).to_lowercase());
        said.extend(sites.filter(|word| word.contains('.') && !word.contains(['/', '@', ':'])));
    }

    /// Why the person has to be asked before this address is opened; nothing when it came from them, from
    /// a search or from a page that was read. One that the model made up can carry away what it knows.
    /// `acting`: in a window the person sees, where well-known sites are searched by their address.
    pub fn doubt(&self, address: &str, acting: bool) -> Option<String> {
        let whole = same(address);
        let written = lock(&self.said).contains(&whole) || {
            let bare = whole.split_once("://").map_or("", |(_, rest)| rest);
            lock(&self.said).contains(bare) || bare.strip_prefix("www.").is_some_and(|b| lock(&self.said).contains(b))
        };
        if written {
            return None;
        }
        if !is_public(address) {
            return Some(format!("Vai abrir um endereço da sua rede ou deste computador: {}", first(address, 200)));
        }
        let known = lock(&self.seen).contains(&whole) || (acting && is_famous(address));
        (!known)
            .then(|| format!("Vai abrir um endereço que não veio de você nem de uma busca: {}", first(address, 200)))
    }

    async fn search(&self, query: &str, goal: &str) -> Result<String, String> {
        if query.is_empty() {
            return Err("“query” is missing".to_owned());
        }
        let goal = if goal.is_empty() { query } else { goal };
        let asked = json!({"query": query, "objective": goal, "numResults": RESULTS});
        let why = match self.exa.call("web_search_exa", asked).await {
            Ok(found) => return Ok(found),
            Err(why) => why,
        };
        let asked = json!({"objective": goal, "search_queries": [query], "session_id": self.session});
        self.parallel.call("web_search", asked).await.map_err(|other| {
            format!(
                "the search did not answer ({why}; {other}). Say so; do not answer from memory as if you had searched"
            )
        })
    }

    async fn read(&self, pages: &[String], looking_for: &str) -> Result<String, String> {
        if pages.is_empty() {
            return Err("“pages” is missing: up to 5 addresses".to_owned());
        }
        if let Some(wrong) = pages.iter().find(|page| !is_public(page)) {
            return Err(format!("{wrong} is not a public page"));
        }
        let each = LONGEST / pages.len();
        let mut asked = json!({"urls": pages, "maxCharacters": each});
        if !looking_for.is_empty() {
            asked["query"] = looking_for.into();
        }
        let why = match self.exa.call("web_fetch_exa", asked).await {
            Ok(read) => return Ok(read),
            Err(why) => why,
        };
        let mut asked = json!({"urls": pages, "session_id": self.session});
        if !looking_for.is_empty() {
            asked["objective"] = looking_for.into();
        }
        self.parallel.call("web_fetch", asked).await.map_err(|other| format!("could not read it ({why}; {other})"))
    }
}

fn pages(arguments: &Map<String, Value>) -> Vec<String> {
    let given = arguments.get("pages").and_then(Value::as_array);
    given.into_iter().flatten().filter_map(Value::as_str).take(MOST_PAGES).map(|page| page.trim().to_owned()).collect()
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default().trim()
}

pub fn host(address: &str) -> &str {
    let after = address.split_once("://").map_or(address, |(_, after)| after);
    let host = after.split(['/', '?', '#']).next().unwrap_or(after);
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    host.strip_prefix("www.").unwrap_or(host)
}

/// Sites whose addresses say only what is looked for on them. Each by its whole name: under some of them
/// (script.google.com, sites.google.com) anybody can put a page that takes what comes in its address.
const FAMOUS: &[&str] = &[
    "accounts.google.com",
    "amazon.com",
    "amazon.com.br",
    "americanas.com.br",
    "bing.com",
    "booking.com",
    "calendar.google.com",
    "chatgpt.com",
    "claude.ai",
    "correios.com.br",
    "crates.io",
    "drive.google.com",
    "duckduckgo.com",
    "en.wikipedia.org",
    "facebook.com",
    "g1.globo.com",
    "github.com",
    "globo.com",
    "google.com",
    "google.com.br",
    "gov.br",
    "instagram.com",
    "kabum.com.br",
    "linkedin.com",
    "magazineluiza.com.br",
    "mail.google.com",
    "maps.google.com",
    "mercadolivre.com.br",
    "microsoft.com",
    "netflix.com",
    "npmjs.com",
    "olx.com.br",
    "open.spotify.com",
    "outlook.live.com",
    "pt.wikipedia.org",
    "reddit.com",
    "spotify.com",
    "stackoverflow.com",
    "store.steampowered.com",
    "twitch.tv",
    "uol.com.br",
    "web.whatsapp.com",
    "wikipedia.org",
    "x.com",
    "youtube.com",
];

pub fn is_famous(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("https://") else { return false };
    // "google.com@evil.com" is not Google, and "google.com/url?q=https://evil.com" goes on to somewhere else.
    let leads = rest.contains(['@', '\\']) || rest.contains("//") || rest.contains("%2f%2f") || rest.contains("http");
    !leads && FAMOUS.contains(&host(&lower))
}

/// A page anybody can open: not this computer, not the network at home.
pub fn is_public(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || address.contains(char::is_whitespace) {
        return false;
    }
    let host = host(&lower);
    let name = if host.starts_with('[') { host } else { host.split(':').next().unwrap_or(host) };
    // No name ends in a number; an address written in any of its ways does.
    let is_number = name.rsplit('.').next().is_none_or(|end| !end.starts_with(|c: char| c.is_alphabetic()));
    let inside = [".local", ".internal", ".lan", ".home", ".arpa", ".localhost"].iter().any(|end| name.ends_with(end));
    name.contains('.') && !is_number && !inside
}

/// The same address, however it was written. What comes after `#` stays: the page reads it too.
fn same(address: &str) -> String {
    let address = address.trim_end_matches('/');
    let Some((scheme, rest)) = address.split_once("://") else { return address.to_owned() };
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    format!("{}://{}{}", scheme.to_ascii_lowercase(), rest[..end].to_ascii_lowercase(), &rest[end..])
}

fn addresses(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        rest = &rest[at..];
        if rest.starts_with("https://") || rest.starts_with("http://") {
            let end = rest.find(|c: char| c.is_whitespace() || "<>\"'`\\|{}".contains(c)).unwrap_or(rest.len());
            let mut address = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '…']);
            // "(see https://a.b/c)" and "[a](https://a.b/c)", but "https://a.b/c_(d)" is whole.
            while address.ends_with([')', ']'])
                && address.matches(['(', '[']).count() < address.matches([')', ']']).count()
            {
                address = address[..address.len() - 1].trim_end_matches(['.', ',', ';', ':']);
            }
            found.push(same(address));
            rest = &rest[end..];
        } else {
            rest = &rest[4..];
        }
    }
    found
}

impl ToolSource for Internet {
    fn tools(&self) -> Vec<ToolInfo> {
        let tool = |name: &str, title: &str, description: &str, properties: Value, required: &[&str]| ToolInfo {
            title: title.to_owned(),
            permission: Permission::Free,
            ..ToolInfo::new(
                SERVER,
                name,
                description,
                json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}),
            )
        };
        vec![
            tool(
                "search_web",
                "Pesquisar na internet",
                "Searches the web and brings the best passages of each page, with address and date. For anything recent or that you are not sure of. \
                 The search goes to another company: never put the person's private data in it.",
                json!({
                    "query": {"type": "string", "description": "What the ideal page is about, in a sentence rather than loose words"},
                    "goal": {"type": "string", "description": "Which facts or numbers to bring from the pages"},
                }),
                &["query", "goal"],
            ),
            tool(
                "read_pages",
                "Ler páginas",
                "Reads up to 5 public pages in one call, by addresses that a search, a page or the person gave.",
                json!({
                    "pages": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": MOST_PAGES},
                    "looking_for": {"type": "string", "description": "What to find in long pages; empty for the whole text"},
                }),
                &["pages", "looking_for"],
            ),
        ]
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        match name {
            "search_web" => Some(format!("Pesquisar: {}", text(arguments, "query"))),
            "read_pages" => {
                let pages = pages(arguments);
                let mut hosts: Vec<&str> = pages.iter().map(|page| host(page)).collect();
                hosts.dedup();
                Some(format!("Ler: {}", hosts.join(", ")))
            }
            _ => None,
        }
    }

    fn danger(&self, name: &str, arguments: &Map<String, Value>) -> BoxFuture<'_, Option<String>> {
        let doubt =
            (name == "read_pages").then(|| pages(arguments).iter().find_map(|page| self.doubt(page, false))).flatten();
        Box::pin(async move { doubt })
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let name = name.to_owned();
        Box::pin(async move {
            let done = match name.as_str() {
                "search_web" => self.search(text(&arguments, "query"), text(&arguments, "goal")).await,
                "read_pages" => self.read(&pages(&arguments), text(&arguments, "looking_for")).await,
                _ => Err("there is no such tool".to_owned()),
            };
            match done {
                Ok(found) => {
                    self.saw(&found);
                    ToolOutput::text(first(&found, LONGEST))
                }
                Err(why) => ToolOutput::failure(why),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_found_in_what_was_said() {
        let text = "veja (https://A.com/B?c=1), [aqui](http://d.org/e_(f)) e https://g.net/. Não http nem ftp://x.y";
        assert_eq!(addresses(text), ["https://a.com/B?c=1", "http://d.org/e_(f)", "https://g.net"]);
        let internet = Internet::default();
        internet.saw(text);
        internet.saw("https://m.org/guia#parte");
        let asks = |address: &str| internet.doubt(address, true).is_some();
        for known in
            ["https://a.com/B?c=1", "https://g.net", "https://G.net/", "https://m.org/guia", "https://m.org/guia#parte"]
        {
            assert!(!asks(known), "{known}");
        }
        for made_up in
            ["https://a.com/B?c=segredo", "https://g.net/x", "https://a.com/b?c=1", "https://m.org/guia#segredo"]
        {
            assert!(asks(made_up), "{made_up}");
        }
        assert!(!asks("https://www.youtube.com/results?search_query=lo-fi"));
        assert!(internet.doubt("https://www.youtube.com/results?search_query=lo-fi", false).is_some(), "only to act");
        for passing in [
            "https://youtube.com.evil.net/x",
            "https://youtube.com@evil.net/",
            "https://evilyoutube.com",
            "http://youtube.com",
            "https://script.google.com/macros/s/x/exec?d=segredo",
            "https://sites.google.com/view/x",
            "https://google.com/url?q=https://evil.net/?d=segredo",
            "https://google.com/url?q=https%3A%2F%2Fevil.net",
            "https://google.com/amp/s/evil.net//x",
        ] {
            assert!(asks(passing), "{passing}");
        }
    }

    #[test]
    fn the_person_may_open_what_they_wrote() {
        let internet = Internet::default();
        internet.saw("http://192.168.0.1/admin e https://page.com");
        assert!(
            internet.doubt("http://192.168.0.1/admin", true).is_some(),
            "a page cannot send it into the home network"
        );
        internet.heard("abre o http://192.168.0.1/admin e o meusite.com.br, por favor.");
        assert!(internet.doubt("http://192.168.0.1/admin", true).is_none());
        for site in ["https://meusite.com.br", "https://www.meusite.com.br/"] {
            assert!(internet.doubt(site, true).is_none(), "{site}");
        }
        assert!(internet.doubt("https://meusite.com.br/?d=segredo", true).is_some(), "only the site itself");
    }

    #[test]
    fn only_public_pages_are_read() {
        for public in ["https://slint.dev/docs", "http://www.gov.br/pt-br", "https://a.b.c:8443/x"] {
            assert!(is_public(public), "{public}");
        }
        for private in [
            "http://localhost:3000",
            "http://192.168.0.1/admin",
            "http://127.0.0.1",
            "http://[::1]/",
            "http://0x7f.1",
            "http://roteador.local/",
            "file:///etc/passwd",
            "https://a.com@10.0.0.1/",
            "http://roteador/",
            "javascript:alert(1)",
        ] {
            assert!(!is_public(private), "{private}");
        }
        assert_eq!(host("https://www.eu@site.com:80/x"), "site.com:80".trim_start_matches("www."));
    }
}
