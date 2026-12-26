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
        /// The seal of the request that the review showed. An earlier version
        /// sends none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seal: Option<String>,
    },
    Decide {
        request: String,
        allow: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seal: Option<String>,
    },
    Yolo {
        enabled: bool,
        /// The commands that wait and would run at once.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        seals: Vec<String>,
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
            Self::Yolo { enabled: true, .. } => "Turned YOLO on",
            Self::Yolo { enabled: false, .. } => "Turned YOLO off",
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// An earlier version refuses a field that it does not know, and it gets
    /// one only after it sent a seal itself.
    #[test]
    fn an_order_for_an_earlier_version_has_no_new_field() {
        let refuse = Act::Decide {
            request: "2".into(),
            allow: false,
            seal: None,
        };
        let sent = serde_json::to_value(&refuse).unwrap();
        assert_eq!(
            sent,
            json!({"act": "decide", "request": "2", "allow": false})
        );
        assert_eq!(serde_json::from_value::<Act>(sent).unwrap(), refuse);
        let answer = json!({"act": "answer", "request": "2:0", "text": "Red"});
        let read: Act = serde_json::from_value(answer.clone()).unwrap();
        assert_eq!(serde_json::to_value(read).unwrap(), answer);
    }
}
