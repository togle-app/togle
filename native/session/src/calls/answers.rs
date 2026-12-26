//! What an agent said after a question about a call. The question is found in the agent's own conversation.
use super::{CallQuestion, CallReply};
use crate::{ChatMessage, Outside, Session};

/// An agent shows a message in its own way, so only the first words count.
const FIRST: usize = 60;
/// The longest answer that the page shows. Agents has the rest.
pub const LONGEST: usize = 12_000;

fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether these words carry the question.
pub fn carries(text: &str, question: &str) -> bool {
    let first: String = plain(question).chars().take(FIRST).collect();
    !first.is_empty() && plain(text).contains(first.trim_end())
}

/// Whether the agent has read the question, and the last thing it said about it.
pub fn answer<'a>(messages: &'a [ChatMessage], question: &str) -> (bool, Option<&'a str>) {
    let asked = messages
        .iter()
        .rposition(|message| message.user && carries(&message.text, question));
    let Some(asked) = asked else {
        return (false, None);
    };
    let after = &messages[asked + 1..];
    let said = |messages: &'a [ChatMessage]| {
        let answer = messages
            .iter()
            .rev()
            .find(|message| !message.user && !message.text.trim().is_empty());
        answer.map(|message| message.text.as_str())
    };
    // The next message of the person starts something else, unless the agent took both in one turn.
    let next = after.iter().position(|message| message.user);
    let own = &after[..next.unwrap_or(after.len())];
    (true, said(own).or_else(|| said(after)))
}

impl Session {
    /// Why a stopped conversation can't take a message from another page of Togle. A running one always can.
    pub fn closed_to_messages(&self) -> Option<&'static str> {
        match self.outside {
            Some(Outside::Terminal | Outside::Window) => Some("It runs in your terminal"),
            Some(Outside::Background) => Some("It runs in a terminal of its own"),
            Some(Outside::Saved) => Some("Open it in Sessions first"),
            None if self.cli.is_none() || self.imported.is_some() => {
                Some("Open it in Sessions first")
            }
            None => None,
        }
    }
}

impl CallReply {
    pub fn new(asked: &CallQuestion, state: super::AgentState) -> Self {
        Self {
            session: asked.session,
            state,
            seen: false,
            text: None,
        }
    }

    pub fn with(mut self, messages: &[ChatMessage], question: &str) -> Self {
        let (seen, text) = answer(messages, question);
        self.seen = seen;
        self.text = text.map(|text| text[..text.floor_char_boundary(LONGEST)].to_owned());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(user: bool, text: &str) -> ChatMessage {
        serde_json::from_value(serde_json::json!({
            "id": text, "user": user, "text": text
        }))
        .unwrap()
    }

    #[test]
    fn an_answer_belongs_to_the_question_before_it() {
        let place = "\n\nA call is saved at \"C:\\calls\\7.md\".";
        let messages = [
            said(true, "Which dishes leave the menu?"),
            said(false, "An older answer."),
            said(true, &format!("Which dishes\nleave the menu?{place}")),
            said(false, "I read the notes."),
            said(false, "The soup and the salad."),
            said(true, &format!("Who prints the menus?{place}")),
        ];
        assert_eq!(
            answer(&messages, "Which dishes leave the menu?"),
            (true, Some("The soup and the salad."))
        );
        assert_eq!(answer(&messages, "Who prints the menus?"), (true, None));
        assert_eq!(answer(&messages, "What does it cost?"), (false, None));
        assert_eq!(answer(&messages, "  "), (false, None));
        // One turn answers two questions.
        let mut both = messages.to_vec();
        both.remove(3);
        both.remove(3);
        both.push(said(false, "Both are in the notes."));
        assert_eq!(
            answer(&both, "Which dishes leave the menu?"),
            (true, Some("Both are in the notes."))
        );
    }

    #[test]
    fn a_long_question_is_found_by_its_first_words() {
        let question = "Read the notes and tell me which of the decisions change the plan for January, and why.";
        let short = format!("{}…", &question[..64]);
        assert!(carries(&short, question));
        assert!(!carries("Read the notes", question));
        let long = "a".repeat(LONGEST + 5);
        let asked = CallQuestion {
            session: 3,
            question: question.into(),
        };
        let reply = CallReply::new(&asked, super::super::AgentState::Idle)
            .with(&[said(true, question), said(false, &long)], question);
        assert_eq!(reply.text.map(|text| text.len()), Some(LONGEST));
        assert!(reply.seen);
    }
}
