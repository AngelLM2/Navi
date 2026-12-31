//! What a voice needs to know of a text: where its sentences and words are, in what language it is, and
//! what is better left unsaid. Places are counted in letters (`char`), as the system counts them.

use std::ops::Range;

/// Longer than this, a sentence is marked in parts: whole, it would fill the screen.
const LONGEST: usize = 240;

/// With a point after them, they do not end a sentence.
const SHORTENED: &[&str] = &[
    "sr", "sra", "srta", "dr", "dra", "prof", "profa", "eng", "av", "r", "pça", "trav", "n", "nº", "no", "núm", "pág",
    "pag", "p", "pp", "ex", "vol", "art", "séc", "tel", "cel", "min", "máx", "aprox", "obs", "ref", "ltda", "cia",
    "jr", "mr", "mrs", "ms", "st", "vs", "inc", "fig", "cap", "ed", "a.c", "d.c", "e.g", "i.e", "u.s", "p.ex",
];

/// The words that show a language best, being in every text of it.
const TELLING: [(&str, &[&str]); 3] = [
    (
        "pt",
        &[
            "não", "uma", "um", "com", "os", "dos", "das", "do", "da", "em", "no", "na", "nos", "nas", "é", "são",
            "mais", "também", "ao", "pelo", "pela", "você", "foi", "isso", "seu", "sua", "muito", "quem", "já", "até",
            "mas", "e", "o",
        ],
    ),
    (
        "en",
        &[
            "the", "and", "of", "to", "in", "is", "are", "that", "it", "for", "with", "you", "was", "this", "be",
            "have", "not", "but", "they", "from", "on", "at", "or", "an",
        ],
    ),
    (
        "es",
        &[
            "el", "la", "los", "las", "una", "un", "con", "del", "en", "es", "son", "más", "también", "al", "y",
            "pero", "fue", "esto", "su", "muy", "ya", "hasta", "lo", "usted", "hay",
        ],
    ),
];

/// The letters in this part of a text.
pub fn part(text: &str, letters: &Range<usize>) -> String {
    text.chars().skip(letters.start).take(letters.len()).collect()
}

/// Where each sentence is, without the blanks around it.
pub fn sentences(text: &str) -> Vec<Range<usize>> {
    let letters: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < letters.len() {
        let mark = letters[at];
        at += 1;
        if mark != '\n' && !matches!(mark, '.' | '!' | '?' | '…') {
            continue;
        }
        // What closes with it goes with it: ...”), ?!
        while at < letters.len()
            && matches!(letters[at], '.' | '!' | '?' | '…' | '”' | '"' | '’' | '\'' | '»' | ')' | ']')
        {
            at += 1;
        }
        let ends =
            mark == '\n' || (letters.get(at).is_none_or(|next| next.is_whitespace()) && !goes_on(&letters, start, at));
        if ends {
            add(&letters, start..at, &mut found);
            start = at;
        }
    }
    add(&letters, start..letters.len(), &mut found);
    found
}

/// A point that is not the end: “Sr. Antônio”, “J. K. Rowling”, “1. Ovos”, “etc. e tal”.
fn goes_on(letters: &[char], start: usize, end: usize) -> bool {
    let Some(next) = letters[end..].iter().find(|letter| !letter.is_whitespace()) else { return false };
    if next.is_lowercase() {
        return true;
    }
    if letters[end - 1] != '.' {
        return false;
    }
    let before = &letters[start..end - 1];
    let word = before.iter().rposition(|letter| letter.is_whitespace() || *letter == '(').map_or(0, |space| space + 1);
    let is_first = before[..word].iter().all(|letter| letter.is_whitespace());
    let word: String = before[word..].iter().collect::<String>().to_lowercase();
    let is_number = !word.is_empty() && word.chars().all(|letter| letter.is_ascii_digit());
    let is_initial = word.chars().count() == 1 && word.chars().all(char::is_alphabetic) && word != "e" && word != "é";
    SHORTENED.contains(&word.as_str()) || is_initial || (is_first && is_number)
}

fn add(letters: &[char], mut range: Range<usize>, found: &mut Vec<Range<usize>>) {
    while range.start < range.end && letters[range.start].is_whitespace() {
        range.start += 1;
    }
    while range.start < range.end && letters[range.end - 1].is_whitespace() {
        range.end -= 1;
    }
    while range.len() > LONGEST {
        let first = &letters[range.start..range.start + LONGEST];
        // After a comma, if there is one not too near the beginning; or between two words.
        let comma = (LONGEST / 3..LONGEST - 1)
            .rev()
            .find(|at| matches!(first[*at], ',' | ';' | ':' | '–' | '—') && first[at + 1].is_whitespace());
        let cut =
            comma.or_else(|| first.iter().rposition(|letter| letter.is_whitespace())).map_or(LONGEST, |at| at + 1);
        add(letters, range.start..range.start + cut, found);
        range.start += cut;
        while range.start < range.end && letters[range.start].is_whitespace() {
            range.start += 1;
        }
    }
    if letters[range.clone()].iter().any(|letter| letter.is_alphanumeric()) {
        found.push(range);
    }
}

/// The word at this letter, or the next one when it is between two. A dash or a bullet is not one.
pub fn word_at(text: &str, letter: usize) -> Range<usize> {
    let mut start = letter;
    let mut letters = text.chars().skip(letter).peekable();
    loop {
        while letters.next_if(|letter| letter.is_whitespace()).is_some() {
            start += 1;
        }
        let word: Vec<char> = std::iter::from_fn(|| letters.next_if(|letter| !letter.is_whitespace())).collect();
        if word.is_empty() || word.iter().any(|letter| letter.is_alphanumeric()) {
            return start..start + word.len();
        }
        start += word.len();
    }
}

/// The language it is in, when it is long enough to tell.
pub fn language(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let words: Vec<&str> =
        lower.split(|letter: char| !letter.is_alphabetic()).filter(|word| !word.is_empty()).collect();
    let mut scores = TELLING
        .map(|(language, telling)| (words.iter().take(400).filter(|word| telling.contains(word)).count(), language));
    scores.sort_unstable_by(|a, b| b.cmp(a));
    let [(first, language), (second, _), _] = scores;
    (first >= 3 && first * 2 >= second * 3).then_some(language)
}

/// What is written there for people to read, and not a menu or a button.
pub fn is_prose(text: &str) -> bool {
    let words = text.split_whitespace().filter(|word| word.chars().any(char::is_alphabetic)).count();
    words >= 6 || (words >= 3 && text.trim_end().ends_with(['.', '!', '?', '…', ':']))
}

/// The same text for a voice, in which every letter stays in its place: an address is only its site, and
/// drawings are silence.
pub fn speakable(text: &str) -> String {
    let mut said = String::with_capacity(text.len());
    for piece in text.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end();
        let begins = ["https://", "http://", "www."].iter().find(|start| word.to_ascii_lowercase().starts_with(*start));
        let Some(begins) = begins else {
            piece.chars().for_each(|letter| add_letter(letter, &mut said));
            continue;
        };
        let after = &word[begins.len()..];
        let more = after.strip_prefix("www.").map_or(0, |_| 4);
        let site = after[more..].find(['/', '?', '#', ':']).unwrap_or(after.len() - more);
        for (at, letter) in piece.char_indices() {
            let is_site = (begins.len() + more..begins.len() + more + site).contains(&at);
            add_letter(if is_site || letter.is_whitespace() { letter } else { ' ' }, &mut said);
        }
    }
    said
}

fn add_letter(letter: char, said: &mut String) {
    let is_silent = letter.is_control()
        || matches!(u32::from(letter),
            0x200B..=0x200F | 0x2022 | 0x2060..=0x206F | 0x2190..=0x21FF | 0x2500..=0x27BF | 0x2B00..=0x2BFF
            | 0xE000..=0xF8FF | 0xFE00..=0xFE0F | 0xFFFC | 0xFFFD | 0x1_F000..=0x1_FFFF | 0xF_0000..)
        || letter == '|';
    if is_silent {
        // Of the same size for the system too, which counts some letters as two.
        said.extend(std::iter::repeat_n(' ', letter.len_utf16()));
    } else {
        said.push(letter);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Vec<String> {
        sentences(text).iter().map(|sentence| part(text, sentence)).collect()
    }

    #[test]
    fn sentences_end_where_people_end_them() {
        assert_eq!(of("A feira voltou. Abre às 7h! Você vem?"), ["A feira voltou.", "Abre às 7h!", "Você vem?"]);
        assert_eq!(
            of("O Sr. Antônio cobra R$ 5.000,00 na Av. Brasil, nº. 80. É perto."),
            ["O Sr. Antônio cobra R$ 5.000,00 na Av. Brasil, nº. 80.", "É perto."]
        );
        assert_eq!(of("“Tem coisa boa.” Ela riu (muito!). Fim"), ["“Tem coisa boa.”", "Ela riu (muito!).", "Fim"]);
        assert_eq!(
            of("J. K. Rowling escreveu. Pão, leite etc. e tal."),
            ["J. K. Rowling escreveu.", "Pão, leite etc. e tal."]
        );
        assert_eq!(of("1. Ovos\n2. Leite"), ["1. Ovos", "2. Leite"]);
        assert_eq!(of("  \n ... \n\n"), Vec::<String>::new());
        assert_eq!(of("Versão 3.0.1 saiu... Será?! Sim"), ["Versão 3.0.1 saiu...", "Será?!", "Sim"]);
    }

    #[test]
    fn a_very_long_one_is_marked_in_parts() {
        let long = "de um lado a rua cheia de gente, do outro a praça vazia, ".repeat(12);
        let parts = sentences(&long);
        assert!(parts.len() > 2 && parts.iter().all(|part| part.len() <= LONGEST), "{parts:?}");
        assert!(of(&long).iter().all(|part| part.ends_with(',')), "it is cut after a comma");
        let whole: String = of(&long).join(" ");
        assert_eq!(whole, long.trim_end(), "and nothing is lost");
        let solid = "x".repeat(700);
        assert_eq!(sentences(&solid).iter().map(Range::len).sum::<usize>(), 700);
    }

    #[test]
    fn the_word_being_said_is_found() {
        let text = "Pão  de queijo.";
        assert_eq!(part(text, &word_at(text, 0)), "Pão");
        assert_eq!(part(text, &word_at(text, 3)), "de", "between two, the next");
        assert_eq!(part(text, &word_at(text, 8)), "queijo.");
        assert_eq!(part("• – Pão", &word_at("• – Pão", 0)), "Pão");
        assert!(word_at(text, 99).is_empty());
    }

    #[test]
    fn it_tells_the_language_or_says_nothing() {
        assert_eq!(language("A feira voltou para a praça do bairro, e quem chega cedo não pega fila."), Some("pt"));
        assert_eq!(language("The shop opens at nine and it is on the corner of the street."), Some("en"));
        assert_eq!(language("La tienda abre a las nueve y está en la esquina, pero hoy no hay pan."), Some("es"));
        assert_eq!(language("Spotify Premium"), None);
        assert_eq!(language("Hi! I am Navi, and this is how I read to you."), Some("en"));
        assert_eq!(language("¡Hola! Soy Navi, y es así como leo para usted."), Some("es"));
    }

    #[test]
    fn what_a_voice_says_keeps_every_letter_in_its_place() {
        for text in [
            "Veja 🎉 em https://www.exemplo.com.br/a/b?c=1 hoje",
            "www.loja.com, • item | outro\u{FFFC} fim",
            "http://",
            "sem nada disso",
        ] {
            let said = speakable(text);
            assert_eq!(said.encode_utf16().count(), text.encode_utf16().count(), "{text}");
            let place = |text: &str, word: &str| text.find(word).map(|at| text[..at].encode_utf16().count());
            for word in ["hoje", "fim", "disso", "exemplo.com.br"] {
                assert_eq!(place(&said, word), place(text, word), "{word} in {text}");
            }
        }
        let said = speakable("Veja 🎉 em https://www.exemplo.com.br/a/b?c=1 hoje");
        assert_eq!(said.split_whitespace().collect::<Vec<_>>(), ["Veja", "em", "exemplo.com.br", "hoje"]);
    }

    #[test]
    fn a_menu_is_not_prose() {
        for text in ["Início", "Entrar", "Fale conosco agora", "Receitas de bolo"] {
            assert!(!is_prose(text), "{text}");
        }
        for text in ["A feira de sábado voltou para a praça", "Leia com calma.", "O que levar:"] {
            assert!(is_prose(text), "{text}");
        }
    }
}
