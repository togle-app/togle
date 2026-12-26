//! Local Agents list organization. A group only changes how sessions are shown.
//! The project the CLI was started in remains the source of truth for access and resume.
use crate::Session;
mod paired;
pub use paired::{GroupAccess, SharedGroupChange};
mod subjects;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use subjects::{SortedTask, SubjectFold, Subjects};

/// Display information for a group of already visible sessions. The first
/// visible member identifies the group within this report only. It grants
/// no access and must never be used in place of a session or pane ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedAgentGroup {
    pub member: u64,
    pub name: String,
    pub kind: SharedGroupKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedGroupKind {
    Project,
    Custom,
    Everyday,
}

impl SharedAgentGroup {
    pub fn valid(&self) -> bool {
        self.member != 0
            && !self.name.trim().is_empty()
            && self.name.chars().count() <= 120
            && !self.name.contains(['/', '\\'])
            && !self.name.chars().any(char::is_control)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AgentGroups {
    pub version: u64,
    pub made: Vec<AgentGroup>,
    pub names: BTreeMap<String, String>,
    pub placed: BTreeMap<u64, String>,
    pub titles: BTreeMap<u64, String>,
    pub archived: BTreeSet<u64>,
    #[serde(skip_serializing_if = "Subjects::empty")]
    pub subjects: Subjects,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentGroup {
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum GroupChange {
    Make {
        name: String,
    },
    Rename {
        group: String,
        name: String,
    },
    Remove {
        group: String,
    },
    Place {
        session: u64,
        group: Option<String>,
    },
    SortSubjects {
        context: Option<String>,
    },
    PlaceInSubject {
        session: u64,
        group: String,
        subject: String,
        #[serde(default)]
        earlier: bool,
    },
    FoldSubject {
        group: String,
        subject: String,
        earlier: bool,
        folded: bool,
    },
    Title {
        session: u64,
        name: String,
    },
    Archive {
        session: u64,
        archived: bool,
    },
}

impl AgentGroups {
    pub fn home(session: &Session) -> String {
        if session.background_job.is_some() {
            "scheduled".into()
        } else {
            project_key(&session.folder.to_string_lossy())
        }
    }

    pub fn group(&self, session: &Session) -> String {
        self.placed
            .get(&session.id)
            .cloned()
            .unwrap_or_else(|| Self::home(session))
    }

    pub fn title(&self, session: &Session) -> String {
        self.titles
            .get(&session.id)
            .or(session.label.as_ref())
            .cloned()
            .unwrap_or_else(|| {
                if let Some(agent) = &session.cli {
                    agent.label()
                } else if let Some(profile) = &session.codex_profile {
                    format!("Codex · {profile}")
                } else {
                    format!("Shell · {}", session.id)
                }
            })
    }

    pub fn name<'a>(&'a self, key: &str) -> Option<&'a str> {
        self.made
            .iter()
            .find(|group| group.key == key)
            .map(|group| group.name.as_str())
            .or_else(|| self.names.get(key).map(String::as_str))
    }
}

/// What the list of sessions calls the project in this folder.
pub fn project_key(path: &str) -> String {
    let root = project_folder(path);
    if root.is_empty() {
        "everyday".into()
    } else if cfg!(windows) {
        format!("project:{}", root.to_lowercase().replace('/', "\\"))
    } else {
        format!("project:{root}")
    }
}

/// Show Claude's isolated worktrees with their parent project, including when
/// a command runs in a subdirectory. Do not canonicalize or touch the filesystem.
pub fn project_folder(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let root = if trimmed.is_empty() || (trimmed.len() == 2 && trimmed.ends_with(':')) {
        path
    } else {
        trimmed
    };
    let normalized = root.to_ascii_lowercase().replace('\\', "/");
    if let Some((project, copy)) = normalized.split_once("/.claude/worktrees/")
        && !project.is_empty()
        && !copy.is_empty()
        && !copy.starts_with('/')
    {
        let parent = &root[..project.len()];
        if parent.len() == 2 && parent.ends_with(':') {
            return &root[..3];
        }
        return parent;
    }
    root
}

#[cfg(test)]
mod tests {
    use super::project_folder;

    #[test]
    fn groups_worktrees_without_rewriting_a_project_named_claude() {
        assert_eq!(
            project_folder("/work/togle/.claude/worktrees/fix/crate/"),
            "/work/togle"
        );
        assert_eq!(
            project_folder(r"D:\togle\.CLAUDE\WORKTREES\test"),
            r"D:\togle"
        );
        assert_eq!(
            project_folder("/work/.claude/worktrees/"),
            "/work/.claude/worktrees"
        );
        assert_eq!(project_folder("/"), "/");
        assert_eq!(project_folder("D:\\"), "D:\\");
        assert_eq!(project_folder("/work/새 폴더/"), "/work/새 폴더");
    }
}
