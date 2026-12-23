//! A paired phone can reopen only schedules made by this same device,
//! with unchanged creation and control grants. List responses contain IDs
//! only. The phone must request instructions for a single current version.
use super::{Create, Outcome, ScheduleRef, Setup};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Managed {
    pub target: ScheduleRef,
    pub grant: String,
}

impl Managed {
    pub fn current(&self, setup: &Setup) -> bool {
        setup.grant == self.grant && setup.valid() && setup.managed.contains(&self.target)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manage {
    pub job: Managed,
    pub action: Management,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Management {
    Inspect,
    Save(Box<Create>),
    Remove,
}

impl Manage {
    pub fn check(&self, setup: &Setup) -> Result<(), Outcome> {
        if !self.job.current(setup) {
            return Err(Outcome::Changed);
        }
        if let Management::Save(draft) = &self.action {
            draft.check(setup)?;
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManagedReply {
    Draft(Box<Create>),
    Done(Outcome),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_and_creation_must_match_the_same_version() {
        let target = ScheduleRef {
            id: 7,
            version: 5,
            grant: "b".repeat(32),
        };
        let mut setup = Setup {
            grant: "f".repeat(32),
            folder: "Togle".into(),
            timezone: "UTC".into(),
            day: "2040-01-01".into(),
            time: "09:45".into(),
            reading: false,
            can_refresh: false,
            workers: vec![],
            managed: vec![target.clone()],
            reserve: crate::checks::RESERVE,
        };
        let mut job = Managed {
            target,
            grant: setup.grant.clone(),
        };
        assert!(job.current(&setup));
        job.target.version = 6;
        assert!(!job.current(&setup));
        job.target.version = 5;
        job.target.grant = "d".repeat(32);
        assert!(!job.current(&setup));
        job.target.grant = "b".repeat(32);
        job.grant = "e".repeat(32);
        assert!(!job.current(&setup));
        setup.managed.push(setup.managed[0].clone());
        assert!(!setup.valid());
    }
}
