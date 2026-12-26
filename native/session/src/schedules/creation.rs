//! The selected computer owns the project, profile and time zone. A phone
//! supplies only reviewed instructions, a local date/time and an opaque
//! worker key tied to the exact installation and account it just saw.
use super::{Outcome, Repeat};
use crate::checks::{RESERVE, Worker};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const WORKER_LIMIT: usize = 500;
pub const TITLE_BYTES: usize = 180;
pub const INSTRUCTION_BYTES: usize = 12_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Setup {
    pub grant: String,
    pub folder: String,
    pub timezone: String,
    pub day: String,
    pub time: String,
    pub reading: bool,
    /// Offer an active allowance check only for an eligible idle account.
    /// Older hosts keep serving passive task snapshots.
    #[serde(default)]
    pub can_refresh: bool,
    pub workers: Vec<Worker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub managed: Vec<super::ScheduleRef>,
    /// What Geni leaves of a plan on this computer, in percent.
    #[serde(default = "usual_reserve")]
    pub reserve: u16,
}

fn usual_reserve() -> u16 {
    RESERVE
}

pub(super) fn token(key: &str, length: usize) -> bool {
    key.len() == length && key.bytes().all(|b| b.is_ascii_hexdigit())
}
fn plain(value: &str, limit: usize) -> bool {
    !value.trim().is_empty() && value.len() <= limit && !value.chars().any(char::is_control)
}
fn date(value: &str) -> bool {
    value.len() == 10
        && value.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
        && ("01"..="12").contains(&&value[5..7])
        && ("01"..="31").contains(&&value[8..10])
}
pub(super) fn valid_zone(zone: &str) -> bool {
    !zone.is_empty()
        && zone.len() <= 100
        && zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
}
pub(super) fn valid_time(value: &str) -> bool {
    value.len() == 5
        && value.split_once(':').is_some_and(|(hour, minute)| {
            hour.len() == 2
                && minute.len() == 2
                && hour
                    .bytes()
                    .chain(minute.bytes())
                    .all(|b| b.is_ascii_digit())
                && hour < "24"
                && minute < "60"
        })
}
impl Setup {
    pub fn valid(&self) -> bool {
        let mut keys = BTreeSet::new();
        let mut jobs = BTreeSet::new();
        self.managed.len() <= super::JOB_LIMIT
            && self
                .managed
                .iter()
                .all(|job| job.valid() && jobs.insert(job.id))
            && token(&self.grant, 32)
            && plain(&self.folder, 256)
            && valid_zone(&self.timezone)
            && date(&self.day)
            && valid_time(&self.time)
            && self.workers.len() <= WORKER_LIMIT
            && self.workers.iter().all(|worker| {
                token(&worker.key, 64)
                    && keys.insert(&worker.key)
                    && plain(&worker.name, 256)
                    && worker.remaining.is_none_or(|percent| {
                        percent <= 100 && (!worker.automatic || percent > self.reserve)
                    })
            })
    }

    /// What a device sees that may not see the usage of the computer.
    pub fn without_usage(mut self) -> Self {
        for worker in &mut self.workers {
            worker.remaining = None;
        }
        self
    }
}

/// No profile ID, executable, arbitrary path, service or meeting field
/// is accepted from the phone. Re-check the offer before consuming a receipt.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Create {
    pub grant: String,
    pub worker: String,
    pub title: String,
    pub instructions: String,
    pub first_day: String,
    pub time: String,
    pub timezone: String,
    pub repeat: Repeat,
}
impl Create {
    pub fn validate(&self) -> Result<(), Outcome> {
        if token(&self.grant, 32)
            && token(&self.worker, 64)
            && plain(&self.title, TITLE_BYTES)
            && self.title.trim() == self.title
            && !self.instructions.is_empty()
            && self.instructions.trim() == self.instructions
            && self.instructions.len() <= INSTRUCTION_BYTES
            && self
                .instructions
                .chars()
                .all(|c| !c.is_control() || matches!(c, '\n' | '\t'))
            && matches!(
                self.repeat,
                Repeat::Once | Repeat::Weekdays | Repeat::Daily | Repeat::Weekly
            )
            && date(&self.first_day)
            && valid_time(&self.time)
            && valid_zone(&self.timezone)
        {
            Ok(())
        } else {
            Err(Outcome::Invalid)
        }
    }
    pub fn check(&self, setup: &Setup) -> Result<(), Outcome> {
        self.validate()?;
        if self.grant != setup.grant {
            return Err(Outcome::Denied);
        }
        if self.timezone != setup.timezone || !setup.valid() {
            return Err(Outcome::Changed);
        }
        let worker = setup
            .workers
            .iter()
            .find(|w| w.key == self.worker)
            .ok_or(Outcome::Changed)?;
        if setup.reading || !worker.automatic {
            return Err(Outcome::Capacity);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_computer_must_still_offer_the_same_subscription_in_the_same_project() {
        let mut setup = Setup {
            managed: vec![],
            reserve: RESERVE,
            grant: "b".repeat(32),
            folder: "Project".into(),
            timezone: "UTC".into(),
            day: "2040-01-01".into(),
            time: "17:30".into(),
            reading: false,
            can_refresh: false,
            workers: vec![Worker {
                key: "c".repeat(64),
                name: "Work · Codex".into(),
                automatic: true,
                remaining: Some(64),
            }],
        };
        let mut request = Create {
            grant: setup.grant.clone(),
            worker: setup.workers[0].key.clone(),
            title: "Weekly summary".into(),
            instructions: "Read the test report.\nSummarize the open items.".into(),
            first_day: setup.day.clone(),
            time: setup.time.clone(),
            timezone: "UTC".into(),
            repeat: Repeat::Weekdays,
        };
        assert!(request.check(&setup).is_ok());
        for field in [
            "folder",
            "profile",
            "command",
            "meeting",
            "service",
            "automatic",
        ] {
            let mut raw = serde_json::to_value(&request).unwrap();
            raw[field] = true.into();
            assert!(serde_json::from_value::<Create>(raw).is_err());
        }
        let original = request.clone();
        for day in [
            "xxx",
            "2041-00-01",
            "2040-01-00",
            "é2041-1-02",
            "2041-12-32",
        ] {
            request.first_day = day.into();
            assert!(request.validate().is_err());
        }
        request = original;
        request.repeat = Repeat::Every30Minutes;
        assert_eq!(request.validate(), Err(Outcome::Invalid));
        request.repeat = Repeat::Once;
        setup.reading = true;
        assert_eq!(request.check(&setup), Err(Outcome::Capacity));
        setup.reading = false;
        // A device without the usage can still choose the agent. A share below
        // the reserve is refused whatever the offer says.
        let private = setup.clone().without_usage();
        assert!(private.valid() && private.workers[0].usage_private());
        assert!(!serde_json::to_string(&private).unwrap().contains("64"));
        assert_eq!(request.check(&private), Ok(()));
        setup.workers[0].remaining = Some(setup.reserve);
        assert!(!setup.valid());
        setup.workers[0].automatic = false;
        assert_eq!(request.check(&setup), Err(Outcome::Capacity));
        setup.workers[0].key = "d".repeat(64);
        assert_eq!(request.check(&setup), Err(Outcome::Changed));
        setup.grant = "a".repeat(32);
        assert_eq!(request.check(&setup), Err(Outcome::Denied));
        setup.workers.push(setup.workers[0].clone());
        assert!(!setup.valid());
    }
}
