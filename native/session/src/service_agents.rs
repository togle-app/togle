//! Reviewed setup for a read-only Inbox or calendar agent. The host owns the
//! project, CLI installation, account, cadence and the service connection.
//! The reply contains display values only. Clients return an opaque offer.
use crate::{
    Provider, Service,
    github::{GithubCli, is_repository},
    group_reports::Page,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const LIMIT: usize = 500;
pub const REVIEW_SECONDS: i64 = 300;
/// "Work" in "Email · Work · Codex". Someone can give an agent a title of
/// its own, and then that title names it.
pub fn account(title: &str, service: Option<Service>) -> String {
    let parts = title.split(" · ").map(str::trim);
    let mut parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    let service = service.map(Service::label);
    while parts.len() > 1 && parts.first().copied() == service {
        parts.remove(0);
    }
    let provider = |name: &str| {
        Provider::WORKERS
            .iter()
            .any(|provider| provider.label() == name)
    };
    if parts.len() > 1 && parts.last().is_some_and(|name| provider(name)) {
        parts.pop();
    }
    parts.join(" · ")
}

/// The title of the scheduled briefing of an account.
pub fn brief_title(account: &str) -> String {
    format!("{account} morning brief")
}

pub fn page(service: Service) -> Page {
    match service {
        Service::Calendar => Page::Meetings,
        _ => Page::Inbox,
    }
}
pub fn cadence(service: Service) -> &'static str {
    match service {
        Service::Calendar => "Every 30 minutes",
        _ => "Weekdays at 09:00",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Schedule,
    CheckOnce,
    Pause,
    Resume,
    /// Ends the checks. The connection, the last report and the chat stay.
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmation {
    pub issued: i64,
    pub offer: String,
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub service: Service,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<Confirmation>,
}

fn key(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}
fn tool(value: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
    !value.is_empty() && value.len() <= 64 && value.bytes().all(plain)
}
fn label(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}

impl Request {
    pub fn review(service: Service) -> Self {
        Self {
            service,
            confirm: None,
        }
    }
    pub fn valid(&self) -> bool {
        self.confirm
            .as_ref()
            .is_none_or(|item| item.issued > 0 && key(&item.offer))
    }
    pub fn accepts(&self, response: &Response) -> bool {
        match response {
            Response::Options(report) => {
                self.confirm.is_none() && report.service == self.service && report.valid()
            }
            Response::Accepted(change) => self
                .confirm
                .as_ref()
                .is_some_and(|item| item.change == *change),
            _ => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Available,
    Checking,
    Scheduled,
    Paused,
    NeedsAccess,
    Reauthorize,
    ManagedElsewhere,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Candidate {
    pub key: String,
    pub offer: String,
    pub name: String,
    /// The share of its plan that is left, in percent. None while it is not
    /// known, or for a device that may not see the usage of the computer.
    pub remaining: Option<u16>,
    pub ready: bool,
    pub state: State,
    /// The schedule whose checks the reader may end, as `CheckStatus` names
    /// it. A host that can't end them this way does not say it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<u64>,
    /// The schedule that this agent already has for the service, whoever set
    /// it up. An older host names only the one in `checks`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<u64>,
    /// The repository that this choice reads through the GitHub CLI of the
    /// computer. Every other choice uses the MCP connections of the profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github: Option<String>,
}
impl Candidate {
    /// The name of a choice that reads through GitHub CLI. It says so by
    /// itself, because an older reader knows nothing of `github`.
    pub fn through_github(profile: &str, repository: &str) -> String {
        format!("{profile} · GitHub CLI · {repository}")
    }
    /// The name of the profile alone.
    pub fn profile(&self) -> &str {
        let Some(repository) = &self.github else {
            return &self.name;
        };
        let end = Self::through_github("", repository);
        self.name.strip_suffix(&end).unwrap_or(&self.name)
    }
    pub fn allows(&self, change: Change) -> bool {
        use Change::*;
        use State::*;
        match change {
            Pause => self.state == Scheduled,
            Resume => self.ready && self.state == Paused,
            Schedule => self.ready && matches!(self.state, Available | NeedsAccess | Reauthorize),
            CheckOnce => {
                self.ready
                    && matches!(
                        self.state,
                        Available | Paused | NeedsAccess | Reauthorize | Scheduled
                    )
            }
            Remove => self.checks.is_some() && !matches!(self.state, Checking | ManagedElsewhere),
        }
    }
    /// What someone can do with the schedule, beside a check of its own.
    pub fn offers(&self) -> Change {
        match self.state {
            State::Scheduled => Change::Pause,
            State::Paused => Change::Resume,
            _ => Change::Schedule,
        }
    }
    pub fn primary(&self) -> Option<Change> {
        let action = self.offers();
        self.allows(action).then_some(action)
    }
    /// Whether the offer is about this schedule.
    pub fn is_for(&self, job: u64) -> bool {
        self.job.or(self.checks) == Some(job)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub service: Service,
    pub issued: i64,
    pub folder: String,
    pub timezone: String,
    pub reading: bool,
    pub choices: Vec<Candidate>,
    /// What the computer leaves of a plan, in percent. A host that does not
    /// say it keeps ten.
    #[serde(default = "least_reserve")]
    pub reserve: u16,
    /// The only MCP tools that the agent gets. An older host does not limit
    /// it and says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// Whether the check can go through the GitHub CLI of this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<GithubCli>,
}

fn least_reserve() -> u16 {
    crate::checks::RESERVE
}

impl Report {
    pub fn valid(&self) -> bool {
        let mut workers = BTreeSet::new();
        let mut offers = BTreeSet::new();
        self.issued > 0
            && label(&self.folder)
            && label(&self.timezone)
            && self.timezone.len() <= 100
            && self
                .timezone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'-' | b'_'))
            && self.choices.len() <= LIMIT
            && self.tools.iter().flatten().all(|name| tool(name))
            && self.tools.as_ref().is_none_or(|tools| tools.len() <= 64)
            && self.choices.iter().all(|c| {
                key(&c.key)
                    && workers.insert(&c.key)
                    && key(&c.offer)
                    && offers.insert(&c.offer)
                    && label(&c.name)
                    && c.github
                        .as_ref()
                        .is_none_or(|name| self.service == Service::Github && is_repository(name))
                    && c.remaining
                        .is_none_or(|p| p <= 100 && (!c.ready || p > crate::checks::LEAST_RESERVE))
                    && !(c.ready && self.reading)
            })
    }

    /// What a device sees that may not see the usage of the computer.
    pub fn without_usage(mut self) -> Self {
        for choice in &mut self.choices {
            choice.remaining = None;
        }
        self
    }

    pub fn confirm(&self, offer: &str, change: Change) -> Option<Request> {
        self.choices
            .iter()
            .any(|c| c.offer == offer && c.allows(change))
            .then(|| Request {
                service: self.service,
                confirm: Some(Confirmation {
                    offer: offer.into(),
                    issued: self.issued,
                    change,
                }),
            })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "result", content = "data", rename_all = "snake_case")]
pub enum Response {
    Options(Report),
    Accepted(Change),
    Denied,
    Changed,
    Unavailable,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn a_review_cannot_supply_a_command_or_choose_a_folder() {
        let request = json!({"service":"email","confirm":{"offer":"a".repeat(64),"issued":10,"change":"schedule"}});
        let review: Request = serde_json::from_value(request.clone()).unwrap();
        assert!(review.valid());
        assert!(!review.accepts(&Response::Accepted(Change::Resume)));
        assert!(!Request::review(Service::Calendar).accepts(&Response::Accepted(Change::Schedule)));
        for field in [
            "profile",
            "folder",
            "command",
            "device",
            "instructions",
            "account",
            "time",
            "tools",
            "github",
            "repository",
        ] {
            let mut data = request.clone();
            data["confirm"][field] = json!("forged");
            assert!(serde_json::from_value::<Request>(data).is_err());
            let mut data = request.clone();
            data[field] = json!("forged");
            assert!(serde_json::from_value::<Request>(data).is_err());
        }
    }
    #[test]
    fn changed_allowance_can_stop_a_check_but_cannot_prevent_pausing() {
        let mut c = Candidate {
            key: "a".repeat(64),
            offer: "b".repeat(64),
            name: "Work".into(),
            remaining: None,
            ready: false,
            state: State::Scheduled,
            checks: None,
            job: None,
            github: None,
        };
        assert!(c.allows(Change::Pause));
        // Only a host that names the schedule can end its checks.
        assert!(!c.allows(Change::Remove));
        c.checks = Some(4);
        assert!(c.allows(Change::Remove));
        c.state = State::Checking;
        assert!(!c.allows(Change::Remove));
        assert!(!c.allows(Change::CheckOnce));
        c.state = State::Reauthorize;
        c.ready = true;
        assert_eq!(c.primary(), Some(Change::Schedule));
        assert!(c.allows(Change::CheckOnce));
        assert!(!c.allows(Change::Resume));
        c.state = State::ManagedElsewhere;
        assert!(c.primary().is_none());
        c.ready = true;
        assert!(!c.allows(Change::CheckOnce) && !c.allows(Change::Remove));
    }

    /// An older host answers without the new part, and an older client reads
    /// past it.
    #[test]
    fn an_older_host_ends_no_checks() {
        let row = json!({"key":"a".repeat(64),"offer":"b".repeat(64),"name":"Work",
            "remaining":50,"ready":true,"state":"scheduled"});
        let old: Candidate = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(old.checks, None);
        assert!(!old.allows(Change::Remove));
        assert_eq!(serde_json::to_value(&old).unwrap(), row);
    }
}
