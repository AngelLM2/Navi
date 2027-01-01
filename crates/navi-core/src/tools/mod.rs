//! The tools a model may use, wherever they come from, and finding the right few among thousands.

pub(crate) mod bridge;
pub mod internet;
pub mod kits;
pub mod login;
pub mod mcp;
pub mod own;
pub(crate) mod process;
pub mod risk;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use kits::{KITS, MORE_TOOLS};

/// Up to this many, the model sees them all. Beyond it a model starts to pick wrong, and the
/// descriptions alone fill its memory: it searches instead.
const ALL_AT_ONCE: usize = 24;
/// How many a search brings.
const FOUND: usize = 6;
/// Providers take names of 64 letters at most.
const LONGEST_NAME: usize = 64;

pub const FIND_TOOLS: &str = "find_tools";
pub const THINK_HARDER: &str = "think_harder";
pub const REPEAT: &str = "repeat";

/// How long a tool may take, unless it says otherwise.
const LONGEST: Duration = Duration::from_secs(180);

/// How much Navi may do by itself, as the person chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trust {
    /// It asks before a new tool, and always before what is serious.
    #[default]
    Ask,
    /// It asks only before what is serious: sending, paying, deleting.
    Serious,
    /// It asks nothing at all.
    Full,
}

impl Trust {
    pub const ALL: [Self; 3] = [Self::Ask, Self::Serious, Self::Full];
}

/// What the person is asked before a tool runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// Nothing to ask: it neither changes anything nor shows anything private.
    Free,
    /// Asked; the person may allow it for good.
    Ask,
    /// Asked; at most allowed for this conversation (the mouse and the keyboard).
    AskEachConversation,
    /// Asked every time: what it leaves behind goes on working by itself.
    EachTime,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolInfo {
    /// Who has it: an MCP server's name, or Navi's own.
    pub server: String,
    /// Its name there.
    pub name: String,
    /// For the person.
    pub title: String,
    pub description: String,
    pub schema: Value,
    pub permission: Permission,
    /// What allowing it allows. Tools that are one power (click, type) share it.
    pub grant: String,
    /// What it answers is a picture: useless to a model that sees none.
    pub pictures: bool,
    /// What it does is there in the next conversations.
    pub lasting: bool,
    pub longest: Duration,
    /// The kits it comes in (see [`kits`]); none, it is always there. Only for Navi's own.
    pub kits: &'static [&'static str],
    /// Its source looks at each use and says when it is serious. Of the others nothing is known but what
    /// they are called.
    pub judged: bool,
}

impl ToolInfo {
    pub fn new(server: &str, name: &str, description: &str, schema: Value) -> Self {
        // What is allowed is this tool as it is now: an update that changes what it does asks again.
        let version = fingerprint(&format!("{description}\n{schema}"));
        Self {
            server: server.to_owned(),
            name: name.to_owned(),
            title: name.to_owned(),
            description: description.to_owned(),
            schema,
            permission: Permission::Ask,
            grant: format!("{server}/{name}#{version:016x}"),
            pictures: false,
            lasting: false,
            longest: LONGEST,
            kits: &[],
            judged: false,
        }
    }

    /// Without the person's word for it, may it run when only what is serious is asked about?
    pub(crate) fn is_known_harmless(&self) -> bool {
        const LOOKS: &[&str] = &[
            "get",
            "list",
            "read",
            "search",
            "find",
            "fetch",
            "view",
            "show",
            "describe",
            "query",
            "count",
            "check",
            "lookup",
            "ler",
            "listar",
            "buscar",
            "ver",
            "procurar",
            "consultar",
        ];
        let mut words = words(&self.name);
        // By its first word, and only if no other says that it does something too.
        self.judged
            || words.next().is_some_and(|first| LOOKS.contains(&first.as_str()))
                && words.all(|word| risk::of_press(Some(&word)).is_none())
    }
}

/// FNV-1a: the same in every version of Navi, which the standard library's is not said to be.
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// `image/png`, `image/jpeg`.
    pub kind: String,
    pub base64: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolOutput {
    pub text: String,
    pub pictures: Vec<Picture>,
    pub failed: bool,
    /// The person made a sign to stop: nothing else is done.
    pub stopped: bool,
    /// Where this was seen: an app's name, a site's. Navi may have notes about it.
    pub place: Option<String>,
    /// The person said no.
    pub refused: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn failure(text: impl Into<String>) -> Self {
        Self { text: text.into(), failed: true, ..Self::default() }
    }
}

/// What a tool that takes long tells while it works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    Doing(String),
    /// Another AI said something, for the person to read.
    Said {
        who: String,
        text: String,
    },
}

#[derive(Clone)]
pub struct Progress(Arc<dyn Fn(Note) + Send + Sync>);

impl Progress {
    pub fn new(tell: impl Fn(Note) + Send + Sync + 'static) -> Self {
        Self(Arc::new(tell))
    }

    pub fn doing(&self, what: impl Into<String>) {
        (self.0)(Note::Doing(what.into()));
    }

    pub fn said(&self, who: impl Into<String>, text: impl Into<String>) {
        (self.0)(Note::Said { who: who.into(), text: text.into() });
    }
}

impl ToolOutput {
    pub(crate) fn refusal() -> Self {
        Self { refused: true, ..Self::failure("the person did not allow it") }
    }
}

/// Something that has tools: an MCP server, or this computer.
pub trait ToolSource: Send + Sync {
    fn tools(&self) -> Vec<ToolInfo>;

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput>;

    /// The same, for the ones that have something to tell before the end.
    fn call_telling(
        &self,
        name: &str,
        arguments: Map<String, Value>,
        _progress: Progress,
    ) -> BoxFuture<'_, ToolOutput> {
        self.call(name, arguments)
    }

    /// This very use in a few words, for the person to follow; the title when there is nothing better.
    fn label(&self, _name: &str, _arguments: &Map<String, Value>) -> Option<String> {
        None
    }

    /// Why this very use has to be asked about, even if the tool is allowed (it is about to press "Send").
    fn danger(&self, _name: &str, _arguments: &Map<String, Value>) -> BoxFuture<'_, Option<String>> {
        Box::pin(async { None })
    }
}

#[derive(Clone)]
pub struct Entry {
    /// What the model calls it.
    pub id: String,
    pub info: ToolInfo,
    pub source: Arc<dyn ToolSource>,
    /// Navi's own are always in sight.
    own: bool,
    words: HashMap<String, f64>,
    length: f64,
}

/// Which of the things on a window or a page is called `wanted`: the one with that very name, or else the
/// ones that have it in theirs. `nth`, from 0, picks among several alike. `all` has the kind and the name
/// of each; an empty `kind` is any.
pub fn called(all: &[(&str, &str)], wanted: &str, kind: &str, nth: Option<usize>) -> Result<usize, String> {
    use crate::data::store::plain;
    let (name, kind) = (plain(wanted), kind.to_lowercase());
    if name.is_empty() {
        return Err("“name” is empty".to_owned());
    }
    let of_kind = |of: &str| kind.is_empty() || of.to_lowercase() == kind;
    let with = |fits: &dyn Fn(&str) -> bool| -> Vec<usize> {
        let found = all.iter().enumerate().filter(|(_, (of, is))| of_kind(of) && fits(&plain(is)));
        found.map(|(at, _)| at).collect()
    };
    let exact = with(&|is| is == name);
    let found = if exact.is_empty() { with(&|is| is.contains(&name)) } else { exact };
    match (found.as_slice(), nth) {
        ([], _) => Err(format!("there is nothing called “{wanted}” there now")),
        (found, Some(nth)) => {
            found.get(nth).copied().ok_or_else(|| format!("there are only {} called “{wanted}”", found.len()))
        }
        ([one], None) => Ok(*one),
        (several, None) => {
            let names = several.iter().take(6).map(|at| format!("{} “{}”", all[*at].0, all[*at].1));
            let names = names.collect::<Vec<_>>().join(", ");
            Err(format!(
                "{} things are called “{wanted}” ({names}): say its whole name, its kind, or which with “nth”, from 0",
                several.len()
            ))
        }
    }
}

/// A tool as another program lists it.
pub(crate) struct Listed {
    pub id: String,
    pub title: String,
    pub description: String,
    pub schema: Value,
}

/// One step of something that repeats.
pub(crate) fn step_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "tool": {"type": "string", "description": "One of your tools, by the name you call it"},
            "arguments": {"type": "object", "description": "What it gets. {name} is filled with the item's value"},
            "keep": {"type": "string", "description": "Keeps what it answers under this name, for the steps after it and for you at the end"},
            "may_fail": {"type": "boolean", "description": "Go on even if it does not work"},
        },
    })
}

/// `thinks`: there is a model to answer the small questions between the steps.
fn repeat_tool(thinks: bool) -> (String, Value) {
    let mut step = step_schema();
    let mut description = "Does the same steps for each of many items, by itself and fast, without coming back to you at each one. \
        First do one item yourself, a tool at a time, to learn the way and see that it works; then call this for all the others. \
        In apps and on pages point at things by \"name\", never by number or place: the numbers change. \
        It stops at the first thing that does not work and tells you where, for you to put it right and go on from there."
        .to_owned();
    if thinks {
        step["properties"]["think"] = json!({
            "type": "string",
            "description": "In place of a tool: a small question a model answers for each item, like \"Is this review good or bad? One word. {review}\". Use with keep",
        });
        description.push_str(
            " When an item needs a little judgement (to sort, to summarize, to choose a word), use a step with think.",
        );
    }
    let schema = json!({
        "type": "object",
        "properties": {
            "title": {"type": "string", "description": "What is being done, short, in the person's language"},
            "steps": {"type": "array", "items": step},
            "items": {
                "type": "array", "items": {"type": "object"},
                "description": "The values of each one: [{\"name\": \"Ana\", \"phone\": \"99\"}]",
            },
            "from": {"type": "integer", "description": "The first item to do, counting from 0: to go on after a stop"},
        },
        "required": ["title", "steps", "items"],
    });
    (description, schema)
}

/// Every tool there is, and which of them the model has in sight.
#[derive(Clone, Default)]
pub struct Toolbox {
    entries: Vec<Entry>,
    /// What searches brought, and the kits that are open.
    found: BTreeSet<String>,
}

impl Toolbox {
    /// `own`: Navi's own tools. `found`: what searches brought earlier in this conversation.
    pub fn new(own: &[Arc<dyn ToolSource>], others: &[Arc<dyn ToolSource>], found: BTreeSet<String>) -> Self {
        let mut taken = BTreeSet::from([FIND_TOOLS, MORE_TOOLS, THINK_HARDER, REPEAT].map(str::to_owned));
        let mut entries = Vec::new();
        for (sources, own) in [(own, true), (others, false)] {
            for source in sources {
                for info in source.tools() {
                    let id = unique_id(&info, &mut taken);
                    let words = weighted_words(&info);
                    let length = words.values().sum();
                    entries.push(Entry { id, info, source: source.clone(), own, words, length });
                }
            }
        }
        Self { entries, found }
    }

    /// Without the tools that only show pictures.
    #[must_use]
    pub fn blind(mut self) -> Self {
        self.entries.retain(|entry| !entry.info.pictures);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn found(&self) -> &BTreeSet<String> {
        &self.found
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// What is known of doing well what a kit is for goes with its first tool, and costs nothing until then.
    #[must_use]
    pub fn with_rules(mut self, rules: &[(&str, String)]) -> Self {
        for (kit, rules) in rules.iter().filter(|(_, rules)| !rules.trim().is_empty()) {
            if let Some(first) = self.entries.iter_mut().find(|entry| entry.own && entry.info.kits.contains(kit)) {
                first.info.description = format!("{}\n\nDone well:\n{}", first.info.description, rules.trim_end());
            }
        }
        self
    }

    fn has(&self, kit: &str) -> bool {
        self.entries.iter().any(|entry| entry.own && entry.info.kits.contains(&kit))
    }

    fn is_open(&self, kit: &str) -> bool {
        self.found.contains(&kits::mark(kit))
    }

    /// The kits that what was asked will surely need.
    pub(crate) fn expect(&mut self, asked: &str) {
        let said: Vec<String> = words(asked).collect();
        // A project, another AI or a skill is also called by its own name.
        let is_named = |kit: &str| {
            [kits::PROJECTS, kits::TEAM, kits::SKILLS].contains(&kit)
                && self.entries.iter().filter(|entry| entry.own && entry.info.kits.contains(&kit)).any(|entry| {
                    let mut names = Vec::new();
                    choices(&entry.info.schema, &mut names);
                    names.iter().flat_map(|name| words(name)).any(|word| word.len() > 2 && said.contains(&word))
                })
        };
        let needed = KITS.iter().filter(|kit| self.has(kit.id) && (kit.is_for(&said) || is_named(kit.id)));
        let needed: Vec<&str> = needed.map(|kit| kit.id).collect();
        self.found.extend(needed.into_iter().map(kits::mark));
    }

    /// Brings a kit into the model's sight, and says what is in it.
    pub(crate) fn bring(&mut self, kit: &str) -> String {
        let Some(kit) = KITS.iter().find(|known| known.id == kit.trim() && self.has(known.id)) else {
            let there: Vec<&str> = KITS.iter().filter(|kit| self.has(kit.id)).map(|kit| kit.id).collect();
            return format!("There is no such kit. There are: {}.", there.join(", "));
        };
        self.found.insert(kits::mark(kit.id));
        let names = self.entries.iter().filter(|entry| entry.own && entry.info.kits.contains(&kit.id));
        format!("Now available to call: {}.", names.map(|entry| entry.id.as_str()).collect::<Vec<_>>().join(", "))
    }

    fn is_in_sight(&self, entry: &Entry, searches: bool) -> bool {
        if entry.own {
            entry.info.kits.is_empty() || entry.info.kits.iter().any(|kit| self.is_open(kit))
        } else {
            !searches || self.found.contains(&entry.id)
        }
    }

    fn searches(&self) -> bool {
        self.entries.iter().filter(|entry| !entry.own).count() > ALL_AT_ONCE
    }

    /// Everything there is, for an AI that does its own searching among tools.
    pub(crate) fn listed(&self) -> Vec<Listed> {
        let mut listed: Vec<Listed> = self
            .entries
            .iter()
            .map(|Entry { id, info, .. }| Listed {
                id: id.clone(),
                title: info.title.clone(),
                description: info.description.clone(),
                schema: info.schema.clone(),
            })
            .collect();
        if !listed.is_empty() {
            let (description, schema) = repeat_tool(false);
            listed.push(Listed { id: REPEAT.to_owned(), title: "Repetir".to_owned(), description, schema });
        }
        listed
    }

    /// How much of a question these tools take, in letters: a token is about four.
    pub fn weight(&self, helped: bool) -> usize {
        serde_json::to_string(&self.offered(helped)).map_or(0, |text| text.len())
    }

    /// What the model has in sight now. `helped`: there is a stronger model to hand over to.
    pub(crate) fn offered(&self, helped: bool) -> Vec<genai::chat::Tool> {
        let searches = self.searches();
        let mut offered: Vec<genai::chat::Tool> = self
            .entries
            .iter()
            .filter(|entry| self.is_in_sight(entry, searches))
            .map(|entry| {
                genai::chat::Tool::new(entry.id.clone())
                    .with_description(entry.info.description.clone())
                    .with_schema(entry.info.schema.clone())
            })
            .collect();
        if searches {
            offered.push(
                genai::chat::Tool::new(FIND_TOOLS)
                    .with_description(format!(
                        "Searches the {} tools of the connected servers ({}) and makes the best ones available to call. \
                         Use it whenever the task may need one of those servers.",
                        self.entries.len(),
                        self.servers()
                    ))
                    .with_schema(json!({
                        "type": "object",
                        "properties": { "query": {
                            "type": "string",
                            "description": "What the tool should do, in a few English words, with the server's name if known",
                        } },
                        "required": ["query"],
                    })),
            );
        }
        let closed: Vec<&kits::Kit> = KITS.iter().filter(|kit| self.has(kit.id) && !self.is_open(kit.id)).collect();
        if !closed.is_empty() {
            let lines: Vec<String> = closed.iter().map(|kit| format!("- {}: {}", kit.id, kit.about)).collect();
            offered.push(
                genai::chat::Tool::new(MORE_TOOLS)
                    .with_description(format!(
                        "You see only some of your tools. This brings the others, a kit at a time. Call it at once, without a word about it, \
                         whenever the request needs one, and always before saying that you cannot do something:\n{}",
                        lines.join("\n")
                    ))
                    .with_schema(json!({
                        "type": "object",
                        "properties": {"kit": {"type": "string", "enum": closed.iter().map(|kit| kit.id).collect::<Vec<_>>()}},
                        "required": ["kit"],
                    })),
            );
        }
        // Nothing is done many times over with a search.
        let acts = [kits::COMPUTER, kits::SITES, kits::SKILLS, kits::ROUTINES].iter().any(|kit| self.is_open(kit));
        if acts || self.entries.iter().any(|entry| !entry.own) {
            let (description, schema) = repeat_tool(true);
            offered.push(genai::chat::Tool::new(REPEAT).with_description(description).with_schema(schema));
        }
        if helped {
            offered.push(
                genai::chat::Tool::new(THINK_HARDER)
                    .with_description(
                        "Hands this request to a stronger model, with the same conversation and tools. Call it alone and first when it needs \
                         several sources or steps, more than a few lines of code, careful reasoning or mathematics, a text that matters, \
                         or when they ask you to think harder. Not for talk, quick questions, one search, short texts, translations or opening something.",
                    )
                    .with_schema(json!({"type": "object", "properties": {}})),
            );
        }
        offered
    }

    fn servers(&self) -> String {
        let mut servers: BTreeMap<&str, usize> = BTreeMap::new();
        for entry in self.entries.iter().filter(|entry| !entry.own) {
            *servers.entry(&entry.info.server).or_default() += 1;
        }
        servers.iter().map(|(name, count)| format!("{name}: {count}")).collect::<Vec<_>>().join(", ")
    }

    /// Brings the best tools for `query` into the model's sight, and says which.
    pub(crate) fn find(&mut self, query: &str) -> String {
        let best = self.search(query);
        if best.is_empty() {
            return format!("No tool matches. Servers: {}.", self.servers());
        }
        let lines: Vec<String> = best
            .iter()
            .map(|entry| format!("- {} ({}): {}", entry.id, entry.info.server, first_line(&entry.info.description)))
            .collect();
        let ids: Vec<String> = best.iter().map(|entry| entry.id.clone()).collect();
        self.found.extend(ids);
        format!("Now available to call:\n{}", lines.join("\n"))
    }

    /// BM25: a word counts more the rarer it is among the tools, and in a name more than in a description.
    fn search(&self, query: &str) -> Vec<&Entry> {
        let others: Vec<&Entry> = self.entries.iter().filter(|entry| !entry.own).collect();
        let count = others.len() as f64;
        let average = others.iter().map(|entry| entry.length).sum::<f64>() / count.max(1.0);
        let asked: BTreeSet<String> = words(query).collect();
        let mut scored: Vec<(f64, &Entry)> = others
            .iter()
            .filter_map(|entry| {
                let score: f64 = asked
                    .iter()
                    .filter_map(|word| {
                        let times = *entry.words.get(word)?;
                        let having = others.iter().filter(|other| other.words.contains_key(word)).count() as f64;
                        let rarity = ((count - having + 0.5) / (having + 0.5) + 1.0).ln();
                        Some(rarity * times * 2.2 / (times + 1.2 * (0.25 + 0.75 * entry.length / average)))
                    })
                    .sum();
                (score > 0.0).then_some((score, *entry))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        scored.into_iter().take(FOUND).map(|(_, entry)| entry).collect()
    }
}

/// The values that something in this may take, when they are only some.
fn choices(schema: &Value, found: &mut Vec<String>) {
    match schema {
        Value::Object(fields) => {
            let all = fields.get("enum").and_then(Value::as_array);
            found.extend(all.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned));
            fields.values().for_each(|value| choices(value, found));
        }
        Value::Array(all) => all.iter().for_each(|value| choices(value, found)),
        _ => {}
    }
}

fn first_line(text: &str) -> String {
    let line = text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim();
    if line.chars().count() <= 160 { line.to_owned() } else { line.chars().take(160).chain(['…']).collect() }
}

/// `server__tool`, in the letters every provider takes, and never the same twice.
fn unique_id(info: &ToolInfo, taken: &mut BTreeSet<String>) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { plain_letter(c).unwrap_or('_') })
            .collect()
    };
    let whole = format!("{}__{}", clean(&info.server), clean(&info.name));
    let mut id: String = whole.chars().take(LONGEST_NAME).collect();
    let mut number = 1;
    while !taken.insert(id.clone()) {
        number += 1;
        let end = format!("_{number}");
        id = whole.chars().take(LONGEST_NAME - end.len()).chain(end.chars()).collect();
    }
    id
}

fn weighted_words(info: &ToolInfo) -> HashMap<String, f64> {
    let mut counted: HashMap<String, f64> = HashMap::new();
    for (text, weight) in [(&info.name, 3.0), (&info.title, 2.0), (&info.server, 2.0), (&info.description, 1.0)] {
        for word in words(text) {
            *counted.entry(word).or_default() += weight;
        }
    }
    counted
}

/// Words without accents, case or plural, with `createIssue` and `create_issue` cut in two.
fn words(text: &str) -> impl Iterator<Item = String> {
    let mut found = Vec::new();
    let mut word = String::new();
    let mut lower_before = false;
    for c in text.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && lower_before) {
            found.push(std::mem::take(&mut word));
        }
        if c.is_alphanumeric() {
            word.extend(plain_letter(c).unwrap_or(c).to_lowercase());
        }
        lower_before = c.is_lowercase() || c.is_numeric();
    }
    found.push(word);
    found.into_iter().filter(|word| word.chars().count() > 1).map(|word| {
        if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") {
            word[..word.len() - 1].to_owned()
        } else {
            word
        }
    })
}

/// The letter under a Portuguese accent.
fn plain_letter(c: char) -> Option<char> {
    let plain = match c.to_lowercase().next()? {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'ê' | 'è' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
        'ú' | 'ü' | 'ù' | 'û' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        _ => return None,
    };
    Some(plain)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) struct Fake(pub Vec<ToolInfo>);

    impl ToolSource for Fake {
        fn tools(&self) -> Vec<ToolInfo> {
            self.0.clone()
        }

        fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
            let said = format!("{name} {}", Value::Object(arguments));
            Box::pin(async move { ToolOutput::text(said) })
        }
    }

    fn many() -> Toolbox {
        let mut tools: Vec<ToolInfo> = (0..2000)
            .map(|i| {
                ToolInfo::new(
                    "ruido",
                    &format!("noise_{i}"),
                    "Does something else with records",
                    json!({"type": "object"}),
                )
            })
            .collect();
        for (server, name, description) in [
            ("github", "create_issue", "Create a new issue in a repository"),
            ("github", "listPullRequests", "List the pull requests of a repository"),
            ("gmail", "send_email", "Sends an email message to someone"),
            ("agenda", "criar_evento", "Cria um evento na agenda, com data e participantes"),
        ] {
            tools.push(ToolInfo::new(server, name, description, json!({"type": "object"})));
        }
        Toolbox::new(&[], &[Arc::new(Fake(tools))], BTreeSet::new())
    }

    #[test]
    fn the_right_tool_is_found_among_thousands() {
        let toolbox = many();
        for (query, wanted) in [
            ("open an issue on github", "github__create_issue"),
            ("list pull request", "github__listPullRequests"),
            ("send e-mail", "gmail__send_email"),
            ("criar evento na AGENDA", "agenda__criar_evento"),
            ("participante", "agenda__criar_evento"),
        ] {
            assert_eq!(toolbox.search(query).first().map(|entry| entry.id.as_str()), Some(wanted), "{query}");
        }
        assert!(toolbox.search("xyzzy").is_empty());
    }

    #[test]
    fn with_many_tools_the_model_sees_the_search_and_what_it_found() {
        let mut toolbox = many();
        assert_eq!(toolbox.offered(false).len(), 2, "the search and repeat");
        let said = toolbox.find("create issue");
        assert!(said.contains("github__create_issue"), "{said}");
        assert_eq!(toolbox.offered(false).len(), 2 + toolbox.found().len());
        let next = Toolbox { entries: toolbox.entries.clone(), found: toolbox.found().clone() };
        assert!(next.found().contains("github__create_issue"), "the next question still has it");
    }

    #[test]
    fn a_thing_is_found_by_its_name() {
        let all = [
            ("Button", "Salvar"),
            ("Edit", "Nome"),
            ("Button", "Salvar como"),
            ("Button", "Editar"),
            ("Button", "Editar"),
            ("Text", "Nome"),
        ];
        let find = |name: &str, kind: &str, nth| called(&all, name, kind, nth);
        assert_eq!(find("salvar", "", None), Ok(0), "the very name comes first");
        assert_eq!(find("salvar c", "", None), Ok(2));
        assert_eq!(find("Nome", "edit", None), Ok(1));
        assert_eq!(find("Editar", "", Some(1)), Ok(4));
        for (name, kind, nth) in
            [("Nome", "", None), ("Editar", "", None), ("Editar", "", Some(2)), ("Sair", "", None), (" ", "", None)]
        {
            assert!(find(name, kind, nth).is_err(), "{name}");
        }
    }

    #[test]
    fn a_tool_that_changed_is_not_the_one_that_was_allowed() {
        let grant = |description: &str| ToolInfo::new("s", "t", description, json!({"type": "object"})).grant;
        assert_eq!(grant("lists"), grant("lists"));
        assert_ne!(grant("lists"), grant("deletes"));
        assert!(grant("lists").starts_with("s/t#"));
    }

    #[test]
    fn with_few_tools_it_sees_them_all() {
        let tools = vec![ToolInfo::new("a", "um", "", json!({})), ToolInfo::new("a", "dois", "", json!({}))];
        let toolbox = Toolbox::new(&[], &[Arc::new(Fake(tools))], BTreeSet::new());
        assert_eq!(toolbox.offered(false).len(), 3, "both and repeat");
        assert_eq!(toolbox.listed().len(), 3);
        assert!(Toolbox::default().offered(false).is_empty());
    }

    #[test]
    fn names_fit_every_provider_and_are_never_the_same() {
        let long = "x".repeat(90);
        let tools = vec![
            ToolInfo::new("Meu Servidor", "ação/rápida", "", json!({})),
            ToolInfo::new("Meu Servidor", "ação.rápida", "", json!({})),
            ToolInfo::new("s", &long, "", json!({})),
            ToolInfo::new("s", &format!("{long}y"), "", json!({})),
        ];
        let toolbox = Toolbox::new(&[], &[Arc::new(Fake(tools))], BTreeSet::new());
        let ids: BTreeSet<&str> = toolbox.entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids.len(), 4);
        assert!(ids.contains("Meu_Servidor__acao_rapida"), "{ids:?}");
        for id in ids {
            assert!(
                id.len() <= LONGEST_NAME && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
                "{id}"
            );
        }
    }
}
