//! Small files of Navi's own: what it remembers, the routines, the conversations.

use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::{fs, sync};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What is in the file, or nothing yet. One that cannot be read is put aside, not written over.
pub(crate) fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            if error.kind() != ErrorKind::NotFound {
                set_aside(path);
            }
            return T::default();
        }
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        set_aside(path);
        T::default()
    })
}

fn set_aside(path: &Path) {
    // If even this fails, the next save says so.
    let _ = fs::rename(path, path.with_extension("com-erro"));
}

pub(crate) fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write(path, &serde_json::to_string_pretty(value).map_err(io::Error::other)?)
}

/// Written beside and then put in place: a crash in the middle leaves the old file whole.
pub(crate) fn write(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let beside = path.with_file_name(name);
    let mut file = fs::File::create(&beside)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&beside, path)
}

/// What a thread that failed left behind is still good to read.
pub(crate) fn lock<T>(mutex: &sync::Mutex<T>) -> sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(sync::PoisonError::into_inner)
}

/// In small letters, without accents or marks, for what is said to match what is written.
pub(crate) fn plain(text: &str) -> String {
    let letters: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
            'ú' | 'ü' | 'ù' | 'û' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    letters.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_file_is_kept_aside() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a").join("x.json");
        assert_eq!(load::<Vec<u32>>(&path), Vec::<u32>::new());
        save(&path, &vec![1, 2]).expect("saved");
        assert_eq!(load::<Vec<u32>>(&path), [1, 2]);
        fs::write(&path, "[1, 2").expect("written");
        assert_eq!(load::<Vec<u32>>(&path), Vec::<u32>::new());
        assert_eq!(fs::read_to_string(path.with_extension("com-erro")).expect("kept"), "[1, 2");
    }

    #[test]
    fn what_is_said_matches_what_is_written() {
        assert_eq!(plain("Começar o dia!"), plain("comecar  o DIA"));
    }
}
