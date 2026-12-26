//! Saved Ask Geni turns belong to the assistant account on one computer.
//! A revision is valid only for the connection that issued it.
use serde::{Deserialize, Serialize};

pub const CHANGED: &str =
    "This conversation changed. Review the latest messages before trying again.";
pub const UNAVAILABLE: &str = "Could not open saved messages. Review the connection and try again.";
pub const NOT_SAVED: &str =
    "This answer is only on this device. It was not saved to the conversation.";
pub const TURN_LIMIT: usize = 30;

/// Local Dev migration. The owner is derived from the selected sign-in before
/// the old app opens its copy. Only the matching ordinary conversation follows.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Previous {
    pub source: String,
    #[serde(default)]
    pub copy: Option<PreviousCopy>,
    #[serde(default)]
    pub review: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviousCopy {
    pub owner: String,
    pub turns: Vec<Entry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PreviousResult {
    Match {
        owner: String,
    },
    Preview {
        add: usize,
        keep: usize,
        omitted: usize,
        review: String,
    },
    Imported {
        added: usize,
    },
    AlreadyImported,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Open {
        #[serde(default)]
        known: Option<String>,
    },
    Clear {
        at: String,
    },
    /// Turns before this one. Sent only when a [`View`] says that it has
    /// earlier ones.
    Earlier {
        before: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub at: u64,
    pub question: String,
    pub answer: String,
    pub model: Option<String>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ask Geni turn")
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct View {
    pub at: String,
    /// None acknowledges an unchanged revision. Some(empty) clears cached turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<Vec<Entry>>,
    /// There are turns before these.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub earlier: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub id: String,
    pub at: u64,
    /// Another conversation update during this question requires a full reload.
    pub revision: Option<String>,
}
