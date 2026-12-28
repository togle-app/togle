//! Which account of an app each check reads, as the person chose it. Nothing
//! here goes into a log or a notice. The window on this computer gets the names
//! and keys that stand for the accounts.

use crate::{save, services};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use togle_session::source_links::{CHANGED, LinkChoice, SourceLink};

const FILE: &str = "source-links.json";
const UNREADABLE: &str =
    "Togle can’t read which account this check uses. Restore source-links.json or remove it.";

/// One account of an app, as its catalog or a read of it names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Account {
    /// What a call names the account by. Empty when the app has one only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub address: String,
    /// What the person recognizes.
    pub name: String,
    /// The ID under which checks verify this account.
    pub tenant: String,
}

impl Account {
    /// Whether this is still the same account behind the same connection.
    pub fn is(&self, other: &Self) -> bool {
        (&self.link, &self.profile, &self.address) == (&other.link, &other.profile, &other.address)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Entry {
    /// The profile and service of the job. A choice never carries over.
    owner: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bound: Option<Account>,
    /// The accounts that wait for the person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    offered: Vec<Account>,
    /// The servers of the profile that a verified check called.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    servers: Vec<String>,
}

pub(crate) struct Links(PathBuf);

impl Links {
    pub fn new(data: &Path) -> Self {
        Self(data.join(FILE))
    }

    fn read(&self) -> Result<BTreeMap<u64, Entry>> {
        let bytes = match save::waiting(&self.0) {
            Some(bytes) => bytes?,
            None => match std::fs::read(&self.0) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
                Err(_) => anyhow::bail!(UNREADABLE),
            },
        };
        serde_json::from_slice(&bytes).context(UNREADABLE)
    }

    fn change(&self, job: u64, owner: &str, change: impl FnOnce(&mut Entry)) -> Result<()> {
        let mut entries = self.read()?;
        let entry = entries.entry(job).or_default();
        if entry.owner != owner {
            *entry = Entry {
                owner: owner.into(),
                ..Entry::default()
            };
        }
        change(entry);
        save::bytes(&self.0, serde_json::to_vec(&entries)?)
    }

    fn entry(&self, job: u64, owner: &str) -> Result<Option<Entry>> {
        Ok(self
            .read()?
            .remove(&job)
            .filter(|entry| entry.owner == owner))
    }

    /// The servers of the profile that a verified check of this job called.
    pub fn servers(&self, job: u64, owner: &str) -> Result<Vec<String>> {
        let entry = self.entry(job, owner)?;
        Ok(entry.map(|entry| entry.servers).unwrap_or_default())
    }

    /// Notes the servers that a verified check read through.
    pub fn keep_servers(&self, job: u64, owner: &str, servers: &[String]) -> Result<()> {
        self.change(job, owner, |entry| {
            entry.servers = servers.to_vec();
            entry.offered.clear();
        })
    }

    /// Takes back a question that no longer applies, because the check reads
    /// through a server.
    pub fn withdraw(&self, job: u64, owner: &str) -> Result<()> {
        let asked = self.entry(job, owner)?;
        if asked.is_some_and(|entry| !entry.offered.is_empty()) {
            self.change(job, owner, |entry| entry.offered.clear())?;
        }
        Ok(())
    }

    pub fn bound(&self, job: u64, owner: &str) -> Result<Option<Account>> {
        Ok(self.entry(job, owner)?.and_then(|entry| entry.bound))
    }

    pub fn bind(&self, job: u64, owner: &str, account: Account) -> Result<()> {
        self.change(job, owner, |entry| {
            entry.bound = Some(account);
            entry.offered.clear();
        })
    }

    /// Waits for the person. An account that was chosen before stays noted, so
    /// that it counts again when it comes back.
    pub fn offer(&self, job: u64, owner: &str, accounts: Vec<Account>) -> Result<()> {
        self.change(job, owner, |entry| entry.offered = accounts)
    }

    /// Takes the person's choice from the list that they saw. `accept` makes
    /// room for the account before the choice is kept.
    pub fn choose(
        &self,
        job: u64,
        owner: &str,
        offer: &str,
        key: &str,
        accept: impl FnOnce(&Account) -> Result<()>,
    ) -> Result<()> {
        let entry = self.entry(job, owner)?.context(CHANGED)?;
        ensure!(
            !entry.offered.is_empty() && offer == offer_of(job, &entry.offered),
            CHANGED
        );
        let account = entry
            .offered
            .iter()
            .find(|account| key == key_of(job, account))
            .context(CHANGED)?
            .clone();
        accept(&account)?;
        self.bind(job, owner, account)
    }

    /// What the window shows for one job.
    pub fn state(&self, job: u64, owner: &str) -> Result<Option<SourceLink>> {
        Ok(self.entry(job, owner)?.and_then(|entry| state(job, &entry)))
    }

    /// What the window shows for each of these jobs, which are all there are.
    /// The choice of a check that was removed goes with it.
    pub fn states(&self, jobs: &[(u64, String)]) -> Result<BTreeMap<u64, SourceLink>> {
        let mut entries = self.read()?;
        let before = entries.len();
        entries.retain(|job, _| jobs.iter().any(|(there, _)| there == job));
        if entries.len() != before {
            save::bytes(&self.0, serde_json::to_vec(&entries)?)?;
        }
        Ok(jobs
            .iter()
            .filter_map(|(job, owner)| {
                let entry = entries.get(job).filter(|entry| &entry.owner == owner)?;
                Some((*job, state(*job, entry)?))
            })
            .collect())
    }
}

fn state(job: u64, entry: &Entry) -> Option<SourceLink> {
    if entry.offered.is_empty() {
        let bound = entry.bound.as_ref()?;
        return Some(SourceLink::Bound {
            name: bound.name.clone(),
        });
    }
    let offer = offer_of(job, &entry.offered);
    let choices = entry
        .offered
        .iter()
        .map(|account| LinkChoice {
            key: key_of(job, account),
            name: account.name.clone(),
        })
        .collect();
    Some(match entry.bound {
        Some(_) => SourceLink::Changed { offer, choices },
        None => SourceLink::Choose { offer, choices },
    })
}

/// Stands for an account without saying an ID of the service.
fn key_of(job: u64, account: &Account) -> String {
    let parts = serde_json::json!([job, account.link, account.profile, account.address]);
    let mut key = services::digest("source-link", &parts.to_string());
    key.truncate(32);
    key
}

fn offer_of(job: u64, accounts: &[Account]) -> String {
    let keys: Vec<_> = accounts
        .iter()
        .map(|account| key_of(job, account))
        .collect();
    let mut offer = services::digest("source-link-offer", &keys.join(" "));
    offer.truncate(32);
    offer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(link: &str, address: &str) -> Account {
        Account {
            link: link.into(),
            profile: format!("profile-{link}"),
            address: address.into(),
            name: address.into(),
            tenant: format!("app-{link}"),
        }
    }

    #[test]
    fn only_a_choice_from_the_list_that_was_shown_counts() {
        let data = tempfile::tempdir().unwrap();
        let links = Links::new(data.path());
        let jobs = [(7, "work|email".to_owned())];
        assert!(links.states(&jobs).unwrap().is_empty());
        let both = vec![
            account("link-a", "ada@example.org"),
            account("link-b", "bo@example.org"),
        ];
        links.offer(7, "work|email", both.clone()).unwrap();
        let SourceLink::Choose { offer, choices } =
            links.states(&jobs).unwrap().remove(&7).unwrap()
        else {
            panic!("The person picks");
        };
        let names: Vec<_> = choices.iter().map(|choice| choice.name.as_str()).collect();
        assert_eq!(names, ["ada@example.org", "bo@example.org"]);
        // Nothing that the window gets is an ID of the service.
        let shown = serde_json::to_string(&(&offer, &choices)).unwrap();
        assert!(
            !shown.contains("link-") && !shown.contains("profile-"),
            "{shown}"
        );
        let choose = |owner: &str, offer: &str, key: &str| {
            let mut chosen = None;
            let done = links.choose(7, owner, offer, key, |account| {
                chosen = Some(account.clone());
                Ok(())
            });
            done.map(|()| chosen.unwrap())
        };
        for (offer, key) in [("old", choices[0].key.as_str()), (offer.as_str(), "other")] {
            let error = choose("work|email", offer, key).unwrap_err();
            assert_eq!(error.to_string(), CHANGED);
        }
        let key = &choices[1].key;
        // The job of another profile or service starts without a choice.
        assert!(choose("other|email", &offer, key).is_err());
        assert_eq!(choose("work|email", &offer, key).unwrap(), both[1]);
        assert!(choose("work|email", &offer, key).is_err());
        assert_eq!(links.bound(7, "work|email").unwrap(), Some(both[1].clone()));
        assert!(links.bound(7, "other|email").unwrap().is_none());
        assert_eq!(
            links.states(&jobs).unwrap()[&7],
            SourceLink::Bound {
                name: "bo@example.org".into()
            }
        );
        // Another list after it says that the account changed.
        links.offer(7, "work|email", both[..1].to_vec()).unwrap();
        assert!(matches!(
            links.states(&jobs).unwrap()[&7],
            SourceLink::Changed { .. }
        ));
        // A removed check takes its choice with it.
        assert!(links.states(&[]).unwrap().is_empty());
        assert!(links.bound(7, "work|email").unwrap().is_none());
        std::fs::write(data.path().join(FILE), b"{").unwrap();
        assert!(links.bound(7, "work|email").is_err());
    }
}
