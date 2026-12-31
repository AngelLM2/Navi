//! The folders the person works in with an AI.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::code::files::real;
use crate::data::store::{self, plain};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub name: String,
    pub folder: PathBuf,
    /// The command that tells whether the work is good: `npm test`. Empty when the person wants none.
    pub check: String,
    /// When it was last opened, in seconds since 1970.
    pub used: u64,
}

#[derive(Debug, Default)]
pub struct Projects {
    all: Vec<Project>,
    path: Option<PathBuf>,
    pub trouble: Option<String>,
}

impl Projects {
    pub fn open(path: Option<PathBuf>) -> Self {
        let kept = store::open(path);
        Self { all: kept.value, path: kept.path, trouble: kept.trouble }
    }

    /// The last ones used first.
    pub fn list(&self) -> Vec<&Project> {
        let mut all: Vec<&Project> = self.all.iter().collect();
        all.sort_by_key(|project| std::cmp::Reverse(project.used));
        all
    }

    pub fn named(&self, name: &str) -> Option<&Project> {
        self.all.iter().find(|project| plain(&project.name) == plain(name))
    }

    /// Another one, or the one that is there already. `now` is in seconds since 1970.
    pub fn add(&mut self, folder: &Path, now: u64) -> Result<Project, String> {
        let folder = real(folder).map_err(|_| format!("Não achei a pasta “{}”.", folder.display()))?;
        if !folder.is_dir() {
            return Err("Isso é um arquivo. Escolha a pasta do projeto.".to_owned());
        }
        if is_too_much(&folder) {
            return Err("Essa pasta tem coisas demais além de um projeto. Escolha só a pasta dele.".to_owned());
        }
        if let Some(known) = self.all.iter_mut().find(|project| project.folder == folder) {
            known.used = now;
            let known = known.clone();
            self.save()?;
            return Ok(known);
        }
        let own = folder.file_name().map_or_else(|| "projeto".to_owned(), |name| name.to_string_lossy().into_owned());
        let name = (1..)
            .map(|number| if number == 1 { own.clone() } else { format!("{own} {number}") })
            .find(|name| self.named(name).is_none())
            .unwrap_or(own);
        let project = Project { name, check: check_of(&folder).unwrap_or_default(), folder, used: now };
        self.all.push(project.clone());
        self.save()?;
        Ok(project)
    }

    pub fn change(&mut self, name: &str, change: impl FnOnce(&mut Project)) -> Result<(), String> {
        if let Some(project) = self.all.iter_mut().find(|project| project.name == name) {
            change(project);
        }
        self.save()
    }

    /// Navi forgets it. The folder stays as it is.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        self.all.retain(|project| project.name != name);
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let saved: io::Result<()> = self.path.as_deref().map_or(Ok(()), |path| store::save(path, &self.all));
        saved.map_err(|error| format!("Não consegui guardar os projetos: {error}"))
    }
}

/// The whole disk, the person's own folder, where the system lives.
fn is_too_much(folder: &Path) -> bool {
    let Some(parent) = folder.parent() else { return true };
    let mut whole: Vec<PathBuf> = Vec::new();
    if let Some(user) = directories::UserDirs::new() {
        let some = [user.desktop_dir(), user.document_dir(), user.download_dir(), user.picture_dir(), user.video_dir()];
        whole.extend(some.into_iter().flatten().map(Path::to_owned));
        whole.push(user.home_dir().to_owned());
    }
    let system = [
        "windows",
        "program files",
        "program files (x86)",
        "programdata",
        "users",
        "usr",
        "etc",
        "bin",
        "system",
        "library",
        "applications",
    ];
    let name = folder.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    let of_the_system = parent.parent().is_none() && system.contains(&name.as_str());
    of_the_system || whole.iter().any(|known| real(known).is_ok_and(|known| known == folder))
}

/// How the project itself is checked, by what is in it.
fn check_of(folder: &Path) -> Option<String> {
    let there = |name: &str| folder.join(name).exists();
    let text = |name: &str| fs::read_to_string(folder.join(name)).unwrap_or_default();
    if there("package.json") {
        let package: Value = serde_json::from_str(&text("package.json")).unwrap_or_default();
        let script = |name: &str| {
            // What npm writes by itself, for who has no tests.
            package["scripts"][name].as_str().is_some_and(|does| !does.contains("no test specified"))
        };
        let with = if there("pnpm-lock.yaml") {
            "pnpm"
        } else if there("yarn.lock") {
            "yarn"
        } else if there("bun.lock") || there("bun.lockb") {
            "bun"
        } else {
            "npm"
        };
        let found = ["test", "typecheck", "build", "lint"].into_iter().find(|name| script(name))?;
        return Some(if found == "test" && with != "bun" {
            format!("{with} test")
        } else {
            format!("{with} run {found}")
        });
    }
    if there("Cargo.toml") {
        return Some("cargo test".to_owned());
    }
    if there("go.mod") {
        return Some("go test ./...".to_owned());
    }
    if there("pytest.ini")
        || there("tests") && (there("pyproject.toml") || there("requirements.txt") || there("setup.py"))
    {
        return Some("python -m pytest -q".to_owned());
    }
    if there("pom.xml") {
        return Some("mvn test".to_owned());
    }
    if text("composer.json").contains("\"test\"") {
        return Some("composer test".to_owned());
    }
    if text("Makefile").lines().any(|line| line.starts_with("test:")) {
        return Some("make test".to_owned());
    }
    let names = fs::read_dir(folder).ok()?.flatten().map(|file| file.file_name().to_string_lossy().to_lowercase());
    let dotnet = names.into_iter().any(|name| [".sln", ".slnx", ".csproj"].iter().any(|end| name.ends_with(end)));
    dotnet.then(|| "dotnet test".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_becomes_a_project_once() {
        let room = tempfile::tempdir().expect("a folder");
        let site = room.path().join("um").join("site");
        let other = room.path().join("dois").join("site");
        for folder in [&site, &other] {
            fs::create_dir_all(folder).expect("made");
        }
        fs::write(site.join("package.json"), r#"{"scripts": {"test": "vitest run"}}"#).expect("written");
        let path = room.path().join("projetos.json");
        let mut projects = Projects::open(Some(path.clone()));
        let first = projects.add(&site, 10).expect("added");
        assert_eq!((first.name.as_str(), first.check.as_str()), ("site", "npm test"));
        assert_eq!(projects.add(&other, 20).expect("added").name, "site 2");
        assert_eq!(projects.add(&site, 30).expect("again").name, "site");
        projects.change("site", |project| project.check.clear()).expect("changed");
        let mut again = Projects::open(Some(path));
        assert_eq!(again.list().iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["site", "site 2"]);
        assert_eq!(again.named("SITE").map(|one| one.check.as_str()), Some(""));
        again.remove("site").expect("forgotten");
        assert!(again.named("site").is_none() && site.exists());
        assert!(again.add(&room.path().join("nada"), 1).is_err());
    }

    #[test]
    fn the_whole_computer_is_not_a_project() {
        let mut projects = Projects::default();
        let home = directories::BaseDirs::new().expect("a home").home_dir().to_owned();
        for folder in [Path::new("/"), home.as_path()] {
            assert!(projects.add(folder, 1).is_err(), "{}", folder.display());
        }
    }

    #[test]
    fn each_kind_of_project_is_checked_its_own_way() {
        for (files, check) in [
            (
                vec![(
                    "package.json",
                    r#"{"scripts": {"test": "echo \"Error: no test specified\" && exit 1", "build": "vite build"}}"#,
                )],
                Some("npm run build"),
            ),
            (vec![("package.json", r#"{"scripts": {"test": "jest"}}"#), ("yarn.lock", "")], Some("yarn test")),
            (vec![("Cargo.toml", "")], Some("cargo test")),
            (vec![("Loja.sln", "")], Some("dotnet test")),
            (vec![("Makefile", "all:\n\ttrue\ntest:\n\ttrue\n")], Some("make test")),
            (vec![("index.html", "")], None),
        ] {
            let folder = tempfile::tempdir().expect("a folder");
            for (name, text) in &files {
                fs::write(folder.path().join(name), text).expect("written");
            }
            assert_eq!(check_of(folder.path()).as_deref(), check, "{files:?}");
        }
    }
}
