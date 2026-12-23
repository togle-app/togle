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
                Err("The host could not save this task. Refresh Tasks before trying again.")
            }
        }
    }
}
