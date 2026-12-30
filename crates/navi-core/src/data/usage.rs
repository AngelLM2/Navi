//! How much each AI was used, day by day: those by key do not say how much is left, so Navi counts.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::data::store;

const MOST_DAYS: usize = 31;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub asks: u64,
    /// Tokens.
    pub read: u64,
    pub written: u64,
}

#[derive(Debug, Default)]
pub struct Usage {
    days: BTreeMap<String, BTreeMap<String, Spent>>,
    path: Option<PathBuf>,
}

pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

impl Usage {
    pub fn open(path: Option<PathBuf>) -> Self {
        let kept = store::open(path);
        Self { days: kept.value, path: kept.path }
    }

    pub fn add(&mut self, who: &str, tokens: [u64; 2]) {
        let spent = self.days.entry(today()).or_default().entry(who.to_owned()).or_default();
        spent.asks += 1;
        spent.read += tokens[0];
        spent.written += tokens[1];
        while self.days.len() > MOST_DAYS {
            self.days.pop_first();
        }
        if let Some(path) = &self.path {
            // Only a count: without it, everything else goes on.
            let _ = store::save(path, &self.days);
        }
    }

    pub fn today(&self, who: &str) -> Spent {
        self.days.get(&today()).and_then(|day| day.get(who)).copied().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_and_forgets_what_is_old() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("uso.json");
        let old: BTreeMap<String, BTreeMap<String, Spent>> =
            (1..=40).map(|day| (format!("1999-01-{day:02}"), BTreeMap::new())).collect();
        store::save(&path, &old).expect("saved");
        let mut usage = Usage::open(Some(path.clone()));
        usage.add("claude", [100, 5]);
        usage.add("claude", [50, 5]);
        assert_eq!(Usage::open(Some(path)).today("claude"), Spent { asks: 2, read: 150, written: 10 });
        assert_eq!((usage.days.len(), usage.today("gemini")), (MOST_DAYS, Spent::default()));
    }
}
