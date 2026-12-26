//! A running turn, and the messages that wait for it.
use serde::{Deserialize, Serialize};

/// What a person does with the turn or with the messages that wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnControl {
    /// Ends the turn, as Esc does in the agent's terminal.
    Stop,
    /// Ends the turn, then sends what waits.
    StopAndSend,
    /// Sends what waits. Only an agent that takes words now can get it.
    Send,
    /// Puts a message back into the empty draft.
    Edit {
        message: u64,
    },
    Remove {
        message: u64,
    },
    RemoveAll,
}

/// What the agent's program asks for on its own screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalNeed {
    Approval,
    Answer,
    SignIn,
    #[default]
    #[serde(other)]
    Input,
}

impl TerminalNeed {
    /// Follows "Claude Code needs".
    pub fn words(self) -> &'static str {
        match self {
            Self::Approval => "approval",
            Self::Answer => "an answer",
            Self::SignIn => "sign-in",
            Self::Input => "your input",
        }
    }

    /// Reads what another device reports. Only known reasons are ever shown.
    pub fn reported(words: Option<&str>) -> Self {
        match words {
            Some("approval" | "permission") => Self::Approval,
            Some("an answer" | "user input" | "a question") => Self::Answer,
            Some("sign-in") => Self::SignIn,
            _ => Self::Input,
        }
    }
}

/// Whether a computer's answer says that its agent has a message, or that the
/// message waits there for the agent.
pub fn confirms_delivery(delivery: Option<&str>) -> bool {
    matches!(delivery, Some("sent" | "queued"))
}

/// The queue on the computer that runs the agent. An older host reports none
/// of this, so its agents take a message only at their prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QueueState {
    /// A new message is taken, now or once the agent can read it.
    pub accepts: bool,
    /// A new message would wait.
    pub holds: bool,
    /// Stop was pressed and the turn has not ended yet.
    pub stopping: bool,
    /// What waits goes in only when a person sends it.
    pub paused: bool,
    pub note: Option<String>,
    /// What waits in the agent's own queue. It takes these in as it works.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub taken: Vec<Taken>,
    /// Names the newest turn. A Stop that names an older one does nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
}

/// What a paired device sends to end the turn that a person saw. An earlier
/// host names no turn and ends the one that runs.
pub fn stop_turn(task: &str, turn: Option<&str>) -> serde_json::Value {
    let mut act = serde_json::json!({"what": "stop", "task": task});
    if let Some(turn) = turn {
        act["turn"] = serde_json::json!(turn);
    }
    act
}

/// A message that the agent already has, and has not read yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    pub text: String,
    /// When someone wrote it.
    #[serde(default)]
    pub at: u64,
}

/// The queue as another device sees it, in the words of the original clients.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedQueue {
    /// Names this exact list. An action on an older one is refused.
    pub revision: String,
    pub messages: Vec<String>,
    pub can_send: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl PairedQueue {
    pub const MOST: usize = 20;
    pub const TEXT: usize = 320;
    pub const NOTE: usize = 220;
    pub const FULL: &str = "The message queue is full. Remove a message first.";

    pub fn is_full(&self) -> bool {
        self.messages.len() >= Self::MOST
    }

    pub fn valid_revision(revision: &str) -> bool {
        revision.len() == 43
            && revision
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
    }

    pub fn valid(&self) -> bool {
        let fits = |text: &str, most| {
            !text.is_empty()
                && text.encode_utf16().nth(most).is_none()
                && text
                    .chars()
                    .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
        };
        Self::valid_revision(&self.revision)
            && (1..=Self::MOST).contains(&self.messages.len())
            && self.messages.iter().all(|text| fits(text, Self::TEXT))
            && self
                .note
                .as_deref()
                .is_none_or(|note| fits(note, Self::NOTE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_travel_as_the_words_that_both_clients_know() {
        for need in [
            TerminalNeed::Approval,
            TerminalNeed::Answer,
            TerminalNeed::SignIn,
            TerminalNeed::Input,
        ] {
            assert_eq!(TerminalNeed::reported(Some(need.words())), need);
            let saved = serde_json::to_value(need).unwrap();
            assert_eq!(serde_json::from_value::<TerminalNeed>(saved).unwrap(), need);
        }
        // A newer host may name a reason that this version never heard of.
        let unknown = serde_json::json!("a_new_reason");
        let read = serde_json::from_value::<TerminalNeed>(unknown).unwrap();
        assert_eq!(read, TerminalNeed::Input);
        for words in [None, Some(""), Some("rm -rf /")] {
            assert_eq!(TerminalNeed::reported(words), TerminalNeed::Input);
        }
    }

    #[test]
    fn a_reported_queue_needs_a_revision_and_readable_messages() {
        let queue = PairedQueue {
            revision: "r".repeat(43),
            messages: vec!["Run the tests\nThen stop".into()],
            can_send: true,
            note: None,
        };
        assert!(queue.valid());
        let broken = [
            PairedQueue {
                revision: "short".into(),
                ..queue.clone()
            },
            PairedQueue {
                messages: Vec::new(),
                ..queue.clone()
            },
            PairedQueue {
                messages: vec!["One".into(); PairedQueue::MOST + 1],
                ..queue.clone()
            },
            PairedQueue {
                messages: vec!["\u{1b}[2J".into()],
                ..queue.clone()
            },
            PairedQueue {
                note: Some("n".repeat(PairedQueue::NOTE + 1)),
                ..queue
            },
        ];
        assert!(broken.iter().all(|queue| !queue.valid()));
    }
}
