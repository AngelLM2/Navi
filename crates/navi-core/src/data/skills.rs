//! Skills: how to do a kind of work well, read only when it comes up. Navi brings some; the person adds
//! others as folders with a `SKILL.md`, the format other assistants use.

use std::fs;
use std::path::{Path, PathBuf};

const OWN: &[&str] = &[
    include_str!("../../skills/pesquisar.md"),
    include_str!("../../skills/comparar-opcoes.md"),
    include_str!("../../skills/escrever.md"),
    include_str!("../../skills/resolver-problema.md"),
    include_str!("../../skills/estudar.md"),
];
/// A skill longer than this would push out the conversation.
const LONGEST: usize = 24_000;
const MOST: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub body: String,
    /// It came with Navi.
    pub own: bool,
}

/// Navi's and the ones in `folder`; one of the person's takes the place of Navi's with the same name.
pub fn all(folder: Option<&Path>) -> Vec<Skill> {
    let mut skills: Vec<Skill> = folder.map(added).unwrap_or_default();
    for text in OWN {
        if let Some(skill) = read(text, "", true)
            && !skills.iter().any(|other| other.name == skill.name)
        {
            skills.push(skill);
        }
    }
    skills.sort_by(|a, b| b.own.cmp(&a.own).then_with(|| a.name.cmp(&b.name)));
    skills
}

fn added(folder: &Path) -> Vec<Skill> {
    let mut folders: Vec<PathBuf> =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    folders.sort();
    folders
        .iter()
        .filter_map(|path| {
            let text = fs::read_to_string(path.join("SKILL.md")).ok()?;
            read(&text, &path.file_name()?.to_string_lossy(), false)
        })
        .take(MOST)
        .collect()
}

/// The lines between `---` say the name and what it is for; the rest is the skill.
fn read(text: &str, folder: &str, own: bool) -> Option<Skill> {
    let text = text.trim_start_matches('\u{FEFF}').replace("\r\n", "\n");
    let (head, body) = text.strip_prefix("---\n")?.split_once("\n---\n")?;
    let value = |name: &str| {
        let value = head.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?.trim();
        let value = value.trim_matches(['"', '\'']);
        (!value.is_empty()).then(|| value.chars().take(500).collect::<String>())
    };
    Some(Skill {
        name: value("name").unwrap_or_else(|| folder.to_owned()),
        description: value("description")?,
        body: body.trim().chars().take(LONGEST).collect(),
        own,
    })
}

/// For the beginning of a conversation.
pub fn told(skills: &[Skill]) -> String {
    skills.iter().map(|skill| format!("- {}: {}\n", skill.name, skill.description)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navis_own_are_whole() {
        let skills = all(None);
        assert_eq!(skills.len(), OWN.len());
        for skill in &skills {
            assert!(!skill.name.is_empty() && skill.description.len() > 20 && skill.body.len() > 300, "{skill:?}");
        }
    }

    #[test]
    fn the_persons_come_too_and_win() {
        let folder = tempfile::tempdir().expect("a folder");
        let write = |name: &str, text: &str| {
            fs::create_dir_all(folder.path().join(name)).expect("a folder");
            fs::write(folder.path().join(name).join("SKILL.md"), text).expect("written");
        };
        write(
            "receitas",
            "---\r\ndescription: \"Cozinha: o que fazer\"\r\nlicense: MIT\r\n---\r\n# Passos\r\n1. Lave\r\n",
        );
        write("minha", "---\nname: escrever\ndescription: Do meu jeito\n---\nCurto.");
        write("quebrada", "sem cabeçalho");
        let skills = all(Some(folder.path()));
        assert_eq!(skills.len(), OWN.len() + 1);
        let find = |name: &str| skills.iter().find(|skill| skill.name == name).expect("it is there");
        assert_eq!(find("receitas").description, "Cozinha: o que fazer");
        assert_eq!(find("receitas").body, "# Passos\n1. Lave");
        assert_eq!((find("escrever").body.as_str(), find("escrever").own), ("Curto.", false));
    }
}
