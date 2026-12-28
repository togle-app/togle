//! The one agent that an account has for its mail or its calendar. Its
//! terminal stays out of the list of sessions, and only the window on its own
//! computer can show it.

use crate::Session;
use serde::{Deserialize, Serialize};

/// What came of "Open terminal".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Opened {
    /// Its terminal runs.
    Open { row: Box<Row> },
    /// Its saved conversation can't open again. Nothing started.
    Gone { words: String },
}

/// The terminal of one account agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    /// The schedule of the check that last used it.
    pub job: u64,
    pub session: Session,
    /// A scheduled check is due and waits until this terminal rests out of
    /// view.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_waits: bool,
    /// The last check of this account is part of its conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}
