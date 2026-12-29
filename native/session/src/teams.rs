//! Local teams use immutable session IDs. Names are for display and suggestions.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Mode {
    #[default]
    Automatic,
    Fast,
    Balanced,
    Thorough,
    Manual {
        model: String,
        effort: String,
    },
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    pub session: u64,
    pub role: String,
    pub prompt: String,
    pub level: u8,
    pub mode: Mode,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Team {
    pub id: String,
    pub revision: u64,
    pub name: String,
    pub members: Vec<Member>,
}

impl Team {
    pub fn member(&self, id: u64) -> Option<&Member> {
        self.members.iter().find(|m| m.session == id)
    }
    pub fn leader(&self) -> Option<&Member> {
        self.members.iter().min_by_key(|m| m.level)
    }
    pub fn downward(&self, from: u64, to: u64) -> bool {
        self.member(from)
            .zip(self.member(to))
            .is_some_and(|(a, b)| a.level < b.level)
    }
    pub fn same_roster(&self, other: &Self) -> bool {
        self.members.len() == other.members.len()
            && self
                .members
                .iter()
                .all(|m| other.member(m.session).is_some())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    pub session: u64,
    pub title: String,
    pub account: Option<String>,
    pub provider: crate::Provider,
    pub running: bool,
    pub tools: bool,
    pub attached: bool,
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Pending,
    Signalled,
    Offered,
    Confirmed,
    Finished,
    Cancelled,
}
impl Stage {
    pub fn open(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Signalled | Self::Offered | Self::Confirmed
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    /// A transient hint for the leader. No editor or draft content.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting_for_input: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
    pub message: String,
    pub role: String,
    pub worker: String,
    pub task: String,
    pub result: Option<String>,
    #[serde(default)]
    pub revoked: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub activity: Vec<Activity>,
    pub id: String,
    pub team: String,
    pub revision: u64,
    pub text: String,
    pub stage: Stage,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub team: String,
    pub revision: u64,
    pub goal: String,
    pub member: Member,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalMail {
    pub context: Context,
    pub text: String,
    pub members: Vec<(String, String, u8)>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    #[serde(default)]
    pub checking_paired: bool,
    pub candidates: Vec<Candidate>,
    pub teams: Vec<Team>,
    pub goals: Vec<Goal>,
}
