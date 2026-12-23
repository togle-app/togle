//! What a person decides about Geni on one computer: the workspace it works in, whether it works by itself, and how much
//! of a plan it leaves alone.
use serde::{Deserialize, Serialize};

mod spaces;
pub use spaces::{
    Agent, Archived, COMPUTER, Login, MEMBERS, Member, NAME_LIMIT, Phone, SPACES, Setup, Source,
    Space, Status,
};

/// What Geni can leave of a plan, in percent.
pub const RESERVES: [u8; 4] = [5, 10, 20, 30];
pub const RESERVE: u8 = 10;
pub const PAUSED: &str = "Geni is paused.";
pub const OFF: &str = "Geni is off.";

/// Whether Geni looks for suggestions between two questions, and what stops it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Suggestions {
    Ready,
    /// The plan has no room above the reserve.
    Limited,
    Unavailable,
    /// Someone dismissed the last ones.
    Quiet,
    #[default]
    #[serde(other)]
    Off,
}

impl Suggestions {
    pub fn on(self) -> bool {
        self != Self::Off
    }

    pub fn words(self) -> &'static str {
        match self {
            Self::Off => "Local alerts only",
            Self::Ready => "Watching for changes",
            Self::Limited => "AI suggestions on hold for usage",
            Self::Unavailable => "Suggestions model unavailable",
            Self::Quiet => "AI suggestions on hold",
        }
    }
}

/// What Geni's own questions used today.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tokens {
    pub requests: u64,
    pub input: u64,
    pub cached: u64,
    pub output: u64,
}

/// "12,480"
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

impl Tokens {
    /// "Today · 12 requests · 48,210 in · 3,904 out · 20,480 cached"
    pub fn words(&self) -> String {
        let requests = if self.requests == 1 {
            "request"
        } else {
            "requests"
        };
        let mut text = format!(
            "Today · {} {requests} · {} in · {} out",
            grouped(self.requests),
            grouped(self.input),
            grouped(self.output)
        );
        if self.cached > 0 {
            text.push_str(&format!(" · {} cached", grouped(self.cached)));
        }
        text
    }
}

/// One idea from the AI about the work of several agents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: String,
    pub title: String,
    pub reason: String,
    /// The sessions it is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<crate::goals::GoalSession>,
    pub at: i64,
}

/// How Geni works by itself in the workspace in use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    /// Off: it follows nothing here, and linked phones cannot use it.
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused_at: Option<i64>,
    /// The time of the last pause, until someone has read what changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub away: Option<(i64, i64)>,
    pub suggestions: Suggestions,
    /// Percent of a plan that Geni leaves alone.
    pub reserve: u8,
    pub today: Tokens,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            enabled: true,
            paused_at: None,
            away: None,
            suggestions: Suggestions::Off,
            reserve: RESERVE,
            today: Tokens::default(),
            suggestion: None,
        }
    }
}

impl Control {
    /// Nothing starts by itself and no question is answered.
    pub fn rests(&self) -> bool {
        !self.enabled || self.paused_at.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    /// The setup of the workspaces that an edit is based on.
    pub revision: String,
    /// Empty as long as nobody named a workspace.
    pub spaces: Vec<Space>,
    /// Why nothing works in the workspace in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
    pub control: Control,
    /// Sessions of agents outside this workspace. Only the computer itself hears about them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<u64>,
    /// What the page for workspaces needs. Only on the computer itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup: Option<Box<Setup>>,
    /// What the last change did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl View {
    pub fn space(&self) -> Option<&Space> {
        self.spaces.iter().find(|space| space.current)
    }

    /// What waits in the other workspaces.
    pub fn others(&self) -> usize {
        let others = self.spaces.iter().filter(|space| !space.current);
        others.map(|space| usize::from(space.reviews)).sum()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    Status,
    /// The same with everything that the page for workspaces shows.
    Open,
    Pause {
        paused: bool,
    },
    Enable {
        on: bool,
    },
    Suggest {
        on: bool,
    },
    Reserve {
        percent: u8,
    },
    /// Someone has read what changed during the pause.
    CaughtUp,
    Dismiss {
        id: String,
    },
    Switch {
        id: String,
    },
    /// Without an id it makes a new workspace.
    Save {
        revision: String,
        #[serde(default)]
        id: Option<String>,
        name: String,
        source: crate::geni_connections::Source,
        members: Vec<Member>,
    },
    Archive {
        revision: String,
        id: String,
    },
    Restore {
        revision: String,
        id: String,
    },
    /// Whether a phone with Geni access may open this workspace.
    Allow {
        id: String,
        device: String,
        on: bool,
    },
}

impl Command {
    /// A phone chooses a workspace and controls Geni in it. Setup stays on the computer.
    pub fn fits_a_phone(&self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::Pause { .. }
                | Self::Reserve { .. }
                | Self::CaughtUp
                | Self::Dismiss { .. }
                | Self::Switch { .. }
        )
    }

    pub fn writes(&self) -> bool {
        !matches!(self, Self::Status | Self::Open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_reads_as_one_line_with_grouped_numbers() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(12_345_678), "12,345,678");
        let mut tokens = Tokens {
            requests: 1,
            input: 48_210,
            cached: 0,
            output: 904,
        };
        assert_eq!(tokens.words(), "Today · 1 request · 48,210 in · 904 out");
        tokens.requests = 12;
        tokens.cached = 20_480;
        assert_eq!(
            tokens.words(),
            "Today · 12 requests · 48,210 in · 904 out · 20,480 cached"
        );
    }

    #[test]
    fn a_phone_controls_geni_but_cannot_change_the_setup() {
        let here = [
            Command::Status,
            Command::Pause { paused: true },
            Command::Reserve { percent: 20 },
            Command::Switch { id: "a".into() },
        ];
        assert!(here.iter().all(Command::fits_a_phone));
        let revision = String::from("1");
        let desktop = [
            Command::Open,
            Command::Enable { on: false },
            Command::Suggest { on: true },
            Command::Archive {
                revision: revision.clone(),
                id: "a".into(),
            },
            Command::Restore {
                revision,
                id: "a".into(),
            },
            Command::Allow {
                id: "a".into(),
                device: "phone".into(),
                on: true,
            },
        ];
        assert!(!desktop.iter().any(Command::fits_a_phone));
        assert!(!Command::Status.writes() && Command::CaughtUp.writes());
    }

    #[test]
    fn an_empty_reply_of_an_older_host_means_nothing_is_paused() -> serde_json::Result<()> {
        let view: View = serde_json::from_str("{}")?;
        assert!(view.control.enabled && !view.control.rests());
        assert_eq!(view.control.reserve, RESERVE);
        let later: Suggestions = serde_json::from_str("\"tomorrow\"")?;
        assert_eq!(later, Suggestions::Off);
        Ok(())
    }
}
