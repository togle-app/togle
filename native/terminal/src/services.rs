use crate::launcher::refresh::Pending;
use crate::meetings::UpcomingKey;
use eframe::egui;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::pages::accounts::Area;
use togle_native_terminal::ui::{assistant::setup::Suggestion, group::InboxList};
use togle_session::{
    Action, InboxItem, JobState, Reply, ScheduledJob, ScheduledJobs, Service, ServiceReport,
    ServiceRows, group_reports::Report,
};

mod account_data;
mod brief;
#[allow(unused_imports)]
pub(crate) use brief::{AccountProblem, Letter, LetterKey};
mod calendar;
mod changes;
mod connection;
mod found;
pub(crate) use found::Assignments;
mod group;
mod opened;
pub(crate) use opened::OpenLetter;
mod page;
mod readers;
mod recover;
pub(crate) use recover::GONE;
mod repair;
pub(crate) use readers::{Reader, Standing};
mod status;
mod talks;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use calendar::{AgentCalendar, CalendarVisibility, SharedRow};
pub(crate) use calendar::{
    Calendars, ListedCalendar, SharedEvent, SharedMeeting, SharedStep, Source, short_label,
};
use connection::ConnectionDraft;
pub use page::Around;
pub(crate) use page::{AgentDialog, Assign};
pub(crate) use page::{Asked, Offered};

pub enum ServiceDestination {
    /// Puts words into Geni's box.
    AskGeni(Suggestion),
    /// Sends words to Geni.
    Ask(String),
    /// The conversation with Geni about an event.
    Talk(UpcomingKey),
    /// Ask Geni on everything in the calendar.
    ManageCalendar,
    /// The AI accounts in Settings.
    AiConnection,
    /// What private answers during a call belong to.
    PrivateAnswers,
    Inbox,
    Calendar,
    /// Opens Geni's conversation about one letter.
    AskAbout(LetterKey),
    /// Opens Geni on everything in the Inbox, or closes it when it shows that.
    Manage,
    /// Shows the agents of one account, to talk to one of them.
    PickAccount(Area),
    /// The agent that reads this service of the account.
    Account(String, Service),
    /// The connected tools in the settings.
    Tools,
    Profiles,
    /// The CLI of a profile in this folder, where someone can set up its tools.
    Setup {
        profile: String,
        folder: PathBuf,
    },
    /// The agents of all computers that can read this service.
    Computers(Service),
    /// The page of one paired computer.
    Device(String),
    Terminal,
    Run(u64),
    Task(u64),
    /// The invitation for the meeting that the open letter asks for, with all
    /// the times of the day when `more` is set.
    Invite {
        more: bool,
    },
    /// The page where a Google or Outlook calendar connects.
    ConnectCalendar,
    /// A saved meeting.
    Meeting(u64),
    /// The letter that asked for this meeting request.
    Source(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct InboxUpdate {
    job: u64,
    checked_at: i64,
    published_run: Option<u64>,
    index: usize,
}

struct CachedReport {
    /// Something changed there, so the next read asks again.
    stale: bool,
    run: Option<(u64, JobState)>,
    report: Option<ServiceReport>,
    published_run: Option<u64>,
    fetched: Instant,
}

/// Freeze the order of a report batch until the host answers. The list can
/// change while a slow agent reads, including a new run on the same job.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Due {
    id: u64,
    version: u64,
    run: Option<(u64, JobState)>,
}

impl Due {
    fn of(job: &ScheduledJob) -> Self {
        Self {
            id: job.id,
            version: job.version,
            run: job.latest.as_ref().map(|run| (run.id, run.state)),
        }
    }
}

#[derive(Default)]
struct ServiceReads {
    jobs: Pending,
    asking: Option<Instant>,
    reports: Pending,
    due: Vec<Due>,
}

impl ServiceReads {
    /// Even the first list and the first reports arrive off the drawing thread.
    fn list(
        &mut self,
        ctx: &egui::Context,
        client: &Client,
        last: &mut Option<Instant>,
        interval: Duration,
        actions: impl FnOnce() -> Vec<Action>,
    ) -> Option<Vec<Reply>> {
        ctx.request_repaint_after(interval);
        if last.is_some_and(|at| at.elapsed() < interval) {
            return None;
        }
        let at = *self.asking.get_or_insert_with(Instant::now);
        let replies = self.jobs.poll_all(ctx, client, at, actions)?;
        self.asking = None;
        *last = Some(Instant::now());
        self.reports.cancel();
        self.due.clear();
        Some(replies)
    }

    fn reports(
        &mut self,
        ctx: &egui::Context,
        client: &Client,
        last: Option<Instant>,
        jobs: Option<&ScheduledJobs>,
    ) -> Vec<(Due, Reply)> {
        let (Some(at), Some(jobs)) = (last, jobs) else {
            return Vec::new();
        };
        if self.due.is_empty() {
            return Vec::new();
        }
        let Some(replies) = self.reports.poll_all(ctx, client, at, || {
            self.due
                .iter()
                .map(|job| Action::ServiceReports { job: job.id })
                .collect()
        }) else {
            return Vec::new();
        };
        self.due
            .drain(..)
            .zip(replies)
            .filter(|(due, _)| jobs.jobs.iter().any(|job| Due::of(job) == *due))
            .collect()
    }
}

/// What the agents of this computer found.
#[derive(Default)]
struct InboxView {
    reports: BTreeMap<u64, CachedReport>,
}

impl InboxView {
    fn due(&mut self, jobs: &ScheduledJobs) -> Vec<Due> {
        self.reports.retain(|id, _| {
            jobs.jobs
                .iter()
                .any(|job| job.id == *id && inbox_source(job))
        });
        jobs.jobs
            .iter()
            .filter(|job| inbox_source(job))
            .map(Due::of)
            .filter(|job| {
                self.reports.get(&job.id).is_none_or(|cached| {
                    cached.stale
                        || cached.fetched.elapsed() >= Duration::from_secs(5)
                        || (cached.run != job.run
                            && !job.run.is_some_and(|(_, state)| state.active()))
                })
            })
            .collect()
    }

    fn take_report(&mut self, job: Due, reply: Reply) {
        let Reply::ServiceReports(reports) = reply else {
            return;
        };
        let report = reports.into_iter().find(|report| {
            report.job == job.id && matches!(report.rows, ServiceRows::Inbox { .. })
        });
        let published_run = report
            .as_ref()
            .and_then(|report| report.published_run)
            .or_else(|| match job.run {
                Some((id, JobState::Finished)) => Some(id),
                _ => self.published_run(job.id),
            });
        self.reports.insert(
            job.id,
            CachedReport {
                stale: false,
                run: job.run,
                report,
                published_run,
                fetched: Instant::now(),
            },
        );
    }

    fn report(&self, job: u64) -> Option<(&ServiceReport, &[InboxItem])> {
        let report = self.reports.get(&job)?.report.as_ref()?;
        let ServiceRows::Inbox { items } = &report.rows else {
            return None;
        };
        Some((report, items))
    }

    fn stale(&mut self) {
        for cached in self.reports.values_mut() {
            cached.stale = true;
        }
    }

    fn published_run(&self, job: u64) -> Option<u64> {
        self.reports
            .get(&job)
            .and_then(|cached| cached.published_run)
    }
}

fn inbox_source(job: &ScheduledJob) -> bool {
    job.schedule.service.is_some_and(Service::is_inbox)
}

#[derive(Default)]
pub struct ServicePanel {
    jobs: Option<ScheduledJobs>,
    refreshed: Option<Instant>,
    reads: ServiceReads,
    /// The host did not answer the last read, so nothing can change now.
    offline: bool,
    editor: Option<ConnectionDraft>,
    error: Option<String>,
    /// What the host still does for an agent here.
    changes: changes::Changes,
    inbox: InboxView,
    /// What someone does on the Inbox page.
    desk: page::Desk,
    group: group::Group,
    /// The private conversations about letters that this window follows.
    talks: talks::Talks,
    /// The dialog that shows when the agents last checked.
    status: Option<status::Shown>,
    /// The agent whose tool someone is setting up.
    repair: Option<repair::Repair>,
    /// The checks that someone runs again, by their schedule.
    retried: BTreeMap<u64, recover::Retried>,
    /// "Open terminal" on a failed check, until the host listed its schedules.
    opening: Option<recover::Opening>,
    /// What came of it, for the window to take.
    opened: Option<recover::Opened>,
    /// The schedule whose terminal did not open, and why.
    refusal: Option<(u64, &'static str)>,
    /// The host that runs has no account agent terminals.
    older_host: bool,
    /// What happened to letters, for Geni to keep with its conversation.
    events: Vec<(LetterKey, &'static str)>,
    calendar: calendar::CalendarView,
    /// The meeting that the open letter asks for.
    asking: page::Asking,
    /// The name of this computer, once its paired ones know it.
    here: Option<String>,
}

impl ServicePanel {
    pub fn has_unfinished_input(&self) -> bool {
        self.editor.is_some()
            || self.calendar.settings_open
            || self.desk.has_input()
            || self.group.has_input()
            || self.talks.has_input()
            || self.changes.busy()
    }

    /// Someone wrote words in the Inbox that are only here.
    pub(crate) fn writes(&self) -> bool {
        self.desk.writes()
    }

    /// Something that someone did with a letter is not at its computer yet.
    pub(crate) fn saving(&self) -> bool {
        self.desk.saving() || self.talks.has_input()
    }

    /// Takes what the host said to the last changes, and clears a request to a
    /// paired device when the connection that asked has closed.
    pub fn settle(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.applied(client);
        self.marked(ctx, client);
        self.settle_talks(ctx, client);
        self.group
            .settle(client.generation(), client.update_required());
    }

    pub fn sync_group(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        peers: &crate::devices::PairedSessions,
        page: togle_session::group_reports::Page,
        active: bool,
    ) {
        self.here = peers.computer_name().map(str::to_owned);
        self.group.sync(ctx, client, peers, page, active);
    }

    /// Opens the form for one more agent that reads this service.
    pub fn configure(&mut self, service: Service) {
        self.error = None;
        if service == Service::Calendar {
            self.calendar.settings_open = true;
            self.editor = Some(ConnectionDraft::new(service));
        } else {
            self.desk.connect(service);
        }
    }

    /// Lets go of every agent that is gone, also when another page or another
    /// window removed it.
    fn forget_removed(&mut self) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        let exists = |id: u64| jobs.jobs.iter().any(|job| job.id == id);
        self.desk.keep(exists);
        self.inbox.reports.retain(|id, _| exists(*id));
        self.calendar.keep(exists);
        self.talks.keep(|target| match target {
            talks::Target::Here(target) => exists(target.job),
            talks::Target::Paired(..) => true,
        });
    }

    /// What the paired computers said last about their Inbox.
    fn shared(&self) -> InboxList<'_> {
        InboxList::collect(self.group.feed.last().filter_map(|(host, report)| {
            let Report::Inbox(list) = report else {
                return None;
            };
            Some((host, list))
        }))
    }

    /// Nothing of a removed agent stays on the screen until the next report.
    fn removed(&mut self, job: u64) {
        if let Some(jobs) = &mut self.jobs {
            jobs.jobs.retain(|row| row.id != job);
        }
        self.forget_removed();
    }

    /// Reads the agents and what they found. Reports that did not change are
    /// not read again.
    fn read(&mut self, ctx: &egui::Context, client: &mut Client, interval: Duration) {
        if let Some(mut replies) =
            self.reads
                .list(ctx, client, &mut self.refreshed, interval, || {
                    vec![Action::ScheduledJobs]
                })
        {
            let Some(Reply::ScheduledJobs(jobs)) = replies.pop() else {
                self.offline = true;
                return;
            };
            self.offline = false;
            self.older_host = !client.supports_account_agents();
            self.reads.due = self.inbox.due(&jobs);
            self.jobs = Some(jobs);
            self.forget_removed();
            self.settle_retries();
        }
        for (job, reply) in self
            .reads
            .reports(ctx, client, self.refreshed, self.jobs.as_ref())
        {
            self.inbox.take_report(job, reply);
        }
    }

    /// What happened to letters since the last look.
    pub(crate) fn take_events(&mut self) -> Vec<(LetterKey, &'static str)> {
        std::mem::take(&mut self.events)
    }
}
