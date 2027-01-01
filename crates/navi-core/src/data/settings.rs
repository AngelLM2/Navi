//! What the person chose, in a file they can read: `%APPDATA%\Navi\config\settings.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::ai::provider::{Pair, Provider};
use crate::data::store;
use crate::theme::RICES;
use crate::tools::Trust;
use crate::tools::mcp::Server;

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+Space";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub provider: Provider,
    pub hotkey: String,
    pub rice: String,
    /// The model the person picked in each provider; without one, Navi chooses by what is asked.
    pub models: BTreeMap<Provider, String>,
    /// The providers used by the person's plan, in the program for it, and not by a key.
    pub by_plan: BTreeSet<Provider>,
    /// The model picked for each of those; without one, the plan's own.
    pub plan_models: BTreeMap<Provider, String>,
    /// The two of each provider that its list had the last time, to begin with before the list comes.
    pub pairs: BTreeMap<Provider, Pair>,
    /// The AIs that are on: "gemini", "codex". One of them answers, and may talk to the others.
    pub team: BTreeSet<String>,
    /// When one is over its limit, another of the team goes on.
    pub relay: bool,
    /// From before there were projects: it becomes one.
    #[serde(skip_serializing)]
    pub work_folder: Option<PathBuf>,
    pub code: Code,
    /// Another address for a provider: LM Studio, OpenRouter, a proxy, Ollama on another computer.
    pub endpoints: BTreeMap<Provider, String>,
    /// The MCP servers, by name.
    pub servers: BTreeMap<String, Server>,
    /// How much it does without asking.
    pub trust: Trust,
    /// The tools that run without asking: "server/tool".
    pub allowed: BTreeSet<String>,
    /// May the model see and use this computer? Off until the person turns it on.
    pub computer: bool,
    /// Searching and reading public pages.
    pub internet: bool,
    /// A browser window of Navi's own, for doing things on sites.
    pub browser: bool,
    /// Keeping facts about the person from one conversation to the next.
    pub memory: bool,
    /// Using what came with Navi of apps, sites, and how things are done well.
    pub base: bool,
    /// Keeping the conversations.
    pub history: bool,
    /// The person has asked something already: the examples are not shown any more.
    pub started: bool,
    pub voice: Voice,
    pub pet: Pet,
    pub access: Access,
    pub teaching: Teaching,
    pub guard: Guarding,
    pub updates: Updating,
}

/// Who works in the person's projects, and how.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Code {
    /// Who does it, by its id; empty lets Navi choose.
    pub maker: String,
    /// Who reads what was done: empty is another AI, if there is one; [`Code::NOBODY`] is nobody.
    pub reviewer: String,
    /// The plan is shown, and nothing changes before the person says yes.
    pub plan_first: bool,
}

impl Code {
    pub const NOBODY: &str = "nobody";
}

impl Default for Code {
    fn default() -> Self {
        Self { maker: String::new(), reviewer: String::new(), plan_first: true }
    }
}

/// What Navi is when nobody is using it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rest {
    /// The character, in a corner of the screen.
    #[default]
    Pet,
    /// Its window stays, as any other program's.
    Window,
    /// Nothing is seen until it is called.
    Hidden,
}

impl Rest {
    pub const ALL: [Self; 3] = [Self::Pet, Self::Window, Self::Hidden];
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pet {
    pub rest: Rest,
    /// Over the other windows.
    pub on_top: bool,
    /// How wide it is.
    pub size: u32,
    /// After so many minutes without use it sleeps; 0 is never.
    pub sleeps_after: u32,
    /// It says in a balloon what it is doing and what it answered.
    pub talks: bool,
    /// There is a button of it in the taskbar too.
    pub taskbar: bool,
    /// Where the person left it, in the screen's pixels.
    pub place: Option<[i32; 2]>,
}

impl Pet {
    pub const SIZES: [u32; 3] = [64, 92, 128];
    pub const SLEEPS: [u32; 4] = [2, 10, 30, 0];
}

impl Default for Pet {
    fn default() -> Self {
        Self {
            rest: Rest::Pet,
            on_top: true,
            size: Self::SIZES[1],
            sleeps_after: Self::SLEEPS[1],
            talks: true,
            taskbar: true,
            place: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    /// Which model, by its id; none until one was downloaded.
    pub model: String,
    /// "pt", "en", "es"; empty lets the model guess.
    pub language: String,
    /// Ask as soon as the key is let go, or leave the text to be read first.
    pub ask_at_once: bool,
    /// Come when it is called by its name: the microphone stays open. Off until the person wants it.
    pub wake: bool,
    /// What they call it; empty is “Navi”.
    pub called: String,
}

impl Default for Voice {
    fn default() -> Self {
        Self { model: String::new(), language: "pt".to_owned(), ask_at_once: true, wake: false, called: String::new() }
    }
}

/// For who sees badly, reads badly, or would rather listen or be shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Access {
    /// The keys that read the window aloud, and then pause and go on; empty is none.
    pub hotkey: String,
    /// The voice of the system that reads, by its id; empty is one of the language of the text.
    pub voice: String,
    /// How fast, in hundredths: 100 is as people talk.
    pub speed: u32,
    /// The color of the marks over what is being read.
    pub tone: String,
    /// The sentence being read, in large letters.
    pub captions: bool,
    /// How large Navi's own window is, in hundredths; 0 is as Windows shows its texts.
    pub size: u32,
    /// Black, white and yellow, whatever the rice.
    pub contrast: bool,
    /// It shows where to click, and leaves the clicking to the person.
    pub shows: bool,
}

impl Access {
    pub const TONES: [&str; 4] = ["yellow", "green", "blue", "pink"];
    pub const SIZES: [u32; 5] = [0, 100, 115, 130, 150];
}

impl Default for Access {
    fn default() -> Self {
        Self {
            hotkey: "Win+Alt+L".to_owned(),
            voice: String::new(),
            speed: 100,
            tone: Self::TONES[0].to_owned(),
            captions: false,
            size: Self::SIZES[0],
            contrast: false,
            shows: false,
        }
    }
}

/// The lessons one person records and another is taken through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Teaching {
    /// Each step is said aloud too.
    pub speaks: bool,
    /// One that comes in the folder of the downloads is offered.
    pub arrivals: bool,
    /// The ones that came until then were offered already, in seconds.
    pub seen: u64,
    /// What the person signs theirs with.
    pub by: String,
    /// The files of lessons open with Navi.
    pub opens: bool,
    /// The ones they stopped in the middle, by name, and in which step.
    pub halfway: BTreeMap<String, usize>,
}

impl Default for Teaching {
    fn default() -> Self {
        Self { speaks: false, arrivals: true, seen: 0, by: String::new(), opens: true, halfway: BTreeMap::new() }
    }
}

/// What is done about a newer Navi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Updating {
    /// It takes the place of this one when nobody is using the computer.
    #[default]
    Auto,
    /// It is brought, and waits for the person.
    Ask,
    /// Nobody looks for it, unless the person does.
    Off,
}

impl Updating {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Ask, Self::Off];
}

/// The guard against tricks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guarding {
    pub on: bool,
    /// In Firefox too. It is asked for apart because there it has a cost: a heavy page takes 57 MB more.
    pub firefox: bool,
    /// What the person does not want to hear of again: a site, a program.
    pub quiet: BTreeSet<String>,
}

impl Default for Guarding {
    fn default() -> Self {
        Self { on: true, firefox: false, quiet: BTreeSet::new() }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: Provider::default(),
            hotkey: DEFAULT_HOTKEY.to_owned(),
            rice: RICES[0].id.to_owned(),
            models: BTreeMap::new(),
            by_plan: BTreeSet::new(),
            plan_models: BTreeMap::new(),
            pairs: BTreeMap::new(),
            team: BTreeSet::new(),
            relay: false,
            work_folder: None,
            code: Code::default(),
            endpoints: BTreeMap::new(),
            servers: BTreeMap::new(),
            trust: Trust::Ask,
            allowed: BTreeSet::new(),
            computer: false,
            internet: true,
            browser: true,
            memory: true,
            base: true,
            history: true,
            started: false,
            voice: Voice::default(),
            pet: Pet::default(),
            access: Access::default(),
            teaching: Teaching::default(),
            guard: Guarding::default(),
            updates: Updating::default(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("não consegui ler {path}: {cause}")]
    Read { path: PathBuf, cause: io::Error },
    #[error("{path} tem um erro: {cause}")]
    Parse { path: PathBuf, cause: Box<toml::de::Error> },
    #[error("não consegui salvar {path}: {cause}")]
    Write { path: PathBuf, cause: io::Error },
}

impl Settings {
    /// Where the file is; nothing when the system does not say where the person's folder is.
    pub fn default_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("", "", "Navi").map(|dirs| dirs.config_dir().join("settings.toml"))
    }

    /// The file, or the defaults when there is none yet. A file with an error is an error: saving the
    /// defaults over it would lose what the person wrote.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(cause) => return Err(SettingsError::Read { path: path.to_owned(), cause }),
        };
        toml::from_str(&text).map_err(|cause| SettingsError::Parse { path: path.to_owned(), cause: Box::new(cause) })
    }

    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other);
        text.and_then(|text| store::write(path, &text))
            .map_err(|cause| SettingsError::Write { path: path.to_owned(), cause })
    }

    /// Who answers for most things and who for what is hard, among `models` when there is a list.
    pub fn pair(&self, provider: Provider, models: &[String]) -> Option<Pair> {
        let known = if models.is_empty() { self.pairs.get(&provider).cloned() } else { None };
        known.or_else(|| provider.pair(models))
    }

    pub fn uses_plan(&self) -> bool {
        self.by_plan.contains(&self.provider)
    }

    /// The one the person picked; nothing when the choice is Navi's.
    pub fn model(&self) -> Option<&str> {
        let models = if self.uses_plan() { &self.plan_models } else { &self.models };
        models.get(&self.provider).map(String::as_str).filter(|model| !model.is_empty())
    }

    /// Empty gives the choice back to Navi.
    pub fn set_model(&mut self, model: &str) {
        let models = if self.uses_plan() { &mut self.plan_models } else { &mut self.models };
        models.insert(self.provider, model.trim().to_owned());
    }

    /// The server and all that was allowed to it: another with the same name starts from nothing.
    pub fn remove_server(&mut self, name: &str) {
        self.servers.remove(name);
        self.allowed.retain(|grant| grant.split_once('/').is_none_or(|(server, _)| server != name));
    }

    pub fn endpoint(&self) -> Option<&str> {
        self.endpoints.get(&self.provider).map(|e| e.trim()).filter(|e| !e.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_as_it_was_saved() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("new").join("settings.toml");
        let mut settings = Settings { provider: Provider::OpenAi, rice: "diva-stage".into(), ..Settings::default() };
        settings.set_model("  some-model ");
        settings.endpoints.insert(Provider::OpenAi, "http://localhost:1234/v1/".into());
        settings.save(&path).expect("saved");
        assert_eq!(Settings::load(&path).expect("read"), settings);
        assert_eq!(settings.model(), Some("some-model"));

        settings.by_plan.insert(Provider::OpenAi);
        assert_eq!(settings.model(), None, "the plan has its own");
        settings.trust = Trust::Full;
        settings.pet = Pet { rest: Rest::Window, place: Some([-5, 9]), ..Pet::default() };
        settings.provider = Provider::Claude;
        settings.save(&path).expect("saved over the old one");
        let read = Settings::load(&path).expect("read");
        assert_eq!(read, settings);
        assert_eq!(read.model(), None, "Navi chooses");
    }

    #[test]
    fn a_removed_server_leaves_nothing_allowed() {
        let mut settings = Settings::default();
        settings.servers.insert("github".into(), Server::default());
        settings.allowed.extend(["github/create_issue".to_owned(), "github-2/x".to_owned()]);
        settings.remove_server("github");
        assert!(settings.servers.is_empty());
        assert_eq!(settings.allowed.iter().collect::<Vec<_>>(), ["github-2/x"]);
    }

    #[test]
    fn no_file_is_the_defaults() {
        let folder = tempfile::tempdir().expect("a folder");
        assert_eq!(Settings::load(&folder.path().join("none.toml")).expect("defaults"), Settings::default());
    }

    #[test]
    fn a_broken_file_is_an_error_and_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings.toml");
        fs::write(&path, "provider = ").expect("written");
        assert!(matches!(Settings::load(&path), Err(SettingsError::Parse { .. })));
        assert_eq!(fs::read_to_string(&path).expect("read"), "provider = ");
    }

    #[test]
    fn a_file_from_an_older_version_keeps_what_it_has() {
        let settings: Settings = toml::from_str("rice = \"fjord-frost\"\nsomething_new = 1\n").expect("read");
        assert_eq!(settings.rice, "fjord-frost");
        assert_eq!(settings.hotkey, DEFAULT_HOTKEY);
    }
}
