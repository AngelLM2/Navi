//! How much a provider takes in a minute. Who does not pay has little of it, and it is not written anywhere a
//! program can read: it is learned from what the provider says when it was too much, and from then on what is
//! sent fits. And when it says how long to wait, Navi waits, and not the person.

use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use genai::chat::{ChatMessage, ChatRole, ContentPart};

use crate::data::store::lock;

/// A word is a little more than one token, and Portuguese takes more of them than English.
const LETTERS: usize = 3;
/// What an answer may take, in tokens: it counts in the same minute.
const ANSWER: usize = 1500;
/// A picture, in letters.
const PICTURE: usize = 6000;
/// With less than this nothing can be answered.
const LEAST: usize = 3000;
const LEFT_OUT: &str = "(Left out, because it was long ago. Read it again if you need it.)";

/// What a provider says when it was too much.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pace {
    pub wait: Duration,
    /// What it takes, and what this asked for, in tokens.
    pub limit: Option<usize>,
    pub asked: Option<usize>,
}

impl Pace {
    /// `after`: what it says apart from the words. Nothing if it does not say how long, nor how much.
    pub(crate) fn read(body: &str, after: Option<Duration>) -> Option<Self> {
        let number = |before: &str| {
            let rest = &body[body.find(before)? + before.len()..];
            let digits: String = rest.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse().ok()
        };
        let said = ["try again in ", "retry in ", "\"retryDelay\": \"", "\"retryDelay\":\""];
        let wait = said.iter().find_map(|before| duration(&body[body.find(before)? + before.len()..])).or(after);
        // Requests have limits too, and a smaller one would not help with those.
        let is_of_tokens = body.contains("tokens per");
        let limit = number("Limit ").filter(|_| is_of_tokens);
        let pace = Self { wait: wait.unwrap_or_default(), limit, asked: number("Requested ").filter(|_| is_of_tokens) };
        (wait.is_some() || limit.is_some()).then_some(pace)
    }

    /// By itself it is more than a whole minute takes: waiting would not help.
    pub fn is_too_large(&self) -> bool {
        self.limit.zip(self.asked).is_some_and(|(limit, asked)| asked > limit)
    }
}

impl std::fmt::Display for Pace {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_too_large() {
            return write!(
                to,
                "Isto é grande demais para o limite por minuto desta IA. Comece uma conversa nova, ou escolha outra nos ajustes."
            );
        }
        let wait = in_words(self.wait);
        if self.wait > Duration::from_secs(90) {
            write!(to, "O limite desta IA acabou e volta em {wait}. Até lá, dá para escolher outra nos ajustes.")
        } else {
            write!(to, "Esta IA tem limite por minuto. Espere {wait} e tente de novo.")
        }
    }
}

/// “12 segundos”, “4 minutos”, “3 horas”.
pub(crate) fn in_words(wait: Duration) -> String {
    let (count, what) = match wait.as_secs_f32().ceil() as u64 {
        seconds @ 0..=90 => (seconds.max(1), "segundo"),
        seconds @ 91..=5400 => (seconds.div_ceil(60), "minuto"),
        seconds => (seconds.div_ceil(3600), "hora"),
    };
    if count == 1 { format!("1 {what}") } else { format!("{count} {what}s") }
}

/// “7.66s”, “3m51.984s”, “1h2m”, “850ms”.
fn duration(text: &str) -> Option<Duration> {
    let (mut whole, mut number, mut letters) = (0.0, String::new(), text.chars().peekable());
    let mut is_one = false;
    while let Some(c) = letters.next() {
        match c {
            '0'..='9' | '.' => number.push(c),
            'h' | 'm' | 's' if !number.is_empty() => {
                let count: f64 = number.trim_end_matches('.').parse().ok()?;
                let is_short = c == 'm' && letters.next_if_eq(&'s').is_some();
                whole += count
                    * if is_short { 0.001 } else { [3600.0, 60.0, 1.0][usize::from(c != 'h') + usize::from(c == 's')] };
                number.clear();
                is_one = true;
            }
            _ => break,
        }
    }
    (is_one && whole < 1e7).then(|| Duration::from_secs_f64(whole))
}

static ROOMS: LazyLock<Mutex<BTreeMap<String, usize>>> = LazyLock::new(Mutex::default);

/// How much this model takes in a minute, in tokens, if it was found out.
pub(crate) fn room_of(model: &str) -> Option<usize> {
    lock(&ROOMS).get(model).copied()
}

pub(crate) fn learn(model: &str, limit: usize) {
    lock(&ROOMS).insert(model.to_owned(), limit);
}

fn size(message: &ChatMessage) -> usize {
    let content = &message.content;
    let said: usize = content.texts().iter().map(|text| text.len()).sum();
    let read: usize = content.tool_responses().iter().map(|response| response.content.len()).sum();
    let called: usize = content.tool_calls().iter().map(|call| call.fn_arguments.to_string().len() + 40).sum();
    said + read + called + PICTURE * content.binaries().len()
}

/// Takes the old readings out, all but the last `fresh`, once they are more than `most` letters. All at once, and
/// not a little each time: a provider reads again for full price whatever comes after a change.
pub(crate) fn tidy(messages: &mut [ChatMessage], most: usize, fresh: usize) {
    let brought = |message: &ChatMessage| match message.role {
        ChatRole::Tool => size(message),
        ChatRole::User => PICTURE * message.content.binaries().len(),
        _ => 0,
    };
    if messages.iter().map(brought).sum::<usize>() < most {
        return;
    }
    let tools: Vec<usize> = (0..messages.len()).filter(|at| messages[*at].role == ChatRole::Tool).collect();
    let Some(&until) = tools.len().checked_sub(fresh).and_then(|at| tools.get(at)) else { return };
    for (at, message) in messages[..until].iter_mut().enumerate() {
        // The picture of a tool comes in a message of its own, right after its answer.
        let of_a_tool = message.role == ChatRole::User && at > 0 && tools.contains(&(at - 1));
        if message.role != ChatRole::Tool && !of_a_tool {
            continue;
        }
        let parts = std::mem::take(&mut message.content).into_parts().into_iter().map(|part| match part {
            ContentPart::ToolResponse(mut response) => {
                if response.content.len() > 400 {
                    response.content = LEFT_OUT.to_owned();
                }
                ContentPart::ToolResponse(response)
            }
            ContentPart::Binary(_) => ContentPart::from_text(LEFT_OUT),
            part => part,
        });
        message.content = parts.collect();
    }
}

/// What fits in a minute of this model, when that is known; `always` is what goes with every question, in letters.
/// The question and what was just read stay; what was said long ago goes first.
pub(crate) fn fitting(model: &str, messages: &[ChatMessage], always: usize) -> Vec<ChatMessage> {
    let mut all = messages.to_vec();
    let Some(room) = room_of(model) else { return all };
    let most = (room.saturating_sub(ANSWER) * LETTERS).saturating_sub(always).max(LEAST);
    let whole = |all: &[ChatMessage]| all.iter().map(size).sum::<usize>();
    if whole(&all) <= most {
        return all;
    }
    tidy(&mut all, 0, 1);
    // An exchange at a time, from the first one.
    loop {
        let asks: Vec<usize> = (0..all.len())
            .filter(|at| all[*at].role == ChatRole::User && (*at == 0 || all[*at - 1].role != ChatRole::Tool))
            .collect();
        match asks.get(1) {
            Some(next) if whole(&all) > most => drop(all.drain(..*next)),
            _ => break,
        }
    }
    let over = whole(&all).saturating_sub(most);
    if over > 0
        && let Some(last) = all.iter_mut().rfind(|message| message.role == ChatRole::Tool)
    {
        let count = last.content.tool_responses().len().max(1);
        let keeps = (size(last).saturating_sub(over) / count).max(LEAST / 2);
        let parts = std::mem::take(&mut last.content).into_parts().into_iter().map(|part| match part {
            ContentPart::ToolResponse(mut response) if response.content.len() > keeps => {
                response.content =
                    response.content.chars().take(keeps).collect::<String>() + "\n(Cut here: ask for less at a time.)";
                ContentPart::ToolResponse(response)
            }
            part => part,
        });
        last.content = parts.collect();
    }
    all
}

#[cfg(test)]
mod tests {
    use genai::chat::{MessageContent, ToolResponse};

    use super::*;

    fn read(id: usize, size: usize) -> ChatMessage {
        ChatMessage::tool(MessageContent::from(ToolResponse::new(format!("c{id}"), "x".repeat(size))))
    }

    #[test]
    fn what_each_provider_says_is_read() {
        let groq = "Rate limit reached for model `openai/gpt-oss-20b` in organization `o` service tier `on_demand` on tokens per minute (TPM): Limit 8000, Used 6911, Requested 5512. Please try again in 33.17s. Need more tokens?";
        let pace = Pace::read(groq, None).expect("it says");
        assert_eq!((pace.limit, pace.asked, pace.wait.as_millis()), (Some(8000), Some(5512), 33_170));
        assert!(!pace.is_too_large() && pace.to_string().contains("Espere 34 segundos"), "{pace}");

        let large = "Request too large for model `x` on tokens per minute (TPM): Limit 8000, Requested 9531, please reduce your message size";
        assert!(Pace::read(large, None).expect("it says").is_too_large());

        let day = "on tokens per day (TPD): Limit 200000, Used 199336, Requested 1201. Please try again in 3m51.984s.";
        assert!(Pace::read(day, None).expect("it says").to_string().contains("volta em 4 minutos"));

        // Of requests, and not of tokens: less would not help.
        let asks =
            Pace::read("on requests per minute (RPM): Limit 30, Used 30, Requested 1. Please try again in 2s.", None);
        assert_eq!(asks.expect("it says").limit, None);
        assert_eq!(Pace::read("{\"retryDelay\": \"32s\"}", None).map(|pace| pace.wait.as_secs()), Some(32));
        assert_eq!(Pace::read("slow down", Some(Duration::from_secs(5))).map(|pace| pace.wait.as_secs()), Some(5));
        assert_eq!(Pace::read("slow down", None), None);
        for (text, seconds) in [("850ms", 0.85), ("1h2m3s", 3723.0), ("7.66s.", 7.66)] {
            assert_eq!(duration(text).map(|found| found.as_secs_f64()), Some(seconds), "{text}");
        }
        assert_eq!((duration("soon"), duration("")), (None, None));
    }

    #[test]
    fn a_long_task_forgets_what_it_read_long_ago() {
        let mut messages = vec![ChatMessage::user("faça")];
        messages.extend((0..30).map(|id| read(id, 20_000)));
        messages.push(read(30, 10));
        tidy(&mut messages, 320_000, 14);
        let size = |message: &ChatMessage| message.content.tool_responses()[0].content.len();
        assert!(messages[1..=17].iter().all(|message| size(message) == LEFT_OUT.len()));
        assert!(messages[18..31].iter().all(|message| size(message) == 20_000), "the last ones stay");
        tidy(&mut messages, 320_000, 14);
        assert_eq!(size(&messages[20]), 20_000, "and then nothing changes for a while");
    }

    #[test]
    fn what_is_sent_fits_in_the_minute() {
        let question = |text: &str| ChatMessage::user(text.to_owned());
        let messages = vec![
            question("primeira"),
            read(0, 9000),
            ChatMessage::assistant("pronto ".repeat(300)),
            question("segunda"),
            read(1, 30_000),
        ];
        assert_eq!(fitting("sem-limite", &messages, 5000).len(), 5, "nothing is known of it");
        learn("apertado", 6000);
        let sent = fitting("apertado", &messages, 4000);
        assert!(sent.iter().map(size).sum::<usize>() <= 6000 * LETTERS, "it fits");
        assert_eq!(sent[0].content.joined_texts().as_deref(), Some("segunda"), "what was said long ago goes first");
        assert!(sent[1].content.tool_responses()[0].content.ends_with("less at a time.)"));
        let short = vec![question("oi")];
        assert_eq!(fitting("apertado", &short, 4000).len(), 1);
    }
}
