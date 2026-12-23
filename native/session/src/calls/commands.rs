//! What a window asks its host about saved calls. None of this reaches a paired device: what was said stays on the
//! computer that heard it.
use super::{Call, CallAgent, CallHit, CallRow, NotesTemplate};
use crate::Provider;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The lines of a long call come in pages, because one answer of the host holds at most a megabyte.
pub const PAGE_BYTES: usize = 384 * 1024;
/// The longest message a person can give agents together with a call.
pub const WORDS_LIMIT: usize = 3_200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallCommand {
    List,
    /// The call with its lines from number `from` on. A window that shows version `known` already gets no copy.
    Open {
        id: u64,
        #[serde(default)]
        from: usize,
        #[serde(default)]
        known: Option<u64>,
    },
    /// Looks in titles, notes and what was said. The first answer can come without results: ask again.
    Find {
        query: String,
    },
    Rename {
        id: u64,
        title: String,
    },
    Remove {
        id: u64,
    },
    /// Has the notes written. `revision` is the one the window shows.
    Write {
        id: u64,
        template: NotesTemplate,
        #[serde(default)]
        revision: Option<u64>,
    },
    StopWriting {
        id: u64,
    },
    SaveNotes {
        id: u64,
        #[serde(default)]
        revision: Option<u64>,
        text: String,
    },
    SaveOwnNotes {
        id: u64,
        before: String,
        text: String,
    },
    /// Names one voice everywhere in the call.
    Name {
        id: u64,
        voice: String,
        name: String,
    },
    /// Saves the call as a text file that the person chose.
    Export {
        id: u64,
        path: PathBuf,
    },
    /// The person's own to-dos in the notes of today's calls, for the list of tasks.
    Offers,
    /// Puts a to-do of the notes on the list, or hides it.
    Todo {
        id: u64,
        text: String,
        add: bool,
    },
    /// The agents that work with this call.
    Connect {
        id: u64,
        sessions: Vec<u64>,
    },
    Give(GiveCall),
    /// What agents said to questions about a call.
    Answers {
        questions: Vec<CallQuestion>,
    },
    AutomaticNotes {
        on: bool,
    },
}

/// A call given to agents. They get the person's words and the place of a file, never what was said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiveCall {
    pub id: u64,
    pub words: String,
    #[serde(default)]
    pub sessions: Vec<u64>,
    #[serde(default)]
    pub start: Option<NewAgent>,
    /// Keep these agents on the call, so that the next question goes to them too.
    #[serde(default)]
    pub connect: bool,
}

/// A question about a call that one agent got.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallQuestion {
    pub session: u64,
    pub question: String,
}

/// How an agent stands now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Working,
    /// It waits for the person.
    Waiting,
    Idle,
    Stopped,
    /// It is no longer in the list.
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallReply {
    pub session: u64,
    pub state: AgentState,
    /// The agent has read the question.
    pub seen: bool,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAgent {
    pub provider: Provider,
    pub profile: String,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallResult {
    List(CallList),
    Page(Box<CallPage>),
    /// The window already shows the current version.
    Unchanged,
    /// Nothing yet while the host still looks.
    Found(Option<Vec<CallHit>>),
    Offers(Vec<CallOffer>),
    /// The change is saved. The next `Open` or `List` shows it.
    Done,
    Given(Vec<CallGiven>),
    /// In the order of the questions.
    Answers(Vec<CallReply>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallList {
    pub calls: Vec<CallRow>,
    /// Notes are written on their own after a call.
    pub automatic_notes: bool,
    /// The connection that would write them, or nothing without one.
    #[serde(default)]
    pub writer: Option<String>,
}

/// A to-do that a call's notes give to the person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallOffer {
    pub call: u64,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallPage {
    /// Everything about the call. Its `lines` are only the ones of this page.
    pub call: Call,
    pub from: usize,
    pub lines: usize,
    #[serde(default)]
    pub agents: Vec<CallAgent>,
}

impl CallPage {
    /// The page of a call that starts at line `from`.
    pub fn of(call: &Call, from: usize, agents: Vec<CallAgent>) -> Self {
        let from = from.min(call.lines.len());
        let mut size = 0;
        let lines: Vec<_> = call.lines[from..]
            .iter()
            .take_while(|line| {
                let first = size == 0;
                size += line.text.len() + 160;
                first || size <= PAGE_BYTES
            })
            .cloned()
            .collect();
        let mut page = Call {
            lines: Vec::new(),
            ..call.clone()
        };
        page.lines = lines;
        Self {
            call: page,
            from,
            lines: call.lines.len(),
            agents,
        }
    }

    pub fn complete(&self) -> bool {
        self.from + self.call.lines.len() >= self.lines
    }

    /// Adds the next page. False when the call changed in between, so that a window starts over.
    pub fn add(&mut self, next: Self) -> bool {
        let fits = next.call.version == self.call.version
            && next.from == self.from + self.call.lines.len()
            && next.lines == self.lines;
        if fits {
            self.call.lines.extend(next.call.lines);
        }
        fits
    }
}

/// What came of giving a call to one agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallGiven {
    /// Nothing for a new agent that did not start.
    pub session: Option<u64>,
    #[serde(default)]
    pub problem: Option<String>,
}
