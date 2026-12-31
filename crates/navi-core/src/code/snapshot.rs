//! What a folder was before an AI worked in it: to show what changed there, and to put it back. It works in
//! any folder, with or without Git, and never touches the person's own Git.
//!
//! One rule is above the others: it only takes back what it is sure that the work did. A file that was there
//! before is never deleted by it, whatever name or place it has now.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File, Metadata};
use std::io::{self, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::{DirEntry, WalkBuilder};
use serde::{Deserialize, Serialize};

use crate::code::diff::{self, Line};
use crate::code::files::is_secret;
use crate::code::text::Written;
use crate::data::store;

/// A file larger than this is not kept byte by byte: it gets another name, among Navi's own files.
pub(crate) const LARGEST: u64 = 8 * 1024 * 1024;
const MOST_LARGE: u32 = 500;
/// Of what is new, a file larger than this is not written twice either.
const LARGE_AND_NEW: u64 = 1024 * 1024;
const MOST_FILES: usize = if cfg!(test) { 200 } else { 60_000 };
const MOST_BYTES: u64 = 1024 * 1024 * 1024;
/// How deep it looks for the files Git leaves out (`.env`), and how much of them it keeps.
const LEFT_OUT_DEPTH: usize = 3;
const LEFT_OUT_MOST: usize = 2000;
const LEFT_OUT_BYTES: u64 = 64 * 1024 * 1024;
const LEFT_OUT_TOLD: usize = 20;
/// A file written this close to when it was looked at may change again without its time changing.
const TOO_CLOSE: Duration = Duration::from_secs(2);
const LIST: &str = "mudancas.json";
/// Beside the pack: what there is in it, the large files, and the last time the work was seen going on.
const NOTE: &str = "json";
const LARGE: &str = "grandes";
const ALIVE: &str = "vivo";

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
    /// When it came to be on this disk. Moved, or with another name, a file keeps it; a copy has its own.
    born: Option<SystemTime>,
    /// Git leaves it out: it may be a password, or what another program keeps there.
    left_out: bool,
}

impl Seen {
    fn of(about: &Metadata, left_out: bool) -> Self {
        // Some programs leave files from before 1970, which is no time at all.
        let real = |time: io::Result<SystemTime>| time.ok().filter(|time| *time >= SystemTime::UNIX_EPOCH);
        let modified = real(about.modified());
        Self { size: about.len(), modified, born: real(about.created()).or(modified), left_out }
    }

    /// It was somewhere on this disk already.
    fn was_there(&self, taken: SystemTime) -> bool {
        self.born.is_none_or(|born| born + TOO_CLOSE < taken)
    }
}

#[derive(Debug, Default)]
struct Look {
    files: BTreeMap<String, Seen>,
    folders: BTreeMap<String, Seen>,
}

/// What there is in a folder. `first`: before the work, when it can still be said that it is too much.
fn look(folder: &Path, first: bool) -> Result<Look, String> {
    // A disk that is not there now is not a folder where all was deleted.
    fs::read_dir(folder).map_err(|error| format!("Não consegui ler a pasta {}: {error}", folder.display()))?;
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
        let (Some(kind), Ok(about)) = (entry.file_type(), entry.metadata()) else { continue };
        if kind.is_dir() {
            found.folders.insert(name, Seen::of(&about, false));
        } else if kind.is_file() {
            bytes += if about.len() > LARGEST { 0 } else { about.len() };
            found.files.insert(name, Seen::of(&about, false));
            if first && (found.files.len() > MOST_FILES || bytes > MOST_BYTES) {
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
            found.files.insert(name, Seen::of(&about, true));
        }
    }
    Ok(found)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    seen: Seen,
    /// Where it begins in the pack, and how long it is there.
    at: Option<(u64, u64)>,
    /// Of a large one, the number that is its other name.
    large: Option<u32>,
}

/// The folder as it was, in one file of Navi's own.
#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot {
    folder: PathBuf,
    pack: PathBuf,
    taken: SystemTime,
    files: BTreeMap<String, Kept>,
    /// And when each was made.
    folders: BTreeMap<String, Option<SystemTime>>,
    /// This folder is only a copy: what changes in it is meant for that one.
    copy_of: Option<PathBuf>,
    /// The work went on until about then, and nobody saw its end. What came after is the person's.
    #[serde(skip)]
    until: Option<SystemTime>,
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
    /// Git leaves it out. Another program may have changed it, and not the work: with the others it is not
    /// put back, only by itself.
    #[serde(default)]
    pub left_out: bool,
    /// Too large to be read: it is known by its size and time.
    #[serde(default)]
    whole: Option<(u64, Option<SystemTime>)>,
    /// The folder has it as it was.
    pub undone: bool,
}

/// What a file has, or where it is when it is large.
enum Side {
    Bytes(Vec<u8>),
    Large(PathBuf),
}

struct Difference {
    changed: Changed,
    before: Option<Side>,
    after: Option<Side>,
}

impl Difference {
    /// `before` and `after` are what is needed to go back and to come again.
    fn new(path: &str, how: How, before: Option<Vec<u8>>, after: Option<Vec<u8>>) -> Self {
        let kept = match how {
            How::New => after.is_some(),
            How::Edited => before.is_some() && after.is_some(),
            How::Deleted => before.is_some(),
        };
        let text = |bytes: &Option<Vec<u8>>| bytes.as_deref().is_none_or(|bytes| Written::read(bytes).is_some());
        let binary = kept && !(text(&before) && text(&after));
        let (added, removed) =
            if binary { (0, 0) } else { diff::count(&read(before.as_deref()), &read(after.as_deref())) };
        let changed = Changed {
            path: path.to_owned(),
            how,
            added,
            removed,
            binary,
            kept,
            left_out: false,
            whole: None,
            undone: false,
        };
        Self { changed, before: before.map(Side::Bytes), after: after.map(Side::Bytes) }
    }

    /// Told, and nothing more: there is no way back.
    fn only_told(path: &str, how: How) -> Self {
        Self::new(path, how, None, None)
    }

    /// Of a large file, that came or went as it is.
    fn large(path: &str, how: How, place: PathBuf, seen: &Seen) -> Self {
        let mut it = Self::new(path, how, None, None);
        (it.changed.kept, it.changed.binary, it.changed.whole) = (true, true, Some((seen.size, seen.modified)));
        match how {
            How::New => it.after = Some(Side::Large(place)),
            How::Edited | How::Deleted => it.before = Some(Side::Large(place)),
        }
        it
    }

    fn left_out(mut self, left_out: bool) -> Self {
        self.changed.left_out = left_out;
        self
    }
}

impl Snapshot {
    /// Reads the whole folder: not to be called where a window waits.
    pub fn take(folder: &Path, pack: &Path) -> Result<Self, String> {
        let trouble = |error: io::Error| format!("Não consegui guardar como a pasta era antes: {error}");
        let taken = SystemTime::now();
        let look = look(folder, true)?;
        if let Some(parent) = pack.parent() {
            fs::create_dir_all(parent).map_err(trouble)?;
        }
        let mut out = BufWriter::new(File::create(pack).map_err(trouble)?);
        let (mut end, mut left_out, mut larges) = (0, 0, 0);
        let mut files = BTreeMap::new();
        for (name, seen) in look.files {
            let (mut at, mut large) = (None, None);
            if seen.size > LARGEST {
                // The same file with one more name costs nothing, and outlives the first. On another disk there
                // is no such thing: then there is no way back, and it is said.
                let other = pack.with_extension(LARGE).join(larges.to_string());
                let made = larges < MOST_LARGE
                    && other.parent().is_some_and(|parent| fs::create_dir_all(parent).is_ok())
                    && fs::hard_link(folder.join(&name), &other).is_ok();
                large = made.then_some(larges);
                larges += u32::from(made);
            } else if !seen.left_out || left_out + seen.size <= LEFT_OUT_BYTES {
                left_out += if seen.left_out { seen.size } else { 0 };
                // Gone since, or closed to us: then it is watched, if it is there.
                if let Ok(bytes) = fs::read(folder.join(&name)) {
                    out.write_all(&bytes).map_err(trouble)?;
                    at = Some((end, bytes.len() as u64));
                    end += bytes.len() as u64;
                }
            }
            files.insert(name, Kept { seen, at, large });
        }
        out.flush().map_err(trouble)?;
        let folders = look.folders.into_iter().map(|(name, seen)| (name, seen.born)).collect();
        let (folder, pack) = (folder.to_owned(), pack.to_owned());
        Ok(Self { folder, pack, taken, files, folders, copy_of: None, until: None })
    }

    /// The same of a copy of the folder, made at `copy`, for work that goes on beside another's. Nothing
    /// reaches the folder itself until the person says.
    pub fn take_in_a_copy(folder: &Path, pack: &Path, copy: &Path) -> Result<Self, String> {
        let there = Self::take(folder, pack)?;
        there.copy_to(copy)?;
        // The large ones of the folder itself are not of the copy.
        let _ = fs::remove_dir_all(pack.with_extension(LARGE));
        Ok(Self { copy_of: Some(folder.to_owned()), ..Self::take(copy, pack)? })
    }

    /// For the day the computer is turned off in the middle of the work, once the work has it. Without this,
    /// it can be undone for as long as Navi is open.
    pub fn note(&self) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = store::write(&self.pack.with_extension(NOTE), &text);
        }
    }

    /// The work goes on.
    pub(crate) fn is_alive(pack: &Path) {
        let _ = fs::write(pack.with_extension(ALIVE), b"");
    }

    pub(crate) fn has_note(pack: &Path) -> bool {
        pack.with_extension(NOTE).exists()
    }

    /// One whose work nobody saw the end of.
    pub fn left(pack: &Path) -> Option<Self> {
        let left: Self = serde_json::from_str(&fs::read_to_string(pack.with_extension(NOTE)).ok()?).ok()?;
        let alive = fs::metadata(pack.with_extension(ALIVE)).and_then(|about| about.modified());
        Some(Self { until: Some(alive.unwrap_or(left.taken) + 2 * EACH_ALIVE), ..left })
    }

    /// Where the work is done.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// If the work changed or deleted this file now, could it be put back?
    pub(crate) fn has_a_way_back(&self, name: &str) -> bool {
        match self.files.get(name) {
            Some(kept) => kept.at.is_some() || kept.large.is_some(),
            // It came with the work, or there is nothing there.
            None => Self::seen_at(&self.folder.join(name)).is_none_or(|seen| !seen.was_there(self.taken)),
        }
    }

    #[cfg(test)]
    pub(crate) fn without_the_large(mut self) -> Self {
        self.files.values_mut().for_each(|kept| kept.large = None);
        self
    }

    fn copy_to(&self, folder: &Path) -> Result<(), String> {
        let trouble = |error: io::Error| format!("Não consegui fazer a cópia do projeto: {error}");
        fs::create_dir_all(folder).map_err(trouble)?;
        for name in self.folders.keys() {
            fs::create_dir_all(folder.join(name)).map_err(trouble)?;
        }
        for (name, kept) in self.files.iter().filter(|(_, kept)| !kept.seen.left_out) {
            if let Some(bytes) = self.was(kept).map_err(trouble)? {
                write_whole(&folder.join(name), &bytes).map_err(trouble)?;
            }
        }
        Ok(())
    }

    fn was(&self, kept: &Kept) -> io::Result<Option<Vec<u8>>> {
        let Some((start, length)) = kept.at else { return Ok(None) };
        let mut pack = File::open(&self.pack)?;
        pack.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        pack.take(length).read_to_end(&mut bytes)?;
        Ok(Some(bytes))
    }

    /// The other name of a large file, while nobody wrote over it.
    fn large_of(&self, kept: &Kept) -> Option<PathBuf> {
        let other = self.pack.with_extension(LARGE).join(kept.large?.to_string());
        let now = Self::seen_at(&other)?;
        (now.size == kept.seen.size && now.modified == kept.seen.modified).then_some(other)
    }

    fn seen_at(path: &Path) -> Option<Seen> {
        fs::symlink_metadata(path).ok().filter(Metadata::is_file).map(|about| Seen::of(&about, false))
    }

    fn is_the_same(&self, before: &Seen, now: &Seen) -> bool {
        let close = |when: SystemTime| when + TOO_CLOSE > self.taken;
        before.size == now.size && before.modified == now.modified && !before.modified.is_none_or(close)
    }

    /// What Git left out then, by the rules of then: the work may have changed them.
    fn old_rules(&self) -> Vec<(String, Gitignore)> {
        let rules = self.files.iter().filter_map(|(name, kept)| {
            let (place, file) = name.rsplit_once('/').unwrap_or(("", name));
            if ![".gitignore", ".ignore"].contains(&file) {
                return None;
            }
            let text = read(self.was(kept).ok()??.as_slice().into());
            let mut builder = GitignoreBuilder::new(self.folder.join(place));
            for line in text.lines() {
                // A line that means nothing leaves nothing out.
                let _ = builder.add_line(None, line);
            }
            Some((place.to_owned(), builder.build().ok()?))
        });
        let mut rules: Vec<_> = rules.collect();
        // The nearest one to a file has the last word.
        rules.sort_by_key(|(place, _)| std::cmp::Reverse(place.len()));
        rules
    }

    fn differences(&self) -> Result<(Vec<Difference>, Look), String> {
        let trouble = |error: io::Error| format!("Não consegui ver o que mudou: {error}");
        let now = look(&self.folder, false)?;
        // The person's, from after the work was cut.
        let after_all = |seen: &Seen| self.until.is_some_and(|until| seen.modified.is_some_and(|when| when > until));
        let any_case: BTreeSet<String> = now.files.keys().map(|name| name.to_lowercase()).collect();
        let mut found = Vec::new();
        // When each of those that are gone was made: one of them may only have another name now.
        let mut gone = BTreeSet::new();
        for (path, kept) in &self.files {
            // Not in sight is not deleted. But where the case of letters is nothing to the disk, the file found
            // by an old name may be the one with the new.
            let seen = now.files.get(path).copied().or_else(|| {
                let renamed = any_case.contains(&path.to_lowercase());
                if renamed { None } else { Self::seen_at(&self.folder.join(path)) }
            });
            let left_out = kept.seen.left_out;
            match seen {
                Some(seen) if self.is_the_same(&kept.seen, &seen) || after_all(&seen) => {}
                Some(seen) if kept.at.is_none() => {
                    if seen.size != kept.seen.size || seen.modified != kept.seen.modified {
                        found.push(Difference::only_told(path, How::Edited).left_out(left_out));
                    }
                }
                Some(seen) => {
                    let before = self.was(kept).map_err(trouble)?;
                    let after = if seen.size > LARGEST { None } else { fs::read(self.folder.join(path)).ok() };
                    if after != before {
                        found.push(Difference::new(path, How::Edited, before, after).left_out(left_out));
                    }
                }
                None => {
                    let it = match self.large_of(kept) {
                        Some(place) => Difference::large(path, How::Deleted, place, &kept.seen),
                        None => Difference::new(path, How::Deleted, self.was(kept).map_err(trouble)?, None),
                    };
                    gone.extend(kept.seen.born.filter(|_| it.changed.kept));
                    found.push(it.left_out(left_out));
                }
            }
        }
        let new = now.files.iter().filter(|(path, seen)| !self.files.contains_key(*path) && !after_all(seen));
        let mut rules = None;
        for (path, seen) in new {
            let rules = rules.get_or_insert_with(|| self.old_rules());
            let here = self.folder.join(path);
            let ruled = rules.iter().filter(|(place, _)| place.is_empty() || path.starts_with(&format!("{place}/")));
            let mut ruled = ruled.map(|(_, rules)| rules.matched_path_or_any_parents(&here, false));
            let was_left_out = ruled.find(|ruled| !ruled.is_none()).is_some_and(|ruled| ruled.is_ignore());
            // One that has another name can go away again: it comes back with the old.
            let was_there = seen.was_there(self.taken) && !seen.born.is_some_and(|born| gone.contains(&born));
            if was_there && was_left_out {
                // It only came into sight, because the rules changed.
                continue;
            }
            let of_the_work = !was_there && !was_left_out && !seen.left_out;
            let it = if !of_the_work {
                Difference::only_told(path, How::New)
            } else if seen.size > LARGE_AND_NEW {
                Difference::large(path, How::New, here, seen)
            } else {
                Difference::new(path, How::New, None, fs::read(here).ok())
            };
            found.push(it.left_out(was_left_out || seen.left_out));
        }
        found.sort_by(|one, other| one.changed.path.cmp(&other.changed.path));
        Ok((found, now))
    }

    /// What changed until now, for another AI to read; at most about `most` letters of it.
    pub fn told(&self, most: usize) -> Result<String, String> {
        let mut text = String::new();
        let (found, others) = without_the_noise(self.differences()?.0);
        if others > 0 {
            let _ = writeln!(text, "(and {others} more files that Git ignores)");
        }
        for Difference { changed, before, after } in found {
            // What may be a password is the person's, and the one that reads may be of another company.
            let hidden = changed.left_out || is_secret(&changed.path) || changed.binary || !changed.kept;
            let what = match (changed.how, before, after) {
                (How::Deleted, ..) => format!("(deleted: {})\n", changed.path),
                (_, before, after) if !hidden => {
                    diff::told(&changed.path, &side_text(before.as_ref()), &side_text(after.as_ref()))
                }
                _ => format!("(changed, not shown: {})\n", changed.path),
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
        let (found, others) = without_the_noise(found);
        fs::create_dir_all(store).map_err(trouble)?;
        let mut files = Vec::new();
        for (index, Difference { mut changed, before, after }) in found.into_iter().enumerate() {
            for (side, what) in [(BEFORE, before), (AFTER, after)] {
                let place = store.join(format!("{index}.{side}"));
                match what {
                    Some(Side::Bytes(bytes)) => fs::write(place, bytes).map_err(trouble)?,
                    Some(Side::Large(from)) => {
                        // On another disk it cannot have another name: then it is copied, or there is no way back.
                        let small = changed.whole.is_some_and(|(size, _)| size <= LARGEST);
                        let copied = || small && fs::copy(&from, &place).is_ok();
                        changed.kept &= fs::hard_link(&from, &place).is_ok() || copied();
                    }
                    None => {}
                }
            }
            files.push(changed);
        }
        let gone = self.folders.iter().filter(|(name, _)| !now.folders.contains_key(*name));
        let gone: BTreeSet<SystemTime> = gone.filter_map(|(_, born)| *born).collect();
        let is_new = |(name, seen): &(&String, &Seen)| {
            let renamed = seen.born.is_some_and(|born| gone.contains(&born));
            !self.folders.contains_key(*name) && (renamed || !seen.was_there(self.taken))
        };
        let new_folders = now.folders.iter().filter(is_new).map(|(name, _)| name.clone()).collect();
        let (folder, store) = (self.folder.clone(), store.to_owned());
        let mut changes = Changes { folder, files, others, new_folders, store, waits: false };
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
        // The note first: without it, the rest is only rubbish.
        for other in [NOTE, ALIVE] {
            let _ = fs::remove_file(self.pack.with_extension(other));
        }
        let _ = fs::remove_dir_all(self.pack.with_extension(LARGE));
        let _ = fs::remove_file(&self.pack);
        if self.copy_of.is_some() {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

/// How often it is noted that the work goes on.
pub(crate) const EACH_ALIVE: Duration = Duration::from_secs(3);

const BEFORE: &str = "antes";
const AFTER: &str = "depois";

fn read(bytes: Option<&[u8]>) -> String {
    bytes.and_then(Written::read).map(|written| written.text).unwrap_or_default()
}

/// Building writes hundreds of files that Git ignores and nobody reads: some of them are enough, and how many
/// more there are. What is missing is always told.
fn without_the_noise(found: Vec<Difference>) -> (Vec<Difference>, usize) {
    let mut room = LEFT_OUT_TOLD;
    let mut others = 0;
    let told = found.into_iter().filter(|it| {
        if it.changed.goes_with_the_others() {
            return true;
        }
        let fits = room > 0;
        room -= usize::from(fits);
        others += usize::from(!fits);
        fits
    });
    (told.collect(), others)
}

fn side_text(side: Option<&Side>) -> String {
    match side {
        Some(Side::Bytes(bytes)) => read(Some(bytes)),
        _ => String::new(),
    }
}

/// What some work changed in a folder. It is kept on this computer, to be seen and undone later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub folder: PathBuf,
    pub files: Vec<Changed>,
    /// How many more there are, that Git ignores.
    #[serde(default)]
    pub others: usize,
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
        self.files.iter().all(|file| file.undone || !file.goes_with_the_others())
            && self.files.iter().any(|file| file.undone)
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
        let mut left = Vec::new();
        if !self.folder.is_dir() {
            let why = "a pasta do projeto não está mais lá".to_owned();
            return vec![Left { path: self.folder.display().to_string(), why }];
        }
        self.waits = false;
        // What goes away goes first: where the case of letters is nothing to the disk, an old name and a new one
        // may be of the same file.
        let goes = |file: &Changed| matches!((file.how, back), (How::New, true) | (How::Deleted, false));
        let (first, then): (Vec<usize>, Vec<usize>) = (0..self.files.len()).partition(|at| goes(&self.files[*at]));
        for index in first.into_iter().chain(then) {
            let file = &self.files[index];
            if which.is_some_and(|which| which != index) || file.undone == back {
                continue;
            }
            let done = if which.is_none() && !file.goes_with_the_others() {
                Err("o Git ignora, e pode ser de outro programa. Para mexer, use o botão do próprio arquivo".to_owned())
            } else {
                self.put_one(index, back)
            };
            match done {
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
        const CHANGED: &str = "mudou depois disso, e deixei como está";
        const LOST: &str = "não achei mais como era";
        let file = &self.files[index];
        if !file.kept {
            return Err("não tenho como desfazer este: veja você se quer mexer nele".to_owned());
        }
        let path = self.folder.join(&file.path);
        if leads_out(&self.folder, &path) {
            return Err("agora leva para fora do projeto".to_owned());
        }
        let now = match fs::symlink_metadata(&path) {
            Ok(about) if !about.is_file() => return Err("agora é outra coisa".to_owned()),
            Ok(about) => Some(about),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        let place = |side: &str| self.store.join(format!("{index}.{side}"));
        let words = |error: io::Error| error.to_string();
        if let Some((size, modified)) = file.whole {
            // It comes and goes as it is, without being read.
            let goes = (file.how == How::New) == back;
            return match now {
                Some(now) if goes => {
                    let now = Seen::of(&now, false);
                    let same = now.size == size && now.modified == modified;
                    if same { fs::remove_file(&path).map_err(words) } else { Err(CHANGED.to_owned()) }
                }
                None if goes => Ok(()),
                Some(_) => Err(CHANGED.to_owned()),
                None => {
                    let from = place(if file.how == How::New { AFTER } else { BEFORE });
                    if !from.exists() {
                        return Err(LOST.to_owned());
                    }
                    if let Some(folder) = path.parent() {
                        fs::create_dir_all(folder).map_err(words)?;
                    }
                    fs::hard_link(&from, &path).or_else(|_| fs::copy(&from, &path).map(drop)).map_err(words)
                }
            };
        }
        let (mut from, mut to) = (self.side(index, AFTER), self.side(index, BEFORE));
        if !back {
            std::mem::swap(&mut from, &mut to);
        }
        // What has to be there for that and is not: the store was touched.
        let whole = match file.how {
            How::New | How::Deleted => from.is_some() || to.is_some(),
            How::Edited => from.is_some() && to.is_some(),
        };
        if !whole {
            return Err(LOST.to_owned());
        }
        let now = now.map(|_| fs::read(&path)).transpose().map_err(words)?;
        if now == to {
            return Ok(());
        }
        if now != from {
            return Err(CHANGED.to_owned());
        }
        match to {
            Some(bytes) => write_whole(&path, &bytes),
            None => fs::remove_file(&path),
        }
        .map_err(words)
    }
}

impl Changed {
    /// Undone or done again with all the others. What Git leaves out is not, unless it is missing: to have it
    /// back takes nothing from anybody.
    fn goes_with_the_others(&self) -> bool {
        !self.left_out || self.how == How::Deleted
    }
}

/// A folder on the way became a link to somewhere else.
fn leads_out(folder: &Path, path: &Path) -> bool {
    let mut there = path.parent();
    while let Some(place) = there.filter(|place| !place.exists()) {
        there = place.parent();
    }
    let real = |path: &Path| fs::canonicalize(path).ok();
    let (Some(folder), Some(there)) = (real(folder), there.and_then(real)) else { return true };
    !there.starts_with(folder)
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
            Self::with(&[
                ("site/index.html", "<h1>Oi</h1>\n<p>um</p>\n"),
                ("site/css/tema.css", "body { color: red }\r\n"),
                ("site/logo.png", "\0PNG"),
                ("site/.gitignore", "dist/\n.env\n"),
                ("site/.env", "SENHA=1"),
                ("site/dist/feito.js", "x"),
                ("site/node_modules/a/index.js", "x"),
            ])
        }

        /// Files that have been there for long, as they are in real life.
        fn with(files: &[(&str, &str)]) -> Self {
            let room = Self { whole: tempfile::tempdir().expect("a folder") };
            for (at, (name, text)) in files.iter().enumerate() {
                room.write(name, text);
                room.make_old(name, at as u64);
            }
            room
        }

        fn make_old(&self, name: &str, seconds: u64) {
            let when = SystemTime::now() - Duration::from_secs(86_400 + seconds);
            let times = fs::FileTimes::new().set_modified(when);
            #[cfg(windows)]
            let times = std::os::windows::fs::FileTimesExt::set_created(times, when);
            #[cfg(target_os = "macos")]
            let times = std::os::darwin::fs::FileTimesExt::set_created(times, when);
            let file = File::options().write(true).open(self.at(name)).expect("the file");
            file.set_times(times).expect("older");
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

        fn in_a_copy(&self) -> Snapshot {
            let copy = self.at("copias/1/site");
            Snapshot::take_in_a_copy(&self.at("site"), &self.at("navi/antes.pack"), &copy).expect("taken")
        }

        fn finish(&self, before: &Snapshot) -> Changes {
            before.finish(&self.at("navi/feito")).expect("finished")
        }

        /// The names as the disk has them, whatever it thinks of the case of letters.
        fn names(&self, folder: &str) -> Vec<String> {
            let entries = fs::read_dir(self.at(folder)).expect("a folder").flatten();
            let mut names: Vec<String> =
                entries.map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        }
    }

    fn told(changes: &Changes) -> Vec<(&str, How, usize, usize)> {
        changes.files.iter().map(|file| (file.path.as_str(), file.how, file.added, file.removed)).collect()
    }

    fn paths(left: &[Left]) -> Vec<&str> {
        left.iter().map(|left| left.path.as_str()).collect()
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
        assert!(!text.contains("SENHA") && !text.contains("outro jeito"), "not for another company: {text}");

        let mut changes = room.finish(&before);
        assert!(!room.at("navi/antes.pack").exists());
        assert_eq!(
            told(&changes),
            [
                (".env", How::Edited, 1, 1),
                ("css/tema.css", How::Deleted, 0, 1),
                ("dist/feito.js", How::Edited, 1, 1),
                ("index.html", How::Edited, 1, 1),
                ("js/novo/menu.js", How::New, 2, 0),
                ("logo.png", How::Edited, 0, 0),
            ]
        );
        assert_eq!(changes.lines(3).len(), 3);
        assert!(changes.files[5].binary && !changes.is_out());

        let left = changes.undo(None);
        assert_eq!(paths(&left), [".env", "dist/feito.js"], "another program may be at work there: {left:?}");
        assert!(changes.is_out());
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"));
        assert_eq!(room.read("site/css/tema.css").as_deref(), Some("body { color: red }\r\n"));
        assert_eq!(room.read("site/logo.png").as_deref(), Some("\0PNG"));
        assert!(!room.at("site/js").exists(), "the folders it made go too");
        assert_eq!(changes.undo(Some(0)), [], "by itself, it can");
        assert_eq!(room.read("site/.env").as_deref(), Some("SENHA=1"));

        let mut again = Changes::open(&room.at("navi/feito")).expect("kept");
        assert_eq!(again, changes);
        assert_eq!(paths(&again.redo(None)), [".env"]);
        assert_eq!(room.read("site/js/novo/menu.js").as_deref(), Some("let a = 1\nlet b = 2\n"));
        assert!(!room.at("site/css/tema.css").exists());
    }

    #[test]
    fn what_the_person_did_after_is_not_lost() {
        let room = Room::new();
        let before = room.take();
        room.write("site/index.html", "da IA\n");
        room.write("site/novo.txt", "da IA\n");
        let mut changes = room.finish(&before);
        room.write("site/index.html", "da IA\ne da pessoa\n");
        let left = changes.undo(None);
        assert_eq!(paths(&left), ["index.html"]);
        assert!(left[0].why.contains("mudou depois"), "{left:?}");
        assert_eq!(room.read("site/index.html").as_deref(), Some("da IA\ne da pessoa\n"));
        assert!(!room.at("site/novo.txt").exists());
        room.write("site/index.html", "da IA\n");
        assert_eq!(changes.undo(Some(0)), []);
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"));

        // The folder has another place now: nothing is written where it was.
        fs::rename(room.at("site"), room.at("outro")).expect("moved");
        assert!(changes.redo(None)[0].why.contains("não está mais lá") && !room.at("site").exists());
    }

    #[test]
    fn what_was_there_before_is_never_deleted() {
        let photos = [
            ("site/.gitignore", "uploads/\n.env\n"),
            ("site/.env", "SENHA=1"),
            ("site/uploads/a.jpg", "FOTO 1"),
            ("site/uploads/2024/01/02/b.jpg", "FOTO 2"),
        ];
        // The work takes a line out of `.gitignore`: what it left out comes into sight.
        let room = Room::with(&photos);
        let before = room.take();
        room.write("site/.gitignore", "node_modules/\n");
        let mut changes = room.finish(&before);
        assert_eq!(told(&changes), [(".gitignore", How::Edited, 1, 2)]);
        assert_eq!(changes.undo(None), []);
        assert_eq!(room.read("site/uploads/2024/01/02/b.jpg").as_deref(), Some("FOTO 2"));

        // It gives another name to what Git leaves out, and to where that is.
        let room = Room::with(&photos);
        let before = room.take();
        fs::rename(room.at("site/.env"), room.at("site/config.txt")).expect("moved");
        fs::rename(room.at("site/uploads"), room.at("site/imagens")).expect("moved");
        let mut changes = room.finish(&before);
        let left = changes.undo(None);
        assert_eq!(room.read("site/.env").as_deref(), Some("SENHA=1"));
        assert_eq!(room.read("site/uploads/a.jpg").as_deref(), Some("FOTO 1"));
        assert_eq!(paths(&left), ["imagens/2024/01/02/b.jpg"], "too deep to be known: it stays where it is");
        assert_eq!(room.read("site/imagens/2024/01/02/b.jpg").as_deref(), Some("FOTO 2"));
        assert!(!room.at("site/config.txt").exists() && !room.at("site/imagens/a.jpg").exists());
    }

    #[test]
    fn what_goes_out_of_sight_was_not_deleted() {
        let sales = [("site/index.html", "oi"), ("site/dados/2024/01/vendas.csv", "VENDAS")];
        let room = Room::with(&sales);
        let before = room.take();
        room.write("site/.gitignore", "dados/\n");
        let mut changes = room.finish(&before);
        assert_eq!(told(&changes), [(".gitignore", How::New, 1, 0)]);
        assert!(changes.undo(None).is_empty() && changes.redo(None).is_empty());
        assert_eq!(room.read("site/dados/2024/01/vendas.csv").as_deref(), Some("VENDAS"));

        let room = Room::with(&sales);
        let before = room.in_a_copy();
        room.write("copias/1/site/.gitignore", "dados/\n");
        room.write("copias/1/site/index.html", "novo");
        assert_eq!(room.finish(&before).redo(None), []);
        assert_eq!(room.read("site/dados/2024/01/vendas.csv").as_deref(), Some("VENDAS"));
        assert_eq!(room.read("site/index.html").as_deref(), Some("novo"));
    }

    #[test]
    fn another_name_is_undone_whole() {
        let room = Room::with(&[("site/css/a.css", "um"), ("site/css/b.css", "dois"), ("site/x.js", "tres")]);
        let before = room.take();
        fs::rename(room.at("site/css"), room.at("site/estilos")).expect("moved");
        fs::rename(room.at("site/x.js"), room.at("site/y.js")).expect("moved");
        room.write("site/y.js", "tres, e mais");
        let mut changes = room.finish(&before);
        assert_eq!(changes.undo(None), []);
        assert_eq!((room.names("site"), room.names("site/css").len()), (vec!["css".into(), "x.js".into()], 2));
        assert_eq!(room.read("site/x.js").as_deref(), Some("tres"));
        assert_eq!(changes.redo(None), []);
        assert_eq!(room.read("site/y.js").as_deref(), Some("tres, e mais"));
        assert!(room.at("site/estilos/a.css").exists() && !room.at("site/css/a.css").exists());
    }

    #[test]
    fn a_name_that_only_changes_its_case_is_not_lost() {
        let files = [("site/Logo.svg", "LOGO"), ("site/Menu.js", "velho")];
        let room = Room::with(&files);
        let before = room.take();
        fs::rename(room.at("site/Logo.svg"), room.at("site/logo.svg")).expect("moved");
        fs::remove_file(room.at("site/Menu.js")).expect("deleted");
        room.write("site/menu.js", "novo");
        let mut changes = room.finish(&before);
        assert_eq!(changes.undo(None), []);
        assert_eq!(room.names("site"), ["Logo.svg", "Menu.js"]);
        assert_eq!(room.read("site/Menu.js").as_deref(), Some("velho"));

        let room = Room::with(&files);
        let before = room.in_a_copy();
        fs::remove_file(room.at("copias/1/site/Menu.js")).expect("deleted");
        room.write("copias/1/site/menu.js", "novo");
        assert_eq!(room.finish(&before).redo(None), []);
        assert_eq!(room.names("site"), ["Logo.svg", "menu.js"]);
        assert_eq!(room.read("site/menu.js").as_deref(), Some("novo"));
    }

    #[test]
    fn a_large_file_comes_back_without_being_copied() {
        let room = Room::with(&[("site/index.html", "oi"), ("site/casamento.mp4", "")]);
        let size = LARGEST + 1;
        File::options().write(true).open(room.at("site/casamento.mp4")).expect("it").set_len(size).expect("large");
        room.make_old("site/casamento.mp4", 5);
        let before = room.take();
        assert!(before.has_a_way_back("casamento.mp4") && before.has_a_way_back("nada.txt"));
        fs::remove_file(room.at("site/casamento.mp4")).expect("deleted");
        File::create(room.at("site/novo.zip")).expect("a file").set_len(size).expect("large");
        let mut changes = room.finish(&before);
        assert!(changes.files.iter().all(|file| file.kept && file.binary) && changes.files.len() == 2);
        assert!(!room.at("navi/antes.grandes").exists());
        assert_eq!(changes.undo(None), []);
        assert_eq!(fs::metadata(room.at("site/casamento.mp4")).expect("it is back").len(), size);
        assert!(!room.at("site/novo.zip").exists());
        assert_eq!(changes.redo(None), []);
        assert!(!room.at("site/casamento.mp4").exists() && room.at("site/novo.zip").exists());
        // One that is another by now is left alone.
        room.write("site/novo.zip", "da pessoa");
        assert_eq!(paths(&changes.undo(None)), ["novo.zip"]);
        assert_eq!(room.read("site/novo.zip").as_deref(), Some("da pessoa"));
    }

    #[test]
    fn work_in_a_copy_comes_to_the_project_when_the_person_wants() {
        let room = Room::new();
        let before = room.in_a_copy();
        assert_eq!(room.read("copias/1/site/css/tema.css").as_deref(), Some("body { color: red }\r\n"));
        assert!(!room.at("copias/1/site/.env").exists() && !room.at("copias/1/site/node_modules").exists());

        room.write("copias/1/site/index.html", "da cópia\n");
        room.write("copias/1/site/css/tema.css", "body { color: blue }\r\n");
        let mut changes = room.finish(&before);
        assert!(changes.is_out() && !room.at("copias/1/site").exists());
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"), "not yet");
        room.write("site/css/tema.css", "body { color: green }\r\n");
        assert_eq!(paths(&changes.redo(None)), ["css/tema.css"]);
        assert_eq!(room.read("site/index.html").as_deref(), Some("da cópia\n"));
        assert_eq!(room.read("site/css/tema.css").as_deref(), Some("body { color: green }\r\n"));
    }

    #[test]
    fn work_that_nobody_saw_the_end_of_can_still_be_undone() {
        let room = Room::new();
        let pack = room.at("navi/antes.pack");
        let taken = room.take();
        assert!(Snapshot::left(&pack).is_none(), "nobody has it yet");
        Snapshot::is_alive(&pack);
        taken.note();
        drop(taken);
        room.write("site/index.html", "pela metade");
        room.write("site/feito.js", "da IA");
        // Two days later, before Navi opens again.
        let later = |name: &str| {
            let when = SystemTime::now() + Duration::from_secs(2 * 86_400);
            let file = File::options().write(true).open(room.at(name)).expect("the file");
            file.set_times(fs::FileTimes::new().set_modified(when)).expect("later");
        };
        room.write("site/css/tema.css", "da pessoa");
        room.write("site/livro.txt", "da pessoa");
        later("site/css/tema.css");
        later("site/livro.txt");
        let left = Snapshot::left(&pack).expect("noted");
        // The disk where it is has to be there.
        fs::rename(room.at("site"), room.at("longe")).expect("moved");
        assert!(left.finish(&room.at("navi/feito")).is_err() && pack.exists());
        fs::rename(room.at("longe"), room.at("site")).expect("moved");
        let mut changes = room.finish(&left);
        assert!(!pack.exists() && Snapshot::left(&pack).is_none());
        assert_eq!(told(&changes), [("feito.js", How::New, 1, 0), ("index.html", How::Edited, 1, 2)]);
        assert_eq!(changes.undo(None), []);
        assert_eq!(room.read("site/index.html").as_deref(), Some("<h1>Oi</h1>\n<p>um</p>\n"));
        assert_eq!(room.read("site/css/tema.css").as_deref(), Some("da pessoa"));
        assert_eq!(room.read("site/livro.txt").as_deref(), Some("da pessoa"));

        let before = room.in_a_copy();
        before.note();
        room.write("copias/1/site/index.html", "na cópia");
        let changes = room.finish(&Snapshot::left(&pack).expect("noted"));
        assert!(changes.waits && changes.folder == room.at("site") && !room.at("copias/1/site").exists());
    }

    #[test]
    fn too_much_is_only_said_before_the_work() {
        let room = Room::with(&[("site/a.txt", "da pessoa")]);
        let before = room.take();
        room.write("site/a.txt", "estragado");
        for at in 0..MOST_FILES + 5 {
            room.write(&format!("site/env/{at}.py"), "x");
        }
        let mut changes = room.finish(&before);
        assert!(Snapshot::take(&room.at("site"), &room.at("navi/outro.pack")).is_err());
        assert_eq!(changes.undo(None), []);
        assert_eq!((room.names("site"), room.read("site/a.txt").as_deref()), (vec!["a.txt".into()], Some("da pessoa")));
    }

    #[test]
    fn what_building_writes_does_not_bury_the_work() {
        let room = Room::with(&[("site/.gitignore", "dist/\n"), ("site/a.js", "um")]);
        let before = room.take();
        room.write("site/a.js", "dois");
        for at in 0..LEFT_OUT_TOLD + 7 {
            room.write(&format!("site/dist/{at}.js"), "x");
        }
        assert!(before.told(10_000).expect("told").contains("(and 7 more files that Git ignores)"));
        let mut changes = room.finish(&before);
        assert_eq!((changes.files.len(), changes.others), (LEFT_OUT_TOLD + 1, 7));
        assert_eq!(changes.undo(None).len(), LEFT_OUT_TOLD, "another program may have made them");
        assert!(changes.is_out() && room.names("site/dist").len() == LEFT_OUT_TOLD + 7);
        assert_eq!(room.read("site/a.js").as_deref(), Some("um"));
    }

    #[test]
    fn a_password_is_not_shown_to_another_ai() {
        let room = Room::with(&[("site/.env", "SENHA=segredo\nPORTA=1\n")]);
        let before = room.take();
        room.write("site/.env", "SENHA=segredo\nPORTA=2\n");
        assert_eq!(before.told(10_000).expect("told"), "(changed, not shown: .env)\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_became_a_link_is_not_followed() {
        let room = Room::with(&[("site/css/a.css", "antes"), ("fora/a.css", "depois")]);
        let before = room.take();
        room.write("site/css/a.css", "depois");
        let mut changes = room.finish(&before);
        fs::rename(room.at("site/css"), room.at("css")).expect("moved");
        std::os::unix::fs::symlink(room.at("fora"), room.at("site/css")).expect("a link");
        assert!(changes.undo(None)[0].why.contains("para fora"));
        assert_eq!(room.read("fora/a.css").as_deref(), Some("depois"));
    }

    #[test]
    fn a_change_of_the_same_size_right_after_is_seen() {
        let room = Room::new();
        let before = room.take();
        room.write("site/index.html", "<h1>Ei</h1>\n<p>um</p>\n");
        assert!(!before.is_untouched().expect("looked"));
    }
}
