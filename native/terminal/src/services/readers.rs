//! Every agent that reads an account for the Inbox or the Calendar, on this
//! computer and on the paired ones.
use super::{
    ServicePanel,
    brief::{provider, trouble},
};
use chrono::Utc;
use togle_native_terminal::pages::{
    accounts,
    jobs::checks::{late, overdue},
};
use togle_session::{JobState, Provider, ScheduledJob, ScheduledJobs, Service};

pub(crate) struct Reader {
    /// "Work"
    pub account: String,
    pub service: Service,
    /// Its program, when its computer says so.
    pub agent: Option<Provider>,
    /// The key of the profile that it uses on this computer.
    pub profile: Option<String>,
    /// The paired computer that runs it, and what that is called.
    pub device: Option<String>,
    pub host: String,
    /// Its schedule on this computer.
    pub job: Option<u64>,
    pub standing: Standing,
    /// Its checks can only read.
    pub held: bool,
}

/// Whether an agent reaches its account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The first check is not over, so nobody knows yet.
    Checking,
    Ready,
    /// The time of a check passed without one, as when the computer slept.
    Late,
    Paused,
    /// Its computer does not answer.
    Away,
    /// What is wrong and what helps.
    Trouble(String),
}

impl ServicePanel {
    /// Whether the host limits the agents of its checks. None until it says
    /// what it has.
    pub(crate) fn limited(&self) -> Option<bool> {
        Some(self.jobs.as_ref()?.limits)
    }

    /// Whether the agent of this check can only read.
    pub(crate) fn holds(&self, job: &ScheduledJob) -> bool {
        self.jobs.as_ref().is_some_and(|jobs| jobs.holds(job))
    }

    /// Everything that starts by the clock on this computer.
    pub(crate) fn schedules(&self) -> Option<&ScheduledJobs> {
        self.jobs.as_ref()
    }

    /// The ones on this computer, for the Inbox and for the Calendar. None
    /// until the host named them.
    pub(crate) fn own_readers(&self) -> Option<Vec<Reader>> {
        let schedules = self.jobs.as_ref()?;
        let now = Utc::now();
        // Before its first good check nobody knows what an agent reaches.
        let new = |job: u64| {
            let mut runs = schedules.history.get(&job).into_iter().flatten();
            !runs.any(|run| run.state == JobState::Finished)
        };
        let readers = schedules.jobs.iter().filter_map(|job| {
            let service = job.schedule.service?;
            let run = job.latest.as_ref().map(|run| run.state);
            let access = self.access(job).map(|issue| issue.words(&self.here()));
            let standing = match (access.or_else(|| trouble(job)), run) {
                (Some(text), _) => Standing::Trouble(text),
                (None, None | Some(JobState::Starting | JobState::Working))
                    if job.enable_on_success || new(job.id) =>
                {
                    Standing::Checking
                }
                _ if job.enabled && job.next_at.is_some_and(|at| overdue(at, now)) => {
                    Standing::Late
                }
                _ if job.enabled => Standing::Ready,
                _ => Standing::Paused,
            };
            Some(Reader {
                account: accounts::account(&job.schedule.title, Some(service)),
                service,
                agent: Some(provider(&job.schedule.profile)),
                profile: Some(job.schedule.profile.clone()),
                device: None,
                host: self.here(),
                job: Some(job.id),
                standing,
                held: schedules.holds(job),
            })
        });
        Some(readers.collect())
    }

    /// The ones that paired computers share with this page.
    pub(crate) fn paired_readers(&self) -> Vec<Reader> {
        let now = Utc::now();
        let known = self.group.known.iter();
        let readers = known.flat_map(|(device, known)| {
            known.checks.iter().map(move |check| Reader {
                account: accounts::account(&check.source, Some(check.service)),
                service: check.service,
                agent: None,
                profile: None,
                device: Some(device.clone()),
                host: known.name.clone(),
                job: None,
                standing: match accounts::trouble(check, &known.name) {
                    _ if known.away => Standing::Away,
                    Some(text) => Standing::Trouble(text),
                    None if late(check, now) => Standing::Late,
                    None => Standing::Ready,
                },
                held: check.held,
            })
        });
        readers.collect()
    }
}
