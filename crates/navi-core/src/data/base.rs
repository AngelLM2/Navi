//! What Navi knows when it arrives, before anybody taught it anything (`base/`): how common apps and sites
//! work, how things are done well, and names that the voice writes wrong. What the person teaches wins.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::data::places::Place;
use crate::data::store::plain;
use crate::tools::kits;

#[derive(Debug, Deserialize)]
struct Note {
    ids: Vec<String>,
    name: String,
    notes: String,
}

#[derive(Debug, Deserialize)]
struct Notes {
    lugar: Vec<Note>,
}

#[derive(Debug, Default, Deserialize)]
struct Lessons {
    sempre: Vec<String>,
    computador: Vec<String>,
    sites: Vec<String>,
    leitura: Vec<String>,
    projetos: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Words {
    palavras: Vec<(String, String)>,
}

#[derive(Debug, Default)]
pub(crate) struct Base {
    /// By each of the names it may have.
    pub places: BTreeMap<String, Place>,
    pub always: Vec<String>,
    /// What goes with the tools of each kit, and only then.
    pub kits: [(&'static str, Vec<String>); 3],
    pub projects: Vec<String>,
    /// As it is heard, and as it is written.
    pub words: Vec<(String, String)>,
}

/// The files go inside the program and are read once. One that does not read is left out; a test keeps
/// that from happening.
pub(crate) static BASE: LazyLock<Base> = LazyLock::new(|| {
    let notes = toml::from_str::<Notes>(include_str!("../../base/lugares.toml")).map(|notes| notes.lugar);
    let lessons: Lessons = toml::from_str(include_str!("../../base/licoes.toml")).unwrap_or_default();
    let words: Words = toml::from_str(include_str!("../../base/palavras.toml")).unwrap_or_default();
    let places = notes.unwrap_or_default().into_iter().flat_map(|Note { ids, name, notes }| {
        ids.into_iter().map(move |id| (plain(&id), Place { name: name.clone(), notes: notes.clone() }))
    });
    Base {
        places: places.collect(),
        always: lessons.sempre,
        kits: [(kits::COMPUTER, lessons.computador), (kits::SITES, lessons.sites), (kits::ALOUD, lessons.leitura)],
        projects: lessons.projetos,
        words: words.palavras,
    }
});

/// How much there is, for the person: lessons, and apps and sites.
pub fn size() -> (usize, usize) {
    let base = &*BASE;
    let mut names: Vec<&str> = base.places.values().map(|place| place.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let of_kits: usize = base.kits.iter().map(|(_, lessons)| lessons.len()).sum();
    (base.always.len() + of_kits + base.projects.len(), names.len())
}

/// All of it, to be read by the person.
pub fn written() -> String {
    let files = [
        include_str!("../../base/licoes.toml"),
        include_str!("../../base/lugares.toml"),
        include_str!("../../base/palavras.toml"),
    ];
    files.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_that_came_is_read() {
        let base = &*BASE;
        assert!(
            base.places.len() > 25
                && base.always.len() >= 3
                && base.kits.iter().all(|(_, lessons)| !lessons.is_empty())
                && base.projects.len() >= 7
                && base.words.len() > 15
        );
        assert_eq!(base.places["excel"].name, "Excel");
        assert_eq!(base.places["web whatsapp com"].name, base.places["whatsapp"].name);
        for (id, place) in &base.places {
            assert!(place.notes.len() > 40 && place.notes.len() < 700, "{id}: {}", place.notes.len());
        }
        // They go with every conversation.
        let all: usize = base.always.iter().map(String::len).sum();
        assert!(all < 500, "{all}");
        for (heard, meant) in &base.words {
            assert!(!heard.is_empty() && heard == &heard.to_lowercase() && heard != meant, "{heard}");
        }
        assert!(written().contains("[[lugar]]"));
    }
}
