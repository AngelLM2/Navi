//! The conversations that ended, each in a file on this computer: what was said, never the pictures.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::ai::conversation::Part;
use crate::data::store::{self, plain};

/// Past this, the ones not used for longer go away.
pub const MOST: usize = 300;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub question: String,
    pub answer: Vec<Part>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub id: String,
    /// Seconds since 1970, of the last answer.
    pub when: u64,
    /// The project it was about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub exchanges: Vec<Said>,
}

impl Saved {
    pub fn title(&self) -> String {
        let question = self.exchanges.first().map_or("", |said| said.question.as_str());
        let line = question.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.chars().count() <= 70 { line } else { line.chars().take(70).chain(['…']).collect() }
    }

    fn has(&self, words: &[&str]) -> bool {
        let mut all = String::new();
        for said in &self.exchanges {
            all.push_str(&said.question);
            for part in &said.answer {
                if let Part::Text(text) = part {
                    all.push(' ');
                    all.push_str(text);
                }
            }
            all.push(' ');
        }
        let all = plain(&all);
        words.iter().all(|word| all.contains(word))
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

/// A name for a new one, in the order they began, and never the same twice.
pub fn new_id() -> String {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_millis() as u64);
    let next = |last: u64| Some(now.max(last + 1));
    let last = LAST.try_update(Ordering::Relaxed, Ordering::Relaxed, next).unwrap_or_default();
    now.max(last + 1).to_string()
}

fn file(folder: &Path, id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_digit());
    safe.then(|| folder.join(format!("{id}.json")))
}

pub fn save(folder: &Path, conversation: &Saved) -> io::Result<()> {
    let path = file(folder, &conversation.id).ok_or(io::ErrorKind::InvalidInput)?;
    let is_new = !path.exists();
    store::save(&path, conversation)?;
    if is_new {
        let used = |path: &PathBuf| fs::metadata(path).and_then(|about| about.modified()).unwrap_or(UNIX_EPOCH);
        let mut files = files(folder);
        files.sort_by_cached_key(used);
        for old in files.iter().take(files.len().saturating_sub(MOST)) {
            fs::remove_file(old)?;
        }
    }
    Ok(())
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries.filter(|path| path.extension().is_some_and(|end| end == "json")).collect()
}

pub fn count(folder: &Path) -> usize {
    files(folder).len()
}

/// The ones that have all the words of `looking_for`, the latest first.
pub fn list(folder: &Path, looking_for: &str) -> Vec<Saved> {
    let looking_for = plain(looking_for);
    let words: Vec<&str> = looking_for.split_whitespace().collect();
    let mut found: Vec<Saved> = files(folder)
        .iter()
        .filter_map(|path| serde_json::from_str(&fs::read_to_string(path).ok()?).ok())
        .filter(|saved: &Saved| !saved.exchanges.is_empty() && saved.has(&words))
        .collect();
    found.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| b.id.cmp(&a.id)));
    found
}

pub fn open(folder: &Path, id: &str) -> Option<Saved> {
    serde_json::from_str(&fs::read_to_string(file(folder, id)?).ok()?).ok()
}

/// Where what some work changed is kept, for all the conversations that have any. Nothing when one of them
/// cannot be read: it is not known, then, what it has.
pub fn stores(folder: &Path) -> Option<BTreeSet<PathBuf>> {
    let changed = |part: &Part| match part {
        Part::Changed(changes) => Some(changes.store().to_owned()),
        _ => None,
    };
    let read = |path: &PathBuf| serde_json::from_str::<Saved>(&fs::read_to_string(path).ok()?).ok();
    let all = files(folder).iter().map(read).collect::<Option<Vec<Saved>>>()?;
    Some(all.iter().flat_map(|saved| &saved.exchanges).flat_map(|said| &said.answer).filter_map(changed).collect())
}

pub fn remove(folder: &Path, id: &str) -> io::Result<()> {
    file(folder, id).map_or(Ok(()), fs::remove_file)
}

pub fn clear(folder: &Path) -> io::Result<()> {
    files(folder).iter().try_for_each(fs::remove_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, when: u64, question: &str, answer: &str) -> Saved {
        let said = Said { question: question.into(), answer: vec![Part::Text(answer.into())] };
        Saved { id: id.into(), when, exchanges: vec![said], ..Saved::default() }
    }

    #[test]
    fn they_are_found_by_what_was_said() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = folder.path().join("conversas");
        assert!(list(&folder, "").is_empty());
        save(&folder, &saved("1", 10, "Como faço pão?", "Com farinha e fermento.")).expect("saved");
        save(&folder, &saved("2", 20, "Notebook bom", "Depende do preço.")).expect("saved");
        let ids = |words: &str| list(&folder, words).into_iter().map(|saved| saved.id).collect::<Vec<_>>();
        assert_eq!((ids(""), count(&folder)), (vec!["2".to_owned(), "1".to_owned()], 2));
        assert_eq!(ids("PAO farinha"), ["1"]);
        assert_eq!(ids("farinha preço"), Vec::<String>::new());
        save(&folder, &saved("1", 30, "Como faço pão?", "Agora com azeite.")).expect("saved again");
        assert_eq!(ids(""), ["1", "2"]);
        assert_eq!(open(&folder, "1").map(|saved| saved.title()).as_deref(), Some("Como faço pão?"));
        remove(&folder, "1").expect("removed");
        assert_eq!(ids(""), ["2"]);
        clear(&folder).expect("cleared");
        assert!(ids("").is_empty());
    }

    #[test]
    fn an_id_is_never_a_path() {
        let folder = tempfile::tempdir().expect("a folder");
        assert!(save(folder.path(), &saved("../x", 1, "a", "b")).is_err());
        assert!(open(folder.path(), "../../etc/passwd").is_none());
    }
}
