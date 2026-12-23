//! Reviewed setup for a read-only Inbox or calendar agent. The host owns the
//! project, CLI installation, account, cadence and the service connection.
//! The reply contains display values only. Clients return an opaque offer.
use crate::{Service, group_reports::Page};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const LIMIT: usize = 60;
pub const REVIEW_SECONDS: i64 = 300;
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
    pub remaining: Option<u16>,
    pub ready: bool,
    pub state: State,
}
impl Candidate {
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
        }
    }
    pub fn primary(&self) -> Option<Change> {
        let action = match self.state {
            State::Scheduled => Change::Pause,
            State::Paused => Change::Resume,
            _ => Change::Schedule,
        };
        self.allows(action).then_some(action)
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
            && self.choices.iter().all(|c| {
                key(&c.key)
                    && workers.insert(&c.key)
                    && key(&c.offer)
                    && offers.insert(&c.offer)
                    && label(&c.name)
                    && c.remaining.is_none_or(|p| p <= 100)
                    && (!c.ready
                        || (!self.reading
                            && c.remaining
                                .is_some_and(|p| p > crate::checks::LEAST_RESERVE)))
            })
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
        };
        assert!(c.allows(Change::Pause));
        assert!(!c.allows(Change::CheckOnce));
        c.state = State::Reauthorize;
        c.ready = true;
        assert_eq!(c.primary(), Some(Change::Schedule));
        assert!(c.allows(Change::CheckOnce));
        assert!(!c.allows(Change::Resume));
        c.state = State::ManagedElsewhere;
        assert!(c.primary().is_none());
        c.ready = true;
        assert!(!c.allows(Change::CheckOnce));
    }
}
