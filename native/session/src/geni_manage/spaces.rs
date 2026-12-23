use serde::{Deserialize, Serialize};

/// Workspaces that can be open at the same time.
pub const SPACES: usize = 12;
/// Agents in one workspace.
pub const MEMBERS: usize = 60;
pub const NAME_LIMIT: usize = 40;
/// Starts the id of a member that stands for all agents of a paired computer.
pub const COMPUTER: &str = "computer/";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Online,
    Paused,
    /// Switched off, or its AI account is missing.
    #[default]
    #[serde(other)]
    Offline,
}

impl Status {
    pub fn words(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Paused => "paused",
            Self::Offline => "offline",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub current: bool,
    pub status: Status,
    /// Agents in it that wait for a person.
    #[serde(default)]
    pub reviews: u16,
}

impl Space {
    /// "Selected · online · 3 to review"
    pub fn detail(&self) -> String {
        let mut words = Vec::new();
        if self.current {
            words.push("Selected".to_owned());
        }
        words.push(self.status.words().to_owned());
        if self.reviews > 0 {
            words.push(format!("{} to review", self.reviews));
        }
        words.join(" · ")
    }
}

/// An agent profile whose sessions belong to a workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub id: String,
    /// The sign-in that was reviewed. Another one needs a new review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// Also the sessions that carry no record of their sign-in.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub existing: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    Detected,
    SignedOut,
    #[default]
    #[serde(other)]
    Unknown,
}

/// An agent that a workspace can take in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub member: Member,
    pub name: String,
    pub computer: String,
    #[serde(default)]
    pub login: Login,
    /// It belongs to the workspace in use.
    #[serde(default)]
    pub selected: bool,
    /// The other workspace that has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    /// It belongs to the workspace in use with an earlier sign-in, or it is gone.
    #[serde(default)]
    pub changed: bool,
}

impl Agent {
    pub fn everything_on_a_computer(&self) -> bool {
        self.member.id.starts_with(COMPUTER)
    }

    pub fn detail(&self) -> String {
        let state = if let Some(space) = &self.space {
            format!("In {space}")
        } else if self.changed {
            "Sign-in changed".into()
        } else if self.everything_on_a_computer() {
            "Paired computer".into()
        } else {
            match self.login {
                Login::Detected => "Sign-in detected",
                Login::SignedOut => "Signed out",
                Login::Unknown => "Unverified account",
            }
            .into()
        };
        format!("{} · {state}", self.computer)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archived {
    pub id: String,
    pub name: String,
    /// Why it cannot come back now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A phone that may use Geni on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    pub device: String,
    pub name: String,
    pub on: bool,
}

/// An AI account that a new workspace can use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub source: crate::geni_connections::Source,
    pub name: String,
    pub usable: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub sources: Vec<Source>,
    /// The account of the workspace in use, or the usual one.
    pub source: Option<crate::geni_connections::Source>,
    pub agents: Vec<Agent>,
    pub archived: Vec<Archived>,
    pub phones: Vec<Phone>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_say_what_a_person_can_act_on() {
        let mut space = Space {
            id: "a".into(),
            name: "Work".into(),
            current: true,
            status: Status::Online,
            reviews: 3,
        };
        assert_eq!(space.detail(), "Selected · online · 3 to review");
        space.current = false;
        space.reviews = 0;
        space.status = Status::Paused;
        assert_eq!(space.detail(), "paused");

        let mut agent = Agent {
            member: Member {
                id: "work".into(),
                login: Some("a".into()),
                existing: false,
            },
            name: "Codex · Work".into(),
            computer: "DESK".into(),
            login: Login::Detected,
            selected: false,
            space: None,
            changed: false,
        };
        assert_eq!(agent.detail(), "DESK · Sign-in detected");
        agent.changed = true;
        assert_eq!(agent.detail(), "DESK · Sign-in changed");
        agent.space = Some("Personal".into());
        assert_eq!(agent.detail(), "DESK · In Personal");
        agent.space = None;
        agent.changed = false;
        agent.member.id = format!("{COMPUTER}tsol");
        agent.computer = "TSOL".into();
        assert_eq!(agent.detail(), "TSOL · Paired computer");
    }
}
