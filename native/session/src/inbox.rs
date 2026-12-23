//! Shared Inbox discussion contract. A source chat has no update. An update
//! carries both the report identity and the version the person reviewed.
use crate::InboxUpdateRef;
use serde::{Deserialize, Serialize};

/// The longest question, in characters.
pub const INBOX_LIMIT: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxTarget {
    pub job: u64,
    pub version: u64,
    pub update: Option<InboxUpdateRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "operation")]
pub enum InboxCommand {
    Read,
    Ask {
        revision: String,
        text: String,
        draft: bool,
    },
    CreateTask {
        revision: String,
    },
    SetHandled {
        revision: String,
        handled: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxRole {
    Update,
    Question,
    Answer,
    Draft,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxTurn {
    pub role: InboxRole,
    pub text: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxDiscussion {
    /// Stable only for a single connection and, if known, a verified thread.
    pub channel: String,
    pub revision: String,
    pub turns: Vec<InboxTurn>,
    pub waiting: bool,
    pub can_ask: bool,
    pub task: Option<u64>,
    pub notice: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxAccess {
    pub grant: String,
    pub target: InboxTarget,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceInboxRequest {
    pub access: InboxAccess,
    pub command: InboxCommand,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "result", content = "data", rename_all = "snake_case")]
pub enum DeviceInboxResult {
    Discussion(InboxDiscussion),
    Denied,
    Unavailable,
}
