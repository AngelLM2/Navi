//! What changed in a text, line by line.

use std::fmt::Write as _;
use std::time::Duration;

use similar::{ChangeTag, TextDiff};

/// Lines shown around what changed.
const AROUND: usize = 3;
/// Two large files with nothing in common would take forever to compare well.
const LONGEST: Duration = Duration::from_millis(800);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Same,
    Added,
    Removed,
    /// Lines left out here, all the same.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub kind: Kind,
    /// In the new text; in the old one, for what was removed.
    pub number: usize,
    pub text: String,
}

fn compare<'a>(before: &'a str, after: &'a str) -> TextDiff<'a, 'a, str> {
    TextDiff::configure().timeout(LONGEST).diff_lines(before, after)
}

/// How many lines came and went.
pub(crate) fn count(before: &str, after: &str) -> (usize, usize) {
    let diff = compare(before, after);
    diff.iter_all_changes().fold((0, 0), |(added, removed), change| match change.tag() {
        ChangeTag::Insert => (added + 1, removed),
        ChangeTag::Delete => (added, removed + 1),
        ChangeTag::Equal => (added, removed),
    })
}

/// What changed and a little around it.
pub fn lines(before: &str, after: &str) -> Vec<Line> {
    let diff = compare(before, after);
    let mut lines = Vec::new();
    for (index, group) in diff.grouped_ops(AROUND).iter().enumerate() {
        let from_the_top = group.first().is_none_or(|op| op.new_range().start == 0 && op.old_range().start == 0);
        if index > 0 || !from_the_top {
            lines.push(Line { kind: Kind::Gap, number: 0, text: String::new() });
        }
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            let (kind, at) = match change.tag() {
                ChangeTag::Equal => (Kind::Same, change.new_index()),
                ChangeTag::Insert => (Kind::Added, change.new_index()),
                ChangeTag::Delete => (Kind::Removed, change.old_index()),
            };
            let text = change.value().trim_end_matches(['\n', '\r']).to_owned();
            lines.push(Line { kind, number: at.map_or(0, |at| at + 1), text });
        }
    }
    lines
}

/// The same for a model to read, as `diff` writes it.
pub(crate) fn told(path: &str, before: &str, after: &str) -> String {
    let mut text = format!("--- {path}\n+++ {path}\n");
    for line in lines(before, after) {
        let _ = match line.kind {
            Kind::Same => writeln!(text, " {}", line.text),
            Kind::Added => writeln!(text, "+{}", line.text),
            Kind::Removed => writeln!(text, "-{}", line.text),
            Kind::Gap => writeln!(text, "@@"),
        };
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_shown_with_a_little_around() {
        let before: String = (1..=40).map(|n| format!("linha {n}\n")).collect();
        let after = before.replace("linha 20\n", "linha vinte\nlinha nova\n").replace("linha 38\n", "");
        assert_eq!(count(&before, &after), (2, 2));
        let shown = lines(&before, &after);
        let kinds = |kind| shown.iter().filter(|line| line.kind == kind).count();
        assert_eq!((kinds(Kind::Added), kinds(Kind::Removed), kinds(Kind::Gap)), (2, 2, 2));
        assert!(shown.iter().any(|line| line.kind == Kind::Added && line.number == 21 && line.text == "linha nova"));
        assert!(shown.iter().any(|line| line.kind == Kind::Removed && line.number == 38), "as it was in the old one");
        assert!(told("a.txt", &before, &after).contains("-linha 20\n+linha vinte\n+linha nova\n"));
        assert_eq!(lines("igual\n", "igual\n"), []);
        assert_eq!(count("", "a\nb"), (2, 0));
    }
}
