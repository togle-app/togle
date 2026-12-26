//! The AI accounts that Geni can use on one computer. A ChatGPT plan comes with a Codex profile. Every other one is a
//! named key, a compatible server or a model on this computer. A key goes to the host once and never comes back.
use crate::{SecretText, models::ModelOption};
use serde::{Deserialize, Serialize};

pub const MAX_CONNECTIONS: usize = 30;
pub const NAME_LIMIT: usize = 60;
pub const ADDRESS_LIMIT: usize = 500;

/// Where a key comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Claude,
    OpenAi,
    Gemini,
    Grok,
    Kimi,
    /// Any server that speaks OpenAI's Chat Completions, also one on this computer.
    Other,
}

impl Service {
    pub const ALL: [Self; 6] = [
        Self::Claude,
        Self::OpenAi,
        Self::Gemini,
        Self::Grok,
        Self::Kimi,
        Self::Other,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Gemini",
            Self::Grok => "Grok",
            Self::Kimi => "Kimi",
            Self::Other => "Another service",
        }
    }

    /// The fixed address of a known service.
    pub const fn address(self) -> Option<&'static str> {
        match self {
            Self::Claude => Some("https://api.anthropic.com/v1"),
            Self::OpenAi => Some("https://api.openai.com/v1"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com/v1beta/openai"),
            Self::Grok => Some("https://api.x.ai/v1"),
            Self::Kimi => Some("https://api.moonshot.ai/v1"),
            Self::Other => None,
        }
    }
}

/// The address of a server without a key: a model on this computer.
pub fn local(address: &str) -> bool {
    matches!(host(address), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// The name of the server in an address, without its port.
pub fn host(address: &str) -> Option<&str> {
    let rest = address
        .trim()
        .strip_prefix("https://")
        .or_else(|| address.trim().strip_prefix("http://"))?;
    let place = rest.split(['/', '?', '#']).next()?;
    let name = match place.find(']') {
        Some(end) if place.starts_with('[') => &place[..=end],
        _ => place.split(':').next()?,
    };
    (!name.is_empty()).then_some(name)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Source {
    /// A Codex profile that is signed in with ChatGPT.
    Profile(String),
    Connection(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Connected,
    SignedOut,
    /// The service turned the key down.
    KeyRefused,
    Limited,
    Offline,
}

impl State {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Connected => "Connected",
            Self::SignedOut => "Signed out",
            Self::KeyRefused => "Key turned down",
            Self::Limited => "At its limit",
            Self::Offline => "Offline",
        }
    }

    pub const fn usable(self) -> bool {
        matches!(self, Self::Connected | Self::Limited)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub source: Source,
    pub name: String,
    /// None for a ChatGPT plan.
    pub service: Option<Service>,
    pub local: bool,
    /// The server of another service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub state: State,
    /// Geni uses it outside named workspaces.
    pub default: bool,
    /// The workspaces that use it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spaces: Vec<String>,
}

impl Row {
    /// "ChatGPT · Signed out", "API · claude-haiku-5-5", "Local · qwen3"
    pub fn detail(&self) -> String {
        let kind = match (self.service, self.local) {
            (None, _) => "ChatGPT",
            (_, true) => "Local",
            _ => "API",
        };
        let rest = if self.service.is_none() {
            match self.state {
                State::Connected => "Signed in",
                state => state.label(),
            }
        } else if self.state != State::Connected {
            self.state.label()
        } else {
            self.model
                .as_deref()
                .or(self.address.as_deref().and_then(host))
                .unwrap_or("Choose a model")
        };
        format!("{kind} · {rest}")
    }
}

/// Work that can run on a model of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    Planning,
    Replies,
    Screenshots,
    Suggestions,
}

impl Job {
    pub const ALL: [Self; 4] = [
        Self::Planning,
        Self::Replies,
        Self::Screenshots,
        Self::Suggestions,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Planning => "Chat & planning",
            Self::Replies => "Replies & recaps",
            Self::Screenshots => "Screenshots",
            Self::Suggestions => "AI suggestions",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    pub job: Job,
    pub source: Source,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Without one the account's usual model does this work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<String>,
    pub usable: bool,
    /// Nothing else was chosen: it follows chat and planning.
    pub follows: bool,
}

impl Route {
    pub fn label(&self) -> String {
        match &self.model {
            Some(model) if *model != self.name => format!("{} · {model}", self.name),
            _ => self.name.clone(),
        }
    }
}

/// A key while its service answers, and what came of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Check {
    Running { name: String },
    Refused { name: String, reason: String },
    Added { source: Source },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Models {
    pub source: Source,
    pub rows: Vec<ModelOption>,
    pub loading: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// The account shown while asking to send microphone audio for captions.
/// A saved edit invalidates the review even if the name and ID stayed the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionReview {
    pub connection: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// Changes with every saved edit. An editor that read an older one can't overwrite it.
    pub at: String,
    pub rows: Vec<Row>,
    pub routes: Vec<Route>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<Models>,
    /// The named workspace in use. It keeps one connection for all its work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
}

impl View {
    pub fn row(&self, source: &Source) -> Option<&Row> {
        self.rows.iter().find(|row| row.source == *source)
    }

    pub fn default_row(&self) -> Option<&Row> {
        self.rows.iter().find(|row| row.default)
    }

    pub fn checking(&self) -> bool {
        matches!(self.check, Some(Check::Running { .. }))
            || self.models.as_ref().is_some_and(|models| models.loading)
    }

    pub fn name_taken(&self, name: &str, except: Option<&Source>) -> bool {
        let name = name.trim().to_lowercase();
        self.rows
            .iter()
            .any(|row| Some(&row.source) != except && row.name.to_lowercase() == name)
    }

    /// The name, with a number when another account has it.
    pub fn free_name(&self, base: &str) -> String {
        let base: String = base.chars().take(NAME_LIMIT - 3).collect();
        let mut name = base.clone();
        let mut number = 1;
        while self.name_taken(&name, None) {
            number += 1;
            name = format!("{base} {number}");
        }
        name
    }

    /// The account that takes over when this one goes.
    pub fn next_default(&self, except: &Source) -> Option<&Row> {
        let others = self.rows.iter().filter(|row| row.source != *except);
        let usable =
            |row: &&Row| row.state.usable() && (row.service.is_none() || row.model.is_some());
        others.clone().find(usable)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    /// The saved connections and how far a check got.
    List,
    /// Saved once the service has listed its models with this key.
    Add {
        service: Service,
        name: String,
        #[serde(default)]
        address: String,
        key: SecretText,
        /// Geni uses it from then on.
        #[serde(default)]
        default: bool,
        /// It takes the place of this connection.
        #[serde(default)]
        instead_of: Option<String>,
    },
    /// A new key can belong to another account, so Geni starts a new workspace with it.
    Replace {
        at: String,
        id: String,
        key: SecretText,
    },
    Rename {
        at: String,
        id: String,
        name: String,
    },
    Use {
        at: String,
        source: Source,
    },
    Models {
        source: Source,
        #[serde(default)]
        refresh: bool,
    },
    Model {
        at: String,
        id: String,
        model: String,
    },
    /// None follows chat and planning again.
    Route {
        at: String,
        job: Job,
        #[serde(default)]
        to: Option<Choice>,
    },
    Remove {
        at: String,
        id: String,
        /// The next account when Geni uses this one.
        #[serde(default)]
        then: Option<Source>,
    },
    /// Forgets a key whose check still runs or failed.
    Dismiss,
}

impl Command {
    /// The version of the list that an edit was made on.
    pub fn revision(&self) -> Option<&str> {
        match self {
            Self::List | Self::Add { .. } | Self::Models { .. } | Self::Dismiss => None,
            Self::Replace { at, .. }
            | Self::Rename { at, .. }
            | Self::Use { at, .. }
            | Self::Model { at, .. }
            | Self::Route { at, .. }
            | Self::Remove { at, .. } => Some(at),
        }
    }

    /// Someone made this edit while their last one was on its way. It belongs
    /// to the list that came of that.
    pub fn follow(&mut self, before: &str, after: &str) {
        match self {
            Self::List | Self::Add { .. } | Self::Models { .. } | Self::Dismiss => {}
            Self::Replace { at, .. }
            | Self::Rename { at, .. }
            | Self::Use { at, .. }
            | Self::Model { at, .. }
            | Self::Route { at, .. }
            | Self::Remove { at, .. } => {
                if at == before {
                    after.clone_into(at);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub source: Source,
    #[serde(default)]
    pub model: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meeting_capture_accepts_older_requests_and_keeps_the_review() {
        use crate::Action;
        use serde_json::json;
        for live in [true, false] {
            let old = json!({"action":"start_meeting_capture", "id":7, "live":live});
            let request: Action = serde_json::from_value(old.clone()).unwrap();
            assert!(matches!(
                request,
                Action::StartMeetingCapture { review: None, .. }
            ));
            assert_eq!(serde_json::to_value(request).unwrap(), old);
        }
        let review = CaptionReview {
            connection: "one".into(),
            at: "v1".into(),
        };
        let action = Action::StartMeetingCapture {
            id: 7,
            live: true,
            review: Some(review.clone()),
        };
        let round: Action = serde_json::from_value(serde_json::to_value(action).unwrap()).unwrap();
        assert!(
            matches!(round, Action::StartMeetingCapture { review: Some(now), .. } if now == review)
        );
    }

    #[test]
    fn a_server_on_this_computer_is_told_apart_by_its_name() {
        for address in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234/v1",
            "https://localhost",
            "http://[::1]:8080/v1",
        ] {
            assert!(local(address), "{address}");
        }
        for address in [
            "http://localhost.example.com/v1",
            "https://openrouter.ai/api/v1",
            "localhost:11434",
            "http://",
        ] {
            assert!(!local(address), "{address}");
        }
        assert_eq!(host("https://openrouter.ai/api/v1"), Some("openrouter.ai"));
        assert_eq!(host("ftp://openrouter.ai"), None);
    }

    #[test]
    fn a_row_says_what_it_is_and_what_is_wrong() {
        let mut row = Row {
            source: Source::Connection("a".into()),
            name: "Work".into(),
            service: Some(Service::Claude),
            local: false,
            address: None,
            model: Some("claude-haiku-5-5".into()),
            state: State::Connected,
            default: true,
            spaces: Vec::new(),
        };
        assert_eq!(row.detail(), "API · claude-haiku-5-5");
        row.state = State::KeyRefused;
        assert_eq!(row.detail(), "API · Key turned down");
        row.state = State::Connected;
        row.model = None;
        row.local = true;
        row.address = Some("http://localhost:11434/v1".into());
        assert_eq!(row.detail(), "Local · localhost");
        row.service = None;
        assert_eq!(row.detail(), "ChatGPT · Signed in");
        row.state = State::SignedOut;
        assert_eq!(row.detail(), "ChatGPT · Signed out");
    }

    #[test]
    fn a_key_never_shows_in_a_log() {
        let command = Command::Add {
            service: Service::Kimi,
            name: "Work".into(),
            address: String::new(),
            key: SecretText("fixture-private-key".into()),
            default: false,
            instead_of: None,
        };
        assert!(!format!("{command:?}").contains("private-key"));
    }

    #[test]
    fn a_free_name_and_the_next_account_come_from_the_list() {
        let row = |id: &str, name: &str, state| Row {
            source: Source::Profile(id.into()),
            name: name.into(),
            service: None,
            local: false,
            address: None,
            model: None,
            state,
            default: id == "one",
            spaces: Vec::new(),
        };
        let view = View {
            at: "a".into(),
            rows: vec![
                row("one", "Claude", State::Connected),
                row("two", "claude 2", State::SignedOut),
                row("three", "Kimi", State::Limited),
            ],
            routes: Vec::new(),
            check: None,
            models: None,
            space: None,
        };
        assert_eq!(view.free_name("Claude"), "Claude 3");
        assert_eq!(view.free_name("Grok"), "Grok");
        let next = view.next_default(&Source::Profile("one".into()));
        assert_eq!(next.map(|row| row.name.as_str()), Some("Kimi"));
        assert!(
            view.next_default(&next.unwrap().source)
                .is_some_and(|row| row.default)
        );
    }
}
