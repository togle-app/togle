//! "Check status": when the sources of the Inbox or the calendar were checked,
//! and what someone can do with the checks of this computer. The host reviews
//! every change to a schedule before it makes it.
use super::{
    ServiceDestination, ServicePanel, brief,
    changes::{Order, REMOVING, Step},
};
use crate::launcher::refresh::Errand;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use eframe::egui::{self, Id};
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    areas::Check,
    lend,
    pages::{
        accounts::{Area, account},
        inbox::Here,
        jobs::{
            Plan,
            checks::{Paired, due, overdue, past},
        },
        limits::Limits,
        recover::reach,
        status::{
            self as page, Body, Checks, Control, Details, ELSEWHERE, EXPIRED, FailedCheck, READING,
            REVIEW, Source, Standing, Status, StatusAction,
        },
    },
    theme::palette,
    ui::{AgentMark, assistant::setup::Suggestion},
    view,
};
use togle_session::{
    Action, AgentProfile, JobState, Provider, Reply, ScheduledJob, Service,
    github::GithubSource,
    service_agents::{Candidate, Change, Report, Request, Response, State},
};

const FAILED: &str = "The service check could not start. Check the connection.";

/// One source in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Job(u64),
    /// The computer, the source and the service.
    Paired(String, String, Service),
}

/// The dialog while it is open.
pub(super) struct Shown {
    calendar: bool,
    /// Only the sources of this account, until someone asks for all.
    account: Option<String>,
    selected: Option<Key>,
    review: Option<Review>,
    /// The number of the last change from here.
    sent: Option<u64>,
    /// The agent of the account opened it beside its own chat, for this source
    /// alone.
    alone: bool,
}

/// What the host said about a source of this computer.
struct Review {
    job: u64,
    at: Instant,
    report: Option<Report>,
    /// Why nobody can act on it.
    note: Option<String>,
    /// The question that is on its way.
    read: Option<Errand>,
}

impl Review {
    fn asked(job: u64) -> Self {
        Self {
            job,
            at: Instant::now(),
            report: None,
            note: None,
            read: None,
        }
    }
}

/// One source, as the list and its own view show it.
struct Row {
    key: Key,
    stands: Standing,
    /// The next check starts by the clock.
    scheduled: bool,
    /// The computer of a paired source can't be reached.
    away: bool,
}

impl ServicePanel {
    /// Opens the dialog on the sources of one account, or of all.
    pub(crate) fn open_status(&mut self, calendar: bool, account: Option<String>) {
        self.status = Some(Shown {
            calendar,
            account,
            selected: None,
            review: None,
            sent: None,
            alone: false,
        });
    }

    pub(crate) fn close_status(&mut self) {
        self.status = None;
    }

    /// The agent of the account opened the dialog, so it leads nowhere else.
    pub(crate) fn status_alone(&mut self) {
        if let Some(status) = &mut self.status {
            status.alone = status.selected.is_some();
        }
    }

    /// Opens the dialog on one source, by its schedule here or by the computer
    /// that runs it.
    pub(crate) fn open_source(
        &mut self,
        service: Service,
        account: String,
        job: Option<u64>,
        device: Option<&str>,
    ) {
        let calendar = service == Service::Calendar;
        let selected = match job {
            Some(job) => Some(Key::Job(job)),
            None => {
                let rows = self.source_rows(calendar).into_iter();
                let mut own = rows.filter(|row| {
                    row.stands.service == service
                        && row.stands.account == account
                        && matches!(&row.key, Key::Paired(at, ..) if Some(at.as_str()) == device)
                });
                own.next().map(|row| row.key)
            }
        };
        self.open_status(calendar, Some(account));
        if let Some(status) = &mut self.status {
            status.selected = selected;
        }
    }

    /// The checks of paired computers, as Scheduled shows them.
    pub(crate) fn away_checks(&self, calendar: bool) -> Vec<Plan> {
        let (zone, _) = self.today();
        let here = Here {
            zone,
            now: Utc::now(),
        };
        let paired = self.paired(calendar);
        paired.filter_map(|source| source.plan(here)).collect()
    }

    /// The sources that paired computers read.
    fn paired(&self, calendar: bool) -> impl Iterator<Item = Paired<'_>> {
        let shared = self.shared();
        let known = self.group.known.iter();
        let checks = known.flat_map(|(device, known)| {
            let checks = known.checks.iter();
            checks.map(move |check| (device, known, check))
        });
        let checks = checks.filter(move |(.., check)| check.service.is_inbox() != calendar);
        checks.map(move |(device, known, check)| Paired {
            device,
            computer: &known.name,
            // The schedules know what kind of computer it is.
            server: false,
            away: known.away,
            check,
            rows: shared
                .items
                .iter()
                .filter(|row| row.host.id == device && row.data.source == check.source)
                .count(),
        })
    }

    /// How the checks of each source stand, for the agents of the accounts.
    pub(crate) fn checks(&self, calendar: bool) -> Vec<Check> {
        let rows = self.source_rows(calendar).into_iter();
        rows.map(|row| {
            let (host, job) = match row.key {
                Key::Job(job) => (String::new(), Some(job)),
                Key::Paired(device, ..) => (device, None),
            };
            let stands = row.stands;
            Check {
                host,
                account: stands.account,
                service: Some(stands.service),
                job,
                state: match row.scheduled {
                    _ if stands.checking => "Checking".into(),
                    true if stands.overdue => "Overdue".into(),
                    true => "Scheduled".into(),
                    false => stands.next.clone(),
                },
                updated: stands.updated.unwrap_or("No report yet".into()),
                next: (row.scheduled && !stands.overdue).then_some(stands.next),
                failed: stands.last.is_some_and(|(failed, _)| failed),
            }
        })
        .collect()
    }

    fn source_rows(&self, calendar: bool) -> Vec<Row> {
        let now = Utc::now();
        let (zone, _) = self.today();
        let mut rows = Vec::new();
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        for job in jobs.filter(|job| job.schedule.meeting.is_none()) {
            let Some(service) = job.schedule.service else {
                continue;
            };
            if (service == Service::Calendar) != calendar {
                continue;
            }
            rows.push(self.local_row(job, service, zone, now));
        }
        let here = Here { zone, now };
        rows.extend(self.paired(calendar).map(|source| {
            let check = source.check;
            Row {
                key: Key::Paired(
                    source.device.to_owned(),
                    check.source.clone(),
                    check.service,
                ),
                stands: source.standing(here),
                scheduled: check.enabled && check.next_at.is_some(),
                away: source.away,
            }
        }));
        rows
    }

    fn local_row(&self, job: &ScheduledJob, service: Service, zone: Tz, now: DateTime<Utc>) -> Row {
        let report = if service == Service::Calendar {
            self.calendar.report_counts(job.id)
        } else {
            let report = self.inbox.report(job.id);
            report.map(|(report, items)| (report.updated_at, items.len()))
        };
        let last = job.latest.as_ref().filter(|run| !run.state.active());
        let finished = job
            .latest
            .as_ref()
            .is_some_and(|run| run.state == JobState::Finished);
        let recurring = AgentProfile::supports_recurring_checks(&job.schedule.profile);
        let jobs = self.jobs.as_ref();
        let ended = jobs.is_some_and(|jobs| jobs.has_ended(job.id));
        let start = job.next_at.filter(|_| job.enabled);
        let next = match start {
            Some(at) => due(at, zone, now),
            None if job.enable_on_success => "After this check".into(),
            None if recurring && finished && report.is_some() && !ended => "Paused".into(),
            None => "Not scheduled".into(),
        };
        Row {
            key: Key::Job(job.id),
            stands: Standing {
                service,
                account: account(&job.schedule.title, Some(service)),
                computer: self.here(),
                updated: report.map(|(at, _)| past(at, zone, now)),
                count: report.map(|(_, count)| count),
                last: last.map(|run| (run.state != JobState::Finished, past(run.at, zone, now))),
                checking: job.latest.as_ref().is_some_and(|run| run.state.active()),
                next,
                overdue: start.is_some_and(|at| overdue(at, now)),
                away: false,
                github: jobs.and_then(|jobs| jobs.github.get(&job.id).cloned()),
                held: self.holds(job),
            },
            scheduled: start.is_some(),
            away: false,
        }
    }

    /// Shows the dialog while it is open, and follows its presses.
    pub(crate) fn show_status(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
    ) -> Option<ServiceDestination> {
        let mut next = None;
        lend::open(
            self,
            |panel| &mut panel.status,
            |panel, shown| {
                let (stays, to) = panel.draw_status(ctx, client, shown, workers);
                next = to;
                stays
            },
        );
        next
    }

    /// Returns whether the dialog stays, and where the window goes.
    fn draw_status(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        shown: &mut Shown,
        workers: &[&AgentProfile],
    ) -> (bool, Option<ServiceDestination>) {
        if let Some(end) = self.changes.end(shown.sent)
            && let Some(job) = end.job
            && shown.selected == Some(Key::Job(job))
        {
            // The dialog says it, or reads the source as it is now.
            self.error = None;
            shown.review = end.error.map(|words| Review {
                note: Some(words),
                ..Review::asked(job)
            });
        }
        self.read_review(ctx, client, shown, workers);
        let rows = self.source_rows(shown.calendar);
        let page = self.status_page(shown, &rows, workers);
        let p = palette(&ctx.style().visuals);
        let (app, narrow) = (ctx.content_rect().width(), view::narrow(ctx));
        let id = Id::new("check-status");
        let seen = view::dialog(ctx, id, narrow, page::status(p, &page, app));
        let listed = Self::listed(shown, &rows);
        let mut next = None;
        let mut open = true;
        for action in seen.actions {
            match action {
                StatusAction::All => {
                    (shown.account, shown.selected, shown.review) = (None, None, None);
                }
                StatusAction::Source(at) => {
                    shown.selected = listed.get(at).map(|row| row.key.clone());
                    shown.review = None;
                }
                StatusAction::Refresh => shown.review = None,
                StatusAction::Once => self.check_change(ctx, client, shown, workers, true),
                StatusAction::Primary => {
                    self.check_change(ctx, client, shown, workers, false);
                }
                StatusAction::Agent => {
                    let selected = shown.selected.as_ref();
                    let row = rows.iter().find(|row| Some(&row.key) == selected);
                    next = row.map(|row| {
                        ServiceDestination::Account(row.stands.account.clone(), row.stands.service)
                    });
                    open = false;
                }
                StatusAction::Geni => {
                    let selected = shown.selected.as_ref();
                    let row = rows.iter().find(|row| Some(&row.key) == selected);
                    let words = row.and_then(|row| {
                        let stands = &row.stands;
                        let paired = matches!(row.key, Key::Paired(..));
                        let host = paired.then_some(stands.computer.as_str());
                        Suggestion::review(stands.service, &stands.account, &stands.computer)
                            .or_else(|| Suggestion::manage(stands.service, host))
                    });
                    next = words.map(ServiceDestination::AskGeni);
                    open = false;
                }
                StatusAction::Tools => {
                    next = Some(ServiceDestination::Tools);
                    open = false;
                }
                StatusAction::Close => open = false,
                // The dialog closes once the terminal opens.
                StatusAction::Terminal(failure) => self.open_terminal(client, failure),
            }
            ctx.request_repaint();
        }
        (open, next)
    }

    /// The rows that the list has, in its order.
    fn listed<'a>(shown: &Shown, rows: &'a [Row]) -> Vec<&'a Row> {
        let account = shown.account.as_ref();
        let listed = rows
            .iter()
            .filter(|row| account.is_none_or(|name| *name == row.stands.account));
        listed.collect()
    }

    fn status_page(&self, shown: &Shown, rows: &[Row], workers: &[&AgentProfile]) -> Status {
        let area = if shown.calendar { "Calendar" } else { "Inbox" };
        let listed = Self::listed(shown, rows);
        let selected = shown.selected.as_ref();
        let row = rows.iter().find(|row| Some(&row.key) == selected);
        let body = match row {
            Some(row) => Body::Source(Box::new(self.details(shown, row, workers))),
            None if selected.is_some() => {
                Body::Nothing("This source is unavailable to this device.".into())
            }
            None if listed.is_empty() => {
                Body::Nothing("No connected sources are available here.".into())
            }
            None => Body::List(listed.iter().map(|row| self.source_line(row)).collect()),
        };
        let tools = match &body {
            Body::Source(details) => matches!(details.control, Control::Reason(_)),
            _ => true,
        };
        let zone = self.zone_name();
        let held = match row {
            Some(row) => row.stands.held,
            None => listed.iter().all(|row| row.stands.held),
        };
        Status {
            area,
            back: selected.is_some() && !shown.alone,
            body,
            tools,
            foot: page::foot(held, &zone),
        }
    }

    /// An agent that someone takes away is there until the host confirms it.
    fn source_line(&self, row: &Row) -> Source {
        let mut line = row.stands.source();
        if let Key::Job(id) = row.key
            && self.changes.removes(id)
        {
            line.next = REMOVING.into();
            line.failed = false;
        }
        line
    }

    fn zone_name(&self) -> String {
        let zone = self.jobs.as_ref().map(|jobs| jobs.timezone.clone());
        zone.unwrap_or_else(|| "UTC".into())
    }

    fn details(&self, shown: &Shown, row: &Row, workers: &[&AgentProfile]) -> Details {
        let stands = &row.stands;
        let failed = match row.key {
            Key::Job(id) => self.failed_check(id, stands.github.is_some(), workers),
            Key::Paired(..) => None,
        };
        let terminal = match row.key {
            Key::Job(id) => self.account_entry(id),
            Key::Paired(..) => None,
        };
        Details {
            failed,
            terminal,
            source: stands.source(),
            facts: stands.facts(),
            warning: stands.warning(),
            summary_only: false,
            control: self.control(shown, row, workers),
            // An Inbox that another computer shares has no agent to talk to
            // here.
            agent: (!shown.alone && (shown.calendar || matches!(row.key, Key::Job(_)))).then(
                || {
                    let area = Area::of(stands.service).name();
                    format!("Open {} {area} agent", stands.account)
                },
            ),
            geni: !shown.alone,
        }
    }

    fn failed_check(
        &self,
        id: u64,
        github: bool,
        workers: &[&AgentProfile],
    ) -> Option<Box<FailedCheck>> {
        let one = self.recovery_of(id)?;
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        let job = jobs.into_iter().find(|job| job.id == id)?;
        let provider = brief::provider(&job.schedule.profile);
        let worker = workers
            .iter()
            .find(|worker| worker.schedule_key() == job.schedule.profile);
        let name = worker.map_or("Gone", |worker| worker.name.as_str());
        Some(Box::new(FailedCheck {
            failure: one.failure,
            problem: one.problem,
            reach: reach(provider, github),
            profile: format!("{} · {name}", provider.label()),
            folder: job.schedule.folder.display().to_string(),
            note: one.note,
            open: one.open,
        }))
    }

    fn control(&self, shown: &Shown, row: &Row, workers: &[&AgentProfile]) -> Control {
        let stands = &row.stands;
        let Key::Job(id) = row.key else {
            let words = if row.away {
                "Reconnect the original computer to check this source."
            } else {
                ELSEWHERE
            };
            return Control::Reason(words.into());
        };
        if self.offline {
            return Control::Reason("Reconnect the original computer to check this source.".into());
        }
        if let Some(words) = self.changes.waits(id) {
            return Control::Waiting(words.into());
        }
        let review = shown.review.as_ref().filter(|review| review.job == id);
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        let mut jobs = jobs.filter(|job| job.id == id);
        let Some(job) = jobs.next() else {
            return Control::Reason("This source is unavailable to this device.".into());
        };
        let worker = workers
            .iter()
            .find(|worker| worker.schedule_key() == job.schedule.profile);
        let Some(worker) = worker else {
            return Control::Reason(
                "The assigned tool is unavailable. Review Connected tools.".into(),
            );
        };
        let provider = brief::provider(&job.schedule.profile);
        let tool = format!("{} · {}", provider.label(), worker.name);
        let warning = (!stands.held).then(|| {
            let limited = self.limited().unwrap_or_default();
            Limits::of(provider, [], limited).words
        });
        if provider != Provider::Codex {
            let folder = job.schedule.folder.file_name();
            let folder = folder
                .map(|name| name.to_string_lossy())
                .unwrap_or_default();
            let checks = Checks {
                mark: AgentMark::of(provider.key(), provider.label()),
                tool,
                run: format!("Run on {} · {folder}", stands.computer),
                reading: None,
                cadence: None,
                warning,
                problem: review.and_then(|review| review.note.clone()),
                once: !stands.checking,
                primary: None,
                hint: "One-time checks leave the schedule unchanged.".into(),
            };
            return Control::Checks(Box::new(checks));
        }
        let Some(review) = review else {
            return Control::Waiting(READING.into());
        };
        if let Some(note) = &review.note {
            return Control::Stale(note.clone());
        }
        if review.at.elapsed() >= REVIEW {
            return Control::Stale(EXPIRED.into());
        }
        let Some(report) = &review.report else {
            return Control::Waiting(READING.into());
        };
        let Some(candidate) = candidate(report, worker, stands.github.as_ref()) else {
            return Control::Reason(
                "Check the assigned project and agent in Connected tools.".into(),
            );
        };
        if candidate.state == State::ManagedElsewhere {
            return Control::Reason(ELSEWHERE.into());
        }
        let (service, computer) = (stands.service, &stands.computer);
        let mut checks = Checks::offered(service, report, candidate, tool, computer);
        checks.warning = checks.warning.or(warning);
        Control::Checks(Box::new(checks))
    }

    /// Asks the host about the selected source of this computer.
    fn read_review(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        shown: &mut Shown,
        workers: &[&AgentProfile],
    ) {
        let Some(Key::Job(id)) = shown.selected else {
            return;
        };
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        let Some(job) = jobs.into_iter().find(|job| job.id == id) else {
            return;
        };
        let Some(service) = job.schedule.service else {
            return;
        };
        if brief::provider(&job.schedule.profile) != Provider::Codex
            || !workers
                .iter()
                .any(|worker| worker.schedule_key() == job.schedule.profile)
        {
            return;
        }
        let mut review = match shown.review.take() {
            Some(review) if review.job == id => review,
            _ => Review::asked(id),
        };
        let open = review.report.is_none() && review.note.is_none();
        // An allowance that is still being read can arrive a moment later.
        let reading = review.report.as_ref().is_some_and(|report| report.reading)
            && review.at.elapsed() >= Duration::from_secs(1);
        if !client.supports_service_agents() {
            review.note = Some("Update this computer to manage its checks here.".into());
        } else if review.read.is_none() && (open || reading) {
            let request = Request::review(service);
            let folder = job.schedule.folder.clone();
            let ask = Action::ServiceAgent { folder, request };
            review.read = Some(Errand::start(client, ask));
        }
        if let Some(reply) = review.read.as_ref().and_then(|read| read.take(client)) {
            review = Review::asked(id);
            match reply {
                Ok(Reply::ServiceAgent(Response::Options(report))) => review.report = Some(report),
                _ => review.note = Some(FAILED.into()),
            }
        }
        ctx.request_repaint_after(match &review.report {
            Some(report) if report.reading => Duration::from_secs(1),
            _ => REVIEW,
        });
        shown.review = Some(review);
    }

    /// "Check once", or the other button.
    fn check_change(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        shown: &mut Shown,
        workers: &[&AgentProfile],
        once: bool,
    ) {
        let Some(Key::Job(id)) = shown.selected else {
            return;
        };
        let jobs = self.jobs.iter().flat_map(|jobs| &jobs.jobs);
        let Some(job) = jobs.into_iter().find(|job| job.id == id).cloned() else {
            return;
        };
        let worker = workers
            .iter()
            .find(|worker| worker.schedule_key() == job.schedule.profile);
        let Some(worker) = worker else {
            return;
        };
        if brief::provider(&job.schedule.profile) != Provider::Codex {
            let run = Action::RunScheduledJob {
                id,
                version: job.version,
            };
            shown.review = None;
            shown.sent = self.apply(client, Order::of(id, run));
            return;
        }
        let Some(review) = shown.review.as_ref() else {
            return;
        };
        if review.at.elapsed() >= REVIEW {
            return;
        }
        let Some(report) = &review.report else {
            return;
        };
        let source = self.jobs.as_ref().and_then(|jobs| jobs.github.get(&id));
        let Some(candidate) = candidate(report, worker, source) else {
            return;
        };
        let change = if once {
            Change::CheckOnce
        } else {
            candidate.offers()
        };
        let Some(request) = report.confirm(&candidate.offer, change) else {
            return;
        };
        let folder = job.schedule.folder.clone();
        let order = Order {
            steps: vec![Step::Ask(Action::ServiceAgent { folder, request })],
            job: Some(id),
            says: match change {
                Change::CheckOnce => "Starting the check…",
                _ => "Saving the change…",
            },
            done: None,
        };
        shown.sent = self.apply(client, order);
        // The next frame says how it ended.
        ctx.request_repaint();
    }
}

/// The agent of the job among those that the host offers, with the source that
/// the job reads. The host can offer another source for the same agent.
fn candidate<'a>(
    report: &'a Report,
    worker: &AgentProfile,
    source: Option<&GithubSource>,
) -> Option<&'a Candidate> {
    let label = worker.label();
    let repository = source.map(|source| source.repository.as_str());
    let same = |one: &&Candidate| {
        one.github.as_deref() == repository
            && one
                .name
                .strip_prefix(&label)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(" · "))
    };
    report.choices.iter().find(same)
}

#[cfg(test)]
mod tests;
