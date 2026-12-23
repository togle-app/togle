//! A private SSH review for one already paired VPS. A fixed list of
//! choices excludes terminal input, sign-in, chatbot and account grants.
use crate::WorkspaceView;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Right {
    Inbox,
    InboxAgents,
    GithubAgents,
    Calendar,
    CalendarAgents,
    Tasks,
    ScheduleControl,
    ScheduleCreation,
}

pub type Rights = BTreeSet<Right>;

impl Right {
    // Prerequisites always come first, including when applying a batch.
    pub const ALL: [Self; 8] = [
        Self::Inbox,
        Self::InboxAgents,
        Self::GithubAgents,
        Self::Calendar,
        Self::CalendarAgents,
        Self::Tasks,
        Self::ScheduleControl,
        Self::ScheduleCreation,
    ];

    pub fn view(self) -> WorkspaceView {
        match self {
            Self::Inbox => WorkspaceView::Inbox,
            Self::InboxAgents => WorkspaceView::InboxAgents,
            Self::GithubAgents => WorkspaceView::GithubAgents,
            Self::Calendar => WorkspaceView::Calendar,
            Self::CalendarAgents => WorkspaceView::CalendarAgents,
            Self::Tasks => WorkspaceView::Tasks,
            Self::ScheduleControl => WorkspaceView::ScheduleControl,
            Self::ScheduleCreation => WorkspaceView::ScheduleCreation,
        }
    }

    pub fn requires(self) -> Option<Self> {
        match self {
            Self::InboxAgents | Self::GithubAgents => Some(Self::Inbox),
            Self::CalendarAgents => Some(Self::Calendar),
            Self::ScheduleControl => Some(Self::Tasks),
            Self::ScheduleCreation => Some(Self::ScheduleControl),
            _ => None,
        }
    }

    pub fn prerequisites_met(self, allow: &Rights) -> bool {
        self.requires().is_none_or(|right| allow.contains(&right))
    }

    pub fn supported(self, automation: bool) -> bool {
        automation
            || !matches!(
                self,
                Self::InboxAgents
                    | Self::GithubAgents
                    | Self::CalendarAgents
                    | Self::ScheduleCreation
            )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipient {
    pub device: String,
    pub name: String,
    pub phone: bool,
    /// The VPS resolves this reference against its own current roster.
    pub binding: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// The manager's existing binding to this server in this group.
    pub scope: String,
    /// Keep device names, IDs and membership details off the SSH request.
    pub recipient: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Change>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub review: String,
    pub allow: Rights,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub review: String,
    /// A short project name. A user never supplies a path in this protocol.
    pub project: String,
    pub automation: bool,
    pub allow: Rights,
}

impl Review {
    pub fn valid(&self) -> bool {
        self.review.len() == 32
            && self.review.bytes().all(|c| c.is_ascii_hexdigit())
            && !self.project.trim().is_empty()
            && self.project.chars().count() <= 64
            && !self
                .project
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\'))
            && self.allow.iter().all(|r| r.prerequisites_met(&self.allow))
    }
    pub fn accepts(&self, change: &Change) -> bool {
        self.review == change.review
            && self.allow != change.allow
            && change.allow.iter().all(|r| {
                r.prerequisites_met(&change.allow)
                    && (r.supported(self.automation) || self.allow.contains(r))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dependency_is_explicit_and_cannot_be_bypassed() {
        let mut review = Review {
            review: "a".repeat(32),
            project: "Demo".into(),
            automation: true,
            allow: Rights::new(),
        };
        let mut change = Change {
            review: review.review.clone(),
            allow: Rights::new(),
        };
        assert!(review.valid());
        assert!(!review.accepts(&change));
        for right in Right::ALL {
            if let Some(prerequisite) = right.requires() {
                assert!(prerequisite < right);
                change.allow.remove(&prerequisite);
                change.allow.insert(right);
                assert!(!review.accepts(&change));
                change.allow.insert(prerequisite);
            }
            change.allow.insert(right);
            assert!(review.accepts(&change));
            review.automation = false;
            assert_eq!(
                review.accepts(&change),
                change.allow.iter().all(|r| r.supported(false))
            );
            review.automation = true;
        }
        change.review = "b".repeat(32);
        assert!(!review.accepts(&change));
        for bad in [
            "terminal",
            "chat",
            "inbox_chat",
            "agent_setup",
            "task_creation",
            "group_changes",
            "geni",
            "yolo",
        ] {
            assert!(serde_json::from_value::<Right>(serde_json::json!(bad)).is_err());
        }
        for bad in ["", "/home/data", "a\nb", "a\\b"] {
            review.project = bad.into();
            assert!(!review.valid());
        }
    }
}
