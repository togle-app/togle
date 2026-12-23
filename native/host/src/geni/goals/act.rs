//! One reviewed change in one session. The computer that owns the session
//! carries it out, here or on the other side of a pairing.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "act", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Act {
    /// Goes in now, or when the turn that runs has ended.
    Send {
        text: String,
    },
    /// Ends the turn that runs, then sends.
    Interrupt {
        text: String,
    },
    Stop,
    /// Sends the messages that wait.
    Release,
    /// Takes one waiting message out again.
    Withdraw {
        index: usize,
        text: String,
    },
    Answer {
        request: String,
        text: String,
    },
    Decide {
        request: String,
        allow: bool,
    },
    Yolo {
        enabled: bool,
    },
}

impl Act {
    /// The same words on every computer, for the person and for Activity.
    pub fn done(&self) -> &'static str {
        match self {
            Self::Send { .. } => "Sent a message",
            Self::Interrupt { .. } => "Stopped the turn and sent a message",
            Self::Stop => "Stopped the current turn",
            Self::Release => "Sent the waiting messages",
            Self::Withdraw { .. } => "Removed a waiting message",
            Self::Answer { .. } => "Answered a question",
            Self::Decide { allow: true, .. } => "Allowed a request once",
            Self::Decide { allow: false, .. } => "Refused a request",
            Self::Yolo { enabled: true } => "Turned YOLO on",
            Self::Yolo { enabled: false } => "Turned YOLO off",
        }
    }

    /// A message is a new instruction. Everything else belongs to the exact
    /// turn or question that someone looked at.
    pub fn needs_turn(&self) -> bool {
        !matches!(self, Self::Send { .. })
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Send { text } | Self::Interrupt { text } | Self::Answer { text, .. } => {
                Some(text)
            }
            _ => None,
        }
    }
}
