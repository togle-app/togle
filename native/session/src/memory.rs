//! Account preferences remain local to the host. A view revision covers
//! the active connection and all notes and habits shown in its editor.
use serde::{Deserialize, Serialize};

pub const NOTE_LIMIT: usize = 240;
pub const MAX_NOTES: usize = 20;
pub const CHANGED: &str = "Memory changed. Review the current preferences before saving again.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Agents,
    Meeting,
    All,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Self::Agents => "Managing agents",
            Self::Meeting => "Meetings",
            Self::All => "Everywhere",
        }
    }

    /// Suggest only one area. Applying a preference everywhere always
    /// takes an explicit choice, even when a question mentions both topics.
    pub fn suggest(text: &str, current: Self) -> Self {
        let words: Vec<_> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase)
            .collect();
        let pair = |a: &str, b: &str| words.windows(2).any(|v| v[0] == a && v[1] == b);
        let meeting = words.iter().any(|s| {
            matches!(
                s.as_str(),
                "meeting" | "meetings" | "calendar" | "agenda" | "attendee" | "attendees"
            )
        }) || pair("in", "call")
            || pair("suggested", "replies");
        let agents = words.iter().any(|s| {
            matches!(
                s.as_str(),
                "agent" | "agents" | "session" | "sessions" | "worker" | "workers"
            )
        }) || pair("usage", "limit")
            || pair("usage", "limits")
            || pair("scheduled", "job")
            || pair("scheduled", "jobs");
        match (agents, meeting) {
            (true, false) => Self::Agents,
            (false, true) => Self::Meeting,
            _ => current,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    pub id: String,
    pub area: Area,
    pub text: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Habit {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub count: usize,
    pub at: u64,
    pub muted: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct View {
    pub at: String,
    pub enabled: bool,
    pub notes: Vec<Preference>,
    pub habits: Vec<Habit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewable: Vec<String>,
    // Instructions are returned only for an explicit, revalidated review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<crate::skills::SkillDraft>,
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Memory")
            .field("enabled", &self.enabled)
            .field("notes", &self.notes.len())
            .field("habits", &self.habits.len())
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Open,
    ReviewSkill {
        at: String,
        id: String,
    },
    Learn {
        at: String,
        enabled: bool,
    },
    Preference {
        at: String,
        id: Option<String>,
        area: Area,
        text: String,
    },
    Forget {
        at: String,
        id: String,
    },
    Mute {
        at: String,
        id: String,
        muted: bool,
    },
    Reset {
        at: String,
    },
}

impl Command {
    pub fn revision(&self) -> Option<&str> {
        match self {
            Self::Open => None,
            Self::ReviewSkill { at, .. }
            | Self::Learn { at, .. }
            | Self::Preference { at, .. }
            | Self::Forget { at, .. }
            | Self::Mute { at, .. }
            | Self::Reset { at } => Some(at),
        }
    }
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.revision().is_some() {
            "Update memory"
        } else {
            "Open memory"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggest_one_area_and_keep_ambiguous_prompts_in_the_current_mode() {
        assert_eq!(
            Area::suggest("Keep in-call replies short", Area::Agents),
            Area::Meeting
        );
        assert_eq!(
            Area::suggest("Show my scheduled jobs", Area::Meeting),
            Area::Agents
        );
        assert_eq!(
            Area::suggest("Mention waiting agents before meetings", Area::Agents),
            Area::Agents
        );
        assert_eq!(
            Area::suggest("Use fewer words", Area::Meeting),
            Area::Meeting
        );
    }
}
