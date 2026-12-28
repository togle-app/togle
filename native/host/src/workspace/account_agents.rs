//! Which terminal and conversations each account agent has. Its key is the
//! check with its CLI profile and folder, never a title. When the account that
//! the check reads turns out to be another one, the agent starts afresh, and
//! what it had stays with the account that it was for.

use super::Workspace;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use togle_session::{Provider, ScheduledJob, Service, source_links::SourceLink};

/// What was verified about the account that a check reads. It holds
/// fingerprints, never an address.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity {
    /// The linked account that the person picked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The account that the last verified check read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

impl Identity {
    /// Whether these are two accounts. Something that only one of them knows
    /// says nothing.
    pub fn differs(&self, other: &Self) -> bool {
        let both = |one: &Option<String>, two: &Option<String>| {
            one.is_some() && two.is_some() && one != two
        };
        both(&self.link, &other.link) || both(&self.account, &other.account)
    }

    /// Whether both know the same account.
    pub fn matches(&self, other: &Self) -> bool {
        let same = |one: &Option<String>, two: &Option<String>| one.is_some() && one == two;
        !self.differs(other)
            && (same(&self.link, &other.link) || same(&self.account, &other.account))
    }

    /// With what `other` has found out since.
    pub fn and(&self, other: &Self) -> Self {
        Self {
            link: other.link.clone().or_else(|| self.link.clone()),
            account: other.account.clone().or_else(|| self.account.clone()),
        }
    }
}

fn fingerprint(value: &str) -> String {
    let digest = Sha256::digest(value.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The history of an account that the check no longer reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Former {
    pub identity: Identity,
    pub session: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AccountAgent {
    /// The session of its terminal.
    pub session: u64,
    /// Its check.
    pub job: u64,
    #[serde(default)]
    pub identity: Identity,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<Former>,
    pub provider: Provider,
    /// The ID of the CLI profile.
    pub profile: String,
    /// Every conversation that it had, so that none of them shows up as one
    /// that someone else started.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<String>,
}

impl Workspace {
    pub(crate) fn account_agent(&self, key: &str) -> Option<&AccountAgent> {
        self.records.account_agents.get(key)
    }

    pub(crate) fn account_agents(&self) -> impl Iterator<Item = (&String, &AccountAgent)> {
        self.records.account_agents.iter()
    }

    pub(crate) fn keep_account_agent(&mut self, key: &str, agent: AccountAgent) -> Result<()> {
        if self.account_agent(key) == Some(&agent) {
            return Ok(());
        }
        let mut records = self.records.clone();
        records.account_agents.insert(key.to_owned(), agent);
        self.replace(records)
    }

    /// The profile is gone, and with it what its agents had.
    pub(crate) fn forget_account_agents(&mut self, provider: Provider, id: &str) -> Result<()> {
        let mut records = self.records.clone();
        records
            .account_agents
            .retain(|_, agent| agent.provider != provider || agent.profile != id);
        if records.account_agents.len() == self.records.account_agents.len() {
            return Ok(());
        }
        self.replace(records)
    }
}

impl Workspace {
    pub(crate) fn source_identity(&self, job: u64) -> Identity {
        let jobs = self.scheduled_jobs(super::now());
        let link = match jobs.source_links.get(&job) {
            Some(SourceLink::Bound { name }) => Some(fingerprint(name)),
            _ => None,
        };
        let account = self.records.bindings.get(&job);
        Identity {
            link,
            account: account.map(|binding| fingerprint(binding)),
        }
    }

    /// The check of an account with this number.
    pub(crate) fn check_job(&self, id: u64) -> Option<ScheduledJob> {
        let job = self.records.jobs.iter().find(|job| job.id == id)?;
        let job = self.display_job(job);
        // Togle reads GitHub itself, so no agent holds that account.
        let service = job.schedule.service;
        let agent = service.is_some_and(|service| service != Service::Github);
        let check = agent && job.schedule.meeting.is_none();
        check.then_some(job)
    }

    /// The checks whose time has come.
    pub(crate) fn due_checks(&self, at: i64) -> Vec<ScheduledJob> {
        let due = |job: &&ScheduledJob| {
            job.enabled
                && job.next_at.is_some_and(|when| when <= at)
                && !job.latest.as_ref().is_some_and(|run| run.state.active())
        };
        let jobs = self.records.jobs.iter().filter(due);
        let jobs = jobs.filter_map(|job| self.check_job(job.id));
        jobs.collect()
    }
}
