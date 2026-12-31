//! The text in a file, and how it was written there: an edit gives back the same letters and line ends it
//! found. Old programs here still write in Windows' own letters.

/// The letters of Windows-1252 from 0x80 to 0x9F; the others are where Unicode has them.
const WINDOWS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’',
    '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];
const MARK: &str = "\u{FEFF}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Letters {
    Utf8,
    /// With the mark some Windows programs put at the beginning.
    Marked,
    Windows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    /// With `\n` at the end of each line, whatever the file has.
    pub text: String,
    letters: Letters,
    /// Its lines end as Windows' do.
    returns: bool,
}

impl Written {
    /// Nothing for what is not text.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.contains(&0) {
            return None;
        }
        let (letters, text) = match std::str::from_utf8(bytes) {
            Ok(text) => match text.strip_prefix(MARK) {
                Some(rest) => (Letters::Marked, rest.to_owned()),
                None => (Letters::Utf8, text.to_owned()),
            },
            Err(_) => (Letters::Windows, bytes.iter().map(|byte| from_windows(*byte)).collect()),
        };
        let returns = text.contains("\r\n");
        let text = if returns { text.replace("\r\n", "\n") } else { text };
        Some(Self { text, letters, returns })
    }

    /// `text` as this file is written.
    pub fn with(&self, text: &str) -> Vec<u8> {
        let text = text.replace("\r\n", "\n");
        let text = if self.returns { text.replace('\n', "\r\n") } else { text };
        match self.letters {
            Letters::Utf8 => text.into_bytes(),
            Letters::Marked => format!("{MARK}{text}").into_bytes(),
            // A letter Windows does not have there takes the whole file to Unicode, rather than being lost.
            Letters::Windows => {
                text.chars().map(to_windows).collect::<Option<Vec<u8>>>().unwrap_or_else(|| text.into_bytes())
            }
        }
    }
}

fn from_windows(byte: u8) -> char {
    if (0x80..0xA0).contains(&byte) { WINDOWS[usize::from(byte) - 0x80] } else { char::from(byte) }
}

fn to_windows(letter: char) -> Option<u8> {
    let special = WINDOWS.iter().position(|known| *known == letter).and_then(|at| u8::try_from(at + 0x80).ok());
    special.or_else(|| u8::try_from(u32::from(letter)).ok().filter(|byte| !(0x80..0xA0).contains(byte)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_how_it_was_written() {
        for bytes in [
            "olá\nmundo\n".as_bytes().to_vec(),
            "olá\r\nmundo\r\n".as_bytes().to_vec(),
            "\u{FEFF}olá\r\n".as_bytes().to_vec(),
            // "ação – fim" as Notepad used to write it.
            b"a\xE7\xE3o \x96 fim\r\n".to_vec(),
        ] {
            let written = Written::read(&bytes).expect("text");
            assert!(!written.text.contains('\r') && !written.text.contains('\u{FEFF}'));
            assert_eq!(written.with(&written.text), bytes);
        }
        let old = Written::read(b"a\xE7\xE3o\r\n").expect("text");
        assert_eq!(old.text, "ação\n");
        assert_eq!(old.with("não\nsim\n"), b"n\xE3o\r\nsim\r\n");
        assert_eq!(old.with("oi 🙂"), "oi 🙂".as_bytes(), "nothing is lost");
        assert_eq!(Written::read(b"GIF89a\0\x01"), None);
    }
}
