//! Things the person does together: said by name, they are done at once, without asking an AI for what
//! is only opening.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::data::store::{self, plain};

const MOST: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routine {
    pub name: String,
    /// Apps by their Start menu name, pages, files or folders.
    pub open: Vec<String>,
    /// What is asked after that; empty when opening is all.
    pub ask: String,
}

#[derive(Debug, Default)]
pub struct Routines {
    list: Vec<Routine>,
    path: Option<PathBuf>,
    /// What was wrong with its file, for the person.
    pub trouble: Option<String>,
}

/// What people say before the name of what they want.
const BEFORE: &[&str] = &[
    "navi", "ei", "oi", "por", "favor", "roda", "rodar", "rode", "faz", "faca", "fazer", "executa", "executar",
    "execute", "inicia", "iniciar", "inicie", "ativa", "ativar", "modo", "a", "o", "minha", "meu", "rotina", "de",
    "do",
];

impl Routines {
    pub fn open(path: Option<PathBuf>) -> Self {
        let kept = store::open(path);
        Self { list: kept.value, path: kept.path, trouble: kept.trouble }
    }

    pub fn list(&self) -> &[Routine] {
        &self.list
    }

    /// One with the same name takes its place. The error is for whoever is adding it.
    pub fn save(&mut self, routine: Routine) -> Result<(), String> {
        let routine = Routine {
            name: routine.name.split_whitespace().collect::<Vec<_>>().join(" "),
            open: routine.open.iter().map(|what| what.trim().to_owned()).filter(|what| !what.is_empty()).collect(),
            ask: routine.ask.trim().to_owned(),
        };
        if plain(&routine.name).is_empty() {
            return Err("Falta o nome da rotina.".to_owned());
        }
        if routine.open.is_empty() && routine.ask.is_empty() {
            return Err("Diga o que a rotina abre ou pede.".to_owned());
        }
        match self.list.iter().position(|other| plain(&other.name) == plain(&routine.name)) {
            Some(same) => self.list[same] = routine,
            None if self.list.len() >= MOST => return Err("Já há rotinas demais: apague alguma.".to_owned()),
            None => self.list.push(routine),
        }
        self.write().map_err(|error| format!("Não consegui guardar a rotina: {error}"))
    }

    pub fn remove(&mut self, name: &str) -> io::Result<()> {
        self.list.retain(|routine| routine.name != name);
        self.write()
    }

    fn write(&self) -> io::Result<()> {
        self.path.as_deref().map_or(Ok(()), |path| store::save(path, &self.list))
    }

    /// The one that `said` calls: its name and nothing else, but for what people say around it.
    pub fn called(&self, said: &str) -> Option<&Routine> {
        let said = plain(said);
        let words: Vec<&str> = said.split(' ').collect();
        // “modo foco” is that one, even if there is also a “foco”.
        if let Some(exact) = self.list.iter().find(|routine| plain(&routine.name) == said) {
            return Some(exact);
        }
        self.list.iter().find(|routine| {
            let name = plain(&routine.name);
            (0..words.len())
                .take_while(|&at| words[..at].iter().all(|word| BEFORE.contains(word)))
                .any(|at| words[at..].join(" ") == name || words[at..].join(" ") == format!("{name} por favor"))
        })
    }

    /// What the person typed that it opens, with commas in between; an address may have some of its own.
    pub fn split(opens: &str) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for piece in opens.split(',') {
            match all.last_mut() {
                Some(last) if last.contains("://") && !piece.starts_with(' ') && !piece.contains("://") => {
                    last.push(',');
                    last.push_str(piece);
                }
                _ => all.push(piece.trim_start().to_owned()),
            }
        }
        all.iter().map(|what| what.trim().to_owned()).filter(|what| !what.is_empty()).collect()
    }

    /// For the beginning of a conversation; empty when there is none.
    pub fn told(&self) -> String {
        self.list
            .iter()
            .map(|routine| {
                let then = if routine.ask.is_empty() { String::new() } else { format!("; then: {}", routine.ask) };
                format!("- “{}”: opens {}{then}\n", routine.name, routine.open.join(", "))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine(name: &str) -> Routine {
        Routine { name: name.into(), open: vec!["Spotify".into()], ask: String::new() }
    }

    #[test]
    fn it_is_called_by_its_name() {
        let mut routines = Routines::default();
        routines.save(routine("Começar o dia")).expect("saved");
        routines.save(routine("Foco")).expect("saved");
        let called = |said: &str| routines.called(said).map(|routine| routine.name.as_str());
        for said in ["começar o dia", "Começar o dia.", "Navi, começar o dia", "roda a rotina começar o dia, por favor"]
        {
            assert_eq!(called(said), Some("Começar o dia"), "{said}");
        }
        assert_eq!(called("modo foco"), Some("Foco"));
        assert_eq!(
            Routines::split("Spotify,Gmail, https://maps.com/@-8,-34,15z, https://a.b"),
            ["Spotify", "Gmail", "https://maps.com/@-8,-34,15z", "https://a.b"]
        );
        routines.save(routine("Modo foco")).expect("saved");
        assert_eq!(routines.called("modo foco").map(|r| r.name.as_str()), Some("Modo foco"), "the exact one first");
        let called = |said: &str| routines.called(said).map(|routine| routine.name.as_str());
        for said in ["como começar o dia bem?", "o que é foco", "começar", "", "roda a rotina"] {
            assert_eq!(called(said), None, "{said}");
        }
    }

    #[test]
    fn it_stays_and_can_be_changed() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("rotinas.json");
        let mut routines = Routines::open(Some(path.clone()));
        assert!(routines.save(Routine::default()).is_err());
        assert!(routines.save(Routine { name: "x".into(), ..Routine::default() }).is_err(), "it does nothing");
        routines.save(routine("Foco")).expect("saved");
        routines.save(Routine { ask: "o que tenho hoje?".into(), ..routine("foco") }).expect("saved");
        let again = Routines::open(Some(path));
        assert_eq!(again.list().len(), 1);
        assert_eq!(again.told(), "- “foco”: opens Spotify; then: o que tenho hoje?\n");
    }
}
