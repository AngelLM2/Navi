//! What was said and done. The window shows it, and the provider gets it back at each question.

use std::collections::BTreeSet;

use genai::chat::{ChatMessage, ContentPart, MessageContent};

use crate::tools::Picture;

/// Something that goes with a question: the text that was selected, a picture of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    Text { title: String, text: String },
    Picture { title: String, picture: Picture },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UseState {
    Running,
    Done,
    Failed,
    Refused,
}

/// One use of a tool, as the person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolUse {
    pub id: u64,
    pub title: String,
    pub server: String,
    pub state: UseState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Tool(ToolUse),
}

#[derive(Debug, Clone, Default)]
pub struct Exchange {
    pub question: String,
    pub attachments: Vec<Attachment>,
    pub answer: Vec<Part>,
    /// The answer as the provider needs it back, tools included. Without it (stopped halfway), the
    /// text alone.
    work: Vec<ChatMessage>,
}

impl Exchange {
    pub fn text(&self) -> String {
        let texts: Vec<&str> = self
            .answer
            .iter()
            .filter_map(|part| match part {
                Part::Text(text) => Some(text.trim()),
                Part::Tool(_) => None,
            })
            .filter(|text| !text.is_empty())
            .collect();
        texts.join("\n\n")
    }

    /// Pictures go only with the question they came with: sent again at each question, they would cost
    /// each time.
    fn question_message(&self, with_pictures: bool) -> ChatMessage {
        let mut content = MessageContent::default();
        for attachment in &self.attachments {
            match attachment {
                Attachment::Text { title, text } => content.push(format!("<{title}>\n{text}\n</{title}>")),
                Attachment::Picture { title, picture } if with_pictures => {
                    content.push(format!("{title}:"));
                    content.push(ContentPart::from_binary_base64(&picture.kind, picture.base64.as_str(), None));
                }
                Attachment::Picture { title, .. } => content.push(format!("({title}, seen before)")),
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

    pub fn tool_ended(&mut self, ended: u64, how: UseState) {
        for part in self.exchanges.last_mut().into_iter().flat_map(|exchange| &mut exchange.answer) {
            if let Part::Tool(tool) = part
                && tool.id == ended
            {
                tool.state = how;
            }
        }
    }

    /// The answer is whole: this is what the provider gets back.
    pub fn finish(&mut self, work: Vec<ChatMessage>) {
        if let Some(exchange) = self.exchanges.last_mut() {
            exchange.work = work;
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

    /// Takes the last question out, to ask it again.
    pub fn take_last(&mut self) -> Option<(String, Vec<Attachment>)> {
        self.exchanges.pop().map(|exchange| (exchange.question, exchange.attachments))
    }

    /// What the provider gets: the answered questions and the one being asked. A question that failed
    /// has no answer, and providers refuse two questions in a row.
    pub fn messages(&self) -> Vec<ChatMessage> {
        let mut messages = Vec::new();
        for (index, exchange) in self.exchanges.iter().enumerate() {
            let text = exchange.text();
            if index + 1 == self.exchanges.len() {
                messages.push(exchange.question_message(true));
            } else if !exchange.work.is_empty() {
                messages.push(exchange.question_message(false));
                messages.extend(exchange.work.iter().cloned());
            } else if !text.is_empty() {
                messages.push(exchange.question_message(false));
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
        conversation.messages().iter().map(|message| message.content.joined_texts().unwrap_or_default()).collect()
    }

    fn tool(id: u64) -> ToolUse {
        ToolUse { id, title: "Buscar".into(), server: "s".into(), state: UseState::Running }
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
                Part::Text(_) => None,
            })
            .collect();
        assert_eq!(states, [UseState::Done, UseState::Failed]);
    }

    #[test]
    fn a_whole_answer_goes_back_with_its_work() {
        let mut conversation = Conversation::default();
        conversation.ask("um", Vec::new());
        conversation.answer("visto");
        conversation.finish(vec![
            ChatMessage::assistant("chamou"),
            ChatMessage::user("resultado"),
            ChatMessage::assistant("fim"),
        ]);
        conversation.ask("dois", Vec::new());
        assert_eq!(texts(&conversation), ["um", "chamou", "resultado", "fim", "dois"]);
    }

    #[test]
    fn a_picture_is_sent_once() {
        let picture = Picture { kind: "image/png".into(), base64: "AAAA".into() };
        let mut conversation = Conversation::default();
        conversation.ask("o que é?", vec![Attachment::Picture { title: "Janela".into(), picture }]);
        let pictures = |conversation: &Conversation| {
            conversation.messages().iter().map(|message| message.content.binaries().len()).sum::<usize>()
        };
        assert_eq!(pictures(&conversation), 1);
        conversation.answer("um gato");
        conversation.ask("de que cor?", Vec::new());
        assert_eq!(pictures(&conversation), 0);
    }

    #[test]
    fn asking_again_takes_the_question_out() {
        let mut conversation = Conversation::default();
        conversation.ask("um", Vec::new());
        conversation.answer("dois");
        conversation.ask("três", Vec::new());
        assert_eq!(conversation.take_last().map(|(question, _)| question).as_deref(), Some("três"));
        assert_eq!(conversation.exchanges().len(), 1);
        conversation.clear();
        assert!(conversation.take_last().is_none());
        conversation.answer("a late piece goes nowhere");
        assert!(conversation.is_empty());
    }
}
