//! The linked account of a connected app that a check reads. One app can have
//! several, such as two mailboxes, and only the person picks one.

use serde::{Deserialize, Serialize};

/// The refusal when the list that the person chose from is old.
pub const CHANGED: &str = "The connections of this profile changed. Choose again.";

/// What the computer of a job says about the account that it reads. A job
/// without an entry has nothing to say. Only the window on that computer gets
/// it, and no program of an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum SourceLink {
    /// The check can't read until the person picks one. None is picked yet.
    Choose {
        offer: String,
        choices: Vec<LinkChoice>,
    },
    /// The check reads this account and no other.
    Bound { name: String },
    /// The account that it read is gone or is signed in as somebody else.
    Changed {
        offer: String,
        choices: Vec<LinkChoice>,
    },
}

/// One account to pick. `offer` and `key` go back with
/// `Action::ChooseSourceLink`. Neither is an ID of the service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkChoice {
    pub key: String,
    /// The mailbox address.
    pub name: String,
}
