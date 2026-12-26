//! What a window asks the host that owns the calendar.
use super::Draft;
use super::direct::{DirectCommand, DirectView};
use super::sources::{CalendarAccess, CalendarScope, ReviewedSource, SourceList};
use crate::Meeting;
use serde::{Deserialize, Serialize};

/// A change of one meeting, as the person reviewed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Create {
        draft: Draft,
    },
    Edit {
        id: u64,
        version: u64,
        draft: Draft,
    },
    /// Takes the meeting off its calendar. What was prepared for it stays.
    Cancel {
        id: u64,
        version: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerCommand {
    Change {
        change: Change,
        /// The person saw which guests get an invitation, an update or a cancellation.
        #[serde(default)]
        notify: bool,
    },
    /// What came of a change that a calendar service has to confirm.
    Outcome {
        ticket: u64,
    },
    /// Deletes a saved meeting with its brief, chat, recap and recordings.
    Delete {
        id: u64,
        version: u64,
    },
    /// Links a task to the meeting, or takes it off.
    Task {
        id: u64,
        task: u64,
        linked: bool,
    },
    /// Gives a follow-up of a recap, by the number of its suggestion, to a task that is there already.
    FollowUp {
        suggestion: u64,
        task: u64,
    },
    /// Looks for words in guests, briefs, recaps and private chats, which the list leaves out.
    Find {
        query: String,
    },
    /// Opens the private record of an event in a connected calendar.
    Open {
        event: super::direct::DirectLink,
    },
    Calendars,
    Direct(DirectCommand),
    /// What Geni may read for this meeting.
    Sources {
        id: u64,
    },
    /// Uses exactly these summaries for the meeting.
    Select {
        id: u64,
        version: u64,
        sources: Vec<ReviewedSource>,
    },
    /// Geni writes the brief from the invitation and the selected summaries.
    Brief {
        id: u64,
        version: u64,
    },
    /// Which agent accounts may supply sources, for each connected calendar.
    Access,
    Allow {
        calendar: CalendarScope,
        revision: String,
        accounts: Vec<String>,
    },
    /// All recordings on this computer, the newest first.
    Recordings,
    RemoveRecording {
        meeting: u64,
        clip: u64,
    },
}

/// One recording that can be played or removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    pub meeting: u64,
    pub clip: u64,
    /// The meeting's title.
    pub title: String,
    /// When it began, in seconds.
    pub at: i64,
    pub seconds: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerResult {
    /// The meeting as it is now, or nothing when an unused one was removed.
    Saved(Option<Box<Meeting>>),
    /// A calendar service is asked. Take the result with this ticket.
    Working {
        ticket: u64,
    },
    Pending,
    /// Geni is asked. The answer comes like any other of its answers.
    Asked {
        ticket: u64,
    },
    Calendars(DirectView),
    /// The page that the browser opens for the person to sign in.
    SignIn {
        url: String,
    },
    Found(Vec<u64>),
    Sources(SourceList),
    Access(Vec<CalendarAccess>),
    Recordings(Vec<Recording>),
    Done,
}
