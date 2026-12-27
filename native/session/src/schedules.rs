//! Shared scheduling for paired devices. The execution host owns the job,
//! worker, project folder, instructions and transcript.
pub mod agent;
pub mod chat;
mod creation;
mod management;
pub mod remote;
#[cfg(feature = "schedule-time")]
pub mod timing;
use crate::{JobRun, JobState, Repeat, geni_manage::READ_ONLY};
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
/// Why a task can't start by itself: nobody knows what its agent has left.
pub const NEEDS_READING: &str = "Automatic runs need a recent Codex subscription reading. Use a regular task for a manual start.";
pub const MISSED: &str = "This computer missed the scheduled time.";
pub const ACCESS_CHANGED: &str = "Access changed.";
pub const OTHER_SERVICE: &str =
    "The device of this schedule is paired through another Togle service.";
const LITTLE_LEFT: &str = "Wait for an allowance above the ";

/// `percent` is what the computer keeps of a plan.
pub fn below_reserve(percent: u16) -> String {
    format!("{LITTLE_LEFT}{percent}% reserve.")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Details {
    pub target: ScheduleRef,
    pub time: String,
    #[serde(flatten, with = "crate::cadence")]
    pub repeat: Repeat,
    pub timezone: String,
    pub history: Vec<RunSummary>,
    /// There are runs before these, and the host answers a `RunsQuery`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<Reason>,
}

/// Why one of the runs was skipped, for the other devices of the person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub at: i64,
    pub words: String,
}

impl Reason {
    /// Only the sentences that every computer uses leave it. An error can name
    /// a folder, and a meeting is private.
    pub fn of(run: &JobRun) -> Option<Self> {
        let words = run.notice.as_deref()?;
        let known = [
            NEEDS_READING,
            MISSED,
            ACCESS_CHANGED,
            OTHER_SERVICE,
            READ_ONLY,
        ]
        .contains(&words)
            || words.starts_with(LITTLE_LEFT);
        (known && run.state == JobState::Skipped).then(|| Self {
            at: run.at,
            words: words.to_owned(),
        })
    }
}

/// Asks for a part of the runs before the ones in the details of a schedule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunsQuery {
    pub target: ScheduleRef,
    /// Where the last part ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
}

/// A part of the runs, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runs {
    pub runs: Vec<RunSummary>,
    /// There are more, before this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
}

impl Runs {
    pub fn valid(&self) -> bool {
        self.runs.len() <= 256 && self.runs.iter().all(|run| run.at >= 0)
    }
}

impl Details {
    pub fn valid(&self) -> bool {
        self.target.valid()
            && self.history.len() <= HISTORY_LIMIT
            && self.history.iter().all(|run| run.at >= 0)
            && self.reasons.len() <= HISTORY_LIMIT
            && self.reasons.iter().all(|reason| reason.words.len() <= 200)
            && creation::valid_zone(&self.timezone)
            && creation::valid_time(&self.time)
    }

    /// What another device says about a run of this schedule.
    pub fn summary(&self, run: &RunSummary, computer: &str) -> String {
        let known = self.reasons.iter().find(|reason| reason.at == run.at);
        match (known, run.state) {
            (Some(reason), JobState::Skipped) => reason.words.clone(),
            (_, JobState::Skipped | JobState::Failed | JobState::Interrupted) => {
                format!("The reason stays on {computer}.")
            }
            _ => format!("The report stays on {computer}."),
        }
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
    fn another_device_reads_why_a_run_was_skipped_and_nothing_private() {
        let run = |at, state, words: &str| JobRun {
            id: 1,
            at,
            state,
            session: None,
            notice: Some(words.into()),
        };
        let runs = [
            run(6, JobState::Skipped, &below_reserve(20)),
            run(5, JobState::Skipped, "A live meeting was in progress."),
            run(4, JobState::Failed, "Could not open C:/work/shop."),
            run(3, JobState::Skipped, MISSED),
            run(2, JobState::Finished, MISSED),
        ];
        let details = Details {
            target: ScheduleRef {
                id: 1,
                version: 2,
                grant: "a".repeat(32),
            },
            time: "09:00".into(),
            repeat: Repeat::Daily,
            timezone: "UTC".into(),
            history: Vec::new(),
            earlier: false,
            reasons: runs.iter().filter_map(Reason::of).collect(),
        };
        // It goes to the device and back.
        let sent = serde_json::to_string(&details).unwrap();
        assert!(!sent.contains("meeting") && !sent.contains("shop"));
        let details: Details = serde_json::from_str(&sent).unwrap();
        assert!(details.valid());
        let words = runs.each_ref().map(|run| {
            let run = RunSummary {
                at: run.at,
                state: run.state,
            };
            details.summary(&run, "Remote PC")
        });
        assert_eq!(
            words,
            [
                "Wait for an allowance above the 20% reserve.",
                "The reason stays on Remote PC.",
                "The reason stays on Remote PC.",
                MISSED,
                "The report stays on Remote PC.",
            ]
        );
    }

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
            earlier: false,
            reasons: Vec::new(),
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
