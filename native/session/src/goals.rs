//! A goal links existing master terminals. Session names help the user
//! choose, but every write includes the exact version the user reviewed.
use crate::{AttentionId, Provider};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_SOURCES: usize = 12;
pub const MAX_DRAFTS: usize = 5;
pub const CHANGED: &str = "The goal or its sessions changed. Refresh and review your selection.";

pub fn validate_title(title: &str) -> Result<(), &'static str> {
    if title.trim().is_empty()
        || title.encode_utf16().count() > 240
        || title
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return Err("Write your goal on one line, up to 240 characters.");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoalTarget {
    /// The owning computer. Absent for sessions on the assistant's own host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub session: u64,
    pub version: String,
}

impl GoalTarget {
    /// A pane, approval, row or link can never be located by a number alone.
    pub fn key(&self) -> String {
        self.host.as_ref().map_or_else(
            || self.session.to_string(),
            |host| format!("{host}/{}", self.session),
        )
    }

    /// The same agent. Its process or the permission may be another one.
    pub fn same(&self, other: &Self) -> bool {
        self.session == other.session && self.host == other.host
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalState {
    Waiting,
    Working,
    Idle,
    Terminal,
}

impl GoalState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Needs a decision",
            Self::Working => "Working",
            Self::Idle => "Idle",
            Self::Terminal => "Check terminal",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalSession {
    pub target: GoalTarget,
    pub title: String,
    pub project: String,
    pub agent: Provider,
    pub state: GoalState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<AttentionId>,
    pub can_send: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalView {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
    pub title: Option<String>,
    pub sessions: Vec<GoalSession>,
    pub linked: Vec<GoalTarget>,
    pub missing: usize,
    pub can_plan: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computers: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

impl GoalView {
    pub fn session(&self, target: &GoalTarget) -> Option<&GoalSession> {
        self.sessions.iter().find(|row| &row.target == target)
    }

    pub fn blocker(&self) -> Option<&GoalSession> {
        self.sessions
            .iter()
            .find(|row| self.linked.contains(&row.target) && row.state == GoalState::Waiting)
    }

    pub fn progress(&self) -> String {
        if let Some(first) = self.blocker() {
            return format!("{} needs a decision", first.title);
        }
        if self.linked.is_empty() {
            return "Choose available sessions to continue.".into();
        }
        let working = self
            .sessions
            .iter()
            .filter(|row| self.linked.contains(&row.target) && row.state == GoalState::Working)
            .count();
        if working > 0 {
            return format!(
                "{working} of {} working · no pending decisions",
                self.linked.len()
            );
        }
        if self
            .sessions
            .iter()
            .any(|row| self.linked.contains(&row.target) && row.state == GoalState::Terminal)
        {
            return "Check the linked terminals for updates.".into();
        }
        "No agents working. Check the results before finishing.".into()
    }

    pub fn suggest(&self, title: &str) -> Vec<GoalTarget> {
        fn words(text: &str) -> BTreeSet<String> {
            text.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| {
                    word.encode_utf16().count() >= 3
                        && !matches!(
                            *word,
                            "the"
                                | "for"
                                | "and"
                                | "with"
                                | "from"
                                | "this"
                                | "that"
                                | "our"
                                | "new"
                                | "all"
                                | "get"
                                | "make"
                                | "check"
                                | "finish"
                                | "ready"
                                | "ship"
                                | "agent"
                                | "agents"
                                | "work"
                        )
                })
                .map(str::to_owned)
                .collect()
        }
        let keys = words(title);
        let mut matches = self
            .sessions
            .iter()
            .filter_map(|row| {
                let terms = words(&format!("{} {}", row.title, row.project));
                let score = keys.intersection(&terms).count();
                (score > 0).then_some((score, &row.target))
            })
            .collect::<Vec<_>>();
        matches.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        matches
            .into_iter()
            .take(MAX_SOURCES)
            .map(|(_, target)| target.clone())
            .collect()
    }
}

/// The activity list never exposes a shell, a local draft or a raw terminal screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionUpdate {
    #[serde(default)]
    pub updated_at: u64,
    pub session: GoalSession,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// What its owner tells beyond the state. An older computer sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Box<crate::geni_work::Marks>>,
}

pub const UPDATE_LIMIT: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum GoalCommand {
    View,
    Discover,
    Resolve {
        ticket: String,
    },
    Updates,
    /// Resolve a live master again at click time. Linked rows also check
    /// that the selection still belongs to the same saved goal.
    Open {
        target: GoalTarget,
        at: Option<String>,
    },
    Save {
        at: String,
        title: String,
        sources: Vec<GoalTarget>,
    },
    Clear {
        at: String,
    },
    Plan {
        at: String,
    },
    Poll {
        at: String,
        ticket: String,
    },
    Send {
        at: String,
        ticket: String,
        target: GoalTarget,
        text: String,
    },
}

impl GoalCommand {
    pub fn writes(&self) -> bool {
        matches!(
            self,
            Self::Save { .. } | Self::Clear { .. } | Self::Plan { .. } | Self::Send { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    pub target: GoalTarget,
    pub text: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum GoalResult {
    Checking {
        ticket: String,
    },
    Updates {
        rows: Vec<SessionUpdate>,
        #[serde(default)]
        partial: bool,
    },
    Located {
        target: GoalTarget,
        terminal: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        process: Option<u32>,
    },
    View {
        view: GoalView,
    },
    Started {
        ticket: String,
    },
    Pending,
    Planned {
        summary: String,
        drafts: Vec<Handoff>,
    },
    Sent {
        target: GoalTarget,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    fn view() -> GoalView {
        let sessions = (1..=15)
            .map(|session| GoalSession {
                target: GoalTarget {
                    host: None,
                    session,
                    version: session.to_string(),
                },
                title: if session == 14 {
                    "Pricing page"
                } else {
                    "Page"
                }
                .into(),
                project: "Shared".into(),
                agent: Provider::Claude,
                state: if session == 1 {
                    GoalState::Waiting
                } else {
                    GoalState::Idle
                },
                review: None,
                can_send: false,
            })
            .collect();
        GoalView {
            at: "now".into(),
            sender: None,
            sessions,
            linked: vec![],
            missing: 0,
            can_plan: true,
            computers: false,
            partial: false,
            title: None,
        }
    }

    #[test]
    fn suggestions_are_ranked_and_never_bind_targets() {
        let view = view();
        assert!(view.suggest("Ship the new agent").is_empty());
        let choices = view.suggest("Ship Pricing Page!");
        assert_eq!(choices.len(), MAX_SOURCES);
        assert_eq!(choices[0].session, 14);
        assert!(view.linked.is_empty());
        assert!(validate_title(&"😀".repeat(120)).is_ok());
        assert!(validate_title(&"😀".repeat(121)).is_err());
        assert!(validate_title("another\nline").is_err());
    }

    #[test]
    fn a_different_version_never_becomes_a_blocker_and_idle_does_not_mean_done() {
        let mut view = view();
        view.linked.push(view.sessions[1].target.clone());
        view.linked.push(GoalTarget {
            host: None,
            session: 1,
            version: "old".into(),
        });
        assert!(view.blocker().is_none());
        assert!(view.progress().contains("Check the results"));
        view.linked[1] = view.sessions[0].target.clone();
        assert_eq!(view.blocker().unwrap().target.session, 1);
    }
}
