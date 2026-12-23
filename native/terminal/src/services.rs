use crate::jobs::removal::{self, Asked};
use chrono_tz::Tz;
use eframe::egui;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_native_terminal::ui::{
    Density, InboxHeader, Listed, StartPane,
    assistant::setup::Suggestion,
    group::CheckList,
    inbox_page,
    page::{SmallStyle, small_button},
    task_list::ListPane,
    toast,
};
use togle_session::{
    Action, AgentProfile, InboxItem, JobState, Reply, ScheduledJob, ScheduledJobs, Service,
    ServiceReport, ServiceRows,
};

mod calendar;
mod connection;
mod discussion;
mod group;
mod review;
mod shared_inbox;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use calendar::{AgentCalendar, CalendarVisibility, SharedRow};
pub(crate) use calendar::{Calendars, SharedEvent};
use connection::{Connect, ConnectionDraft, Form};

pub enum ServiceDestination {
    AskGeni(Suggestion),
    Profiles,
    Run(u64),
    Task(u64),
    Schedule(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct InboxUpdate {
    job: u64,
    checked_at: i64,
    published_run: Option<u64>,
    index: usize,
}

struct CachedReport {
    run: Option<(u64, JobState)>,
    report: Option<ServiceReport>,
    published_run: Option<u64>,
    fetched: Instant,
}

#[derive(Default)]
struct InboxView {
    reports: BTreeMap<u64, CachedReport>,
    selected_update: Option<InboxUpdate>,
    summary: Option<shared_inbox::Summary>,
    review_on_narrow: bool,
    /// A form for a new agent has the page, so no row is marked.
    adding: bool,
}

enum InboxNavigation {
    Source(u64),
    Update(InboxUpdate),
    Summary(shared_inbox::Summary),
    Chat(String, togle_session::InboxAccess),
    AddConnection,
    AskGeni(Suggestion),
}

impl InboxView {
    fn refresh(&mut self, client: &mut Client, jobs: &ScheduledJobs) {
        let selected_thread = self.selected_update.and_then(|update| {
            self.item(update)?
                .thread
                .clone()
                .map(|thread| (update.job, thread))
        });
        self.reports.retain(|id, _| {
            jobs.jobs
                .iter()
                .any(|job| job.id == *id && inbox_source(job))
        });
        for job in jobs.jobs.iter().filter(|job| inbox_source(job)) {
            let run = job.latest.as_ref().map(|run| (run.id, run.state));
            if self.reports.get(&job.id).is_some_and(|cached| {
                cached.fetched.elapsed() < Duration::from_secs(5)
                    && (cached.run == run || run.is_some_and(|(_, state)| state.active()))
            }) {
                continue;
            }
            if let Ok(Reply::ServiceReports(reports)) =
                client.call(Action::ServiceReports { job: job.id })
            {
                let report = reports.into_iter().find(|report| {
                    report.job == job.id && matches!(report.rows, ServiceRows::Inbox { .. })
                });
                let published_run = report
                    .as_ref()
                    .and_then(|report| report.published_run)
                    .or_else(|| match run {
                        Some((id, JobState::Finished)) => Some(id),
                        _ => self
                            .reports
                            .get(&job.id)
                            .and_then(|cached| cached.published_run),
                    });
                self.reports.insert(
                    job.id,
                    CachedReport {
                        run,
                        report,
                        published_run,
                        fetched: Instant::now(),
                    },
                );
            }
        }
        if let Some((job, thread)) = selected_thread
            && let Some((report, items)) = self.report(job)
            && let Some(index) = items
                .iter()
                .position(|item| item.thread.as_deref() == Some(&thread))
        {
            self.selected_update = Some(InboxUpdate {
                job,
                checked_at: report.updated_at,
                published_run: self.published_run(job),
                index,
            });
        }
    }

    fn report(&self, job: u64) -> Option<(&ServiceReport, &[InboxItem])> {
        let report = self.reports.get(&job)?.report.as_ref()?;
        let ServiceRows::Inbox { items } = &report.rows else {
            return None;
        };
        Some((report, items))
    }

    fn item(&self, update: InboxUpdate) -> Option<&InboxItem> {
        let (report, items) = self.report(update.job)?;
        (report.updated_at == update.checked_at
            && self.published_run(update.job) == update.published_run)
            .then(|| items.get(update.index))
            .flatten()
    }

    fn published_run(&self, job: u64) -> Option<u64> {
        self.reports
            .get(&job)
            .and_then(|cached| cached.published_run)
    }

    fn updates<'a>(
        &'a self,
        jobs: &'a [&ScheduledJob],
    ) -> Vec<(&'a ScheduledJob, InboxUpdate, &'a InboxItem)> {
        let mut updates = Vec::new();
        for &job in jobs {
            if let Some((report, items)) = self.report(job.id) {
                updates.extend(items.iter().enumerate().map(|(index, item)| {
                    (
                        job,
                        InboxUpdate {
                            job: job.id,
                            checked_at: report.updated_at,
                            published_run: self.published_run(job.id),
                            index,
                        },
                        item,
                    )
                }));
            }
        }
        updates
            .sort_by_key(|(_, update, _)| (Reverse(update.checked_at), update.job, update.index));
        updates
    }
}

fn inbox_source(job: &ScheduledJob) -> bool {
    job.schedule.service.is_some_and(Service::is_inbox)
}

#[derive(Default)]
pub struct ServicePanel {
    jobs: Option<ScheduledJobs>,
    selected: Option<u64>,
    refreshed: Option<Instant>,
    /// The host did not answer the last read, so nothing can change now.
    offline: bool,
    editor: Option<ConnectionDraft>,
    /// The agent that someone wants to remove.
    removing: Option<removal::Question>,
    error: Option<String>,
    inbox: InboxView,
    group: group::Group,
    discussion: discussion::DiscussionPanel,
    calendar: calendar::CalendarView,
    unread: Option<(Instant, usize)>,
}

impl ServicePanel {
    pub fn has_unfinished_input(&self) -> bool {
        self.editor.is_some()
            || self.calendar.settings_open
            || self.discussion.has_input()
            || self.group.has_input()
    }

    /// Clears a request to a paired device when the connection that asked has closed.
    pub fn settle(&mut self, client: &Client) {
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
        self.group.sync(ctx, client, peers, page, active);
    }

    pub fn group_unread(&self, directory: &crate::devices::PairedSessions) -> usize {
        let now = Instant::now();
        directory
            .shared_services(now)
            .filter_map(|(host, status, at)| {
                let count = status.inbox?;
                if self.group.scope(&host.device) == host.project_task_scope.as_deref() {
                    self.group
                        .feed
                        .newer_count(&host.device, at, now)
                        .or(Some(count))
                } else {
                    Some(count)
                }
            })
            .sum()
    }

    pub fn unread_count(&mut self, ctx: &egui::Context, client: &mut Client) -> usize {
        let interval = Duration::from_secs(2);
        ctx.request_repaint_after(interval);
        if let Some((checked, count)) = self.unread
            && checked.elapsed() < interval
        {
            return count;
        }
        let count = match client
            .supports_inbox_handling()
            .then(|| client.call(Action::InboxUnread))
        {
            Some(Ok(Reply::InboxUnread(count))) => count,
            _ => self
                .inbox
                .reports
                .keys()
                .filter_map(|job| self.inbox.report(*job))
                .flat_map(|(_, items)| items)
                .filter(|item| !item.handled)
                .count(),
        };
        self.unread = Some((Instant::now(), count));
        count
    }

    pub fn configure(&mut self, service: Service) {
        if service == Service::Calendar {
            self.calendar.settings_open = true;
        }
        self.editor = Some(ConnectionDraft::new(service));
        self.error = None;
    }

    /// Lets go of every agent that is gone, also when another page or another
    /// window removed it.
    fn forget_removed(&mut self) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        let exists = |id: u64| jobs.jobs.iter().any(|job| job.id == id);
        if self.selected.is_some_and(|id| !exists(id)) {
            self.selected = None;
            self.inbox.selected_update = None;
            self.inbox.review_on_narrow = false;
        }
        self.inbox.reports.retain(|id, _| exists(*id));
        self.calendar.keep(exists);
        self.discussion.keep(exists);
    }

    /// Asks before an agent goes, with the words that Tasks has.
    fn ask_removal(&mut self, ctx: &egui::Context, client: &mut Client) {
        let (Some(question), Some(jobs)) = (self.removing, &self.jobs) else {
            return;
        };
        let answer = question.show(ctx, jobs, !self.offline);
        if matches!(answer, Asked::Open) {
            return;
        }
        self.removing = None;
        self.refreshed = None;
        ctx.request_repaint();
        self.error = match answer {
            Asked::Open | Asked::Kept => return,
            Asked::Changed => Some(removal::CHANGED.into()),
            Asked::Remove(action) => match client.call(*action) {
                Ok(Reply::Ok) => {
                    self.removed(question.job());
                    None
                }
                Ok(Reply::Error(error)) => Some(error),
                _ => Some(
                    "Could not confirm the removal. Check the list before you try again.".into(),
                ),
            },
        };
    }

    /// Nothing of a removed agent stays on the screen until the next report.
    fn removed(&mut self, job: u64) {
        if let Some(jobs) = &mut self.jobs {
            jobs.jobs.retain(|row| row.id != job);
        }
        self.forget_removed();
        self.unread = None;
    }

    pub fn show_inbox(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        folder: &str,
    ) -> Option<ServiceDestination> {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            let reply = client.call(Action::ScheduledJobs);
            self.offline = !matches!(reply, Ok(Reply::ScheduledJobs(_)));
            if let Ok(Reply::ScheduledJobs(jobs)) = reply {
                self.inbox.refresh(client, &jobs);
                self.jobs = Some(jobs);
                self.forget_removed();
            }
        }

        let connections: Vec<_> = self
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .filter(|job| inbox_source(job))
            .collect();
        let timezone = self
            .jobs
            .as_ref()
            .map_or("UTC", |jobs| jobs.timezone.as_str());
        let zone = timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
        if self
            .inbox
            .selected_update
            .is_some_and(|update| self.inbox.item(update).is_none())
        {
            self.inbox.selected_update = None;
        }
        if self.selected.is_none()
            && !self.inbox.selected_shared(&self.group)
            && let Some(nav) = self.inbox.first(&connections, &self.group)
        {
            match nav {
                InboxNavigation::Source(id) => self.selected = Some(id),
                InboxNavigation::Update(update) => {
                    self.selected = Some(update.job);
                    self.inbox.selected_update = Some(update);
                }
                InboxNavigation::Chat(device, access) => self.group.chat.select(&device, &access),
                InboxNavigation::Summary(summary) => self.inbox.summary = Some(summary),
                InboxNavigation::AddConnection | InboxNavigation::AskGeni(_) => {}
            }
        }
        let page = ctx.available_rect();
        let opened = self.selected.is_some() || self.inbox.selected_shared(&self.group);
        let reads = self.editor.is_some() || self.inbox.review_on_narrow && opened;
        let mut pane = ListPane::inbox(ctx, reads);
        let alone = pane.alone();
        self.inbox.adding = self.editor.is_some();
        let feed = pane.list(ctx, |ui| {
            self.inbox.feed(
                ui,
                &connections,
                self.selected,
                zone,
                self.jobs.is_none(),
                &self.group,
            )
        });
        let mut navigation = feed.flatten();
        let mut action = None;
        let mut destination = None;
        let mut connect = None;
        pane.details(ctx, |ui| {
            if let Some(draft) = &mut self.editor {
                let form = Form {
                    workers,
                    folder,
                    timezone,
                };
                connect = show_connection(ui, draft, form, alone);
                return;
            }
            let mut back = false;
            if self.inbox.selected_shared(&self.group) {
                back = self
                    .inbox
                    .shared_review(ui, &mut self.group, client, zone, alone);
            } else if let Some(jobs) = &self.jobs
                && let Some(job) = connections.iter().find(|job| Some(job.id) == self.selected)
            {
                let source = review::Source {
                    job,
                    jobs,
                    online: !self.offline,
                    workers,
                    zone,
                    back: alone,
                };
                let review = self.inbox.review(ui, source, client, &mut self.discussion);
                action = review.action;
                destination = review.destination;
                navigation = review
                    .open
                    .map(InboxNavigation::Update)
                    .or(navigation.take());
                back = review.back;
                if review.remove {
                    self.removing = Some(removal::Question::new(job));
                    ctx.request_repaint();
                }
            } else {
                let start = StartPane {
                    listed: Listed::Inbox,
                    title: "Inbox",
                    text: "Updates from your background agents open here.",
                    action: self.jobs.is_some().then_some("Add connection"),
                };
                if start.show(ui) {
                    navigation = Some(InboxNavigation::AddConnection);
                }
            }
            if back {
                self.inbox.review_on_narrow = false;
                ctx.request_repaint();
            }
        });
        self.show_problem(ctx, page);

        match connect {
            None => {}
            Some(Connect::Check(check)) => action = Some(*check),
            Some(Connect::Profiles) => destination = Some(ServiceDestination::Profiles),
            Some(Connect::Cancel) => {
                self.editor = None;
                ctx.request_repaint();
            }
        }
        if let Some(navigation) = navigation {
            if !matches!(navigation, InboxNavigation::AskGeni(_)) {
                self.inbox.summary = None;
                self.group.chat.close();
                self.group.error = None;
                // The form would hide what someone just opened.
                if !matches!(navigation, InboxNavigation::AddConnection) {
                    self.editor = None;
                }
            }
            match navigation {
                InboxNavigation::Summary(summary) => {
                    self.inbox.summary = Some(summary);
                    self.inbox.review_on_narrow = true;
                }
                InboxNavigation::Chat(device, access) => {
                    self.group.chat.select(&device, &access);
                    self.inbox.review_on_narrow = true;
                }
                InboxNavigation::Source(id) => {
                    self.selected = Some(id);
                    self.inbox.selected_update = None;
                    self.inbox.review_on_narrow = true;
                }
                InboxNavigation::Update(update) => {
                    self.selected = Some(update.job);
                    self.inbox.selected_update = Some(update);
                    self.inbox.review_on_narrow = true;
                }
                InboxNavigation::AskGeni(suggestion) => {
                    destination = Some(ServiceDestination::AskGeni(suggestion))
                }
                InboxNavigation::AddConnection => {
                    if workers.is_empty() {
                        destination = Some(ServiceDestination::Profiles);
                    } else if self.editor.is_none() {
                        self.configure(Service::Email);
                    }
                }
            }
            ctx.request_repaint();
        }
        if let Some(action) = action {
            self.apply(ctx, client, action);
        }
        self.ask_removal(ctx, client);
        destination
    }

    /// Stands over the page, so it pushes nothing down. A read that failed
    /// says so until one works again.
    fn show_problem(&mut self, ctx: &egui::Context, page: egui::Rect) {
        let id = egui::Id::new("inbox-message");
        if let Some(error) = self.error.as_ref().or(self.group.error.as_ref()) {
            if toast(ctx, id, page, error, Some("Dismiss")) {
                self.error = None;
                self.group.error = None;
            }
        } else if self.selected.is_some()
            && self.editor.is_none()
            && !self.inbox.selected_shared(&self.group)
            && let Some(problem) = self.discussion.unread()
        {
            toast(ctx, id, page, problem, None);
        } else if self.offline {
            let text = "Could not read your agents. Trying again.";
            toast(ctx, id, page, text, None);
        }
    }

    fn apply(&mut self, ctx: &egui::Context, client: &mut Client, action: Action) {
        self.refreshed = None;
        let conversation = match &action {
            Action::Inbox { target, command } => Some((*target, command.clone())),
            _ => None,
        };
        self.error = match client.call(action) {
            Ok(Reply::InboxDiscussion(view)) => {
                if let Some((target, command)) = conversation {
                    if matches!(command, togle_session::InboxCommand::SetHandled { .. }) {
                        self.unread = None;
                        if let Some(cached) = self.inbox.reports.get_mut(&target.job) {
                            cached.fetched = Instant::now() - Duration::from_secs(6);
                        }
                    }
                    self.discussion.received(target, &command, view);
                }
                None
            }
            Ok(Reply::ServiceConnected { job, run }) => {
                self.selected = Some(job);
                self.editor = None;
                self.inbox.selected_update = None;
                self.inbox.review_on_narrow = true;
                run.notice
            }
            Ok(Reply::JobRun(_) | Reply::ScheduledJob(_)) => None,
            Ok(Reply::InboxHandled { report, unread }) => {
                if let Some(cached) = self.inbox.reports.get_mut(&report.job) {
                    cached.report = Some(report);
                }
                self.unread = Some((Instant::now(), unread));
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not update the service connection.".into()),
        };
        ctx.request_repaint();
    }
}

/// When the agents last checked. It is the first line over the rows of Inbox
/// and Meetings.
fn check_status(ui: &mut egui::Ui, checks: &CheckList) -> Option<Suggestion> {
    let inset = egui::Frame::NONE.inner_margin(egui::Margin {
        left: 7,
        right: 7,
        top: 0,
        bottom: if checks.is_empty() { 0 } else { 8 },
    });
    inset
        .show(ui, |ui| checks.show(ui, Density::Desktop, true))
        .inner
}

/// A new background agent, in the page beside the list.
fn show_connection(
    ui: &mut egui::Ui,
    draft: &mut ConnectionDraft,
    form: Form<'_>,
    alone: bool,
) -> Option<Connect> {
    let header = InboxHeader {
        service: Some(draft.service),
        title: "Add connection",
        status: "Reads a service through one of your agents",
        private: false,
        paused: None,
        back: alone,
    };
    if header.show(ui, Density::Desktop).is_some() {
        return Some(Connect::Cancel);
    }
    inbox_page(ui, Density::Desktop, |ui| {
        ui.spacing_mut().item_spacing.y = 10.;
        draft.show(ui, form)
    })
}

/// What someone can do with the checks of one agent, and how the last went.
fn check_controls(
    ui: &mut egui::Ui,
    job: &ScheduledJob,
    calendar: bool,
) -> (Option<Action>, Option<ServiceDestination>) {
    let density = Density::Desktop;
    let busy = removal::busy(job);
    let mut action = None;
    let mut destination = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(10., 6.);
        let quiet = |ui: &mut egui::Ui, text: &str| {
            let ink = theme::palette(ui.visuals()).muted;
            ui.label(egui::RichText::new(text).size(12.).color(ink));
        };
        let check = match (calendar, busy) {
            (true, _) => "Sync now",
            (false, true) => "Checking…",
            (false, false) => "Run now",
        };
        if small_button(ui, density, check, SmallStyle::Plain, !busy).clicked() {
            action = Some(Action::RunScheduledJob {
                id: job.id,
                version: job.version,
            });
        }
        let cadence = if job.enable_on_success {
            "Cancel recurring setup"
        } else if job.enabled {
            "Pause checks"
        } else if calendar {
            "Check every 30 minutes"
        } else {
            "Check on weekdays"
        };
        if !job.enabled
            && !job.enable_on_success
            && !AgentProfile::supports_recurring_checks(&job.schedule.profile)
        {
            quiet(ui, "Manual checks only");
        } else if small_button(ui, density, cadence, SmallStyle::Plain, true).clicked() {
            action = Some(Action::SetScheduleEnabled {
                id: job.id,
                version: job.version,
                enabled: !job.enabled && !job.enable_on_success,
            });
        }
        if let Some(run) = &job.latest {
            let status = match run.state {
                JobState::Starting => "Starting check",
                JobState::Working => "Checking",
                JobState::Finished => "Checked",
                JobState::Failed => "Check failed",
                JobState::Interrupted => "Check interrupted",
                JobState::Skipped => "Check skipped",
            };
            quiet(ui, run.notice.as_deref().unwrap_or(status));
            if let Some(id) = run.session
                && small_button(ui, density, "Open check", SmallStyle::Quiet, true).clicked()
            {
                destination = Some(ServiceDestination::Run(id));
            }
        }
    });
    (action, destination)
}
