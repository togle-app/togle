//! Shared Inbox discussion contract. A source chat has no update. An update
//! carries both the report identity and the version the person reviewed.
use crate::{InboxUpdateRef, Service, TaskAccount};
use serde::{Deserialize, Serialize};

/// The longest question, in characters.
pub const INBOX_LIMIT: usize = 2_000;

/// The longest reply that waits for someone to send it, in characters.
pub const REPLY_LIMIT: usize = 8_000;

/// The next step in a letter, as a task that someone can add.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LetterSuggestion {
    /// Stays the same while the letter asks for this step.
    pub id: String,
    pub text: String,
    /// The title of the letter.
    pub letter: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub service: Service,
    #[serde(default)]
    pub account: TaskAccount,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    pub update: InboxUpdateRef,
}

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
    /// The turns before the ones that a view with this `earlier` has.
    Earlier {
        before: String,
    },
    Ask {
        revision: String,
        text: String,
        draft: bool,
    },
    CreateTask {
        revision: String,
        /// The title that someone reviewed. None takes the one of the letter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    SetHandled {
        revision: String,
        handled: bool,
    },
    /// Moves a letter out of the way until this time, or brings it back.
    Snooze {
        revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<i64>,
    },
    /// Someone opened the letter.
    Seen,
    /// Keeps a reply that nobody sent yet. An empty one takes it away.
    Write {
        /// The `InboxNote::version` that the writer saw.
        version: u64,
        text: String,
    },
    /// Removes the questions and the answers. What the reports said stays.
    Clear {
        revision: String,
    },
    /// Lets go of the answer that is on its way.
    Stop,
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InboxDiscussion {
    /// Stable only for a single connection and, if known, a verified thread.
    pub channel: String,
    pub revision: String,
    pub turns: Vec<InboxTurn>,
    /// There are turns before these ones. `InboxCommand::Earlier` takes this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earlier: Option<String>,
    pub waiting: bool,
    pub can_ask: bool,
    pub task: Option<u64>,
    pub notice: Option<String>,
    /// What a person keeps here. None on a host that keeps no such notes. It
    /// also refuses the commands from `Snooze` on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<InboxNote>,
    /// Where the original opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// What a person keeps with a letter. Every device that may open it shares it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxNote {
    /// The reply that nobody sent yet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reply: String,
    /// Another one after every change of the reply.
    #[serde(default)]
    pub version: u64,
    /// The reply holds something that this device may not see, so only its
    /// own computer can change it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    /// The question that the agent answers now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<InboxAsked>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxAsked {
    pub text: String,
    /// Someone wants a reply to send, and not only an answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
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
// One answer at a time, and the page that asked takes it at once.
#[allow(clippy::large_enum_variant)]
pub enum DeviceInboxResult {
    Discussion(InboxDiscussion),
    Denied,
    Unavailable,
}
