//! What was said and done. The window shows it, and the provider gets it back at each question.

use std::collections::BTreeSet;
use std::path::PathBuf;

use genai::chat::{ChatMessage, ContentPart, MessageContent};
use serde::{Deserialize, Serialize};

use crate::ai::chat::without_thoughts;
use crate::code::snapshot::Changes;
use crate::data::history::{Said, Saved};
use crate::tools::Picture;

/// The title of a note of Navi's own, when the day changed in the middle of a conversation.
pub const TODAY: &str = "today";

/// Something that goes with a question: the text that was selected, a picture of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    Text { title: String, text: String },
    Picture { title: String, picture: Picture },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UseState {
    Running,
    Done,
    Failed,
    Refused,
}

/// One use of a tool, as the person sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolUse {
    #[serde(skip)]
    pub id: u64,
    pub title: String,
    pub server: String,
    pub state: UseState,
    /// How far something long has gone: "3 de 20".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doing: String,
}

impl ToolUse {
    pub fn new(state: UseState) -> Self {
        Self { id: 0, title: String::new(), server: String::new(), state, doing: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Text(String),
    Tool(ToolUse),
    /// Another AI of the person's spoke.
    Said {
        who: String,
        text: String,
    },
    /// What some work in a project changed there.
    Changed(Changes),
}

#[derive(Debug, Clone, Default)]
pub struct Exchange {
    pub question: String,
    pub attachments: Vec<Attachment>,
    pub answer: Vec<Part>,
    /// The answer as the provider needs it back, tools included. Without it (stopped halfway), the
    /// text alone.
    work: Vec<ChatMessage>,
    /// The model that gave it.
    model: String,
}

impl Exchange {
    pub fn text(&self) -> String {
        let texts: Vec<&str> = self
            .answer
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text.trim()),
                Part::Tool(_) | Part::Said { .. } | Part::Changed(_) => None,
            })
            .filter(|text| !text.is_empty())
            .collect();
        texts.join("\n\n")
    }

    /// The same every time it is sent, pictures too: what a provider has read already costs little to
    /// read again, and Claude refuses a conversation whose past changed.
    fn question_message(&self) -> ChatMessage {
        let mut content = MessageContent::default();
        for attachment in &self.attachments {
            match attachment {
                Attachment::Text { title, text } => content.push(format!("<{title}>\n{text}\n</{title}>")),
                Attachment::Picture { title, picture } => {
                    content.push(format!("{title}:"));
                    content.push(ContentPart::from_binary_base64(&picture.kind, picture.base64.as_str(), None));
                }
            }
        }
        content.push(self.question.clone());
        ChatMessage::user(content)
    }
}

#[derive(Debug, Default)]
pub struct Conversation {
    exchanges: Vec<Exchange>,
    /// The tools that searches brought.
    pub found: BTreeSet<String>,
    /// What the person allowed until the end of this conversation.
    pub granted: BTreeSet<String>,
    /// What the model was told at the beginning.
    pub system: Option<String>,
    /// The strong model has taken over.
    pub strong: bool,
    /// Something in it came from outside: a page, the screen, a selection. It may try to pass for the
    /// person.
    pub tainted: bool,
    /// Its file, once it has one.
    id: Option<String>,
    /// The ones before this were deleted by the person, and are not saved again.
    kept_from: usize,
}

impl Conversation {
    pub fn exchanges(&self) -> &[Exchange] {
        &self.exchanges
    }

    pub fn last(&self) -> Option<&Exchange> {
        self.exchanges.last()
    }

    pub fn is_empty(&self) -> bool {
        self.exchanges.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn ask(&mut self, question: &str, attachments: Vec<Attachment>) {
        let outside = |attachment: &Attachment| !matches!(attachment, Attachment::Text { title, .. } if title == TODAY);
        self.tainted |= attachments.iter().any(outside);
        self.exchanges.push(Exchange { question: question.trim().to_owned(), attachments, ..Exchange::default() });
    }

    /// The next piece of the last answer.
    pub fn answer(&mut self, piece: &str) {
        let Some(exchange) = self.exchanges.last_mut() else { return };
        match exchange.answer.last_mut() {
            Some(Part::Text(text)) => text.push_str(piece),
            _ => exchange.answer.push(Part::Text(piece.to_owned())),
        }
    }

    pub fn tool_started(&mut self, tool: ToolUse) {
        if let Some(exchange) = self.exchanges.last_mut() {
            exchange.answer.push(Part::Tool(tool));
        }
    }

    /// The strong model takes over and starts again: what the other had begun to say goes away.
    pub fn handed(&mut self, why: &str, model: &str) {
        if let Some(exchange) = self.exchanges.last_mut() {
            exchange.answer.pop_if(|part| matches!(part, Part::Text(_)));
            let (title, server) = (why.to_owned(), model.to_owned());
            exchange.answer.push(Part::Tool(ToolUse { title, server, ..ToolUse::new(UseState::Done) }));
        }
    }

    pub fn tool_doing(&mut self, which: u64, what: String) {
        for part in self.exchanges.last_mut().into_iter().flat_map(|exchange| &mut exchange.answer) {
            if let Part::Tool(tool) = part
                && tool.id == which
            {
                what.clone_into(&mut tool.doing);
            }
        }
    }

    pub fn said(&mut self, who: String, text: String) {
        if let Some(exchange) = self.exchanges.last_mut() {
            exchange.answer.push(Part::Said { who, text });
        }
    }

    pub fn changed(&mut self, changes: Changes) {
        self.changed_in(self.exchanges.len().saturating_sub(1), changes);
    }

    /// The same, of work that was asked for before the last question.
    pub fn changed_in(&mut self, exchange: usize, changes: Changes) {
        if let Some(exchange) = self.exchanges.get_mut(exchange) {
            exchange.answer.push(Part::Changed(changes));
        }
    }

    /// The changes at that place of the conversation, to be seen or put back.
    pub fn changes_at(&mut self, exchange: usize, part: usize) -> Option<&mut Changes> {
        match self.exchanges.get_mut(exchange)?.answer.get_mut(part)? {
            Part::Changed(changes) => Some(changes),
            _ => None,
        }
    }

    pub fn tool_ended(&mut self, ended: u64, how: UseState) {
        for part in self.exchanges.last_mut().into_iter().flat_map(|exchange| &mut exchange.answer) {
            if let Part::Tool(tool) = part
                && tool.id == ended
            {
                tool.state = how;
            }
        }
    }

    /// The answer of `model` is whole: this is what the provider gets back.
    pub fn finish(&mut self, work: Vec<ChatMessage>, model: &str) {
        if let Some(exchange) = self.exchanges.last_mut() {
            exchange.work = work;
            model.clone_into(&mut exchange.model);
        }
    }

    /// Stopped: whatever was running did not end.
    pub fn stop(&mut self) {
        for part in self.exchanges.last_mut().into_iter().flat_map(|exchange| &mut exchange.answer) {
            if let Part::Tool(tool) = part
                && tool.state == UseState::Running
            {
                tool.state = UseState::Failed;
            }
        }
    }

    /// Where what was changed in it, in projects, is kept.
    pub fn stores(&self) -> Vec<PathBuf> {
        let changed = |part: &Part| match part {
            Part::Changed(changes) => Some(changes.store().to_owned()),
            Part::Text(_) | Part::Tool(_) | Part::Said { .. } => None,
        };
        self.exchanges.iter().flat_map(|exchange| &exchange.answer).filter_map(changed).collect()
    }

    /// What is kept of it on this computer; nothing while nothing was answered.
    pub fn saved(&mut self) -> Option<Saved> {
        let said = |exchange: &Exchange| Said { question: exchange.question.clone(), answer: exchange.answer.clone() };
        let exchanges: Vec<Said> = self
            .exchanges
            .iter()
            .skip(self.kept_from)
            .filter(|exchange| !exchange.answer.is_empty())
            .map(said)
            .collect();
        if exchanges.is_empty() {
            return None;
        }
        let id = self.id.get_or_insert_with(crate::data::history::new_id).clone();
        Some(Saved { id, when: crate::data::history::now(), project: None, exchanges })
    }

    /// One from before, to go on with. The provider gets the words of it, without what the tools said.
    pub fn from_saved(saved: Saved) -> Self {
        Self {
            // What came in it from outside is not told apart any more.
            tainted: true,
            exchanges: saved
                .exchanges
                .into_iter()
                .map(|said| Exchange { question: said.question, answer: said.answer, ..Exchange::default() })
                .collect(),
            id: Some(saved.id),
            ..Self::default()
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// Its file was deleted: what was said until now does not come back with the next answer.
    pub fn file_deleted(&mut self) {
        self.id = None;
        self.kept_from = self.exchanges.len();
    }

    /// What was said until now, for one that was not there: the last of it, if it is long.
    pub fn transcript(&self) -> String {
        const MOST: usize = 12_000;
        let said = self.exchanges.iter().map(|exchange| {
            let answer = exchange.text();
            let answer = if answer.is_empty() { String::new() } else { format!("AI: {answer}\n\n") };
            format!("Person: {}\n\n{answer}", exchange.question)
        });
        let said: String = said.collect();
        let skip = said.chars().count().saturating_sub(MOST);
        said.chars().skip(skip).collect()
    }

    /// The last question, to be asked again. It is taken out, unless its work changed something: then it
    /// stays where it is, with the way back. Says whether it was taken.
    pub fn take_last(&mut self) -> Option<(String, Vec<Attachment>, bool)> {
        let last = self.exchanges.last()?;
        let stays = last.answer.iter().any(|part| matches!(part, Part::Changed(_)));
        let again = (last.question.clone(), last.attachments.clone());
        if !stays {
            self.exchanges.pop();
        }
        Some((again.0, again.1, !stays))
    }

    /// What the provider gets: the answered questions and the one being asked. A question that failed
    /// has no answer, and providers refuse two questions in a row. What another model than `model`
    /// thought is left out: it is only for the one that thought it.
    pub fn messages(&self, model: &str) -> Vec<ChatMessage> {
        let mut messages = Vec::new();
        for (index, exchange) in self.exchanges.iter().enumerate() {
            let text = exchange.text();
            if index + 1 == self.exchanges.len() {
                messages.push(exchange.question_message());
            } else if !exchange.work.is_empty() {
                messages.push(exchange.question_message());
                if exchange.model == model {
                    messages.extend(exchange.work.iter().cloned());
                } else {
                    messages.extend(exchange.work.iter().map(without_thoughts));
                }
            } else if !text.is_empty() {
                messages.push(exchange.question_message());
                messages.push(ChatMessage::assistant(text));
            }
        }
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(conversation: &Conversation) -> Vec<String> {
        conversation.messages("m").iter().map(|message| message.content.joined_texts().unwrap_or_default()).collect()
    }

    fn tool(id: u64) -> ToolUse {
        ToolUse { id, title: "Buscar".into(), server: "s".into(), ..ToolUse::new(UseState::Running) }
    }

    #[test]
    fn the_messages_end_in_the_question_being_asked() {
        let mut conversation = Conversation::default();
        conversation.ask(" oi ", Vec::new());
        conversation.answer("ol");
        conversation.answer("á");
        conversation.ask("tudo bem?", Vec::new());
        assert_eq!(texts(&conversation), ["oi", "olá", "tudo bem?"]);
    }

    #[test]
    fn a_question_without_an_answer_is_not_sent_again() {
        let mut conversation = Conversation::default();
        conversation.ask("falhou", Vec::new());
        conversation.ask("agora vai", Vec::new());
        assert_eq!(texts(&conversation), ["agora vai"]);
        assert_eq!(conversation.exchanges().len(), 2, "the window still shows it");
    }

    #[test]
    fn text_and_tools_keep_their_order() {
        let mut conversation = Conversation::default();
        conversation.ask("busque", Vec::new());
        conversation.answer("Vou ver.");
        conversation.tool_started(tool(1));
        conversation.tool_started(tool(2));
        conversation.tool_ended(1, UseState::Done);
        conversation.answer("Achei.");
        conversation.stop();
        let last = conversation.last().expect("it");
        assert_eq!(last.text(), "Vou ver.\n\nAchei.");
        let states: Vec<UseState> = last
            .answer
            .iter()
            .filter_map(|part| match part {
                Part::Tool(tool) => Some(tool.state),
                Part::Text(_) | Part::Said { .. } | Part::Changed(_) => None,
            })
            .collect();
        assert_eq!(states, [UseState::Done, UseState::Failed]);
    }

    #[test]
    fn a_whole_answer_goes_back_with_its_work() {
        let mut conversation = Conversation::default();
        conversation.ask("um", Vec::new());
        conversation.answer("visto");
        let work = [ChatMessage::assistant("chamou"), ChatMessage::user("resultado"), ChatMessage::assistant("fim")];
        conversation.finish(work.to_vec(), "m");
        conversation.ask("dois", Vec::new());
        assert_eq!(texts(&conversation), ["um", "chamou", "resultado", "fim", "dois"]);
    }

    #[test]
    fn the_past_does_not_change() {
        let picture = Picture { kind: "image/png".into(), base64: "AAAA".into() };
        let mut conversation = Conversation::default();
        conversation.ask("o que é?", vec![Attachment::Picture { title: "Janela".into(), picture }]);
        let sent = |conversation: &Conversation| serde_json::to_value(conversation.messages("m")).expect("json");
        let first = sent(&conversation);
        assert!(first.to_string().contains("AAAA"));
        conversation.answer("um gato");
        conversation.ask("de que cor?", Vec::new());
        assert_eq!(sent(&conversation)[0], first[0], "Claude refuses a past that changed");
    }

    #[test]
    fn one_from_before_goes_on() {
        let mut conversation = Conversation::default();
        assert!(conversation.saved().is_none());
        conversation.ask("quanto custa?", Vec::new());
        assert!(conversation.saved().is_none(), "nothing was answered");
        conversation.answer("Vou ");
        conversation.handed("Pensar melhor", "forte");
        conversation.tool_started(tool(1));
        conversation.tool_ended(1, UseState::Done);
        conversation.answer("Dez reais.");
        let saved = conversation.saved().expect("it");
        assert_eq!(conversation.saved().map(|again| again.id), Some(saved.id.clone()), "always the same file");
        let text = serde_json::to_string(&saved).expect("json");
        let mut again = Conversation::from_saved(serde_json::from_str(&text).expect("read"));
        assert_eq!(again.exchanges()[0].answer.len(), 3);
        assert!(again.tainted && !conversation.tainted);
        again.ask("e dois?", Vec::new());
        assert_eq!(texts(&again), ["quanto custa?", "Dez reais.", "e dois?"]);
        assert_eq!(again.id(), Some(saved.id.as_str()));
        again.answer("Vinte.");
        again.file_deleted();
        assert!(again.saved().is_none(), "deleted is deleted");
        again.ask("e três?", Vec::new());
        again.answer("Trinta.");
        let after = again.saved().expect("only what came after");
        assert_eq!((after.exchanges.len(), after.title().as_str()), (1, "e três?"));
        assert_eq!(texts(&again).len(), 5, "and it still knows what was said");
    }

    #[test]
    fn asking_again_takes_the_question_out() {
        let mut conversation = Conversation::default();
        conversation.ask("um", Vec::new());
        conversation.answer("dois");
        conversation.ask("três", Vec::new());
        assert_eq!(conversation.take_last().map(|(question, ..)| question).as_deref(), Some("três"));
        assert_eq!(conversation.exchanges().len(), 1);
        conversation.clear();
        assert!(conversation.take_last().is_none());
        conversation.answer("a late piece goes nowhere");
        assert!(conversation.is_empty());
    }
}
