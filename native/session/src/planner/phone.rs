//! What a phone may change in the calendars of a computer. Only a phone that
//! was allowed to gets any of this, and only a press on its review screen
//! sends a change.
use super::{Draft, Keeper, MOST_GUESTS, direct::DirectLink};
use serde::{Deserialize, Serialize};

/// The permission and the calendars that take a new meeting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneCalendars {
    /// Names the permission. A change that was reviewed before it was taken
    /// away is refused.
    pub grant: String,
    #[serde(default)]
    pub calendars: Vec<PhoneCalendar>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneCalendar {
    pub keeper: Keeper,
    /// The address of the account, or the name of the service.
    pub account: String,
}

/// What a phone needs to change one meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneMeeting {
    pub target: PhoneTarget,
    pub keeper: Keeper,
    #[serde(default)]
    pub guests: Vec<String>,
    /// None when this calendar keeps the agenda to itself.
    #[serde(default)]
    pub agenda: Option<String>,
    /// The message that asked for the meeting.
    #[serde(default)]
    pub request: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PhoneTarget {
    /// A meeting that the computer saved, at the version that the phone saw.
    Saved { id: u64, version: u64 },
    /// An event of a connected calendar, at the provider's version.
    Event { link: DirectLink, revision: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "operation")]
pub enum DeviceMeetingChange {
    /// Creates a meeting, or changes the one that `target` names.
    Make {
        grant: String,
        #[serde(default)]
        target: Option<PhoneTarget>,
        draft: Box<Draft>,
        /// The person saw which guests get an invitation or an update.
        #[serde(default)]
        notify: bool,
    },
    /// Asks what came of a change that a calendar service has to confirm.
    Outcome { grant: String, ticket: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "result", content = "data")]
pub enum DeviceMeetingChanged {
    /// The key of the meeting in the shared calendar.
    Saved(String),
    Working(u64),
    Pending,
    Refused(String),
}

/// The number of a connected calendar in a shared report. Jobs count from
/// one, so these can't meet theirs.
pub fn calendar_number(keeper: Keeper) -> u64 {
    u64::MAX
        - match keeper {
            Keeper::Togle => 0,
            Keeper::Google => 1,
            Keeper::Outlook => 2,
        }
}

/// The key of a saved meeting in the shared calendar.
pub fn saved_key(meeting: u64) -> String {
    format!("saved-{meeting}")
}

impl PhoneCalendars {
    pub fn valid(&self) -> bool {
        self.grant.len() == 32
            && self.calendars.len() <= 8
            && self.calendars.iter().all(|one| one.account.len() <= 320)
    }
}

impl PhoneMeeting {
    pub fn valid(&self) -> bool {
        let short = |text: &Option<String>, limit| text.as_ref().is_none_or(|t| t.len() <= limit);
        let target = match &self.target {
            PhoneTarget::Saved { .. } => true,
            PhoneTarget::Event { link, revision } => {
                link.event.len() <= 2048 && revision.len() <= 1024
            }
        };
        target
            && self.guests.len() <= MOST_GUESTS
            && self.guests.iter().all(|guest| guest.len() <= 320)
            && short(&self.agenda, 8000)
            && short(&self.request, 64)
    }
}
