//! The calendars that agents, this computer and its paired ones read, and
//! which of them show.
use super::{CachedReport, Due, ServicePanel, ServiceReads};
use chrono_tz::Tz;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{
    Action, CalendarEvent, Reply, ScheduledJob, ScheduledJobs, Service, ServiceRows,
    planner::{Keeper, PlannerCommand, PlannerResult, direct::DirectView},
};

mod connections;
mod listed;
mod shared;
mod sources;
pub(crate) use listed::{ListedCalendar, Source};
pub(crate) use shared::{SharedEvent, SharedMeeting, SharedRow, SharedStep};
#[cfg(test)]
pub(crate) use sources::AgentCalendar;
pub(crate) use sources::Calendars;

#[derive(Default)]
pub(super) struct CalendarView {
    /// A dialog about the calendars is open.
    pub(super) settings_open: bool,
    /// The agent that shows in it instead of the list.
    agent: Option<connections::Shown>,
    reports: BTreeMap<u64, CachedReport>,
    visibility: Option<CalendarVisibility>,
    direct: DirectView,
    direct_unavailable: bool,
    generation: Option<u64>,
    unavailable: bool,
    reads: ServiceReads,
}

impl CalendarView {
    /// Drops what the removed agents read.
    pub(super) fn keep(&mut self, exists: impl Fn(u64) -> bool) {
        self.reports.retain(|id, _| exists(*id));
    }

    /// When the last report of an agent came, and how many meetings it has.
    pub(super) fn report_counts(&self, job: u64) -> Option<(i64, usize)> {
        let report = self.reports.get(&job)?.report.as_ref()?;
        match &report.rows {
            ServiceRows::Calendar { events, .. } => Some((report.updated_at, events.len())),
            ServiceRows::Inbox { .. } => None,
        }
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CalendarVisibility {
    direct: BTreeSet<Keeper>,
    hidden: BTreeSet<u64>,
    /// Opaque pairing scopes keep a calendar visibility choice on its owner.
    shared: BTreeMap<String, BTreeSet<u64>>,
    hide_local: bool,
}

impl CalendarVisibility {
    /// Every calendar shows.
    pub(crate) const ALL: Self = Self {
        direct: BTreeSet::new(),
        hidden: BTreeSet::new(),
        shared: BTreeMap::new(),
        hide_local: false,
    };

    pub(crate) fn hide_shared(&mut self, scope: &str, id: u64, hidden: bool) {
        let ids = self.shared.entry(scope.to_owned()).or_default();
        if hidden {
            ids.insert(id);
        } else {
            ids.remove(&id);
        }
        self.shared.retain(|_, ids| !ids.is_empty());
    }

    pub(crate) fn hides_agent(&self, job: u64) -> bool {
        self.hidden.contains(&job)
    }

    pub(crate) fn hide_agent(&mut self, job: u64, hidden: bool) {
        if hidden {
            self.hidden.insert(job);
        } else {
            self.hidden.remove(&job);
        }
    }

    pub(crate) fn hide_direct(&mut self, keeper: Keeper, hidden: bool) {
        if hidden {
            self.direct.insert(keeper);
        } else {
            self.direct.remove(&keeper);
        }
    }

    fn differs(&self, other: &Self) -> bool {
        self.direct != other.direct
            || self.hidden != other.hidden
            || self.shared != other.shared
            || self.hide_local != other.hide_local
    }

    fn path() -> Option<PathBuf> {
        togle_native_host::dev_home()
            .ok()
            .map(|root| root.join("desktop-calendar-visibility.json"))
    }

    fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self) -> bool {
        let Some(path) = Self::path() else {
            return false;
        };
        let Some(folder) = path.parent() else {
            return false;
        };
        let write = || -> anyhow::Result<()> {
            std::fs::create_dir_all(folder)?;
            let mut temp = tempfile::NamedTempFile::new_in(folder)?;
            serde_json::to_writer(temp.as_file_mut(), self)?;
            temp.persist(&path)?;
            Ok(())
        };
        write().is_ok()
    }
}

impl ServicePanel {
    pub fn refresh_calendar(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.calendar
            .visibility
            .get_or_insert_with(CalendarVisibility::load);
        let interval = Duration::from_secs(2);
        let generation = client.generation();
        if self.calendar.generation != Some(generation) {
            self.calendar.generation = Some(generation);
            self.calendar.reports.clear();
            self.calendar.direct = DirectView::default();
            self.refreshed = None;
        }
        let planner = client.supports_meeting_planner();
        if !planner {
            self.calendar.direct = DirectView::default();
        }
        let asks = || {
            let calendars = planner.then_some(Action::Planner {
                command: PlannerCommand::Calendars,
            });
            calendars
                .into_iter()
                .chain([Action::ScheduledJobs])
                .collect()
        };
        if let Some(replies) =
            self.calendar
                .reads
                .list(ctx, client, &mut self.refreshed, interval, asks)
        {
            self.take_calendars(planner, replies);
        }
        for (job, reply) in
            self.calendar
                .reads
                .reports(ctx, client, self.refreshed, self.jobs.as_ref())
        {
            self.calendar.take_report(job, reply);
        }
    }

    fn take_calendars(&mut self, planner: bool, replies: Vec<Reply>) {
        let mut replies = replies.into_iter();
        // What a failed read leaves out stays from the last one that worked.
        self.calendar.direct_unavailable = false;
        if planner {
            match replies.next() {
                Some(Reply::Planner(PlannerResult::Calendars(view))) => {
                    self.calendar.direct = view;
                }
                _ => self.calendar.direct_unavailable = true,
            }
        }
        let jobs = match replies.next() {
            Some(Reply::ScheduledJobs(jobs)) => Some(jobs),
            _ => None,
        };
        self.offline = jobs.is_none();
        self.calendar.unavailable = jobs.is_none();
        let Some(jobs) = jobs else {
            return;
        };
        self.calendar.reports.retain(|id, _| {
            jobs.jobs
                .iter()
                .any(|job| job.id == *id && calendar_job(job))
        });
        self.calendar.reads.due = self.calendar.due(&jobs);
        if jobs.calendar_disconnect
            && let Some(previous) = &self.calendar.visibility
        {
            let mut visibility = previous.clone();
            visibility.hidden.retain(|id| {
                let mut jobs = jobs.jobs.iter().filter(|job| calendar_job(job));
                jobs.any(|job| job.id == *id)
            });
            if visibility.hidden != previous.hidden && visibility.save() {
                self.calendar.visibility = Some(visibility);
            }
        }
        self.jobs = Some(jobs);
    }
}

impl CalendarView {
    /// The agents with a new run, or with a report that was read a while ago.
    fn due(&self, jobs: &ScheduledJobs) -> Vec<Due> {
        let jobs = jobs.jobs.iter().filter(|job| calendar_job(job));
        let runs = jobs.map(Due::of);
        runs.filter(|due| {
            self.reports.get(&due.id).is_none_or(|cached| {
                cached.run != due.run || cached.fetched.elapsed() >= Duration::from_secs(8)
            })
        })
        .collect()
    }

    fn take_report(&mut self, due: Due, reply: Reply) {
        let Reply::ServiceReports(reports) = reply else {
            self.unavailable = true;
            return;
        };
        let report = CachedReport {
            stale: false,
            run: due.run,
            report: reports.into_iter().rev().find(|report| {
                report.job == due.id && matches!(report.rows, ServiceRows::Calendar { .. })
            }),
            published_run: None,
            fetched: Instant::now(),
        };
        self.reports.insert(due.id, report);
    }
}

/// The zone of the host's clock. Until the host says it, the one of this
/// computer, where that host runs.
fn zone(jobs: Option<&ScheduledJobs>) -> Tz {
    static HERE: OnceLock<Tz> = OnceLock::new();
    let told = jobs.and_then(|jobs| jobs.timezone.parse().ok());
    told.unwrap_or_else(|| *HERE.get_or_init(togle_native_host::time_zone))
}

/// "Google", as it stands beside each of its meetings.
pub(crate) fn short_label(keeper: Keeper) -> &'static str {
    match keeper {
        Keeper::Togle => "Togle",
        Keeper::Google => "Google",
        Keeper::Outlook => "Outlook",
    }
}

impl ServicePanel {
    /// The agents that read only a part of their calendar.
    pub(crate) fn partial_calendars(&self) -> Vec<u64> {
        let reports = self.calendar.reports.iter();
        reports
            .filter(|(_, cached)| calendar_report(cached).is_some_and(|(_, all)| !all))
            .map(|(job, _)| *job)
            .collect()
    }
}

fn calendar_job(job: &ScheduledJob) -> bool {
    job.schedule.service == Some(Service::Calendar)
}

fn calendar_label(job: &ScheduledJob) -> &str {
    job.schedule
        .title
        .strip_prefix("Calendar · ")
        .unwrap_or(&job.schedule.title)
}

fn calendar_report(cached: &CachedReport) -> Option<(&[CalendarEvent], bool)> {
    match &cached.report.as_ref()?.rows {
        ServiceRows::Calendar { events, complete } => Some((events, *complete)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_open_calendars_dialog_holds_the_window() {
        let mut panel = ServicePanel::default();
        assert!(!panel.has_unfinished_input());
        panel.open_calendar_settings();
        assert!(panel.has_unfinished_input());
        panel.close_calendar_settings();
        assert!(!panel.has_unfinished_input());
        // Geni opens the same dialog.
        panel.configure(Service::Calendar);
        assert!(panel.has_unfinished_input());
        panel.close_calendar_settings();
        assert!(!panel.has_unfinished_input());
    }
}
