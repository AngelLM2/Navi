//! What a folder was before an AI worked in it: to show what changed there, and to put it back. It works in
//! any folder, with or without Git, and never touches the person's own Git.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Metadata};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ignore::{DirEntry, WalkBuilder};
use serde::{Deserialize, Serialize};

use crate::code::diff::{self, Line};
use crate::code::text::Written;
use crate::data::store;

/// A file larger than this is only watched: that it changed is told, but it cannot be put back.
const LARGEST: u64 = 8 * 1024 * 1024;
const MOST_FILES: usize = 60_000;
const MOST_BYTES: u64 = 1024 * 1024 * 1024;
/// How deep it looks for the files Git leaves out (`.env`), which are only watched.
const LEFT_OUT_DEPTH: usize = 3;
const LEFT_OUT_MOST: usize = 2000;
/// A file written this close to when it was looked at may change again without its time changing.
const TOO_CLOSE: Duration = Duration::from_secs(2);
const LIST: &str = "mudancas.json";
const NOTE: &str = "json";

/// What others make and nobody edits, even where no `.gitignore` says so.
const MADE_BY_OTHERS: &[&str] = &[
    "node_modules",
    ".git",
    ".hg",
    ".svn",
    "__pycache__",
    ".venv",
    ".next",
    ".nuxt",
    ".gradle",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".tox",
    ".vs",
    ".parcel-cache",
    ".turbo",
];

pub(crate) fn is_made_by_others(entry: &DirEntry) -> bool {
    let name = entry.file_name().to_string_lossy();
    if !entry.file_type().is_some_and(|kind| kind.is_dir()) || entry.depth() == 0 {
        return false;
    }
    let beside = |file: &str| entry.path().parent().is_some_and(|parent| parent.join(file).exists());
    MADE_BY_OTHERS.contains(&name.as_ref())
        || name == "target" && (beside("Cargo.toml") || beside("pom.xml"))
        || name == "venv" && entry.path().join("pyvenv.cfg").exists()
}

/// `a/b.txt`, the same on every system.
pub(crate) fn name_in(folder: &Path, path: &Path) -> Option<String> {
    let parts: Vec<_> =
        path.strip_prefix(folder).ok()?.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    size: u64,
    modified: Option<SystemTime>,
    /// Git leaves it out, or it is too large: it is not kept.
    only_watched: bool,
}

#[derive(Debug, Default)]
struct Look {
    files: BTreeMap<String, Seen>,
    folders: BTreeSet<String>,
}

/// Some programs leave files from before 1970, which is no time at all.
fn when(about: &Metadata) -> Option<SystemTime> {
    about.modified().ok().filter(|time| *time >= SystemTime::UNIX_EPOCH)
}

fn look(folder: &Path) -> Result<Look, String> {
    let mut found = Look::default();
    let mut bytes = 0;
    let walk = WalkBuilder::new(folder)
        .hidden(false)
        .git_global(false)
        .require_git(false)
        .parents(false)
        .filter_entry(|entry| !is_made_by_others(entry))
        .build();
    for entry in walk.flatten() {
        let Some(name) = name_in(folder, entry.path()) else { continue };
        let Some(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            found.folders.insert(name);
        } else if kind.is_file()
            && let Ok(about) = entry.metadata()
        {
            let only_watched = about.len() > LARGEST;
            bytes += if only_watched { 0 } else { about.len() };
            found.files.insert(name, Seen { size: about.len(), modified: when(&about), only_watched });
            if found.files.len() > MOST_FILES || bytes > MOST_BYTES {
                return Err(
                    "Esta pasta tem coisa demais para eu guardar como ela era antes. Escolha só a pasta do projeto."
                        .to_owned(),
                );
            }
        }
    }
    // What Git leaves out is often what matters most (passwords in a `.env`): a change there is told.
    let left_out = WalkBuilder::new(folder)
        .standard_filters(false)
        .max_depth(Some(LEFT_OUT_DEPTH))
        .filter_entry(|entry| !is_made_by_others(entry))
        .build();
    let mut room = LEFT_OUT_MOST;
    for entry in left_out.flatten() {
        let Some(name) = name_in(folder, entry.path()).filter(|name| !found.files.contains_key(name)) else { continue };
        if entry.file_type().is_some_and(|kind| kind.is_file())
            && let Ok(about) = entry.metadata()
        {
            let Some(left) = room.checked_sub(1) else { break };
            room = left;
            found.files.insert(name, Seen { size: about.len(), modified: when(&about), only_watched: true });
        }
    }
    Ok(found)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    seen: Seen,
    /// Where it begins in the pack, and how long it is there.
    at: Option<(u64, u64)>,
}

/// The folder as it was, in one file of Navi's own, and beside it what there is in that file.
#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot {
    folder: PathBuf,
    pack: PathBuf,
    taken: SystemTime,
    files: BTreeMap<String, Kept>,
    folders: BTreeSet<String>,
    /// This folder is only a copy: what changes in it is meant for that one.
    copy_of: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    New,
    Edited,
    Deleted,
}

/// A file that is not as it was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    pub path: String,
    pub how: How,
    pub added: usize,
    pub removed: usize,
    /// There are no lines to show: a picture, a program.
    pub binary: bool,
    /// What it was is kept, and it can be put back.
    pub kept: bool,
    /// The folder has it as it was.
    pub undone: bool,
}

struct Difference {
    changed: Changed,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
}

impl Snapshot {
    /// Reads the whole folder: not to be called where a window waits.
    pub fn take(folder: &Path, pack: &Path) -> Result<Self, String> {
        let taken = Self::read(folder, pack)?;
        taken.note();
        Ok(taken)
    }

    /// For the day the computer is turned off in the middle of the work. Without it, the work can be undone
    /// for as long as Navi is open.
    fn note(&self) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = store::write(&self.pack.with_extension(NOTE), &text);
        }
    }

    /// One whose work nobody saw the end of.
    pub fn left(pack: &Path) -> Option<Self> {
        serde_json::from_str(&fs::read_to_string(pack.with_extension(NOTE)).ok()?).ok()
    }

    fn read(folder: &Path, pack: &Path) -> Result<Self, String> {
        let trouble = |error: io::Error| format!("Não consegui guardar como a pasta era antes: {error}");
        let taken = SystemTime::now();
        let look = look(folder)?;
        if let Some(parent) = pack.parent() {
            fs::create_dir_all(parent).map_err(trouble)?;
        }
        let mut out = BufWriter::new(File::create(pack).map_err(trouble)?);
        let mut end = 0;
        let mut files = BTreeMap::new();
        for (name, seen) in look.files {
            let mut at = None;
            if !seen.only_watched {
                // Gone since, or closed to us: then it is watched, if it is there.
                if let Ok(bytes) = fs::read(folder.join(&name)) {
                    out.write_all(&bytes).map_err(trouble)?;
                    at = Some((end, bytes.len() as u64));
                    end += bytes.len() as u64;
                }
            }
            files.insert(name, Kept { seen, at });
        }
        out.flush().map_err(trouble)?;
        let (folder, pack) = (folder.to_owned(), pack.to_owned());
        Ok(Self { folder, pack, taken, files, folders: look.folders, copy_of: None })
    }

    /// The same of a copy of the folder, made at `copy`, for work that goes on beside another's. Nothing
    /// reaches the folder itself until the person says.
    pub fn take_in_a_copy(folder: &Path, pack: &Path, copy: &Path) -> Result<Self, String> {
        let there = Self::read(folder, pack)?;
        there.copy_to(copy)?;
        let taken = Self { copy_of: Some(folder.to_owned()), ..Self::read(copy, pack)? };
        taken.note();
        Ok(taken)
    }

    /// Where the work is done.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn copy_to(&self, folder: &Path) -> Result<(), String> {
        let trouble = |error: io::Error| format!("Não consegui fazer a cópia do projeto: {error}");
        fs::create_dir_all(folder).map_err(trouble)?;
        for name in &self.folders {
            fs::create_dir_all(folder.join(name)).map_err(trouble)?;
        }
        for (name, kept) in &self.files {
            if kept.at.is_some() {
                write_whole(&folder.join(name), &self.was(kept).map_err(trouble)?).map_err(trouble)?;
            }
        }
        Ok(())
    }

    fn was(&self, kept: &Kept) -> io::Result<Vec<u8>> {
        let (start, length) = kept.at.ok_or_else(|| io::Error::from(ErrorKind::NotFound))?;
        let mut pack = File::open(&self.pack)?;
        pack.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        pack.take(length).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn is_the_same(&self, before: &Seen, now: &Seen) -> bool {
        let close = |when: SystemTime| when + TOO_CLOSE > self.taken;
        before.size == now.size && before.modified == now.modified && !before.modified.is_none_or(close)
    }

    fn differences(&self) -> Result<(Vec<Difference>, Look), String> {
        let trouble = |error: io::Error| format!("Não consegui ver o que mudou: {error}");
        let now = look(&self.folder)?;
        let mut found = Vec::new();
        for (path, kept) in &self.files {
            let seen = now.files.get(path);
            if seen.is_some_and(|seen| self.is_the_same(&kept.seen, seen)) {
                continue;
            }
            let how = if seen.is_some() { How::Edited } else { How::Deleted };
            let watched = seen.is_some_and(|seen| seen.only_watched) || kept.at.is_none();
            if watched {
                let same = seen.is_some_and(|seen| seen.size == kept.seen.size && seen.modified == kept.seen.modified);
                if !same {
                    found.push(difference(path, how, None, None));
                }
                continue;
            }
            let before = self.was(kept).map_err(trouble)?;
            let after = if seen.is_some() { fs::read(self.folder.join(path)).ok() } else { None };
            if after.as_ref() != Some(&before) {
                let how = if after.is_some() { How::Edited } else { How::Deleted };
                found.push(difference(path, how, Some(before), after));
            }
        }
        for (path, seen) in now.files.iter().filter(|(path, _)| !self.files.contains_key(*path)) {
            let after = if seen.only_watched { None } else { fs::read(self.folder.join(path)).ok() };
            found.push(difference(path, How::New, None, after));
        }
        found.sort_by(|one, other| one.changed.path.cmp(&other.changed.path));
        Ok((found, now))
    }

    /// What changed until now, for another AI to read; at most about `most` letters of it.
    pub fn told(&self, most: usize) -> Result<String, String> {
        let mut text = String::new();
        for Difference { changed, before, after } in self.differences()?.0 {
            let what = match (changed.how, changed.binary || !changed.kept) {
                (How::Deleted, _) => format!("(deleted: {})\n", changed.path),
                (_, true) => format!("(changed, not shown: {})\n", changed.path),
                _ => diff::told(&changed.path, &read(before.as_deref()), &read(after.as_deref())),
            };
            if text.len() + what.len() > most {
                let short: String = what.chars().take(most.saturating_sub(text.len()).min(4000)).collect();
                text.push_str(&short);
                text.push_str("\n(Cut here. Read the files for the rest.)\n");
                break;
            }
            text.push_str(&what);
        }
        Ok(text)
    }

    /// Nothing is different from how it was.
    pub fn is_untouched(&self) -> Result<bool, String> {
        Ok(self.differences()?.0.is_empty())
    }

    /// The end of the work: what changed goes to `store`, and the rest of the pack is not needed any more.
    pub fn finish(&self, store: &Path) -> Result<Changes, String> {
        let trouble = |error: io::Error| format!("Não consegui guardar o que mudou: {error}");
        let (found, now) = self.differences()?;
        fs::create_dir_all(store).map_err(trouble)?;
        let mut files = Vec::new();
        for (index, Difference { changed, before, after }) in found.into_iter().enumerate() {
            for (side, bytes) in [(BEFORE, before), (AFTER, after)] {
                if let Some(bytes) = bytes {
                    fs::write(store.join(format!("{index}.{side}")), bytes).map_err(trouble)?;
                }
            }
            files.push(changed);
        }
        let new_folders = now.folders.difference(&self.folders).cloned().collect();
        let (folder, store) = (self.folder.clone(), store.to_owned());
        let mut changes = Changes { folder, files, new_folders, store, waits: false };
        match &self.copy_of {
            Some(folder) => changes.meant_for(folder),
            None => changes.save(),
        }
        .map_err(trouble)?;
        self.forget();
        Ok(changes)
    }

    /// The pack goes away, and the copy with it.
    pub fn forget(&self) {
        let _ = fs::remove_file(&self.pack);
        let _ = fs::remove_file(self.pack.with_extension(NOTE));
        if self.copy_of.is_some() {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

const BEFORE: &str = "antes";
const AFTER: &str = "depois";

fn read(bytes: Option<&[u8]>) -> String {
    bytes.and_then(Written::read).map(|written| written.text).unwrap_or_default()
}

fn difference(path: &str, how: How, before: Option<Vec<u8>>, after: Option<Vec<u8>>) -> Difference {
    // What is needed to go back and to come again is here.
    let kept = match how {
        How::New => after.is_some(),
        How::Edited => before.is_some() && after.is_some(),
        How::Deleted => before.is_some(),
    };
    let text = |bytes: &Option<Vec<u8>>| bytes.as_deref().is_none_or(|bytes| Written::read(bytes).is_some());
    let binary = kept && !(text(&before) && text(&after));
    let (added, removed) = if binary { (0, 0) } else { diff::count(&read(before.as_deref()), &read(after.as_deref())) };
    let changed = Changed { path: path.to_owned(), how, added, removed, binary, kept, undone: false };
    Difference { changed, before, after }
}

/// What some work changed in a folder. It is kept on this computer, to be seen and undone later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub folder: PathBuf,
    pub files: Vec<Changed>,
    new_folders: Vec<String>,
    #[serde(default)]
    store: PathBuf,
    /// Made in a copy, and the person has not taken it to the project yet.
    #[serde(default)]
    pub waits: bool,
}

/// Why a file was left as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub path: String,
    pub why: String,
}

impl Changes {
    /// From an earlier time; nothing if it is not there any more.
    pub fn open(store: &Path) -> Option<Self> {
        let text = fs::read_to_string(store.join(LIST)).ok()?;
        let changes: Self = serde_json::from_str(&text).ok()?;
        Some(Self { store: store.to_owned(), ..changes })
    }

    fn save(&self) -> io::Result<()> {
        store::save(&self.store.join(LIST), self)
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Where the files are kept as they were, and as they are.
    pub fn store(&self) -> &Path {
        &self.store
    }

    /// Lines that came and went, in what was not undone.
    pub fn count(&self) -> (usize, usize) {
        let standing = self.files.iter().filter(|file| !file.undone);
        standing.fold((0, 0), |(added, removed), file| (added + file.added, removed + file.removed))
    }

    fn side(&self, index: usize, side: &str) -> Option<Vec<u8>> {
        fs::read(self.store.join(format!("{index}.{side}"))).ok()
    }

    /// What changed in one of the files, to be read.
    pub fn lines(&self, index: usize) -> Vec<Line> {
        let shown = self.files.get(index).is_some_and(|file| file.kept && !file.binary);
        if !shown {
            return Vec::new();
        }
        diff::lines(&read(self.side(index, BEFORE).as_deref()), &read(self.side(index, AFTER).as_deref()))
    }

    /// None of it is in the folder: it was put back, or never came from the copy it was made in.
    pub fn is_out(&self) -> bool {
        self.files.iter().all(|file| file.undone)
    }

    /// The work was done in a copy: from here on these are changes that `folder` does not have yet.
    fn meant_for(&mut self, folder: &Path) -> io::Result<()> {
        folder.clone_into(&mut self.folder);
        self.waits = true;
        for file in &mut self.files {
            file.undone = true;
        }
        self.save()
    }

    /// Puts one file as it was, or all of them. What changed again since then is left alone, and told.
    pub fn undo(&mut self, which: Option<usize>) -> Vec<Left> {
        self.put(which, true)
    }

    /// The other way: the work is there again.
    pub fn redo(&mut self, which: Option<usize>) -> Vec<Left> {
        self.put(which, false)
    }

    fn put(&mut self, which: Option<usize>, back: bool) -> Vec<Left> {
        self.waits = false;
        let mut left = Vec::new();
        for index in 0..self.files.len() {
            let file = &self.files[index];
            if which.is_some_and(|which| which != index) || file.undone == back {
                continue;
            }
            match self.put_one(index, back) {
                Ok(()) => self.files[index].undone = back,
                Err(why) => left.push(Left { path: self.files[index].path.clone(), why }),
            }
        }
        if back {
            // The deepest first; one that is not empty is not Navi's to take.
            for folder in self.new_folders.iter().rev() {
                let _ = fs::remove_dir(self.folder.join(folder));
            }
        }
        if let Err(error) = self.save() {
            left.push(Left { path: String::new(), why: error.to_string() });
        }
        left
    }

    fn put_one(&self, index: usize, back: bool) -> Result<(), String> {
        let file = &self.files[index];
        if !file.kept {
            return Err("não guardei como era (é grande demais, ou o Git o deixa de fora)".to_owned());
        }
        let (mut from, mut to) = (self.side(index, AFTER), self.side(index, BEFORE));
        if !back {
            std::mem::swap(&mut from, &mut to);
        }
        // What has to be there for that and is not: the store was touched.
        let whole = match file.how {
            How::New => from.is_some() || to.is_some(),
            How::Edited => from.is_some() && to.is_some(),
            How::Deleted => from.is_some() || to.is_some(),
        };
        if !whole {
            return Err("não achei mais como era".to_owned());
        }
        let path = self.folder.join(&file.path);
        let now = match fs::symlink_metadata(&path) {
            Ok(about) if !about.is_file() => return Err("agora é outra coisa".to_owned()),
            Ok(_) => Some(fs::read(&path).map_err(|error| error.to_string())?),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        if now == to {
            return Ok(());
        }
        if now != from {
            return Err("mudou depois disso, e deixei como está".to_owned());
        }
        let done = match to {
            Some(bytes) => write_whole(&path, &bytes),
            None => fs::remove_file(&path),
        };
        done.map_err(|error| error.to_string())
    }
}

fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room {
        whole: tempfile::TempDir,
    }

    impl Room {
        fn new() -> Self {
            let room = Self { whole: tempfile::tempdir().expect("a folder") };
            room.write("site/index.html", "<h1>Oi</h1>\n<p>um</p>\n");
            room.write("site/css/tema.css", "body { color: red }\r\n");
            room.write("site/logo.png", "\0PNG");
            room.write("site/.gitignore", "dist/\n.env\n");
            room.write("site/.env", "SENHA=1");
            room.write("site/dist/feito.js", "x");
            room.write("site/node_modules/a/index.js", "x");
            room
        }

        fn write(&self, name: &str, text: &str) {
            write_whole(&self.at(name), text.as_bytes()).expect("written");
        }

        fn at(&self, name: &str) -> PathBuf {
            self.whole.path().join(name)
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read(self.at(name)).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        }

        fn take(&self) -> Snapshot {
            Snapshot::take(&self.at("site"), &self.at("navi/antes.pack")).expect("taken")
        }
    }

    fn told(changes: &Changes) -> Vec<(&str, How, usize, usize)> {
        changes.files.iter().map(|file| (file.path.as_str(), file.how, file.added, file.removed)).collect()
    }

    #[test]
    fn what_changed_is_told_and_put_back() {
        let room = Room::new();
        let before = room.take();
        assert!(before.is_untouched().expect("looked"));
        room.write("site/index.html", "<h1>Olá</h1>\n<p>um</p>\n");
        room.write("site/js/novo/menu.js", "let a = 1\nlet b = 2\n");
        fs::remove_file(room.at("site/css/tema.css")).expect("deleted");
        room.write("site/logo.png", "\0PNG2");
        room.write("site/.env", "SENHA=22");
        room.write("site/dist/feito.js", "outro jeito");

        let text = before.told(10_000).expect("told");
        assert!(text.contains("-<h1>Oi</h1>\n+<h1>Olá</h1>") && text.contains("(deleted: css/tema.css)"), "{text}");
        assert!(!text.contains("SENHA"), "what is in it is not for another company: {text}");

        let mut changes = before.finish(&room.at("navi/1")).expect("finished");
        assert!(!room.at("navi/antes.pack").exists());
        assert_eq!(
            told(&changes),
            [
                (".env", How::Edited, 0, 0),
                ("css/tema.css", How::Deleted, 0, 1),
                ("dist/feito.js", How::Edited, 0, 0),
                ("index.html", How::Edited, 1, 1),
                ("js/novo/menu.js", How::New, 2, 0),
                ("logo.png", How::Edited, 0, 0),
            ]
        );
        assert_eq!(changes.count(), (3, 2));
        assert_eq!(changes.lines(3).len(), 3);
        assert!(changes.lines(0).is_empty() && changes.files[5].binary);

        let left = changes.undo(None);
        let names: Vec<&str> = left.iter().map(|left| left.path.as_str()).collect();
        assert_eq!(names, [".env", "dist/feito.js"], "only watched: {left:?}");
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"));
        assert_eq!(room.read("site/css/tema.css").as_deref(), Some("body { color: red }\r\n"));
        assert_eq!(room.read("site/logo.png").as_deref(), Some("\0PNG"));
        assert!(!room.at("site/js").exists(), "the folders it made go too");
        assert_eq!(changes.count(), (0, 0));

        let mut again = Changes::open(&room.at("navi/1")).expect("kept");
        assert_eq!(again, changes);
        assert_eq!(again.redo(None), []);
        assert_eq!(room.read("site/js/novo/menu.js").as_deref(), Some("let a = 1\nlet b = 2\n"));
        assert!(!room.at("site/css/tema.css").exists());
    }

    #[test]
    fn what_the_person_did_after_is_not_lost() {
        let room = Room::new();
        let before = room.take();
        room.write("site/index.html", "da IA\n");
        room.write("site/novo.txt", "da IA\n");
        let mut changes = before.finish(&room.at("navi/2")).expect("finished");
        room.write("site/index.html", "da IA\ne da pessoa\n");
        let left = changes.undo(None);
        assert_eq!(left.len(), 1);
        assert!(left[0].path == "index.html" && left[0].why.contains("mudou depois"), "{left:?}");
        assert_eq!(room.read("site/index.html").as_deref(), Some("da IA\ne da pessoa\n"));
        assert!(!room.at("site/novo.txt").exists());
        room.write("site/index.html", "da IA\n");
        assert_eq!(changes.undo(Some(0)), []);
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"));
    }

    #[test]
    fn work_in_a_copy_comes_to_the_project_when_the_person_wants() {
        let room = Room::new();
        let (site, pack) = (room.at("site"), room.at("navi/copia.pack"));
        let before = Snapshot::take_in_a_copy(&site, &pack, &room.at("copia")).expect("taken");
        assert_eq!(room.read("copia/css/tema.css").as_deref(), Some("body { color: red }\r\n"));
        assert!(!room.at("copia/.env").exists() && !room.at("copia/node_modules").exists());

        room.write("copia/index.html", "da cópia\n");
        room.write("copia/css/tema.css", "body { color: blue }\r\n");
        let mut changes = before.finish(&room.at("navi/3")).expect("finished");
        assert!(changes.is_out() && !room.at("copia").exists());
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"), "not yet");
        room.write("site/css/tema.css", "body { color: green }\r\n");
        let left = changes.redo(None);
        assert_eq!(left.iter().map(|left| left.path.as_str()).collect::<Vec<_>>(), ["css/tema.css"]);
        assert_eq!(room.read("site/index.html").as_deref(), Some("da cópia\n"));
        assert_eq!(room.read("site/css/tema.css").as_deref(), Some("body { color: green }\r\n"));
    }

    #[test]
    fn work_that_nobody_saw_the_end_of_can_still_be_undone() {
        let room = Room::new();
        let pack = room.at("navi/antes.pack");
        assert!(Snapshot::left(&pack).is_none());
        drop(room.take());
        room.write("site/index.html", "pela metade");
        let mut changes = Snapshot::left(&pack).expect("noted").finish(&room.at("navi/4")).expect("finished");
        assert!(!pack.exists() && Snapshot::left(&pack).is_none());
        assert_eq!((changes.files.len(), changes.undo(None).len()), (1, 0));
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"));

        let copy = room.at("copia");
        drop(Snapshot::take_in_a_copy(&room.at("site"), &pack, &copy).expect("taken"));
        room.write("copia/index.html", "na cópia");
        let changes = Snapshot::left(&pack).expect("noted").finish(&room.at("navi/5")).expect("finished");
        assert!(changes.waits && changes.folder == room.at("site") && !copy.exists());
    }

    #[test]
    fn a_change_of_the_same_size_right_after_is_seen() {
        let room = Room::new();
        let before = room.take();
        room.write("site/index.html", "<h1>Ei</h1>\n<p>um</p>\n");
        assert!(!before.is_untouched().expect("looked"));
    }
}
