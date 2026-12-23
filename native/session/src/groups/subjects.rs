//! Subject headings organize master rows inside a project. A manual move always
//! wins, including a deliberate move out of a heading into the loose list.
use super::AgentGroups;
use crate::Session;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Subjects {
    /// The local AI connection revision for which sorting was enabled.
    pub connection: Option<String>,
    pub enabled: bool,
    pub sorted: BTreeMap<u64, SortedTask>,
    pub placed: BTreeMap<u64, String>,
    pub folded: Vec<SubjectFold>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortedTask {
    pub subject: Option<String>,
    /// No copy of the task name or prompt is needed for change detection.
    pub revision: u64,
    pub joined: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectFold {
    pub group: String,
    pub subject: String,
    pub earlier: bool,
}

impl Subjects {
    pub fn empty(&self) -> bool {
        self.connection.is_none()
            && self.sorted.is_empty()
            && self.placed.is_empty()
            && self.folded.is_empty()
    }

    pub fn folded(&self, group: &str, subject: &str, earlier: bool) -> bool {
        let name = subject.to_lowercase();
        self.folded.iter().any(|fold| {
            fold.group == group && fold.earlier == earlier && fold.subject.to_lowercase() == name
        })
    }
}

impl AgentGroups {
    pub fn automatic_subject(&self, id: u64) -> Option<&str> {
        self.subjects.enabled.then_some(())?;
        self.subjects.sorted.get(&id)?.subject.as_deref()
    }

    pub fn subject(&self, session: &Session) -> Option<&str> {
        if !session.agent_item() {
            return None;
        }
        if self.placed.contains_key(&session.id) {
            return self.subjects.placed.get(&session.id).map(String::as_str);
        }
        self.automatic_subject(session.id)
    }
}
