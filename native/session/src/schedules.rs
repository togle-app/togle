//! Shared scheduling for paired devices. The execution host owns the job,
//! worker, project folder, instructions and transcript.
pub mod agent;
pub mod chat;
mod creation;
mod management;
pub mod remote;
#[cfg(feature = "schedule-time")]
pub mod timing;
use crate::{JobState, Repeat};
pub use creation::{Create, INSTRUCTION_BYTES, Setup, TITLE_BYTES, WORKER_LIMIT};
pub use management::{Manage, Managed, ManagedReply, Management};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleRef {
    pub id: u64,
    pub version: u64,
    pub grant: String,
}
impl ScheduleRef {
    pub fn valid(&self) -> bool {
        self.id != 0
            && self.version != 0
            && self.grant.len() == 32
            && self.grant.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunSummary {
    pub at: i64,
    pub state: JobState,
}

pub const HISTORY_LIMIT: usize = 12;
pub const JOB_LIMIT: usize = 24;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Details {
    pub target: ScheduleRef,
    pub time: String,
    pub repeat: Repeat,
    pub timezone: String,
    pub history: Vec<RunSummary>,
}
impl Details {
    pub fn valid(&self) -> bool {
        self.target.valid()
            && self.history.len() <= HISTORY_LIMIT
            && self.history.iter().all(|run| run.at >= 0)
            && creation::valid_zone(&self.timezone)
            && creation::valid_time(&self.time)
    }

    pub fn availability(&self, enabled: bool, next: Option<i64>) -> Availability {
        Availability::new(
            enabled,
            self.repeat,
            next,
            self.history.first().map(|run| run.state),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Run,
    Pause,
    Resume,
}

/// The host checks these conditions again against its authoritative job
/// at dispatch, including changes made while the phone was disconnected.
#[derive(Clone, Copy, Debug)]
pub struct Availability {
    pub enabled: bool,
    pub consumed: bool,
    pub busy: bool,
}

impl Availability {
    pub fn new(enabled: bool, repeat: Repeat, next: Option<i64>, latest: Option<JobState>) -> Self {
        Self {
            enabled,
            consumed: repeat == Repeat::Once && next.is_none(),
            busy: latest.is_some_and(JobState::active),
        }
    }

    pub fn allows(self, action: Action) -> bool {
        !self.consumed
            && match action {
                Action::Run => !self.busy,
                Action::Pause => self.enabled,
                Action::Resume => !self.enabled,
            }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub target: ScheduleRef,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Saved,
    Started,
    Changed,
    Denied,
    Invalid,
    Failed,
    Unavailable,
    Capacity,
    Duplicate,
    Full,
    InvalidTime,
}
impl Outcome {
    pub fn check(self) -> Result<(), &'static str> {
        match self {
            Self::Saved | Self::Started => Ok(()),
            Self::Changed => {
                Err("This schedule changed. Open the latest version before trying again.")
            }
            Self::Denied => Err("This device can no longer control this schedule."),
            Self::Failed => Err("The job could not start. Check its history on the computer."),
            Self::Invalid => Err("Check the schedule title, instructions, date and time."),
            Self::Full => Err("There is no room for another shared schedule on this computer."),
            Self::Duplicate => Err("This task is already scheduled on the computer."),
            Self::Capacity => {
                Err("Choose an available subscription with a recent allowance above the reserve.")
            }
            Self::InvalidTime => Err("Choose a future time in the computer’s time zone."),
            Self::Unavailable => {
                Err("Could not confirm the change. Check the schedule before trying again.")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_exact_job_and_permission_can_be_requested() {
        let target = ScheduleRef {
            id: 1,
            version: 2,
            grant: "a".repeat(32),
        };
        let mut request = serde_json::json!({"target":target,"action":"run"});
        let action = serde_json::from_value::<Change>(request.clone()).unwrap();
        assert!(action.target.valid());
        request["instructions"] = "replace prompt".into();
        assert!(serde_json::from_value::<Change>(request).is_err());
        let mut d = Details {
            target,
            time: "23:59".into(),
            repeat: Repeat::Once,
            timezone: "Etc/GMT+2".into(),
            history: Vec::new(),
        };
        assert!(d.valid());
        for invalid in ["24:00", "0:30", "12:60", "a0:18", "1:002"] {
            d.time = invalid.into();
            assert!(!d.valid());
        }
        d.time = "00:00".into();
        d.history = vec![
            RunSummary {
                at: 1,
                state: JobState::Working
            };
            HISTORY_LIMIT
        ];
        assert!(d.valid() && d.availability(true, Some(1)).busy);
        for action in [Action::Run, Action::Pause, Action::Resume] {
            assert!(!d.availability(true, None).allows(action));
        }
        assert!(!d.availability(true, Some(1)).allows(Action::Run));
        assert!(d.availability(true, Some(1)).allows(Action::Pause));
        assert!(d.availability(false, Some(1)).allows(Action::Resume));
        d.history.push(d.history[0]);
        assert!(!d.valid());
        d.history.clear();
        d.target.version = 0;
        assert!(!d.valid());
    }
}
