//! How this person calls Navi: the sound of the name when they say it, and what the voice model writes
//! then, which is not always “Navi”.

use navi_core::data::store::plain;
use serde::{Deserialize, Serialize};

use crate::name::{Name, NotAName};

/// What people say before a name.
const GREETINGS: [&str; 13] = ["ei", "oi", "ola", "hey", "hei", "ok", "e", "ai", "eh", "opa", "alo", "ou", "bom"];
/// What models write for “Navi”, that is not a word people say after a greeting.
const NAMES: [&str; 11] = ["navi", "navy", "navie", "navis", "navim", "navii", "nave", "nabi", "naive", "nav", "naviu"];

/// People, whose names sound the same.
const OTHERS: [&str; 8] = ["davi", "david", "ravi", "levi", "dani", "nati", "nani", "savi"];

/// What begins with the same sound as “Navi” and is no name: “na vida”, “não vi”.
const SENTENCES: [&str; 8] = ["navida", "naovi", "naovia", "navila", "navinda", "navio", "navios", "navespera"];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Call {
    pub name: Name,
    /// What they call it, in letters; empty is “Navi”.
    called: String,
    written: Vec<String>,
    /// The model did not write “Navi” every time: what it writes cannot say that it is somebody else.
    unclear: bool,
}

impl Call {
    pub fn is_known(&self) -> bool {
        self.name.is_known()
    }

    /// What they call it.
    pub fn called(&self) -> &str {
        if self.called.is_empty() { NAVI } else { &self.called }
    }

    /// Is this word the name, as a model may write it?
    fn is_it(&self, word: &str) -> bool {
        let called = plain(self.called()).replace(' ', "");
        word == called || called == "navi" && NAMES.contains(&word)
    }

    /// What was said after the name; nothing if it does not begin with it.
    pub fn after_it<'a>(&self, said: &'a str) -> Option<&'a str> {
        let words = words(said);
        let begins = |written: &str| {
            let count = written.split(' ').count();
            let same = written.split(' ').zip(&words).filter(|(one, (other, _))| one == other).count();
            (same == count).then_some(count)
        };
        let by_ear = || {
            let before = words.iter().take(2).take_while(|(word, _)| GREETINGS.contains(&word.as_str())).count();
            let word = |at: usize| words.get(before + at).map_or("", |(word, _)| word.as_str());
            let two = format!("{}{}", word(0), word(1));
            if self.is_it(word(0)) { Some(before + 1) } else { self.is_it(&two).then_some(before + 2) }
        };
        let count = self.written.iter().filter_map(|written| begins(written)).max().or_else(by_ear)?;
        let (_, end) = words.get(count.checked_sub(1)?)?;
        Some(said[*end..].trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end())
    }

    /// Who was called is a person.
    pub(crate) fn is_someone_else(&self, said: &str) -> bool {
        let words = words(said);
        let two: String = words.iter().take(2).map(|(word, _)| word.as_str()).collect();
        let is_a_sentence = |begins: &str| plain(self.called()) == "navi" && SENTENCES.contains(&begins);
        if is_a_sentence(&two) || words.first().is_some_and(|(word, _)| is_a_sentence(word)) {
            return true;
        }
        let first = words.iter().find(|(word, _)| !GREETINGS.contains(&word.as_str()));
        !self.unclear && first.is_some_and(|(word, _)| OTHERS.contains(&word.as_str()) && !self.is_it(word))
    }

    /// One more time it was said, in a real call.
    pub fn grow(&mut self, so_far: &[f32]) -> Result<(), NotAName> {
        self.name.learn_inside(so_far)
    }

    fn write(&mut self, name: &[String]) {
        let letters: usize = name.iter().map(String::len).sum();
        let only_greets = name.iter().all(|word| GREETINGS.contains(&word.as_str()));
        let written = name.join(" ");
        if (1..=4).contains(&name.len()) && letters >= 4 && !only_greets && !self.written.contains(&written) {
            self.written.push(written);
        }
    }
}

/// Each word without case, accents and marks, and where it ends.
fn words(said: &str) -> Vec<(String, usize)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in said.char_indices().chain([(said.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                words.push((plain(&said[from..at]), at));
                start = None;
            }
            _ => {}
        }
    }
    words
}

pub const NAVI: &str = "Navi";

/// The person teaches it, a line at a time: the name by itself, and then with something after it.
#[derive(Debug, Clone, Default)]
pub struct Lesson {
    call: Call,
    line: usize,
    /// How many times this line did not come out right.
    misses: usize,
}

impl Lesson {
    /// What is said after the name, and the words in it.
    const LINES: [(&str, &[&str]); 4] = [
        ("", &[]),
        ("", &[]),
        (", que horas são?", &["que", "horas", "sao"]),
        (", abre o YouTube", &["abre", "o", "youtube"]),
    ];

    /// For a name that the person chose; empty is “Navi”.
    pub fn of(called: &str) -> Self {
        let called = called.split_whitespace().collect::<Vec<_>>().join(" ");
        Self { call: Call { called, ..Call::default() }, ..Self::default() }
    }

    /// What to say now, which line it is, and of how many. Nothing when it is over.
    pub fn line(&self) -> Option<(String, usize, usize)> {
        let (after, _) = Self::LINES.get(self.line)?;
        Some((format!("{}{after}", self.call.called()), self.line + 1, Self::LINES.len()))
    }

    /// One line was said: its sound, and what the voice model wrote. The error is for the person.
    pub fn take(&mut self, samples: &[f32], said: &str) -> Result<(), String> {
        let Some((_, after)) = Self::LINES.get(self.line) else { return Ok(()) };
        let words: Vec<String> = words(said).into_iter().map(|(word, _)| word).collect();
        let found = words.iter().position(|word| after.contains(&word.as_str()));
        // The model does not understand everybody: twice is enough to ask.
        let strange = if after.is_empty() { words.len() > 4 } else { found.is_none() };
        if strange && self.misses < 2 {
            self.misses += 1;
            return Err("Não entendi essa. Fale de novo.".to_owned());
        }
        let learned =
            if after.is_empty() { self.call.name.learn(samples) } else { self.call.name.learn_inside(samples) };
        if let Err(why) = learned {
            self.misses += 1;
            // In a sentence some people say it in too many ways: how they say it alone is enough.
            if !after.is_empty() && self.misses > 2 {
                (self.line, self.misses) = (self.line + 1, 0);
                return Ok(());
            }
            // It may be the first one that came out strange.
            if self.misses > 3 {
                *self = Self::of(&self.call.called);
                return Err("Saiu diferente demais. Vamos de novo, do começo.".to_owned());
            }
            return Err(format!("{why} Fale de novo."));
        }
        self.call.unclear |= Call { written: Vec::new(), ..self.call.clone() }.after_it(said).is_none();
        if !strange {
            self.call.write(&words[..found.unwrap_or(words.len())]);
        }
        self.line += 1;
        self.misses = 0;
        Ok(())
    }

    /// What was learned, once all the lines were said.
    pub fn learned(&self) -> Option<&Call> {
        (self.line == Self::LINES.len()).then_some(&self.call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::name::tests::{EI_NAVI, OTHER, say, slower};

    #[test]
    fn what_was_asked_comes_after_the_name() {
        let call = Call::default();
        for (said, after) in [
            ("Ei, Navi, que horas são?", Some("que horas são?")),
            ("Oi Navi abre o Spotify.", Some("abre o Spotify.")),
            ("Navi, para!", Some("para!")),
            ("E aí, Navy: põe \"Aquarela\" ", Some("põe \"Aquarela\"")),
            ("Ei, na vi, liga o som", Some("liga o som")),
            ("Ei, Navi.", Some("")),
            ("Ei, Davi, vem jantar", None),
            ("Oi, tudo bem com você?", None),
            ("A Navi que horas chega?", None),
            ("", None),
        ] {
            assert_eq!(call.after_it(said), after, "{said}");
        }
        assert!(call.is_someone_else("Ei, Davi, vem jantar") && !call.is_someone_else("Eita, me..."));
        assert!(call.is_someone_else("Na vida a gente aprende") && call.is_someone_else("Não vi ninguém"));
        let taught =
            Call { written: vec!["ei davi".to_owned(), "diga me".to_owned()], unclear: true, ..Call::default() };
        assert!(!taught.is_someone_else("Oi, Davi, abre o Spotify"));
        assert_eq!(taught.after_it("Ei, Davi, que horas são?"), Some("que horas são?"));
        assert_eq!(taught.after_it("Diga-me: que horas são?"), Some("que horas são?"));
        assert_eq!(taught.after_it("Diga que eu vou"), None);

        // They may call it something else.
        let other = Lesson::of("  Chefe ").call;
        assert_eq!(other.after_it("Ô, chefe, que horas são?"), None, "“ô” is not one of them");
        assert_eq!(other.after_it("Oi, chefe, que horas são?"), Some("que horas são?"));
        assert_eq!((other.after_it("Navi, para"), other.called()), (None, "Chefe"));
        assert_eq!(Lesson::of("Jarvis").line().map(|(line, ..)| line).as_deref(), Some("Jarvis"));
    }

    #[test]
    fn it_is_taught_a_line_at_a_time() {
        let mut lesson = Lesson::default();
        let alone = |times| say(&slower(&EI_NAVI, times), 120.0, 0.8);
        let with_more = || say(&EI_NAVI.into_iter().chain(OTHER).collect::<Vec<_>>(), 120.0, 0.8);
        assert_eq!(lesson.line(), Some(("Navi".to_owned(), 1, 4)));
        assert!(lesson.take(&alone(1.0), "Boa noite, essas são as notícias de hoje").is_err());
        assert_eq!(lesson.take(&alone(1.0), "Ei, Davi."), Ok(()));
        assert!(lesson.take(&say(&OTHER, 120.0, 0.8), "Oi.").is_err(), "it is not like the first");
        assert_eq!(lesson.take(&alone(1.1), "Ei, navi!"), Ok(()));
        assert_eq!(lesson.line(), Some(("Navi, que horas são?".to_owned(), 3, 4)));
        assert!(lesson.learned().is_none() && lesson.take(&with_more(), "Boa tarde").is_err());
        assert_eq!(lesson.take(&with_more(), "Ei, Davi, que horas são?"), Ok(()));
        // The model does not understand this one, and it is right all the same.
        for wrong in 0..3 {
            assert_eq!(lesson.take(&with_more(), "Lá na mesa").is_ok(), wrong == 2);
        }
        let call = lesson.learned().expect("it is over");
        assert!(call.is_known() && lesson.line().is_none());
        assert_eq!(call.written, ["ei davi", "ei navi"]);
        let kept: Call = serde_json::from_str(&serde_json::to_string(call).expect("text")).expect("the same");
        assert_eq!(&kept, call);
    }

    #[test]
    fn a_bad_beginning_is_forgotten() {
        let mut lesson = Lesson::default();
        assert_eq!(lesson.take(&say(&OTHER, 120.0, 0.8), "Oi."), Ok(()));
        let told: Vec<_> = (0..4).map(|_| lesson.take(&say(&EI_NAVI, 120.0, 0.8), "Ei, navi.")).collect();
        assert!(told.iter().all(Result::is_err) && told[3].as_ref().is_err_and(|why| why.contains("do começo")));
        assert_eq!(lesson.line().map(|(_, at, _)| at), Some(1));
    }
}
