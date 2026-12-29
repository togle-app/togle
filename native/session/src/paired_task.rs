//! Host-to-host assignment requests. Only an authenticated response to
//! a fresh pickup or recovery may reveal the task body.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub team: String,
    pub attempt: String,
    pub revision: u64,
    pub goal: String,
    pub work: String,
    pub lead_level: u8,
    pub worker_level: u8,
    pub lead: u64,
    pub worker: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Offer,
    Pickup,
    Recover,
    Confirm,
    Status,
    Complete,
    Revoke,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Pending,
    Offered,
    Picked,
    Confirmed,
    Completed,
    Revoked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub nonce: String,
    pub scope: Scope,
    pub phase: Phase,
    // Only the worker's final result travels in a request.
    pub result: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub work: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<crate::teams::Member>,
    pub stage: Stage,
    pub count: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Report {
    pub fn valid(&self) -> bool {
        crate::collab::own_id(&self.work)
            && self.count == u8::from(self.stage == Stage::Completed)
            && self
                .text
                .as_deref()
                .is_none_or(|t| crate::collab::check(t).is_ok())
    }
}
