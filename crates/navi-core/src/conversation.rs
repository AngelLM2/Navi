//! What was said. The window shows it and the provider gets it back at each question.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Person,
    Navi,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub role: Role,
    pub text: String,
}

/// Turns always alternate, starting with the person: every question gets its answer (maybe empty).
#[derive(Debug, Default)]
pub struct Conversation {
    turns: Vec<Turn>,
}

impl Conversation {
    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn clear(&mut self) {
        self.turns.clear();
    }

    /// A question, with room for its answer.
    pub fn ask(&mut self, question: &str) {
        self.turns.push(Turn { role: Role::Person, text: question.trim().to_owned() });
        self.turns.push(Turn { role: Role::Navi, text: String::new() });
    }

    /// The next piece of the last answer.
    pub fn answer(&mut self, piece: &str) {
        if let Some(turn) = self.turns.last_mut().filter(|turn| turn.role == Role::Navi) {
            turn.text.push_str(piece);
        }
    }

    /// Takes the last question out, to ask it again.
    pub fn take_last_question(&mut self) -> Option<String> {
        self.turns.pop()?;
        self.turns.pop().map(|turn| turn.text)
    }

    /// What the provider gets: the answered questions and the one being asked. A question that failed
    /// has no answer, and providers refuse two questions in a row.
    pub fn history(&self) -> Vec<Turn> {
        let (pairs, _) = self.turns.as_chunks::<2>();
        let mut history = Vec::with_capacity(self.turns.len());
        for (index, [question, answer]) in pairs.iter().enumerate() {
            if index + 1 == pairs.len() {
                history.push(question.clone());
            } else if !answer.text.trim().is_empty() {
                history.extend([question.clone(), answer.clone()]);
            }
        }
        history
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(turns: &[Turn]) -> Vec<&str> {
        turns.iter().map(|turn| turn.text.as_str()).collect()
    }

    #[test]
    fn the_history_ends_in_the_question_being_asked() {
        let mut conversation = Conversation::default();
        conversation.ask(" oi ");
        conversation.answer("ol");
        conversation.answer("á");
        conversation.ask("tudo bem?");
        assert_eq!(texts(&conversation.history()), ["oi", "olá", "tudo bem?"]);
    }

    #[test]
    fn a_question_without_an_answer_is_not_sent_again() {
        let mut conversation = Conversation::default();
        conversation.ask("falhou");
        conversation.ask("agora vai");
        assert_eq!(texts(&conversation.history()), ["agora vai"]);
        assert_eq!(conversation.turns().len(), 4, "the window still shows it");
    }

    #[test]
    fn asking_again_takes_the_question_and_its_piece_of_answer() {
        let mut conversation = Conversation::default();
        conversation.ask("um");
        conversation.answer("dois");
        conversation.ask("três");
        conversation.answer("qua");
        assert_eq!(conversation.take_last_question().as_deref(), Some("três"));
        assert_eq!(texts(conversation.turns()), ["um", "dois"]);
        conversation.clear();
        assert_eq!(conversation.take_last_question(), None);
    }

    #[test]
    fn a_late_piece_with_no_question_goes_nowhere() {
        let mut conversation = Conversation::default();
        conversation.answer("perdido");
        assert!(conversation.is_empty());
    }
}
