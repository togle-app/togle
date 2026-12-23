use chrono_tz::Tz;
use eframe::egui;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{theme, ui::assistant::setup::Suggestion};
use togle_session::{
    Action, AgentProfile, InboxItem, JobState, Reply, ScheduledJob, ScheduledJobs, Service,
    ServiceReport, ServiceRows,
};

mod calendar;
mod discussion;
mod group;
mod review;
mod shared_inbox;
#[cfg(test)]
pub(crate) use calendar::{AgentCalendar, CalendarVisibility, SharedRow};
pub(crate) use calendar::{Calendars, SharedEvent};

pub enum ServiceDestination {
    AskGeni(Suggestion),
    Profiles,
    Run(u64),
    Task(u64),
    Schedule(u64),
}

struct ConnectionDraft {
    service: Service,
    profile: String,
    recurring: bool,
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
    editor: Option<ConnectionDraft>,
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
        self.editor = Some(ConnectionDraft {
            service,
            profile: String::new(),
            recurring: false,
        });
        self.error = None;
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
            if let Ok(Reply::ScheduledJobs(jobs)) = client.call(Action::ScheduledJobs) {
                self.inbox.refresh(client, &jobs);
                self.jobs = Some(jobs);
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
            .selected
            .is_some_and(|id| !connections.iter().any(|job| job.id == id))
        {
            self.selected = None;
            self.inbox.selected_update = None;
        }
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
        let split = ctx.available_rect().width() > 645.0;
        let margin = egui::Margin {
            left: 10,
            right: 10,
            top: 15,
            bottom: 0,
        };
        let mut navigation = None;
        let mut action = None;
        let mut destination = None;
        if split {
            let colors = theme::palette(&ctx.style().visuals);
            let feed = egui::SidePanel::left("inbox-feed-panel")
                .default_width(308.0)
                .width_range(270.0..=340.0)
                .show_separator_line(false)
                .frame(egui::Frame::new().fill(colors.surface).inner_margin(margin))
                .show(ctx, |ui| {
                    navigation = self.inbox.feed(
                        ui,
                        &connections,
                        self.selected,
                        zone,
                        self.jobs.is_none(),
                        &self.group,
                    );
                });
            let edge = feed.response.rect;
            ctx.layer_painter(feed.response.layer_id).line_segment(
                [edge.right_top(), edge.right_bottom()],
                egui::Stroke::new(1.0_f32, colors.line),
            );
        }
        let page = egui::Frame::NONE.fill(theme::palette(&ctx.style().visuals).surface);
        egui::CentralPanel::default().frame(page).show(ctx, |ui| {
            let padded = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(20, 15));
            if self.editor.is_some() {
                padded.show(ui, |ui| {
                    ui.label(egui::RichText::new("Add connection").font(theme::display(22.0)));
                    if let Some(error) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                    (action, destination) =
                        connection_editor(ui, &mut self.editor, workers, folder, timezone, false);
                });
                return;
            }
            if !split
                && (!self.inbox.review_on_narrow
                    || self.selected.is_none() && !self.inbox.selected_shared(&self.group))
            {
                egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
                    navigation = self.inbox.feed(
                        ui,
                        &connections,
                        self.selected,
                        zone,
                        self.jobs.is_none(),
                        &self.group,
                    );
                });
                return;
            }
            let errors = [&self.error, &self.group.error];
            if errors.iter().any(|error| error.is_some()) {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(20, 8))
                    .show(ui, |ui| {
                        for error in errors.into_iter().flatten() {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    });
            }
            let mut back = !split
                && ui
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if self.inbox.selected_shared(&self.group) {
                back |= self
                    .inbox
                    .shared_review(ui, &mut self.group, client, zone, !split);
            } else if let Some(job) = connections.iter().find(|job| Some(job.id) == self.selected) {
                let source = review::Source {
                    job,
                    workers,
                    zone,
                    back: !split,
                };
                let review = self.inbox.review(ui, source, client, &mut self.discussion);
                action = review.action;
                destination = review.destination;
                navigation = review
                    .open
                    .map(InboxNavigation::Update)
                    .or(navigation.take());
                back |= review.back;
            }
            if back {
                self.inbox.review_on_narrow = false;
                ctx.request_repaint();
            }
        });

        if let Some(navigation) = navigation {
            self.inbox.summary = None;
            self.group.chat.close();
            self.group.error = None;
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
        destination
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

fn connection_editor(
    ui: &mut egui::Ui,
    editor: &mut Option<ConnectionDraft>,
    workers: &[&AgentProfile],
    folder: &str,
    timezone: &str,
    calendar: bool,
) -> (Option<Action>, Option<ServiceDestination>) {
    let Some(ConnectionDraft {
        service,
        profile,
        recurring,
    }) = editor
    else {
        return (None, None);
    };
    if profile.is_empty()
        && let [worker] = workers
    {
        *profile = worker.schedule_key();
    }
    let mut action = None;
    let mut destination = None;
    let mut cancel = false;
    let frame = if calendar {
        egui::Frame::NONE
    } else {
        egui::Frame::group(ui.style())
    };
    frame.show(ui, |ui| {
        if !calendar {
            ui.horizontal_wrapped(|ui| {
                for kind in Service::INBOX {
                    ui.selectable_value(service, kind, kind.label());
                }
            });
        }
        if calendar {
            ui.label("Use an agent’s calendar");
            ui.weak("Read the next 7 days through a profile with calendar MCP access. Each check uses that profile’s allowance.");
        } else {
            ui.label("Use a profile with an authorized MCP connection.");
        }
        if workers.is_empty() && ui.button("Set up an agent profile").clicked() {
            destination = Some(ServiceDestination::Profiles);
        }
        let mut profiles = egui::ComboBox::from_id_salt("service-profile").selected_text(
            workers
                .iter()
                .find(|worker| worker.schedule_key() == *profile)
                .map_or_else(|| "Choose a profile".into(), |worker| worker.label()),
        );
        if calendar {
            ui.add_space(5.0);
            profiles = profiles.width(ui.available_width());
        }
        ui.scope(|ui| {
            if calendar {
                ui.spacing_mut().interact_size.y = 35.0;
            }
            profiles.show_ui(ui, |ui| {
                for worker in workers {
                    ui.selectable_value(profile, worker.schedule_key(), worker.label());
                }
            });
        });
        let can_schedule = AgentProfile::supports_recurring_checks(profile);
        if !can_schedule {
            *recurring = false;
        }
        if can_schedule || profile.is_empty() {
            ui.add_enabled(can_schedule, egui::Checkbox::new(
                recurring,
                if calendar {
                    "Check every 30 minutes after setup"
                } else {
                    "Check at 9:00 on weekdays after setup"
                },
            ))
            .on_hover_text(format!(
                "{timezone} · Uses the selected profile’s configured model and billing"
            ));
        } else {
            ui.weak("One-time check. Automatic checks need a Codex profile with verified allowance.");
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    workers
                        .iter()
                        .any(|worker| worker.schedule_key() == *profile),
                    egui::Button::new(if calendar { "Check calendar" } else { "Connect and check" }),
                )
                .clicked()
            {
                action = Some(Action::ConnectService {
                    service: *service,
                    profile: profile.clone(),
                    folder: PathBuf::from(folder),
                    recurring: *recurring,
                });
            }
            cancel = ui.button("Cancel").clicked();
        });
    });
    if cancel {
        *editor = None;
    }
    (action, destination)
}

fn check_controls(
    ui: &mut egui::Ui,
    job: &ScheduledJob,
    calendar: bool,
) -> (Option<Action>, Option<ServiceDestination>) {
    let busy = job.latest.as_ref().is_some_and(|run| run.state.active());
    let mut action = None;
    let mut destination = None;
    ui.horizontal_wrapped(|ui| {
        let check = match (calendar, busy) {
            (true, _) => "Sync now",
            (false, true) => "Checking…",
            (false, false) => "Run now",
        };
        if ui.add_enabled(!busy, egui::Button::new(check)).clicked() {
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
            ui.weak("Manual checks only");
        } else if ui.button(cadence).clicked() {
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
            ui.label(run.notice.as_deref().unwrap_or(status));
            if let Some(id) = run.session
                && ui.button("Open check").clicked()
            {
                destination = Some(ServiceDestination::Run(id));
            }
        }
    });
    (action, destination)
}

#[cfg(test)]
mod tests {
    use super::{review::show_inbox_item, *};
    use togle_session::{Repeat, Schedule};

    fn source(id: u64, service: Service) -> ScheduledJob {
        ScheduledJob {
            id,
            version: 1,
            schedule: Schedule {
                title: service.label().into(),
                instructions: String::new(),
                profile: "fixture".into(),
                folder: PathBuf::from("fixture"),
                first_day: "2026-12-21".into(),
                time: "09:00".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Weekdays,
                service: Some(service),
                meeting: None,
            },
            enabled: true,
            enable_on_success: false,
            next_at: None,
            latest: None,
        }
    }

    fn report(job: u64, run: u64, at: i64, title: &str) -> CachedReport {
        CachedReport {
            run: Some((run, JobState::Finished)),
            published_run: Some(run),
            fetched: Instant::now(),
            report: Some(ServiceReport {
                job,
                updated_at: at,
                published_run: Some(run),
                rows: ServiceRows::Inbox {
                    items: vec![InboxItem {
                        title: title.into(),
                        sender: None,
                        due: None,
                        urgent: false,
                        next: "Review the result.".into(),
                        draft: None,
                        thread: None,
                        handled: false,
                        state_version: 0,
                    }],
                },
            }),
        }
    }

    #[test]
    fn inbox_copy_keeps_the_update_and_its_private_draft_separate() {
        let mut report = report(3, 7, 120, "Email update").report.unwrap();
        let ServiceRows::Inbox { items } = &mut report.rows else {
            panic!("expected Inbox fixture");
        };
        let item = &mut items[0];
        item.draft = Some("Private draft text.".into());
        let update = InboxUpdate {
            job: 3,
            checked_at: 120,
            published_run: Some(7),
            index: 0,
        };
        let ctx = egui::Context::default();
        theme::apply_desktop(&ctx);
        ctx.style_mut(|style| style.animation_time = 0.0);
        let draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 480.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| show_inbox_item(ui, update, item));
                },
            )
        };
        let find = |output: &egui::FullOutput, label| {
            output.shapes.iter().find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                (text.galley.text() == label).then(|| text.visual_bounding_rect().center())
            })
        };
        let click = |label| {
            let pos = find(&draw(Vec::new()), label).expect("visible copy control");
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw(vec![egui::Event::PointerMoved(pos), button(true)]);
            draw(vec![button(false)])
        };
        let copied = |output: egui::FullOutput| {
            output
                .platform_output
                .commands
                .into_iter()
                .filter_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(find(&draw(Vec::new()), "Copy draft").is_none());
        assert_eq!(copied(click("Copy update")), ["Review the result."]);
        assert!(copied(click("Private draft")).is_empty());
        assert_eq!(copied(click("Copy draft")), ["Private draft text."]);
    }

    #[test]
    fn inbox_opens_a_report_update_without_retargeting_it_after_refresh() {
        let mut inbox = InboxView::default();
        let email = source(3, Service::Email);
        let slack = source(4, Service::Slack);
        let sources = [&email, &slack];
        assert!(!inbox_source(&source(5, Service::Calendar)));
        assert!(inbox_source(&source(6, Service::Github)));
        inbox
            .reports
            .insert(email.id, report(email.id, 6, 120, "Email update"));
        inbox
            .reports
            .insert(slack.id, report(slack.id, 7, 180, "Slack update"));
        let first = inbox.updates(&sources)[0].1;
        assert_eq!(first.job, slack.id);
        let ctx = egui::Context::default();
        theme::apply_desktop(&ctx);
        let draw = |events| {
            let mut navigation = None;
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(310.0, 480.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        navigation = inbox.feed(
                            ui,
                            &sources,
                            None,
                            chrono_tz::UTC,
                            false,
                            &Default::default(),
                        );
                    });
                },
            );
            (output, navigation)
        };
        let position = draw(Vec::new())
            .0
            .shapes
            .iter()
            .find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                (text.galley.text() == "Slack update").then(|| text.visual_bounding_rect().center())
            })
            .expect("visible Slack update");
        let pointer = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(position), pointer(true)]);
        assert!(
            matches!(draw(vec![pointer(false)]).1, Some(InboxNavigation::Update(update)) if update == first)
        );

        inbox
            .reports
            .insert(slack.id, report(slack.id, 8, 180, "Replacement"));
        assert!(inbox.item(first).is_none());
        assert_eq!(inbox.updates(&sources)[0].2.title, "Replacement");
    }
}
