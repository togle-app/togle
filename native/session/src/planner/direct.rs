//! Google and Outlook calendars that this computer signs in to itself. A window sees the account and the events, never a
//! token. The person's own registered desktop app is the client, as in the settings of their organization.
use super::{Draft, Keeper};
use crate::SecretText;
use serde::{Deserialize, Serialize};

/// One meeting of a connected calendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectEvent {
    /// Stable on this computer, also when the provider gives a moved occurrence a new number.
    pub id: String,
    pub keeper: Keeper,
    /// The provider's version. A change of any other version is refused.
    pub revision: String,
    pub title: String,
    pub start: i64,
    pub minutes: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<String>,
    /// Someone else organizes it, it repeats, or it takes whole days. Change it in its own calendar.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

impl DirectEvent {
    pub fn draft(&self) -> Draft {
        Draft {
            title: self.title.clone(),
            keeper: self.keeper,
            start: Some(self.start),
            minutes: self.minutes,
            guests: self.guests.clone(),
            ..Draft::default()
        }
    }
}

/// A meeting that belongs to an event of a connected calendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectLink {
    pub keeper: Keeper,
    pub event: String,
}

/// One calendar on the page about calendars.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectCalendar {
    pub keeper: Keeper,
    pub state: DirectState,
    /// A client ID comes with this computer, so the person need not type one.
    #[serde(default)]
    pub configured: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectState {
    #[default]
    Off,
    /// The browser is open and waits for the person.
    SigningIn,
    Connected,
    Syncing,
}

impl DirectState {
    pub fn connected(self) -> bool {
        matches!(self, Self::Connected | Self::Syncing)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectCommand {
    /// Opens the browser for the person to sign in.
    Connect {
        keeper: Keeper,
        #[serde(default)]
        client_id: String,
        #[serde(default)]
        client_secret: Option<SecretText>,
    },
    CancelSignIn {
        keeper: Keeper,
    },
    Sync {
        keeper: Keeper,
    },
    /// Events stay in the calendar, private preparation stays in Togle.
    Disconnect {
        keeper: Keeper,
    },
}

/// The connected calendars and their meetings from yesterday to 60 days ahead.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectView {
    pub calendars: Vec<DirectCalendar>,
    pub events: Vec<DirectEvent>,
}
