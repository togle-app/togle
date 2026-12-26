//! Meetings that a person plans: what a new or changed one must look like, what it overlaps and who has to hear about it.
//!
//! The computer that owns a calendar makes the change. A window or a phone sends the reviewed draft together with the
//! version it was made from. Times are seconds since 1970.
use crate::Meeting;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[cfg(feature = "schedule-time")]
pub mod agenda;
mod commands;
pub mod direct;
pub mod phone;
pub mod sources;
pub use commands::{Change, PlannerCommand, PlannerResult, Recording};

#[cfg(test)]
mod tests;

pub const TITLE_LIMIT: usize = 160;
pub const SHORTEST: u32 = 5;
pub const LONGEST: u32 = 1_440;
pub const MOST_GUESTS: usize = 50;
/// How long a meeting takes when nobody said.
pub const USUAL_MINUTES: u32 = 30;
/// The longest text of a brief for paired devices, in characters.
pub const EXCERPT: usize = 2_400;
/// The longest agenda, in characters.
pub const AGENDA_LIMIT: usize = 2_000;
/// The most people that a message may name as guests.
pub const ASKED_GUESTS: usize = 10;

/// A meeting that a message asks for. The inbox check names it, and a person
/// reviews every part before anything is sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeetingRequest {
    /// The same whenever a check finds this message again, so that it gets
    /// one invitation.
    pub id: String,
    /// How long it should take, where the message says.
    pub minutes: Option<u32>,
    /// The earliest and the latest time the message asks for.
    pub from: Option<i64>,
    pub until: Option<i64>,
    pub guests: Vec<String>,
    /// What the guests should prepare.
    pub agenda: String,
}

/// Where a meeting is kept, and so who sends its invitations.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Keeper {
    /// Only on this computer. Nobody is invited.
    #[default]
    Togle,
    Google,
    Outlook,
}

impl Keeper {
    pub const DIRECT: [Self; 2] = [Self::Google, Self::Outlook];

    pub fn label(self) -> &'static str {
        match self {
            Self::Togle => "Togle",
            Self::Google => "Google Calendar",
            Self::Outlook => "Outlook Calendar",
        }
    }
}

/// What a person can say about a meeting. Only the agenda becomes the text of a calendar event. Notes, sources and
/// answers never do.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub title: String,
    #[serde(default)]
    pub keeper: Keeper,
    /// Nothing for a private preparation without a time.
    #[serde(default)]
    pub start: Option<i64>,
    pub minutes: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guests: Vec<String>,
    /// What the guests should prepare. Nothing leaves the agenda of a saved
    /// meeting as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agenda: Option<String>,
    /// The id of the message's request that this meeting answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
}

impl Draft {
    pub fn end(&self) -> Option<i64> {
        self.start.map(|start| start + i64::from(self.minutes) * 60)
    }

    /// What is wrong with the draft, in words for the person.
    pub fn problem(&self, now: i64) -> Option<&'static str> {
        let title = self.title.trim();
        if title.is_empty()
            || title.encode_utf16().count() > TITLE_LIMIT
            || title.chars().any(char::is_control)
        {
            return Some("Enter a meeting title of up to 160 characters.");
        }
        if !(SHORTEST..=LONGEST).contains(&self.minutes) {
            return Some("Choose a length between 5 minutes and a day.");
        }
        if self.end().is_some_and(|end| end <= now) {
            return Some("Choose a valid time that hasn’t passed.");
        }
        if self.keeper != Keeper::Togle && self.start.is_none() {
            return Some("Choose a date and time.");
        }
        if self.keeper == Keeper::Togle && !self.guests.is_empty() {
            return Some("Choose a connected calendar to invite guests.");
        }
        if self.guests.len() > MOST_GUESTS || !self.guests.iter().all(|guest| is_address(guest)) {
            return Some("Use up to 50 complete guest email addresses.");
        }
        let unreadable = |letter: char| letter.is_control() && !matches!(letter, '\n' | '\t');
        if self.agenda.as_ref().is_some_and(|agenda| {
            agenda.chars().count() > AGENDA_LIMIT || agenda.chars().any(unreadable)
        }) {
            return Some("Keep the agenda under 2,000 characters.");
        }
        if self.request.as_ref().is_some_and(|id| id.len() > 64) {
            return Some("Open the message again before you invite.");
        }
        None
    }

    /// The draft as it is saved.
    pub fn tidy(mut self) -> Self {
        self.title = self.title.trim().to_owned();
        self.agenda = self
            .agenda
            .map(|agenda| agenda.replace("\r\n", "\n").trim().to_owned());
        self
    }
}

/// Which private texts a meeting has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Holds {
    pub brief: bool,
    pub recap: bool,
    pub chat: bool,
}

impl Meeting {
    pub fn new(id: u64, title: String, starts_at: Option<i64>) -> Self {
        Self {
            id,
            version: 1,
            title,
            starts_at,
            calendar: None,
            sources: Vec::new(),
            preparation: None,
            recap: None,
            share_preparation: false,
            shared_text: None,
            share_chat: false,
            device_preparation: false,
            preparation_current: false,
            device_captions: false,
            geni_private_sources: true,
            preparation_job: None,
            geni_history: Vec::new(),
            geni_context: None,
            geni_context_start: 0,
            geni_after: None,
            minutes: None,
            guests: Vec::new(),
            cancelled: false,
            direct: None,
            tasks: Vec::new(),
            brief_outdated: false,
            holds: None,
            agenda: String::new(),
            request: None,
        }
    }

    pub fn length(&self) -> u32 {
        self.minutes.unwrap_or(USUAL_MINUTES)
    }

    /// Paired devices no longer read its brief.
    pub fn stop_sharing(&mut self) {
        self.share_preparation = false;
        self.shared_text = None;
    }

    pub fn holds(&self) -> Holds {
        self.holds.unwrap_or(Holds {
            brief: self.preparation.is_some(),
            recap: self.recap.is_some(),
            chat: !self.geni_history.is_empty(),
        })
    }

    /// Something was prepared, asked or shared for it, so it is worth keeping after it left its calendar.
    pub fn has_private(&self) -> bool {
        let Holds { brief, recap, chat } = self.holds();
        brief || recap || chat || !self.sources.is_empty() || !self.tasks.is_empty()
    }

    /// What the editor starts from.
    pub fn draft(&self) -> Draft {
        Draft {
            title: self.title.clone(),
            keeper: self
                .direct
                .as_ref()
                .map_or(Keeper::Togle, |link| link.keeper),
            start: self.starts_at,
            minutes: self.length(),
            guests: self.guests.clone(),
            agenda: Some(self.agenda.clone()).filter(|agenda| !agenda.is_empty()),
            request: self.request.clone(),
        }
    }
}

/// `name@example.com`: one `@`, no spaces, and a dot inside the second part.
pub fn is_address(text: &str) -> bool {
    let Some((name, host)) = text.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && text.len() <= 254
        && !text.contains(char::is_whitespace)
        && !host.contains('@')
        && host
            .rsplit_once('.')
            .is_some_and(|(site, end)| !site.is_empty() && !end.is_empty())
}

/// The addresses in a line that a person typed or pasted. Each one comes once.
pub fn addresses(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    text.split(|letter: char| matches!(letter, ';' | ',') || letter.is_whitespace())
        .map(str::to_lowercase)
        .filter(|part| !part.is_empty() && seen.insert(part.clone()))
        .collect()
}

/// Time that is taken, from any calendar. Hidden calendars count too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Busy<K> {
    pub key: K,
    pub title: String,
    pub start: i64,
    pub minutes: u32,
    /// The calendar as the page names it.
    pub calendar: String,
}

impl<K> Busy<K> {
    pub fn end(&self) -> i64 {
        self.start + i64::from(self.minutes) * 60
    }
}

/// What a meeting at this time overlaps.
pub fn conflicts<'a, K: PartialEq>(
    start: i64,
    minutes: u32,
    busy: &'a [Busy<K>],
    skip: Option<&K>,
) -> Vec<&'a Busy<K>> {
    let end = start + i64::from(minutes) * 60;
    busy.iter()
        .filter(|row| Some(&row.key) != skip && start < row.end() && end > row.start)
        .collect()
}

/// How the editor names what a meeting overlaps. Titles stay within their own calendar.
pub fn overlap<K>(clashes: &[&Busy<K>], calendar: &str) -> Option<String> {
    let mut names: Vec<&str> = Vec::new();
    for row in clashes {
        let name = if row.calendar == calendar {
            row.title.as_str()
        } else {
            "a busy time on another calendar"
        };
        if !names.contains(&name) {
            names.push(name);
        }
    }
    (!names.is_empty()).then(|| format!("Overlaps {}.", names.join(", ")))
}

/// Who hears about a change of the guest list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestReview {
    pub invite: Vec<String>,
    pub update: Vec<String>,
    pub remove: Vec<String>,
}

impl GuestReview {
    pub fn is_empty(&self) -> bool {
        self.invite.is_empty() && self.update.is_empty() && self.remove.is_empty()
    }
}

pub fn guest_review(before: &[String], after: &[String]) -> GuestReview {
    let pick = |from: &[String], keep: &dyn Fn(&String) -> bool| -> Vec<String> {
        from.iter().filter(|guest| keep(guest)).cloned().collect()
    };
    GuestReview {
        invite: pick(after, &|guest| !before.contains(guest)),
        update: pick(after, &|guest| before.contains(guest)),
        remove: pick(before, &|guest| !after.contains(guest)),
    }
}
