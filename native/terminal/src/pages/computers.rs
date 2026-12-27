//! The computers of a person and the agents that run on them, the way Today
//! and Devices show them. The window and the phone fill in what they know.
use super::accounts::account;
use crate::{
    ui::{
        AgentMark, SessionStatus, Symbol, account_badge, provider_for, schedule::repeat_label,
        title_without_provider,
    },
    view::State,
};
use togle_session::{Repeat, Service, group_reports::Status};

/// A session, on whichever computer it runs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    Local(u64),
    Paired { device: String, key: String },
}

impl Place {
    pub fn paired(device: &str, session: u64) -> Self {
        Self::Paired {
            device: device.into(),
            key: session.to_string(),
        }
    }

    /// What a page calls it.
    pub fn name(&self) -> String {
        match self {
            Self::Local(id) => id.to_string(),
            Self::Paired { device, key } => format!("{device}/{key}"),
        }
    }
}

pub struct Agent {
    pub place: Place,
    pub title: String,
    pub mark: Option<AgentMark>,
    /// Its maker, such as Codex.
    pub maker: String,
    pub account: Option<String>,
    pub state: State,
    /// Someone put it away, so it asks for nothing.
    pub archived: bool,
    /// Togle can read what it says.
    pub reads: bool,
}

/// What another computer reports about one of its sessions.
pub struct Reported<'a> {
    pub device: &'a str,
    pub key: &'a str,
    /// Its agent in the words of that computer, such as "codex".
    pub agent: &'a str,
    pub title: &'a str,
    pub account: Option<&'a str>,
    pub status: SessionStatus,
    pub archived: bool,
    pub reads: bool,
}

impl Agent {
    /// It asks its person something.
    pub fn asks(&self) -> bool {
        self.state == State::Waiting && !self.archived
    }

    /// It works or waits, so it needs its computer now.
    pub fn active(&self) -> bool {
        matches!(
            self.state,
            State::Working | State::Waiting | State::Watching
        )
    }

    pub fn reported(row: Reported<'_>) -> Self {
        let provider = provider_for(row.agent);
        let title = title_without_provider(row.title, provider).to_owned();
        Self {
            place: Place::Paired {
                device: row.device.into(),
                key: row.key.into(),
            },
            mark: AgentMark::reported(row.agent),
            maker: match provider {
                Some(provider) => provider.label().to_owned(),
                None if row.agent.trim().is_empty() => "The agent".into(),
                None => row.agent.to_owned(),
            },
            account: account_badge(row.account, &title, provider).map(str::to_owned),
            state: state(row.status),
            archived: row.archived,
            reads: row.reads,
            title,
        }
    }
}

/// Only the agent itself says that a result is ready. One that is quiet has
/// nothing to review.
pub fn state(status: SessionStatus) -> State {
    match status {
        SessionStatus::Waiting | SessionStatus::Failed => State::Waiting,
        SessionStatus::Working => State::Working,
        SessionStatus::Watching => State::Watching,
        SessionStatus::Ready => State::Ready,
        SessionStatus::Idle | SessionStatus::Stopped | SessionStatus::Offline => State::Idle,
    }
}

/// Those that wait come first. Among the same state each one keeps its place.
pub fn ordered(mut agents: Vec<Agent>) -> Vec<Agent> {
    let rank = |state| match state {
        State::Waiting => 0,
        State::Working | State::Watching => 1,
        _ => 2,
    };
    agents.sort_by(|a, b| {
        let key = |agent: &Agent| (rank(agent.state), agent.place.clone());
        key(a).cmp(&key(b))
    });
    agents
}

/// "Work Email" for the agent "Email · Work". Someone can give an agent a
/// title of its own, and then that title names it.
pub fn reached(service: Service, title: &str) -> String {
    let name = title
        .strip_prefix(service.label())
        .and_then(|rest| rest.strip_prefix(" · "))
        .map(|rest| account(rest, None))
        .filter(|name| !name.is_empty());
    name.map_or_else(
        || title.to_owned(),
        |name| format!("{name} {}", service.label()),
    )
}

/// When scheduled work starts, such as "Weekdays · 8:30 AM".
pub fn routine(repeat: Repeat, time: &str) -> String {
    let label = repeat_label(repeat);
    if repeat == Repeat::Every30Minutes {
        return label.into();
    }
    let time = chrono::NaiveTime::parse_from_str(time, "%H:%M").map_or_else(
        |_| time.to_owned(),
        |time| time.format("%-I:%M %p").to_string(),
    );
    format!("{label} · {time}")
}

pub struct Computer {
    /// None is the one that shows the page.
    pub device: Option<String>,
    pub name: String,
    /// Such as "Windows 11". Of another computer only its kind is known.
    pub system: String,
    pub server: bool,
    pub online: bool,
    /// It has not answered yet, so nobody knows whether it is online.
    pub connects: bool,
    /// The accounts that its agents read.
    pub accounts: Vec<(Service, String)>,
    /// When its scheduled work starts.
    pub routines: Vec<String>,
    pub agents: Vec<Agent>,
}

impl Computer {
    pub fn symbol(&self) -> Symbol {
        if self.server {
            Symbol::Server
        } else {
            Symbol::Monitor
        }
    }

    /// What a page calls it.
    pub fn key(&self) -> String {
        self.device.clone().unwrap_or_default()
    }

    pub fn active(&self) -> usize {
        let agents = self.agents.iter();
        agents.filter(|agent| agent.active()).count()
    }
}

/// What a paired computer is in the group.
pub fn kind(server: bool) -> &'static str {
    if server { "Server" } else { "Linked computer" }
}

/// What a computer has when it says no more than that.
pub fn unnamed_accounts(services: Status) -> Vec<(Service, String)> {
    let inbox = services.inbox.map(|_| (Service::Email, "Inbox"));
    let calendar = services.calendar.then_some((Service::Calendar, "Calendar"));
    let rows = inbox.into_iter().chain(calendar);
    rows.map(|(service, words)| (service, words.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn those_that_wait_come_first_and_the_others_keep_their_places() {
        let agent = |id, state| Agent {
            place: Place::Local(id),
            title: String::new(),
            mark: None,
            maker: String::new(),
            account: None,
            state,
            archived: false,
            reads: true,
        };
        let rows = ordered(vec![
            agent(12, State::Idle),
            agent(5, State::Ready),
            agent(9, State::Working),
            agent(3, State::Working),
            agent(7, State::Watching),
            agent(20, State::Waiting),
        ]);
        let ids: Vec<_> = rows.iter().map(|row| row.place.name()).collect();
        assert_eq!(ids, ["20", "3", "7", "9", "5", "12"]);
    }

    #[test]
    fn a_reported_agent_has_its_maker_and_no_name_twice() {
        let row = |agent, title, status| {
            Agent::reported(Reported {
                device: "vps",
                key: "9",
                agent,
                title,
                account: Some("Work"),
                status,
                archived: false,
                reads: true,
            })
        };
        let agent = row("codex", "Export · Codex", SessionStatus::Ready);
        assert_eq!((&*agent.title, &*agent.maker), ("Export", "Codex"));
        assert_eq!(agent.account.as_deref(), Some("Work"));
        assert!(agent.state == State::Ready && !agent.active());
        assert_eq!(agent.place.name(), "vps/9");
        assert!(row("codex", "Export", SessionStatus::Idle).state == State::Idle);
        // A command of a turn that is over needs the computer, and nobody.
        let left = row("codex", "Export", SessionStatus::Watching);
        assert!(left.state == State::Watching && left.active());
        assert_eq!(
            (left.state.name(), State::Waiting.name()),
            ("Waiting", "Needs input")
        );
        assert_eq!(row(" ", "Export", SessionStatus::Idle).maker, "The agent");
    }

    #[test]
    fn a_computer_names_what_it_has_without_its_accounts() {
        let words = |inbox, calendar| {
            let rows = unnamed_accounts(Status { inbox, calendar }).into_iter();
            rows.map(|(_, words)| words).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(words(Some(0), true), "Inbox Calendar");
        assert_eq!(words(None, false), "");
    }

    #[test]
    fn an_account_is_named_before_its_service() {
        for (service, title, words) in [
            (Service::Email, "Email · Work", "Work Email"),
            (Service::Email, "Email · Work · Codex", "Work Email"),
            (Service::Calendar, "Calendar · Home", "Home Calendar"),
            // Someone gave it a title of their own.
            (Service::Slack, "Launch channel", "Launch channel"),
            (Service::Jira, "Jira · ", "Jira · "),
        ] {
            assert_eq!(reached(service, title), words);
        }
    }

    #[test]
    fn a_routine_says_when_it_starts() {
        assert_eq!(routine(Repeat::Weekdays, "08:30"), "Weekdays · 8:30 AM");
        assert_eq!(routine(Repeat::Daily, "16:05"), "Daily · 4:05 PM");
        assert_eq!(routine(Repeat::Every30Minutes, "08:00"), "Every 30 minutes");
    }
}
