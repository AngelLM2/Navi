//! When a routine runs by itself, as people say it: “todo dia às 9h”, “seg a sex 08:30”, “a cada 30 min”.

/// Navi may have been closed, or busy, at the very minute.
const LATE: i64 = 10;
const DAYS: [&[&str]; 7] = [
    &["segunda", "seg", "monday", "mon"],
    &["terca", "ter", "tuesday", "tue"],
    &["quarta", "qua", "wednesday", "wed"],
    &["quinta", "qui", "thursday", "thu"],
    &["sexta", "sex", "friday", "fri"],
    &["sabado", "sab", "saturday", "sat"],
    &["domingo", "dom", "sunday", "sun"],
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum When {
    /// On these days (Monday first), at these minutes of the day.
    At { days: [bool; 7], minutes: Vec<i64> },
    /// Every so many minutes.
    Every(i64),
}

/// A moment, in the clock of the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// 0 is Monday.
    pub day: usize,
    /// Of the day.
    pub minute: i64,
    /// Since 1970.
    pub absolute: i64,
}

/// Said around the days and the hours, and changes nothing.
const AROUND: &[&str] = &[
    "todo",
    "todos",
    "toda",
    "todas",
    "o",
    "os",
    "a",
    "as",
    "dia",
    "dias",
    "de",
    "da",
    "do",
    "e",
    "em",
    "no",
    "na",
    "nos",
    "nas",
    "ate",
    "feira",
    "feiras",
    "hora",
    "horas",
    "h",
    "on",
    "at",
    "every",
    "day",
    "daily",
    "and",
    "to",
    "diariamente",
    "sempre",
    "manha",
];
const WORK: &[&str] = &["uteis", "util", "weekday", "weekdays"];
const REST: &[&str] = &["fim", "fins", "semana", "semanas", "weekend", "weekends"];

impl When {
    /// Nothing for what it does not understand whole: a routine at the wrong time is worse than none.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.to_lowercase().replace("meio-dia", "12:00").replace("meio dia", "12:00");
        let text = text.replace("meia-noite", "00:00").replace("meia noite", "00:00");
        let text: String = text
            .chars()
            .map(|c| match c {
                'á' | 'à' | 'â' | 'ã' => 'a',
                'é' | 'ê' => 'e',
                'í' => 'i',
                'ó' | 'ô' | 'õ' => 'o',
                'ú' => 'u',
                'ç' => 'c',
                '-' | ',' | '.' => ' ',
                c => c,
            })
            .collect();
        let words: Vec<&str> = text.split_whitespace().collect();
        if words == ["de", "hora", "em", "hora"] {
            return Some(Self::Every(60));
        }
        if let ["a", rest @ ..] | rest = words.as_slice()
            && let ["cada" | "every", rest @ ..] = rest
        {
            let (word, next) = (rest.first()?, rest.get(1).copied());
            let every = interval(word, next)?;
            // All of it was the interval: “a cada 30 min, seg a sex” asks for more than this knows.
            let glued = !word.chars().all(|c| c.is_ascii_digit());
            return (every >= 5 && rest.len() == if glued { 1 } else { 2 }).then_some(Self::Every(every));
        }
        let mut minutes: Vec<i64> = Vec::new();
        for (at, word) in words.iter().enumerate() {
            let before = if at > 0 { words[at - 1] } else { "" };
            let next = words.get(at + 1).copied();
            if let Some(minute) = time(word, matches!(before, "as" | "at"), next) {
                // “9h da noite”.
                let part =
                    words[at + 1..].iter().find(|word| !matches!(**word, "h" | "hora" | "horas" | "da" | "de" | "a"));
                let later = part.is_some_and(|part| matches!(*part, "noite" | "tarde")) && minute < 12 * 60;
                minutes.push(if later { minute + 12 * 60 } else { minute });
            } else if !(AROUND.contains(word) || WORK.contains(word) || REST.contains(word) || day(word).is_some())
                && !(matches!(*word, "noite" | "tarde") && matches!(before, "da" | "a" | "de"))
            {
                return None;
            }
        }
        minutes.sort_unstable();
        minutes.dedup();
        let days = days(&words);
        (!minutes.is_empty()).then_some(Self::At { days, minutes })
    }

    /// The moment it should have run by now, if it did not: to be kept as `last`.
    pub fn due(&self, last: Option<i64>, now: Moment) -> Option<i64> {
        match self {
            Self::Every(every) => last.is_none_or(|last| now.absolute - last >= *every).then_some(now.absolute),
            Self::At { days, minutes } => minutes
                .iter()
                .filter(|minute| days[now.day] && (0..=LATE).contains(&(now.minute - **minute)))
                .map(|minute| now.absolute - (now.minute - minute))
                .rfind(|moment| last.is_none_or(|last| last < *moment)),
        }
    }
}

fn day(word: &str) -> Option<usize> {
    DAYS.iter().position(|names| names.contains(&word) || names[0] == word.trim_end_matches('s'))
}

fn days(words: &[&str]) -> [bool; 7] {
    let has = |word: &str| words.contains(&word);
    if WORK.iter().any(|word| has(word)) {
        return [true, true, true, true, true, false, false];
    }
    if REST.iter().any(|word| has(word)) {
        return [false, false, false, false, false, true, true];
    }
    let mut days = [false; 7];
    for (at, word) in words.iter().enumerate() {
        let Some(first) = day(word) else { continue };
        days[first] = true;
        // “seg a sex”, “segunda feira ate sexta”
        let rest: Vec<&&str> = words[at + 1..].iter().filter(|word| **word != "feira").take(2).collect();
        if let [to, last] = rest[..]
            && matches!(*to, "a" | "ate" | "to")
            && let Some(last) = day(last)
        {
            (0..7).map(|step| (first + step) % 7).take_while(|at| *at != last).for_each(|at| days[at] = true);
            days[last] = true;
        }
    }
    if days.contains(&true) { days } else { [true; 7] }
}

/// “30 min”, “30min”, “2 horas”, “hora”.
fn interval(word: &str, next: Option<&str>) -> Option<i64> {
    let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
    let (count, unit) = if digits.is_empty() {
        (1, word)
    } else {
        let glued = &word[digits.len()..];
        (digits.parse::<i64>().ok()?, if glued.is_empty() { next? } else { glued })
    };
    let each = if unit.starts_with("min") {
        1
    } else if unit.starts_with('h') {
        60
    } else {
        return None;
    };
    count.checked_mul(each).filter(|minutes| (1..=7 * 24 * 60).contains(minutes))
}

/// “9h”, “9h30”, “09:30”, and “às 9”.
fn time(word: &str, after_at: bool, next: Option<&str>) -> Option<i64> {
    let (hour, minute) = match word.split_once([':', 'h']) {
        Some((hour, minute)) => (hour, minute.trim_end_matches("min")),
        None if after_at || next.is_some_and(|next| matches!(next, "h" | "hora" | "horas")) => (word, ""),
        None => return None,
    };
    let minute = minute.trim_start_matches("oras").trim_start_matches("ora").trim_start_matches("rs");
    let hour: i64 = hour.parse().ok()?;
    let minute: i64 = if minute.is_empty() { 0 } else { minute.parse().ok()? };
    ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some(hour * 60 + minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_understands_what_people_say() {
        let every = [true; 7];
        let work = [true, true, true, true, true, false, false];
        let on = |list: &[usize]| std::array::from_fn(|day| list.contains(&day));
        for (said, days, minutes) in [
            ("todo dia às 9h", every, vec![540]),
            ("Todos os dias, 09:30", every, vec![570]),
            ("às 9", every, vec![540]),
            ("seg a sex 8h30", work, vec![510]),
            ("dias úteis às 18 horas", work, vec![1080]),
            ("segunda-feira até sexta-feira às 8:00", work, vec![480]),
            ("terça e quinta às 7h e 19h", on(&[1, 3]), vec![420, 1140]),
            ("sex a seg 10:00", on(&[4, 5, 6, 0]), vec![600]),
            ("fim de semana meio-dia", on(&[5, 6]), vec![720]),
            ("sábados 10h", on(&[5]), vec![600]),
            ("todo dia às 9h da noite", every, vec![1260]),
            ("às 3 da tarde", every, vec![900]),
            ("às 9h da manhã", every, vec![540]),
        ] {
            assert_eq!(When::read(said), Some(When::At { days, minutes }), "{said}");
        }
        for (said, minutes) in [
            ("a cada 30 min", 30),
            ("a cada 2 horas", 120),
            ("cada hora", 60),
            ("de hora em hora", 60),
            ("a cada 45min", 45),
        ] {
            assert_eq!(When::read(said), Some(When::Every(minutes)), "{said}");
        }
        for said in [
            "",
            "quando der",
            "todo dia",
            "25:00",
            "a cada 1 min",
            "segunda",
            "amanhã às 9h",
            "a cada 2 dias às 9h",
            "dia 5 de cada mês às 9h",
            "25/12 às 9h",
            "a cada 30 min, seg a sex",
            "a cada hora das 9h às 18h",
            "às 9 e 15",
            "todo dia às 9h menos domingo",
        ] {
            assert_eq!(When::read(said), None, "{said}");
        }
    }

    #[test]
    fn it_runs_once_and_not_much_later() {
        let nine = When::read("seg a sex 9h").expect("understood");
        let moment = |day, minute| Moment { day, minute, absolute: 10_000 + minute };
        assert_eq!(nine.due(None, moment(0, 539)), None);
        assert_eq!(nine.due(None, moment(0, 540)), Some(10_540));
        assert_eq!(nine.due(Some(10_540), moment(0, 541)), None, "it ran");
        assert_eq!(nine.due(Some(10_540 - 1440), moment(0, 548)), Some(10_540), "a little late");
        assert_eq!(nine.due(None, moment(0, 551)), None, "too late");
        assert_eq!(nine.due(None, moment(5, 540)), None, "it is Saturday");
        let often = When::Every(30);
        assert_eq!(often.due(Some(10_000), moment(0, 29)), None);
        assert_eq!(often.due(Some(10_000), moment(0, 30)), Some(10_030));
    }
}
