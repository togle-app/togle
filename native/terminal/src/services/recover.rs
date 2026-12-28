//! The checks of this computer that failed or wait for an account, with what
//! someone can do about each one: open the terminal of its account agent, run
//! it again or say which account it reads. A check runs only when someone
//! asks. The host applies its permission and account guards to that run as to
//! any other.
//!
//! A press carries the failure that someone saw. The terminal opens only after
//! the host listed its schedules again and the check still reads the same
//! account with the same profile and folder.

use super::{
    ServiceDestination, ServicePanel,
    brief::{number, trouble},
    changes::Order,
};
use crate::launcher::refresh::Course;
use chrono::{DateTime, Utc};
use std::io;
use togle_native_host::Client;
use togle_native_terminal::pages::{
    accounts::account,
    recover::{CHECKING, Choose, Failure, Recovery, Retry, Step},
    route::Issue,
    status::Entry,
};
use togle_session::{
    Action, AgentProfile, JobState, Provider, Reply, ScheduledJob, Service,
    source_links::{self, LinkChoice, SourceLink},
};

/// The press was for another check: its schedule is gone, or reads another
/// account or another thing now.
pub(super) const OTHER: &str = "This button belongs to another check, so no terminal was opened.";
pub(super) const REPLACED: &str =
    "This account uses another CLI profile or folder now, so no terminal was opened.";
pub(super) const ACCOUNT: &str = "This CLI profile leads to another account now, so no terminal was opened. Review Connected tools.";
pub(super) const SILENT: &str = "Togle did not answer, so no terminal was opened. Try again.";
pub(crate) const GONE: &str =
    "The CLI profile of this check is gone from this computer, so no terminal was opened.";
pub(super) const OLDER: &str =
    "Finish the Togle update to use the account terminal. See Settings → Updates.";
pub(super) const NO_CONVERSATION: &str = "There is no conversation to open for this check.";

/// The accounts that the person has to pick one of.
struct Asks<'a> {
    offer: &'a str,
    choices: &'a [LinkChoice],
    /// The one that the check read is gone.
    changed: bool,
}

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

/// "Personal · Email"
fn name_of(job: &ScheduledJob, service: Service) -> String {
    let account = account(&job.schedule.title, Some(service));
    format!("{account} · {}", service.label())
}

/// What a Codex profile saves of the checks of this service. Claude Code keeps
/// no conversation of a check.
fn keeps(job: &ScheduledJob, service: Service) -> Option<&'static str> {
    let provider = AgentProfile::scheduled_provider(&job.schedule.profile);
    (provider == Provider::Codex).then_some(match service {
        Service::Email => "Codex saves check history in this profile. It can include email text.",
        Service::Calendar => {
            "Codex saves check history in this profile. It can include event details."
        }
        _ => "Codex saves check history in this profile. It can include message text.",
    })
}

fn number_of(offer: &str, choice: &LinkChoice) -> u64 {
    number(&(offer, &choice.key))
}

fn choose_words(job: &ScheduledJob, service: Service, changed: bool) -> String {
    let what = match service {
        Service::Email => "mailbox",
        Service::Calendar => "calendar account",
        _ => "account",
    };
    let name = name_of(job, service);
    match changed {
        false => format!("Choose the {what} that {name} reads. Togle checks only that one."),
        true => format!(
            "The {what} that {name} read no longer matches. Choose it again. Togle checks only that one."
        ),
    }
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

    fn asks(&self, job: u64) -> Option<Asks<'_>> {
        let (offer, choices, changed) = match self.jobs.as_ref()?.source_links.get(&job)? {
            SourceLink::Choose { offer, choices } => (offer, choices, false),
            SourceLink::Changed { offer, choices } => (offer, choices, true),
            SourceLink::Bound { .. } => return None,
        };
        Some(Asks {
            offer,
            choices,
            changed,
        })
    }

    /// Why no account agent terminal can open at all.
    fn no_terminal(&self) -> Option<&'static str> {
        self.older_host.then_some(OLDER)
    }

    fn recovery(&self, job: &ScheduledJob) -> Option<Recovery> {
        let service = service_of(job)?;
        let run = job.latest.as_ref();
        let ran = run.map_or(0, |run| run.id);
        let moved = self.access(job) == Some(Issue::Identity);
        let asks = self.asks(job.id).filter(|_| !moved);
        let retried = self.retried.get(&job.id);
        // Until the list shows the new run, the old one still stands there.
        let checking = retried.is_some_and(|retried| {
            self.changes.sends(Some(retried.change))
                || retried.refused.is_none()
                    && (ran == retried.run || run.is_some_and(|run| run.state.active()))
        });
        let failed = run.is_some_and(|run| run.state == JobState::Failed);
        if !failed && !checking && asks.is_none() {
            return None;
        }
        let problem = match retried.and_then(|retried| retried.refused.clone()) {
            _ if checking => CHECKING.to_owned(),
            Some(words) => words,
            None => match &asks {
                Some(asks) => choose_words(job, service, asks.changed),
                None => trouble(job)?,
            },
        };
        let retry = if checking {
            Retry::Checking
        } else if moved {
            Retry::Never
        } else if self.offline || self.changes.waits(job.id).is_some() {
            Retry::Blocked
        } else {
            Retry::Ready
        };
        let refused = self.refusal.as_ref().filter(|(id, _)| *id == job.id);
        let cannot = self.no_terminal();
        let kept = self.jobs.as_ref();
        let kept = kept.is_some_and(|jobs| jobs.account_terminals.contains(&job.id));
        let note = refused.map(|(_, words)| words.as_str()).or(cannot);
        let choose = asks.filter(|_| !checking).map(|asks| Choose {
            keeps: keeps(job, service),
            choices: asks
                .choices
                .iter()
                .map(|one| (number_of(asks.offer, one), one.name.clone()))
                .collect(),
            ready: retry == Retry::Ready,
        });
        Some(Recovery {
            failure: Failure {
                job: job.id,
                run: ran,
                source: source_of(job, service),
                setup: setup_of(job),
            },
            account: account(&job.schedule.title, Some(service)),
            service,
            problem,
            note: note.map(str::to_owned),
            terminal: kept && cannot.is_none(),
            open: !self.offline && !moved && !checking,
            retry,
            choose,
        })
    }

    /// The way to the account agent from the details of a check that did not
    /// fail, so that it opens again after a good check and with nothing in the
    /// inbox. A failed one has its button beside what went wrong.
    pub(super) fn account_entry(&self, id: u64) -> Option<Entry> {
        let job = self.job(id)?;
        let service = service_of(job)?;
        if self.offline || self.recovery(job).is_some() {
            return None;
        }
        if let Some(words) = self.no_terminal() {
            return Some(Entry::Without(words));
        }
        let kept = self.jobs.as_ref()?.account_terminals.contains(&id);
        Some(match kept {
            true => Entry::Open(Failure {
                job: id,
                run: job.latest.as_ref().map_or(0, |run| run.id),
                source: source_of(job, service),
                setup: setup_of(job),
            }),
            false => Entry::Without(NO_CONVERSATION),
        })
    }

    /// The profile and folder of the account agent for this failure. The
    /// press can be older than the latest run.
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
        if let Some(words) = self.no_terminal() {
            return Err(words);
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
            self.refusal = Some((failure.job, words.to_owned()));
        }
        self.opened = Some((failure, verdict));
    }

    pub(crate) fn take_terminal(&mut self) -> Option<Opened> {
        self.opened.take()
    }

    /// Keeps why a terminal did not open, for the buttons of that check.
    pub(crate) fn refuse(&mut self, job: u64, words: impl Into<String>) {
        self.refusal = Some((job, words.into()));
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
            let Some(job) = self.job(*id) else {
                return false;
            };
            if self.changes.sends(Some(one.change)) {
                return true;
            }
            let run = job.latest.as_ref();
            let same = run.map_or(0, |run| run.id) == one.run;
            match one.refused {
                // Another run replaces the words about this one.
                Some(_) => same,
                None => same || run.is_some_and(|run| run.state.active()),
            }
        });
        self.retried = retried;
    }

    /// Tells the host which account this check reads, and runs the check.
    fn choose_account(&mut self, client: &mut Client, failure: Failure, picked: u64) {
        let shown = self.recovery_of(failure.job);
        if !shown
            .and_then(|one| one.choose)
            .is_some_and(|one| one.ready)
        {
            return;
        }
        let Some(job) = self.job(failure.job) else {
            return;
        };
        let (id, version) = (job.id, job.version);
        let run = job.latest.as_ref().map_or(0, |run| run.id);
        let choice = self.asks(id).and_then(|asks| {
            let mut choices = asks.choices.iter();
            let one = choices.find(|one| number_of(asks.offer, one) == picked)?;
            Some((asks.offer.to_owned(), one.key.clone()))
        });
        let Some((offer, key)) = choice else {
            self.refusal = Some((id, source_links::CHANGED.to_owned()));
            return;
        };
        self.refusal = None;
        let choose = Action::ChooseSourceLink {
            job: id,
            version,
            offer,
            key,
        };
        if let Some(change) = self.apply(client, Order::choose(id, choose)) {
            let retried = Retried {
                change,
                run,
                refused: None,
            };
            self.retried.insert(id, retried);
        }
    }

    /// "Personal · Email", for the agent of this check.
    pub(crate) fn check_name(&self, job: u64) -> Option<String> {
        let job = self.job(job)?;
        Some(name_of(job, service_of(job)?))
    }

    /// What Togle itself last saw of the account of this check.
    pub(crate) fn last_check(&self, job: u64) -> Option<String> {
        let job = self.job(job)?;
        let run = job.latest.as_ref()?;
        if run.state.active() {
            return Some("Togle is checking this account now.".to_owned());
        }
        let zone = self.zone();
        let at = DateTime::from_timestamp(run.at, 0)?.with_timezone(&zone);
        let today = Utc::now().with_timezone(&zone).date_naive();
        let day = match (today - at.date_naive()).num_days() {
            0 => String::new(),
            1 => "yesterday ".to_owned(),
            _ => format!("on {} ", at.format("%b %-d")),
        };
        let when = format!("{day}at {}", at.format("%-I:%M %p"));
        Some(match run.state {
            JobState::Finished => {
                format!("Togle last checked this account {when}, and the check worked.")
            }
            JobState::Failed => {
                let why = trouble(job).unwrap_or_default();
                format!("Togle’s last check of this account, {when}, failed. {why}")
            }
            _ => format!("Togle’s last check of this account, {when}, did not finish."),
        })
    }

    /// Shows what Details says about this check, over any page.
    pub(crate) fn open_check(&mut self, job: u64) {
        let Some(one) = self.job(job) else {
            return;
        };
        let Some(service) = service_of(one) else {
            return;
        };
        let account = account(&one.schedule.title, Some(service));
        self.open_source(service, account, Some(job), None);
        self.status_alone();
    }

    /// What a press on a failed check does.
    pub(crate) fn recover(&mut self, client: &mut Client, step: Step, failure: Failure) {
        match step {
            Step::Terminal => self.open_terminal(client, failure),
            Step::Retry => self.retry_check(client, failure),
            Step::Choose(picked) => self.choose_account(client, failure, picked),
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
