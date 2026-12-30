//! Things the person does together: said by name, they are done at once, without asking an AI for what
//! is only opening.

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::data::schedule::{Moment, When};
use crate::data::store::{self, plain};

const MOST: usize = 60;

/// One use of a tool, or one small question to the AI, in something that repeats.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tool: String,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub arguments: Map<String, Value>,
    /// Asked of the AI, in place of a tool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub think: Option<String>,
    /// The name its answer gets, for the steps after it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<String>,
    /// It goes on even if this does not work.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub may_fail: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Routine {
    pub name: String,
    /// Apps by their Start menu name, pages, files or folders.
    pub open: Vec<String>,
    /// What is done after that, always the same way and without an AI...
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// ...for each of these, if there are any.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Map<String, Value>>,
    /// What is asked at the end; empty when the rest is all.
    pub ask: String,
    /// When it runs by itself, in the person's words; empty when it only runs if called.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub when: String,
    /// The minute (since 1970) it last ran by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<i64>,
}

impl Routine {
    /// What it does, for the person.
    pub fn in_words(&self) -> String {
        let mut said = Vec::new();
        if !self.when.is_empty() {
            said.push(format!("Roda sozinha: {}.", self.when));
        }
        if !self.open.is_empty() {
            said.push(format!("Abre {}.", self.open.join(", ")));
        }
        match (self.steps.len(), self.items.len()) {
            (0, _) => {}
            (1, 0 | 1) => said.push("Faz 1 passo.".to_owned()),
            (steps, 0 | 1) => said.push(format!("Faz {steps} passos.")),
            (steps, items) => said.push(format!("Repete {steps} passos para {items} itens.")),
        }
        if !self.ask.is_empty() {
            said.push(format!("Pergunta “{}”.", self.ask));
        }
        said.join(" ")
    }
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

/// Since 1970.
fn minute_now() -> i64 {
    jiff::Timestamp::now().as_second().div_euclid(60)
}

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
            when: routine.when.trim().to_owned(),
            ..routine
        };
        if plain(&routine.name).is_empty() {
            return Err("Falta o nome da rotina.".to_owned());
        }
        if routine.open.is_empty() && routine.ask.is_empty() && routine.steps.is_empty() {
            return Err("Diga o que a rotina abre ou pede.".to_owned());
        }
        if !routine.when.is_empty() && When::read(&routine.when).is_none() {
            return Err(format!(
                "Não entendi quando: “{}”. Tente “todo dia 09:00”, “seg a sex 08:30” ou “a cada 30 min”.",
                routine.when
            ));
        }
        // What was just done by hand, or saved a little after its time, waits for the next one.
        let same = self.list.iter().find(|other| plain(&other.name) == plain(&routine.name));
        let last = same.filter(|same| same.when == routine.when).and_then(|same| same.last);
        let last = last.or_else(|| Some(minute_now())).filter(|_| !routine.when.is_empty());
        let routine = Routine { last, ..routine };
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

    /// The next one that should run by itself now. It counts as run from here on.
    pub fn due(&mut self, now: Moment) -> Option<Routine> {
        let (at, moment) = self
            .list
            .iter()
            .enumerate()
            .find_map(|(at, routine)| Some((at, When::read(&routine.when)?.due(routine.last, now)?)))?;
        self.list[at].last = Some(moment);
        // If it cannot be written, at worst it runs again when Navi is opened within the same minutes.
        let _ = self.write();
        Some(self.list[at].clone())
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
        self.list.iter().map(|routine| format!("- “{}”: {}\n", routine.name, routine.in_words())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine(name: &str) -> Routine {
        Routine { name: name.into(), open: vec!["Spotify".into()], ..Routine::default() }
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
        assert!(routines.save(Routine { when: "um dia desses".into(), ..routine("x") }).is_err());
        routines.save(Routine { when: "a cada 30 min".into(), ..routine("Checar") }).expect("saved");
        let saved = minute_now();
        let after = |minutes| Moment { day: 0, minute: 0, absolute: saved + minutes };
        assert_eq!(routines.due(after(0)), None, "it was just saved");
        assert_eq!(routines.due(after(31)).map(|routine| routine.name), Some("Checar".into()));
        assert_eq!(routines.due(after(50)), None);
        assert!(routines.due(after(62)).is_some());
        assert_eq!(again.told(), "- “foco”: Abre Spotify. Pergunta “o que tenho hoje?”.\n");
    }
}
