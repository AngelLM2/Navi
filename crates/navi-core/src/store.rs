//! Small files of Navi's own: what it remembers, the routines, the conversations.

use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, sync};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What was in a file, and where it goes back to.
#[derive(Debug, Default)]
pub(crate) struct Kept<T> {
    pub value: T,
    /// Nothing when the file is there but could not be read: then it is not written over.
    pub path: Option<PathBuf>,
    /// For the person, when something is wrong with it.
    pub trouble: Option<String>,
}

pub(crate) fn open<T: DeserializeOwned + Default>(path: Option<PathBuf>) -> Kept<T> {
    let Some(path) = path else { return Kept::default() };
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // An antivirus may hold it for a moment.
    let mut read = fs::read_to_string(&path);
    for _ in 0..4 {
        if read.as_ref().err().is_none_or(|error| error.kind() == ErrorKind::NotFound) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        read = fs::read_to_string(&path);
    }
    let text = match read {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Kept { path: Some(path), ..Kept::default() };
        }
        Err(error) => {
            let trouble = format!("Não consegui ler {name}, e nada novo vai ser guardado nele agora: {error}");
            return Kept { trouble: Some(trouble), ..Kept::default() };
        }
    };
    if let Ok(value) = serde_json::from_str(&text) {
        return Kept { value, path: Some(path), trouble: None };
    }
    let aside = path.with_extension("com-erro");
    match fs::rename(&path, &aside) {
        Ok(()) => {
            let other = aside.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let trouble = format!("{name} estava com erro. Guardei o que havia nele em {other} e comecei outro.");
            Kept { path: Some(path), trouble: Some(trouble), ..Kept::default() }
        }
        Err(error) => {
            let trouble = format!("{name} está com erro, e nada novo vai ser guardado nele agora: {error}");
            Kept { trouble: Some(trouble), ..Kept::default() }
        }
    }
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
        let load = || open::<Vec<u32>>(Some(path.clone()));
        assert_eq!((load().value, load().trouble), (Vec::new(), None));
        save(&path, &vec![1, 2]).expect("saved");
        assert_eq!(load().value, [1, 2]);
        fs::write(&path, "[1, 2").expect("written");
        let kept = load();
        assert!(kept.value.is_empty() && kept.trouble.is_some_and(|why| why.contains("com-erro")));
        assert_eq!(kept.path.as_ref(), Some(&path), "a new one can be written");
        assert_eq!(fs::read_to_string(path.with_extension("com-erro")).expect("kept"), "[1, 2");
    }

    #[test]
    fn one_that_cannot_be_read_is_not_written_over() {
        let folder = tempfile::tempdir().expect("a folder");
        // A folder in the place of the file: there, and not readable as one.
        let kept = open::<Vec<u32>>(Some(folder.path().to_owned()));
        assert!(kept.path.is_none() && kept.trouble.is_some());
    }

    #[test]
    fn what_is_said_matches_what_is_written() {
        assert_eq!(plain("Começar o dia!"), plain("comecar  o DIA"));
    }
}
