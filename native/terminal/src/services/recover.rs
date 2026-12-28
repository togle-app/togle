//! The checks of this computer that failed, with what someone can do about
//! each one: open a new terminal in its profile and folder, or run it again.
//! A check runs only when someone presses "Retry". The host applies its
//! permission and account guards to that run as to any other.
//!
//! A press carries the failure that someone saw. A terminal opens only after
//! the host listed its schedules again and that failure is still the latest
//! word about the same account, profile and folder.

use super::{
    ServiceDestination, ServicePanel,
    brief::{number, trouble},
    changes::Order,
};
use crate::launcher::refresh::Course;
use std::io;
use togle_native_host::Client;
use togle_native_terminal::pages::{
    accounts::account,
    recover::{CHECKING, Failure, Recovery, Retry, Step},
    route::Issue,
};
use togle_session::{Action, JobRun, JobState, Reply, ScheduledJob, Service};

/// The press was for another check: its schedule is gone, or reads another
/// account or another thing now.
pub(super) const OTHER: &str = "This button belongs to another check, so no terminal was opened.";
pub(super) const REPLACED: &str =
    "This account uses another CLI profile or folder now, so no terminal was opened.";
pub(super) const ACCOUNT: &str = "This CLI profile leads to another account now, so no terminal was opened. Review Connected tools.";
pub(super) const STALE: &str =
    "A newer check replaced this failure, so no terminal was opened. Look at the latest result.";
pub(super) const SILENT: &str = "Togle did not answer, so no terminal was opened. Try again.";
pub(crate) const GONE: &str =
    "The CLI profile of this check is gone from this computer, so no terminal was opened.";

/// A retry that someone pressed, until its run is over.
pub(super) struct Retried {
    /// The number of the change that asks the host.
    change: u64,
    /// The run that failed, which the new one replaces.
    run: u64,
    /// Why the host did not start it.
    refused: Option<String>,
}

/// "Open terminal" reads the schedules again before anything opens.
pub(super) struct Opening {
    failure: Failure,
    read: Course<io::Result<Reply>>,
}

/// What came of "Open terminal": the failure and where the window goes, or why
/// it stays.
pub(crate) type Opened = (Failure, Result<ServiceDestination, &'static str>);

/// The schedule of a check for an account, which is not a task.
fn service_of(job: &ScheduledJob) -> Option<Service> {
    job.schedule
        .service
        .filter(|_| job.schedule.meeting.is_none())
}

fn source_of(job: &ScheduledJob, service: Service) -> u64 {
    let account = account(&job.schedule.title, Some(service));
    number(&(account, service.label()))
}

fn setup_of(job: &ScheduledJob) -> u64 {
    number(&(&job.schedule.profile, &job.schedule.folder))
}

impl ServicePanel {
    fn job(&self, id: u64) -> Option<&ScheduledJob> {
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        jobs.into_iter().find(|job| job.id == id)
    }

    /// The failed checks of this computer, and the ones that run again after
    /// someone pressed "Retry".
    pub(crate) fn recoveries(&self) -> Vec<Recovery> {
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        jobs.filter_map(|job| self.recovery(job)).collect()
    }

    pub(crate) fn recovery_of(&self, id: u64) -> Option<Recovery> {
        self.recovery(self.job(id)?)
    }

    fn recovery(&self, job: &ScheduledJob) -> Option<Recovery> {
        let service = service_of(job)?;
        let run: &JobRun = job.latest.as_ref()?;
        let retried = self.retried.get(&job.id);
        // Until the list shows the new run, the old one still stands there.
        let checking = retried.is_some_and(|retried| {
            self.changes.sends(Some(retried.change))
                || retried.refused.is_none() && (run.id == retried.run || run.state.active())
        });
        if run.state != JobState::Failed && !checking {
            return None;
        }
        let problem = match retried.and_then(|retried| retried.refused.clone()) {
            _ if checking => CHECKING.to_owned(),
            Some(words) => words,
            None => trouble(job)?,
        };
        let moved = self.access(job) == Some(Issue::Identity);
        let retry = if checking {
            Retry::Checking
        } else if moved {
            Retry::Never
        } else if self.offline || self.changes.waits(job.id).is_some() {
            Retry::Blocked
        } else {
            Retry::Ready
        };
        let note = self.refusal.filter(|(id, _)| *id == job.id);
        Some(Recovery {
            failure: Failure {
                job: job.id,
                run: run.id,
                source: source_of(job, service),
                setup: setup_of(job),
            },
            account: account(&job.schedule.title, Some(service)),
            service,
            problem,
            note: note.map(|(_, words)| words.to_owned()),
            open: !self.offline && !moved && !checking,
            retry,
        })
    }

    /// Where a terminal for this failure goes: the very profile and folder of
    /// its check. It starts a new session and types nothing.
    pub(super) fn verdict(&self, failure: Failure) -> Result<ServiceDestination, &'static str> {
        let job = self.job(failure.job).ok_or(OTHER)?;
        let service = service_of(job).ok_or(OTHER)?;
        if source_of(job, service) != failure.source {
            return Err(OTHER);
        }
        if setup_of(job) != failure.setup {
            return Err(REPLACED);
        }
        if self.access(job) == Some(Issue::Identity) {
            return Err(ACCOUNT);
        }
        let latest = job.latest.as_ref();
        if !latest.is_some_and(|run| run.id == failure.run && run.state == JobState::Failed) {
            return Err(STALE);
        }
        Ok(ServiceDestination::Setup {
            profile: job.schedule.profile.clone(),
            folder: job.schedule.folder.clone(),
        })
    }

    /// Asks the host for its schedules. [`Self::take_terminal`] says what came
    /// of it.
    pub(crate) fn open_terminal(&mut self, client: &mut Client, failure: Failure) {
        if self.opening.is_some() {
            return;
        }
        self.refusal = None;
        let read = Course::read(client, |host| host.call(Action::ScheduledJobs));
        self.opening = Some(Opening { failure, read });
        self.take_opening(client);
    }

    pub(super) fn take_opening(&mut self, client: &Client) {
        let Some(opening) = &self.opening else {
            return;
        };
        let Some(end) = opening.read.take(client) else {
            return;
        };
        let failure = opening.failure;
        self.opening = None;
        let verdict = match end {
            Ok(Ok(Reply::ScheduledJobs(jobs))) => {
                self.offline = false;
                self.jobs = Some(jobs);
                self.forget_removed();
                self.verdict(failure)
            }
            _ => Err(SILENT),
        };
        if let Err(words) = verdict {
            self.refusal = Some((failure.job, words));
        }
        self.opened = Some((failure, verdict));
    }

    pub(crate) fn take_terminal(&mut self) -> Option<Opened> {
        self.opened.take()
    }

    /// Keeps why a terminal did not open, for the buttons of that check.
    pub(crate) fn refuse(&mut self, job: u64, words: &'static str) {
        self.refusal = Some((job, words));
    }

    /// Runs the check of this schedule once more. It does nothing while nobody
    /// may, or after another check took the place of this failure.
    pub(crate) fn retry_check(&mut self, client: &mut Client, failure: Failure) {
        let shown = self.recovery_of(failure.job);
        if !shown.is_some_and(|one| one.retry == Retry::Ready && one.failure == failure) {
            return;
        }
        let Some(job) = self.job(failure.job) else {
            return;
        };
        let (id, version) = (job.id, job.version);
        self.refusal = None;
        let order = Order::of(id, Action::RunScheduledJob { id, version });
        if let Some(change) = self.apply(client, order) {
            let retried = Retried {
                change,
                run: failure.run,
                refused: None,
            };
            self.retried.insert(id, retried);
        }
    }

    /// Keeps why the host did not start a check, and forgets the retries that
    /// are over.
    pub(super) fn settle_retries(&mut self) {
        let mut retried = std::mem::take(&mut self.retried);
        retried.retain(|id, one| {
            if let Some(end) = self.changes.end(Some(one.change)) {
                one.refused = end.error;
            }
            let Some(run) = self.job(*id).and_then(|job| job.latest.as_ref()) else {
                return false;
            };
            if self.changes.sends(Some(one.change)) {
                return true;
            }
            match one.refused {
                // Another run replaces the words about this one.
                Some(_) => run.id == one.run,
                None => run.id == one.run || run.state.active(),
            }
        });
        self.retried = retried;
    }

    /// What a press on a failed check does.
    pub(crate) fn recover(&mut self, client: &mut Client, step: Step, failure: Failure) {
        match step {
            Step::Terminal => self.open_terminal(client, failure),
            Step::Retry => self.retry_check(client, failure),
            Step::Details => {
                if let Some(one) = self.recovery_of(failure.job) {
                    self.open_source(one.service, one.account, Some(failure.job), None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
