//! A new agent together with its first words, and what another program asks
//! of the window that is open on this computer.
use crate::{Provider, Session, Task};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The most characters of a title someone gives a task.
pub const TITLE_LENGTH: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStart {
    pub provider: Provider,
    /// The account. Without one the host takes the first it knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub folder: PathBuf,
    pub text: String,
    /// Names the session and its task. Without one the first line does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Up to four pictures the agent looks at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<PathBuf>,
    /// The open task this session works on. Without one the host adds a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    /// Ask before commands and edits, if the agent has a way to be told so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
}

/// An agent that is open. Its words go in as soon as it takes them, also
/// after a sign-in or a question about the folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentStarted {
    pub session: Session,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    /// Why the words are not with the agent. The session is open anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// What another program asks of the open window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WindowRequest {
    /// Come to the front.
    Show,
    /// Open the task box, for the person to type or say the task.
    TaskBox { provider: Provider, folder: PathBuf },
}
