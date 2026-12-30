//! What Navi knows about the person from one conversation to the next. In a file they can read, and
//! nothing gets in it without showing in the conversation.

use std::fmt::Write as _;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::data::store::{self, plain};

/// All of it goes with each conversation: past this it would cost more than it helps.
const MOST: usize = 120;
const LONGEST: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub id: u32,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Memory {
    facts: Vec<Fact>,
    path: Option<PathBuf>,
    /// What was wrong with its file, for the person.
    pub trouble: Option<String>,
}

impl Memory {
    pub fn open(path: Option<PathBuf>) -> Self {
        let kept = store::open(path);
        Self { facts: kept.value, path: kept.path, trouble: kept.trouble }
    }

    pub fn facts(&self) -> &[Fact] {
        &self.facts
    }

    /// The error is for the model.
    pub fn add(&mut self, text: &str) -> Result<u32, String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Err("there is nothing to remember in that".to_owned());
        }
        if text.chars().count() > LONGEST {
            return Err(format!("too long: one short fact at a time, up to {LONGEST} characters"));
        }
        if let Some(same) = self.facts.iter().find(|fact| plain(&fact.text) == plain(&text)) {
            return Ok(same.id);
        }
        if self.facts.len() >= MOST {
            return Err("the memory is full: forget something old first".to_owned());
        }
        let id = self.facts.iter().map(|fact| fact.id).max().unwrap_or(0) + 1;
        self.facts.push(Fact { id, text });
        self.save().map_err(|error| format!("it could not be saved: {error}"))?;
        Ok(id)
    }

    pub fn remove(&mut self, id: u32) -> Result<Option<Fact>, io::Error> {
        let Some(at) = self.facts.iter().position(|fact| fact.id == id) else { return Ok(None) };
        let fact = self.facts.remove(at);
        self.save()?;
        Ok(Some(fact))
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.facts.clear();
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        self.path.as_deref().map_or(Ok(()), |path| store::save(path, &self.facts))
    }

    /// For the beginning of a conversation; empty when there is nothing.
    pub fn told(&self) -> String {
        self.facts.iter().fold(String::new(), |mut all, fact| {
            let _ = writeln!(all, "- [{}] {}", fact.id, fact.text);
            all
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_the_next_time() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("memoria.json");
        let mut memory = Memory::open(Some(path.clone()));
        assert_eq!(memory.add("  Mora em\nRecife "), Ok(1));
        assert_eq!(memory.add("mora em recife."), Ok(1), "once is enough");
        assert_eq!(memory.add("Prefere respostas curtas"), Ok(2));
        assert!(memory.add(&"a".repeat(400)).is_err());

        let mut again = Memory::open(Some(path.clone()));
        assert_eq!(again.told(), "- [1] Mora em Recife\n- [2] Prefere respostas curtas\n");
        assert_eq!(again.remove(1).expect("saved").map(|fact| fact.text).as_deref(), Some("Mora em Recife"));
        assert_eq!(again.remove(1).expect("saved"), None);
        assert_eq!(again.add("Usa Windows 11"), Ok(3), "a number is not used again for something else");
        again.clear().expect("saved");
        assert!(Memory::open(Some(path)).facts().is_empty());
    }
}
