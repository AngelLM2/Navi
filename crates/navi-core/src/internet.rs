//! Looking things up. The search is one made for assistants, free and without an account (Exa, and
//! Parallel when Exa does not answer), reached as any other MCP server. The pages are read by them too:
//! nothing of the person's computer or accounts goes along, only what is searched for.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};

use crate::mcp::{self, ConnectError, Connected, Server};
use crate::store::lock;
use crate::tools::{Permission, ToolInfo, ToolOutput, ToolSource};

const SERVER: &str = "Internet";
const RESULTS: usize = 8;
const MOST_PAGES: usize = 5;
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
            session: format!("navi-{}", crate::history::new_id()),
        }
    }

    /// Notes the addresses in what the person wrote, or in what came from a tool.
    pub fn saw(&self, text: &str) {
        lock(&self.seen).extend(addresses(text));
    }

    /// Did it come from somewhere, or did the model make it up? One made up is fine on a site that no
    /// stranger reads what is asked of.
    pub fn knows(&self, address: &str) -> bool {
        lock(&self.seen).contains(&same(address)) || is_famous(address)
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

const FAMOUS: &[&str] = &[
    "amazon.com",
    "amazon.com.br",
    "americanas.com.br",
    "bing.com",
    "booking.com",
    "correios.com.br",
    "crates.io",
    "duckduckgo.com",
    "facebook.com",
    "github.com",
    "globo.com",
    "google.com",
    "google.com.br",
    "gov.br",
    "instagram.com",
    "kabum.com.br",
    "linkedin.com",
    "magazineluiza.com.br",
    "mercadolivre.com.br",
    "microsoft.com",
    "netflix.com",
    "npmjs.com",
    "olx.com.br",
    "openai.com",
    "reddit.com",
    "spotify.com",
    "stackoverflow.com",
    "steampowered.com",
    "twitch.tv",
    "uol.com.br",
    "whatsapp.com",
    "wikipedia.org",
    "x.com",
    "youtube.com",
    "claude.ai",
    "chatgpt.com",
];

fn is_famous(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    // "https://google.com@evil.com" and "https://google.com:x" are not Google.
    let plain = !lower.contains(['@', '\\']) && lower.starts_with("https://");
    let host = host(&lower);
    plain
        && FAMOUS
            .iter()
            .any(|site| host == *site || host.strip_suffix(site).is_some_and(|before| before.ends_with('.')))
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

/// Without what does not change the page: `#part`, the last `/`, the letters of the host.
fn same(address: &str) -> String {
    let address = address.split('#').next().unwrap_or(address).trim_end_matches('/');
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
        let made_up = (name == "read_pages")
            .then(|| pages(arguments).into_iter().find(|page| !self.knows(page)))
            .flatten()
            .map(|page| format!("Vai ler um endereço que não veio de você nem de uma busca: {}", first(&page, 200)));
        Box::pin(async move { made_up })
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
        for known in ["https://a.com/B?c=1#parte", "https://g.net", "https://G.net/"] {
            assert!(internet.knows(known), "{known}");
        }
        for made_up in ["https://a.com/B?c=segredo", "https://g.net/x", "https://a.com/b?c=1"] {
            assert!(!internet.knows(made_up), "{made_up}");
        }
        assert!(internet.knows("https://www.youtube.com/results?search_query=lo-fi"));
        for passing in [
            "https://youtube.com.evil.net/x",
            "https://youtube.com@evil.net/",
            "https://evilyoutube.com",
            "http://youtube.com",
        ] {
            assert!(!internet.knows(passing), "{passing}");
        }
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
