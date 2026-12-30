//! What the person chose, in a file they can read: `%APPDATA%\Navi\config\settings.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::mcp::Server;
use crate::provider::Provider;
use crate::theme::RICES;

pub const DEFAULT_HOTKEY: &str = "Ctrl+Shift+Space";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub provider: Provider,
    pub hotkey: String,
    pub rice: String,
    /// The model of each provider, so going back to one finds it as it was.
    pub models: BTreeMap<Provider, String>,
    /// Another address for a provider: LM Studio, OpenRouter, a proxy, Ollama on another computer.
    pub endpoints: BTreeMap<Provider, String>,
    /// The MCP servers, by name.
    pub servers: BTreeMap<String, Server>,
    /// The tools that run without asking: "server/tool".
    pub allowed: BTreeSet<String>,
    /// May the model see and use this computer? Off until the person turns it on.
    pub computer: bool,
    pub voice: Voice,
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
}

impl Default for Voice {
    fn default() -> Self {
        Self { model: String::new(), language: "pt".to_owned(), ask_at_once: true }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            provider: Provider::default(),
            hotkey: DEFAULT_HOTKEY.to_owned(),
            rice: RICES[0].id.to_owned(),
            models: BTreeMap::new(),
            endpoints: BTreeMap::new(),
            servers: BTreeMap::new(),
            allowed: BTreeSet::new(),
            computer: false,
            voice: Voice::default(),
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

    /// Written beside and then put in place: a crash in the middle leaves the old file whole.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let write = || -> io::Result<()> {
            let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let beside = path.with_extension("toml.new");
            let mut file = fs::File::create(&beside)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&beside, path)
        };
        write().map_err(|cause| SettingsError::Write { path: path.to_owned(), cause })
    }

    pub fn model(&self) -> &str {
        self.models.get(&self.provider).map_or(self.provider.first_model(), String::as_str)
    }

    pub fn set_model(&mut self, model: &str) {
        self.models.insert(self.provider, model.trim().to_owned());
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
        assert_eq!(settings.model(), "some-model");

        settings.provider = Provider::Claude;
        settings.save(&path).expect("saved over the old one");
        assert_eq!(Settings::load(&path).expect("read").model(), Provider::Claude.first_model());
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
