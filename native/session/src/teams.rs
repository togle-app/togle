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
/// The host still tracks work and receipts by request. A room is the
/// saved team itself. A direct delegation stays in the lead's own thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    #[default]
    Legacy,
    Room,
    Direct,
    /// A status or stop action handled by the host. Never agent input.
    Notice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomCommand {
    Status,
    Stop,
    StopAll,
}

impl RoomCommand {
    /// Only unambiguous whole-message controls bypass the lead. In
    /// particular, "stop after the tests" must reach the lead intact.
    pub fn parse(text: &str) -> Option<Self> {
        let words = text
            .trim()
            .trim_end_matches(['.', '!', '?'])
            .to_ascii_lowercase();
        match words.as_str() {
            "status"
            | "what's the status"
            | "what’s the status"
            | "what is the status"
            | "team status" => Some(Self::Status),
            "stop" | "stop that" | "cancel that" => Some(Self::Stop),
            "stop all" | "stop all team work" => Some(Self::StopAll),
            _ => None,
        }
    }
}

/// Only a work indicator is shared with the room. A direct request and
/// its result stay in the lead session.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomInfo {
    pub direct: Vec<PrivateWork>,
    pub waiting: Vec<(String, String)>,
    pub attention: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateWork {
    pub id: String,
    pub roles: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<u64>,
    #[serde(default)]
    pub channel: Channel,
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
    #[serde(default)]
    pub channel: Channel,
    #[serde(default)]
    pub team_name: String,
    /// Previous exchanges in this room only, oldest first. No private
    /// CLI transcript, worker evidence or other team's requests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<Exchange>,
    pub context: Context,
    pub text: String,
    pub members: Vec<(String, String, u8)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exchange {
    pub message: String,
    pub reply: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedTeam {
    pub id: String,
    pub name: String,
    pub revision: u64,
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
