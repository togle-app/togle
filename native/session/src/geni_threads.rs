//! Conversations with Geni about one letter, thread, issue or event. They
//! belong to the account of the main conversation, stay on its computer and
//! have turns of their own. The main conversation never reads them.
use crate::{Service, geni_history::View};
use serde::{Deserialize, Serialize};
use std::fmt;

/// So many conversations are in the list. Older ones follow in parts.
pub const LIMIT: usize = 120;
/// A panel shows the last three things that happened.
pub const NOTES: usize = 6;
pub const INVALID: &str = "This conversation can’t be saved. Open the item again.";

/// The letter or the event. The client that shows it knows its name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    /// It stays the same as long as the item exists.
    pub id: String,
    /// None when a paired computer does not name it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<Service>,
    pub account: String,
    pub title: String,
}

impl Topic {
    pub fn valid(&self) -> bool {
        let short = |text: &str, most| text.len() <= most && !text.contains(['\n', '\r', '\0']);
        !self.id.trim().is_empty()
            && short(&self.id, 1_000)
            && short(&self.account, 200)
            && short(&self.title, 500)
    }
}

/// A question in one of these conversations.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub topic: Topic,
    /// Tells the model what the item is. The conversation leaves it out.
    pub about: String,
}

/// Something that happened with the item, such as a reply that went out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// In milliseconds.
    pub at: u64,
    pub text: String,
}

/// A conversation in the list of all.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub topic: Topic,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub pinned: bool,
    /// When someone asked or something happened last, in milliseconds.
    pub at: u64,
    pub turns: usize,
    /// How the last question starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
}

// None of these names what someone reads or writes in a log.
macro_rules! private {
    ($($name:ident)+) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        })+
    };
}
private!(Topic Asked Note Row);

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// All of them, the newest one first.
    List {
        #[serde(default)]
        known: Option<String>,
    },
    Open {
        topic: Topic,
        #[serde(default)]
        known: Option<String>,
    },
    Pin {
        topic: Topic,
        pinned: bool,
    },
    Note {
        topic: Topic,
        text: String,
    },
    /// Removes the turns. The item itself stays as it is.
    Clear {
        topic: Topic,
        at: String,
    },
    /// Turns before this one. Sent only when a [`View`] says that it has
    /// earlier ones.
    Earlier {
        topic: Topic,
        before: String,
    },
    /// The conversations after the ones in the list. `after` is the last one
    /// of the part before.
    Older {
        #[serde(default)]
        after: Option<String>,
    },
    /// The one about this item, however old it is. Hosts whose list names a
    /// number of older ones know this.
    Find {
        id: String,
    },
}

fn none(count: &u64) -> bool {
    *count == 0
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer {
    List {
        at: String,
        /// None acknowledges an unchanged list.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<Vec<Row>>,
        /// How many more there are than in this list.
        #[serde(default, skip_serializing_if = "none")]
        older: u64,
        /// This computer answers [`Command::Find`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        finds: bool,
    },
    Turns {
        view: View,
    },
}
