//! What Navi learned of an app or a site: where things are in it, and how they get done. It reads its own
//! notes when it is there again, instead of finding everything out once more.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::data::base::BASE;
use crate::data::store::{self, plain};

const MOST: usize = 200;
const LONGEST: usize = 2500;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub name: String,
    pub notes: String,
}

#[derive(Debug, Default)]
pub struct Places {
    all: BTreeMap<String, Place>,
    /// What came with Navi is used where it has no notes of its own.
    pub with_base: bool,
    path: Option<PathBuf>,
    pub trouble: Option<String>,
}

impl Places {
    pub fn open(path: Option<PathBuf>) -> Self {
        let kept = store::open(path);
        Self { all: kept.value, with_base: false, path: kept.path, trouble: kept.trouble }
    }

    pub fn list(&self) -> impl Iterator<Item = &Place> {
        self.all.values()
    }

    /// In the place of what was noted before.
    pub fn note(&mut self, name: &str, notes: &str) -> Result<(), String> {
        let (key, notes) = (plain(name), notes.trim());
        if key.is_empty() || notes.is_empty() {
            return Err("it needs the place and the notes".to_owned());
        }
        if notes.chars().count() > LONGEST {
            return Err(format!("too long: at most {LONGEST} letters"));
        }
        if self.all.len() >= MOST && !self.all.contains_key(&key) {
            return Err("there are too many places: the person can remove some in the settings".to_owned());
        }
        self.all.insert(key, Place { name: name.trim().to_owned(), notes: notes.to_owned() });
        self.write().map_err(|error| format!("it could not be saved: {error}"))
    }

    pub fn of(&self, name: &str) -> Option<&Place> {
        let name = plain(name);
        self.all.get(&name).or_else(|| if self.with_base { BASE.places.get(&name) } else { None })
    }

    pub fn remove(&mut self, name: &str) -> io::Result<()> {
        self.all.remove(&plain(name));
        self.write()
    }

    fn write(&self) -> io::Result<()> {
        self.path.as_deref().map_or(Ok(()), |path| store::save(path, &self.all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_known_again_by_its_name() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("lugares.json");
        let mut places = Places::open(Some(path.clone()));
        places.note("Bloco de Notas", "Salvar: ctrl+s").expect("noted");
        places.note("bloco de notas", "Salvar: ctrl+s. Novo: ctrl+n").expect("noted again");
        assert!(places.note("x", &"a".repeat(LONGEST + 1)).is_err());
        let mut again = Places::open(Some(path));
        assert_eq!(again.list().count(), 1);
        assert_eq!(again.of("BLOCO DE NOTAS").map(|place| place.notes.as_str()), Some("Salvar: ctrl+s. Novo: ctrl+n"));
        again.remove("Bloco de notas").expect("removed");
        assert!(again.of("bloco de notas").is_none());
        assert!(again.of("youtube.com").is_none());
        again.with_base = true;
        assert!(again.of("youtube.com").is_some_and(|place| place.notes.contains("search_query")));
        again.note("youtube.com", "Do meu jeito").expect("noted");
        assert_eq!(again.of("youtube.com").map(|place| place.notes.as_str()), Some("Do meu jeito"), "its own wins");
    }
}
