//! The shared Tasks contract deliberately has no notes, session paths or commands.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedProjectTask {
    pub id: u64,
    pub title: String,
    pub done: bool,
    /// Session keys are local to the computer serving this report. A key
    /// only permits navigation after the current session list confirms it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<ProjectTaskRevision>,
}

impl PairedProjectTask {
    pub fn valid(&self) -> bool {
        self.id != 0
            && self.agents.len() <= 16
            && self.agents.iter().enumerate().all(|(i, key)| {
                key.parse::<u64>()
                    .is_ok_and(|id| id != 0 && id.to_string() == *key)
                    && !self.agents[..i].contains(key)
            })
            && valid_title(&self.title)
            && self
                .revision
                .as_ref()
                .is_none_or(ProjectTaskRevision::valid)
    }

    pub fn change(&self, edit: ProjectTaskEdit) -> Option<ProjectTaskChange> {
        let change = ProjectTaskChange {
            id: self.id,
            revision: self.revision.clone()?,
            edit,
        };
        change.valid().then_some(change)
    }
}

fn valid_title(title: &str) -> bool {
    !title.trim().is_empty() && title.chars().count() <= 180 && !title.chars().any(char::is_control)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTaskRevision {
    pub version: u64,
    pub links: u64,
    pub grant: String,
    pub can_rename: bool,
}

impl ProjectTaskRevision {
    fn valid(&self) -> bool {
        self.version > 0
            && self.links > 0
            && self.grant.len() == 32
            && self.grant.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTaskChange {
    pub id: u64,
    pub revision: ProjectTaskRevision,
    pub edit: ProjectTaskEdit,
}

impl ProjectTaskChange {
    pub fn valid(&self) -> bool {
        self.id > 0
            && self.revision.valid()
            && match &self.edit {
                ProjectTaskEdit::Rename { title } => self.revision.can_rename && valid_title(title),
                ProjectTaskEdit::SetDone { .. } => true,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectTaskEdit {
    Rename { title: String },
    SetDone { done: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectTaskResult {
    Saved,
    Changed,
    Denied,
    Invalid,
    Unavailable,
}

impl ProjectTaskResult {
    pub fn check(self) -> Result<(), &'static str> {
        match self {
            Self::Saved => Ok(()),
            Self::Changed => Err("This task changed. Open its latest version before editing."),
            Self::Denied => Err("This device can no longer edit that task."),
            Self::Invalid => Err("Check the task name and try again."),
            Self::Unavailable => {
                Err("The computer could not save this task. Refresh Tasks before trying again.")
            }
        }
    }
}

/// A computer offers this to a phone that may add to-dos there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectTaskOffer {
    pub grant: String,
}

/// A to-do that a phone adds on a computer. No agent starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTaskAdd {
    pub grant: String,
    /// The phone's own name for this copy, so that a second request adds
    /// nothing.
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default)]
    pub account: crate::TaskAccount,
    /// The shared message that a suggestion came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::InboxAccess>,
}

pub const TASK_TITLE_LIMIT: usize = 180;
pub const TASK_NOTES_LIMIT: usize = 2_000;

impl ProjectTaskAdd {
    pub fn valid(&self) -> bool {
        let token = |text: &str| {
            (8..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
        };
        token(&self.grant)
            && token(&self.key)
            && valid_title(&self.title)
            && self.notes.len() <= TASK_NOTES_LIMIT
            && !self
                .notes
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ProjectTaskAddResult {
    Added {
        id: u64,
    },
    /// The message has a task there already.
    AlreadyAdded,
    Changed,
    Denied,
    Invalid,
    Unavailable,
}

impl ProjectTaskAddResult {
    pub fn check(self) -> Result<(), &'static str> {
        match self {
            Self::Added { id } if id != 0 => Ok(()),
            Self::AlreadyAdded => Ok(()),
            Self::Changed => Err("Access changed on that computer. Check the task and try again."),
            Self::Denied => Err("This phone may not add tasks on that computer."),
            Self::Invalid => Err("Check the task name and details, then try again."),
            Self::Added { .. } | Self::Unavailable => {
                Err("The computer could not save this task. Try again.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_to_do_needs_a_name_and_keeps_its_details_short() {
        let add = ProjectTaskAdd {
            grant: "0".repeat(32),
            key: "1a2b3c4d5e".into(),
            title: "Check the launch copy".into(),
            notes: "Two lines.\nBy Friday.".into(),
            account: crate::TaskAccount::Personal,
            source: None,
        };
        assert!(add.valid());
        let with = |change: fn(&mut ProjectTaskAdd)| {
            let mut other = add.clone();
            change(&mut other);
            other.valid()
        };
        assert!(!with(|add| add.title = "  ".into()));
        assert!(!with(|add| add.title = "a".repeat(TASK_TITLE_LIMIT + 1)));
        assert!(!with(|add| add.title = "two\nlines".into()));
        assert!(!with(|add| add.notes = "a".repeat(TASK_NOTES_LIMIT + 1)));
        assert!(!with(|add| add.key = "not hex".into()));
        assert!(ProjectTaskAddResult::Added { id: 0 }.check().is_err());
    }
}
