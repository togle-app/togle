//! A saved call: what was said, who said it and when, the moments a person marked, and the notes written from it.
//!
//! Capture writes `lines`, `marks` and `told_others` while a call runs. The Meetings pages own everything else.
//! Times are milliseconds since 1970 on the computer that heard the call. Saved calls outlive the version that wrote
//! them, so a new field needs a serde default.
use serde::{Deserialize, Serialize};

pub mod answers;
mod commands;
pub mod notes;
pub mod speech;
pub mod title;
pub mod todos;
pub use commands::{
    AgentState, CallCommand, CallGiven, CallList, CallOffer, CallPage, CallQuestion, CallReply,
    CallResult, GiveCall, NewAgent, PAGE_BYTES, WORDS_LIMIT,
};

/// The longest title a person can give a call.
pub const TITLE_LIMIT: usize = 140;
/// The longest notes a call keeps.
pub const NOTES_LIMIT: usize = 60_000;
/// The longest own notes of a person.
pub const OWN_NOTES_LIMIT: usize = 20_000;
/// A call that runs longer keeps its latest lines.
pub const LINE_LIMIT: usize = 20_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    /// The person at this computer, heard by the microphone.
    Me,
    /// Anyone else on the call.
    #[default]
    Them,
}

/// How a voice got its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NamedBy {
    /// The voice introduced itself. The person has not confirmed the name.
    Suggested,
    /// The person typed or confirmed the name.
    User,
    /// The voice memory of this computer knew the voice.
    Remembered,
}

/// One voice within a call. The microphone is `me`, the others are `voice:1`, `voice:2` and so on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Voice {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named_by: Option<NamedBy>,
    /// A person in the voice memory of this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
}

/// One finished utterance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallLine {
    /// Unique within the call. Lines of a call are kept in the order they were said.
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub at: i64,
    pub end: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<Voice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallStatus {
    Live,
    Ended,
    /// Togle stopped while the call was running.
    Interrupted,
}

/// The meeting a call belongs to, as it was when the call started.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallMeeting {
    pub id: u64,
    pub title: String,
}

/// Where a call's title came from. A title a person typed always stays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitledBy {
    Person,
    Meeting,
    Brief,
    /// An earlier version chose it.
    Earlier,
    /// Geni named the call from what was said.
    Geni,
    #[default]
    Nobody,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotesTemplate {
    #[default]
    Concise,
    Detailed,
    ActionItems,
}

impl NotesTemplate {
    pub const ALL: [Self; 3] = [Self::Concise, Self::Detailed, Self::ActionItems];

    pub fn label(self) -> &'static str {
        match self {
            Self::Concise => "Concise",
            Self::Detailed => "Detailed",
            Self::ActionItems => "Action items",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotesState {
    /// Nobody asked for notes yet, or the call changed since.
    #[default]
    Idle,
    Writing,
    Ready,
    Failed,
}

/// The written notes of a call. The text of the last notes stays while new ones are written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallNotes {
    pub text: String,
    #[serde(default)]
    pub template: NotesTemplate,
    #[serde(default)]
    pub state: NotesState,
    /// Goes up with every change of the notes, so that a late answer never replaces a newer text.
    #[serde(default)]
    pub revision: u64,
    /// The person changed the text. Automatic notes leave it alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// The AI connection that wrote them, as Geni's settings name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What the notes were written from. Unchanged calls are not written up twice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub id: u64,
    /// Goes up with every save. A window sends back the version it shows.
    #[serde(default)]
    pub version: u64,
    pub title: String,
    #[serde(default)]
    pub titled_by: TitledBy,
    /// Quick notes belong to no meeting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<CallMeeting>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    pub status: CallStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<CallLine>,
    /// The moments the person marked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<i64>,
    /// When the person said they told the others that the call is written down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_others: Option<i64>,
    /// What the call was about, written before it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub brief: String,
    /// The person's own notes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub own_notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<CallNotes>,
    /// Voices that still wait for a name.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub names_to_confirm: usize,
    /// To-dos of the notes that the person added or hid.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub handled: Vec<String>,
    /// The record of another Togle version that this call was copied from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<String>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

impl Call {
    /// A call that starts now.
    pub fn live(id: u64, started_at: i64, meeting: Option<CallMeeting>) -> Self {
        let mut call = Self {
            id,
            version: 1,
            title: String::new(),
            titled_by: TitledBy::Nobody,
            meeting,
            started_at,
            ended_at: None,
            status: CallStatus::Live,
            lines: Vec::new(),
            marks: Vec::new(),
            told_others: None,
            brief: String::new(),
            own_notes: String::new(),
            notes: None,
            names_to_confirm: 0,
            handled: Vec::new(),
            imported: None,
        };
        call.settle_title();
        call
    }

    pub fn is_live(&self) -> bool {
        self.status == CallStatus::Live
    }

    /// The written notes, or nothing when there is no text yet.
    pub fn notes_text(&self) -> Option<&str> {
        self.notes
            .as_ref()
            .map(|notes| notes.text.as_str())
            .filter(|text| !text.trim().is_empty())
    }

    /// The to-dos in the notes that are the person's own and still wait for an answer.
    pub fn open_todos(&self) -> Vec<String> {
        let Some(notes) = self
            .notes
            .as_ref()
            .filter(|notes| notes.state == NotesState::Ready)
        else {
            return Vec::new();
        };
        let me = self.lines.iter().rev().find_map(|line| {
            let voice = line
                .voice
                .as_ref()
                .filter(|_| line.speaker == Speaker::Me)?;
            voice.name.as_deref()
        });
        let names: Vec<_> = me.into_iter().collect();
        todos::mine(&notes.text, &names)
            .into_iter()
            .filter(|text| {
                !self
                    .handled
                    .iter()
                    .any(|handled| todos::same(handled, text))
            })
            .collect()
    }

    /// How long the call ran, up to its last line while nobody ended it.
    pub fn duration(&self) -> i64 {
        let end = self
            .ended_at
            .or_else(|| self.lines.last().map(|line| line.end))
            .unwrap_or(self.started_at);
        (end - self.started_at).max(0)
    }

    pub fn row(&self) -> CallRow {
        let notes = self.notes.as_ref();
        CallRow {
            id: self.id,
            version: self.version,
            title: self.title.clone(),
            titled_by: self.titled_by,
            meeting: self.meeting.as_ref().map(|meeting| meeting.id),
            started_at: self.started_at,
            ended_at: self.ended_at,
            status: self.status,
            lines: self.lines.len(),
            notes: notes.map(|notes| notes.state).unwrap_or_default(),
            has_notes: self.notes_text().is_some(),
            names_to_confirm: self.names_to_confirm,
        }
    }
}

/// A call in the list. What was said stays out of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallRow {
    pub id: u64,
    pub version: u64,
    pub title: String,
    #[serde(default)]
    pub titled_by: TitledBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<u64>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    pub status: CallStatus,
    pub lines: usize,
    #[serde(default)]
    pub notes: NotesState,
    #[serde(default)]
    pub has_notes: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub names_to_confirm: usize,
}

impl CallRow {
    pub fn duration(&self) -> i64 {
        (self.ended_at.unwrap_or(self.started_at) - self.started_at).max(0)
    }
}

/// A call that has the words someone searched for, with the first lines that have them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallHit {
    pub call: u64,
    pub title: String,
    pub started_at: i64,
    /// Empty when only the title or the notes have the words.
    pub lines: Vec<CallHitLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallHitLine {
    pub at: i64,
    pub who: String,
    pub text: String,
}

/// An agent session that works with a call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallAgent {
    pub session: u64,
    /// When the call was last sent to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<i64>,
}

#[cfg(test)]
mod tests;
