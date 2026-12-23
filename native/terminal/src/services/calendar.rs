use super::{CachedReport, ServiceDestination, ServicePanel, check_controls, connection_editor};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_native_terminal::ui::{
    Density,
    agenda::{AgendaDates, MeetingGroup, MeetingRow, scope_color},
};
use togle_session::{
    Action, AgentProfile, CalendarConnectionRef, CalendarEvent, Meeting, MeetingCalendar, Reply,
    ScheduledJob, Service, ServiceRows,
};

mod shared;
pub(crate) use shared::SharedEvent;

pub enum CalendarSelection {
    Shared(SharedEvent),
    Saved(u64),
    Event(MeetingCalendar),
}

#[derive(Default)]
pub(super) struct CalendarView {
    pub(super) settings_open: bool,
    ask_geni: Option<super::Suggestion>,
    reports: BTreeMap<u64, CachedReport>,
    visibility: Option<CalendarVisibility>,
    dates: AgendaDates,
    disconnect: Option<PendingDisconnect>,
    unavailable: bool,
}

struct PendingDisconnect {
    connection: CalendarConnectionRef,
    label: String,
}

enum CalendarDialog {
    Open,
    Close,
    CancelDisconnect,
    ConfirmDisconnect,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct CalendarVisibility {
    hidden: BTreeSet<u64>,
    /// Opaque pairing scopes keep a calendar visibility choice on its owner.
    shared: BTreeMap<String, BTreeSet<u64>>,
    hide_local: bool,
}

impl CalendarVisibility {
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
        ctx.request_repaint_after(interval);
        if self.refreshed.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.refreshed = Some(Instant::now());
        let Ok(Reply::ScheduledJobs(jobs)) = client.call(Action::ScheduledJobs) else {
            self.calendar.unavailable = true;
            self.calendar.reports.clear();
            return;
        };
        self.calendar.unavailable = false;
        let connections: Vec<_> = jobs.jobs.iter().filter(|job| calendar_job(job)).collect();
        self.calendar
            .reports
            .retain(|id, _| connections.iter().any(|job| job.id == *id));
        for job in &connections {
            let run = job.latest.as_ref().map(|run| (run.id, run.state));
            if self.calendar.reports.get(&job.id).is_some_and(|cached| {
                cached.run == run && cached.fetched.elapsed() < Duration::from_secs(8)
            }) {
                continue;
            }
            let report = match client.call(Action::ServiceReports { job: job.id }) {
                Ok(Reply::ServiceReports(mut reports)) => reports.pop(),
                _ => None,
            };
            self.calendar.reports.insert(
                job.id,
                CachedReport {
                    run,
                    report,
                    published_run: None,
                    fetched: Instant::now(),
                },
            );
        }
        if jobs.calendar_disconnect
            && let Some(previous) = &self.calendar.visibility
        {
            let mut visibility = previous.clone();
            visibility
                .hidden
                .retain(|id| connections.iter().any(|job| job.id == *id));
            if visibility.hidden != previous.hidden && visibility.save() {
                self.calendar.visibility = Some(visibility);
            }
        }
        self.jobs = Some(jobs);
    }

    pub fn open_calendar_settings(&mut self) {
        if self.editor.is_none() {
            self.configure(Service::Calendar);
        } else {
            self.calendar.settings_open = true;
        }
    }

    /// Nothing stays behind a closed dialog. A form that nobody sees would keep the window from taking a new version.
    fn close_calendar_settings(&mut self) {
        self.calendar.settings_open = false;
        self.calendar.disconnect = None;
        self.editor = None;
    }

    pub fn show_scope_dots(&self, ui: &mut egui::Ui) {
        let jobs = self.jobs.iter().flat_map(|current| &current.jobs);
        let visible = jobs.filter(|job| {
            calendar_job(job)
                && self
                    .calendar
                    .visibility
                    .as_ref()
                    .is_some_and(|visibility| !visibility.hidden.contains(&job.id))
        });
        let local = visible.take(4).map(|job| job.id);
        let remote = self
            .shared_sources()
            .into_iter()
            .filter_map(|((scope, id), (color, _))| {
                let hidden = self
                    .calendar
                    .visibility
                    .as_ref()
                    .and_then(|v| v.shared.get(&scope));
                (!hidden.is_some_and(|values| values.contains(&id))).then_some(color)
            });
        for source in local.chain(remote).take(4) {
            scope_dot(ui, Some(source));
        }
    }

    pub fn show_agenda(
        &mut self,
        ui: &mut egui::Ui,
        meetings: &[Meeting],
        selected: Option<u64>,
        remote: Option<&SharedEvent>,
        search: &str,
    ) -> Option<CalendarSelection> {
        let shared = self.shared_rows();
        let visibility = self
            .calendar
            .visibility
            .get_or_insert_with(CalendarVisibility::load);
        let jobs = self.jobs.as_ref();
        let zone = jobs
            .and_then(|jobs| jobs.timezone.parse::<Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        let today = DateTime::<Utc>::from(SystemTime::now())
            .with_timezone(&zone)
            .date_naive();
        let connections: BTreeMap<_, _> = jobs
            .into_iter()
            .flat_map(|jobs| &jobs.jobs)
            .filter(|job| calendar_job(job))
            .map(|job| (job.id, job))
            .collect();
        let mut rows = agenda_rows(
            meetings,
            &connections,
            &self.calendar.reports,
            visibility,
            zone,
            today,
        );
        shared::include_shared(&mut rows, &shared, visibility, zone, today);
        let mut checks = togle_native_terminal::ui::group::CheckList::default();
        for (origin, report) in self.group.feed.calendars(Instant::now()) {
            checks.shared(origin, &report.checks);
        }
        for job in connections.values() {
            checks.local(
                job,
                self.calendar
                    .reports
                    .get(&job.id)
                    .and_then(|c| c.report.as_ref()),
            );
        }
        let query = search.trim().to_lowercase();
        if query.is_empty() {
            let marked = rows.iter().filter_map(AgendaRow::date).collect();
            self.calendar
                .dates
                .show_week(ui, Density::Desktop, today, &marked);
        }

        if let Some(prompt) = checks.show(ui, Density::Desktop, true) {
            self.calendar.ask_geni = Some(prompt);
        }
        if let Some(name) = self.group.feed.unavailable(Instant::now()).next() {
            ui.weak(format!("Couldn’t refresh {name}. Checking again…"));
        }
        if let Some(error) = self.group.error.as_ref().filter(|_| remote.is_none()) {
            ui.colored_label(theme::palette(ui.visuals()).danger, error);
        }
        if self.calendar.unavailable {
            ui.weak("Could not read your calendars.");
        } else if self.calendar.reports.iter().any(|(job, cache)| {
            !visibility.hidden.contains(job)
                && calendar_report(cache).is_some_and(|(_, complete)| !complete)
        }) {
            ui.weak("A calendar check returned a partial list.");
        }

        let rows: Vec<_> = rows
            .into_iter()
            .filter(|row| {
                if query.is_empty() {
                    self.calendar.dates.includes(row.date())
                } else {
                    row.title.to_lowercase().contains(&query)
                        || row.label.to_lowercase().contains(&query)
                }
            })
            .collect();
        if rows.is_empty() {
            ui.add_space(8.0);
            if !query.is_empty() {
                ui.weak("No matching meetings.");
            } else if self.group.feed.checking() {
                ui.weak("Checking shared calendars…");
            } else if connections.is_empty()
                && meetings.is_empty()
                && shared.is_empty()
                && checks.is_empty()
                && !self.calendar.unavailable
            {
                ui.label(egui::RichText::new("Bring your meetings into Togle").strong());
                ui.weak("Use your agent’s calendar to see upcoming meetings.");
                if togle_native_terminal::ui::assistant::setup::suggest(
                    ui,
                    Density::Desktop,
                    togle_session::group_reports::Page::Meetings,
                ) {
                    self.calendar.ask_geni =
                        Some(togle_session::group_reports::Page::Meetings.into());
                }
                if ui.button("Connect calendar").clicked() {
                    self.open_calendar_settings();
                }
            } else {
                ui.weak("No meetings on the selected dates.");
            }
            return None;
        }

        egui::ScrollArea::vertical()
            .id_salt("calendar-agenda-rows")
            .show(ui, |ui| {
                let mut picked = None;
                let mut group = None;
                for row in rows {
                    if group != Some(row.group) {
                        group = Some(row.group);
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(row.group.label())
                                .small()
                                .strong()
                                .weak(),
                        );
                        ui.add_space(3.0);
                    }
                    let clicked = ui
                        .push_id(row.target, |ui| {
                            row.show(ui, selected, remote, self.calendar.dates.day.is_some())
                        })
                        .inner;
                    if clicked {
                        picked = Some(row.target.selection());
                    }
                }
                picked
            })
            .inner
    }

    pub fn show_calendar_settings(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        folder: &str,
    ) -> Option<ServiceDestination> {
        if let Some(suggestion) = self.calendar.ask_geni.take() {
            return Some(ServiceDestination::AskGeni(suggestion));
        }
        if !self.calendar.settings_open {
            return None;
        }
        self.refresh_calendar(ctx, client);
        let mut action = None;
        let mut destination = None;
        let shared_sources = self.shared_sources();
        let initial_visibility = self.calendar.visibility.clone().unwrap_or_default();
        let mut visibility = initial_visibility.clone();
        let padding = if ctx.content_rect().width() <= 480.0 {
            16
        } else {
            22
        };
        let width = (ctx.content_rect().width() - 26.0).clamp(120.0, 454.0);
        let frame = egui::Frame::popup(&ctx.style())
            .corner_radius(16)
            .inner_margin(egui::Margin {
                left: padding,
                right: padding,
                top: 18,
                bottom: 20,
            });
        let dialog_id = if self.calendar.disconnect.is_some() {
            "calendar-disconnect"
        } else {
            "calendar-connections"
        };
        let reply = egui::Modal::new(egui::Id::new(dialog_id))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width - f32::from(padding) * 2.0);
                if let Some(target) = &self.calendar.disconnect {
                    return disconnect_prompt(ui, target);
                }
                let close = dialog_title(ui);
                ui.add_space(12.0);
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 130.0).clamp(100.0, 470.0))
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            ui.colored_label(theme::palette(ui.visuals()).danger, error);
                        }
                        for ((scope, id), (color, label)) in &shared_sources {
                            section_separator(ui);
                            let hidden = visibility.shared.entry(scope.clone()).or_default();
                            let mut checked = !hidden.contains(id);
                            ui.push_id((scope, id), |ui| {
                                visibility_row(
                                    ui,
                                    Some(*color),
                                    &mut checked,
                                    label,
                                    Some("Shared calendar".into()),
                                )
                            });
                            if checked {
                                hidden.remove(id);
                            } else {
                                hidden.insert(*id);
                            }
                        }
                        visibility.shared.retain(|_, ids| !ids.is_empty());
                        if self.calendar.unavailable {
                            ui.weak("Could not read your calendars.");
                            return;
                        }
                        if self.editor.is_none() && ui.button("Use an agent’s calendar").clicked()
                        {
                            self.configure(Service::Calendar);
                        }
                        let Some(jobs) = &self.jobs else {
                            return;
                        };
                        (action, destination) = connection_editor(
                            ui,
                            &mut self.editor,
                            workers,
                            folder,
                            &jobs.timezone,
                            true,
                        );
                        let zone = jobs.timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
                        for job in jobs.jobs.iter().filter(|job| calendar_job(job)) {
                            section_separator(ui);
                            let mut checked = !visibility.hidden.contains(&job.id);
                            let sync = self
                                .calendar
                                .reports
                                .get(&job.id)
                                .and_then(|cache| cache.report.as_ref())
                                .and_then(|report| DateTime::from_timestamp(report.updated_at, 0))
                                .map(|at| {
                                    format!(
                                        "Synced {}",
                                        at.with_timezone(&zone).format("%-I:%M %p")
                                    )
                                });
                            visibility_row(
                                ui,
                                Some(job.id),
                                &mut checked,
                                calendar_label(job),
                                sync,
                            );
                            if checked {
                                visibility.hidden.remove(&job.id);
                            } else {
                                visibility.hidden.insert(job.id);
                            }
                            ui.indent(("calendar-check", job.id), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let (check, run) = check_controls(ui, job, true);
                                    action = check.or(action.take());
                                    destination = run.or(destination.take());
                                    if jobs.calendar_disconnect && disconnect_link(ui, job) {
                                        self.calendar.disconnect = Some(PendingDisconnect {
                                            connection: CalendarConnectionRef {
                                                job: job.id,
                                                version: job.version,
                                                profile: job.schedule.profile.clone(),
                                                folder: job.schedule.folder.clone(),
                                            },
                                            label: calendar_label(job).to_owned(),
                                        });
                                    }
                                });
                            });
                        }
                        section_separator(ui);
                        let mut checked = !visibility.hide_local;
                        visibility_row(ui, None, &mut checked, "Togle · This device", None);
                        visibility.hide_local = !checked;
                        ui.indent("local-calendar-publish", |ui| {
                            ui.weak("Local meetings have no invitations.");
                        });
                    });
                ui.add_space(20.0);
                let done = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let colors = theme::palette(ui.visuals());
                        ui.add(
                            egui::Button::new(
                                egui::RichText::new("Done")
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(colors.accent)
                            .stroke(egui::Stroke::NONE)
                            .min_size(egui::vec2(53.0, 28.0)),
                        )
                        .clicked()
                    })
                    .inner;
                if close || done {
                    CalendarDialog::Close
                } else {
                    CalendarDialog::Open
                }
            });
        if visibility.hidden != initial_visibility.hidden
            || visibility.hide_local != initial_visibility.hide_local
            || visibility.shared != initial_visibility.shared
        {
            if visibility.save() {
                self.calendar.visibility = Some(visibility);
                self.error = None;
                ctx.request_repaint();
            } else {
                self.error = Some("Could not save calendar visibility.".into());
            }
        }
        match reply.inner {
            CalendarDialog::ConfirmDisconnect => {
                if let Some(target) = self.calendar.disconnect.take() {
                    self.confirm_calendar_disconnect(ctx, client, target);
                }
            }
            CalendarDialog::CancelDisconnect => self.calendar.disconnect = None,
            CalendarDialog::Close => self.close_calendar_settings(),
            CalendarDialog::Open if reply.should_close() => {
                if self.calendar.disconnect.take().is_none() {
                    self.close_calendar_settings();
                }
            }
            CalendarDialog::Open => {}
        }
        if destination.is_some() {
            self.close_calendar_settings();
        }
        if let Some(action) = action {
            self.apply(ctx, client, action);
        }
        destination
    }

    fn confirm_calendar_disconnect(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        target: PendingDisconnect,
    ) {
        if !self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.calendar_disconnect)
        {
            self.error = Some("This host does not support disconnecting calendars.".into());
            return;
        }
        let job = target.connection.job;
        self.error = match client.call(Action::DisconnectCalendar {
            connection: target.connection,
        }) {
            Ok(Reply::Ok) => {
                self.calendar.reports.remove(&job);
                if let Some(jobs) = &mut self.jobs {
                    jobs.jobs.retain(|row| row.id != job);
                }
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not disconnect this calendar.".into()),
        };
        self.refreshed = None;
        self.refresh_calendar(ctx, client);
        ctx.request_repaint();
    }
}

fn disconnect_link(ui: &mut egui::Ui, job: &ScheduledJob) -> bool {
    let enabled = !job.latest.as_ref().is_some_and(|run| run.state.active());
    let colors = theme::palette(ui.visuals());
    let link = ui.add_enabled(
        enabled,
        egui::Button::new(egui::RichText::new("Disconnect").color(colors.accent)).frame(false),
    );
    link.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            enabled,
            format!("Disconnect {}", calendar_label(job)),
        )
    });
    link.clicked()
}

fn disconnect_prompt(ui: &mut egui::Ui, target: &PendingDisconnect) -> CalendarDialog {
    ui.label(egui::RichText::new("Disconnect calendar?").font(theme::semibold(18.0)));
    ui.add_space(10.0);
    ui.label(format!(
        "Togle will stop syncing {} and remove its imported calendar results.",
        target.label
    ));
    ui.weak("Saved meetings and notes stay on this device.");
    ui.add_space(16.0);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 30.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let colors = theme::palette(ui.visuals());
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("Disconnect calendar").color(egui::Color32::WHITE),
                    )
                    .fill(colors.danger)
                    .min_size(egui::vec2(110.0, 28.0)),
                )
                .clicked()
            {
                CalendarDialog::ConfirmDisconnect
            } else if ui.button("Cancel").clicked() {
                CalendarDialog::CancelDisconnect
            } else {
                CalendarDialog::Open
            }
        },
    )
    .inner
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum AgendaTarget<'a> {
    Shared(&'a SharedEvent),
    Saved(u64),
    Event(u64, &'a str),
}

impl AgendaTarget<'_> {
    fn selection(self) -> CalendarSelection {
        match self {
            Self::Shared(event) => CalendarSelection::Shared(event.clone()),
            Self::Saved(id) => CalendarSelection::Saved(id),
            Self::Event(job, key) => CalendarSelection::Event(MeetingCalendar {
                job,
                event: key.to_owned(),
            }),
        }
    }
}

struct AgendaRow<'a> {
    target: AgendaTarget<'a>,
    title: &'a str,
    label: &'a str,
    source: Option<u64>,
    starts: Option<DateTime<Tz>>,
    minutes: Option<i64>,
    brief_ready: bool,
    group: MeetingGroup,
}

impl AgendaRow<'_> {
    fn date(&self) -> Option<NaiveDate> {
        self.starts.as_ref().map(DateTime::date_naive)
    }

    fn show(
        &self,
        ui: &mut egui::Ui,
        selected: Option<u64>,
        remote: Option<&SharedEvent>,
        single_day: bool,
    ) -> bool {
        let selected = selected.is_some_and(|id| self.target == AgendaTarget::Saved(id))
            || remote.is_some_and(|entry| self.target == AgendaTarget::Shared(entry));
        let time = self
            .starts
            .as_ref()
            .map(|starts| {
                let pattern = if single_day
                    || matches!(self.group, MeetingGroup::Today | MeetingGroup::Tomorrow)
                {
                    "%-I:%M %p"
                } else {
                    "%b %-d"
                };
                starts.format(pattern).to_string()
            })
            .unwrap_or_default();
        let summary = if self.brief_ready {
            format!("{} · Brief ready", self.label)
        } else if let Some(minutes) = self.minutes {
            format!("{} · {minutes} min", self.label)
        } else {
            self.label.to_owned()
        };
        MeetingRow {
            title: self.title,
            summary: &summary,
            time: &time,
            source: self.source,
        }
        .show(ui, Density::Desktop, selected)
        .clicked()
    }
}

fn agenda_rows<'a>(
    meetings: &'a [Meeting],
    connections: &BTreeMap<u64, &'a ScheduledJob>,
    reports: &'a BTreeMap<u64, CachedReport>,
    visibility: &CalendarVisibility,
    zone: Tz,
    today: NaiveDate,
) -> Vec<AgendaRow<'a>> {
    let mut saved: BTreeMap<_, _> = meetings
        .iter()
        .filter_map(|meeting| {
            let link = meeting.calendar.as_ref()?;
            Some(((link.job, link.event.as_str()), meeting))
        })
        .collect();
    let mut rows = Vec::new();
    for (id, job) in connections {
        if visibility.hidden.contains(id) {
            continue;
        }
        let Some((events, _)) = reports.get(id).and_then(calendar_report) else {
            continue;
        };
        for event in events {
            let Some(starts) = local_time(event.start, zone) else {
                continue;
            };
            let meeting = saved.remove(&(*id, event.remote.as_str()));
            rows.push(AgendaRow {
                target: meeting.map_or(AgendaTarget::Event(*id, &event.remote), |meeting| {
                    AgendaTarget::Saved(meeting.id)
                }),
                title: meeting.map_or(event.title.as_str(), |meeting| meeting.title.as_str()),
                label: calendar_label(job),
                source: Some(*id),
                starts: Some(starts),
                minutes: Some(event.end.saturating_sub(event.start).div_euclid(60).max(1)),
                brief_ready: meeting.is_some_and(|meeting| meeting.preparation_current),
                group: MeetingGroup::new(Some(starts.date_naive()), today),
            });
        }
    }
    let remaining = meetings
        .iter()
        .filter(|meeting| meeting.calendar.is_none())
        .chain(saved.into_values());
    for meeting in remaining {
        let source = meeting.calendar.as_ref().map(|link| link.job);
        let visible = source.map_or(!visibility.hide_local, |job| {
            !visibility.hidden.contains(&job)
        });
        if !visible {
            continue;
        }
        let starts = meeting.starts_at.and_then(|at| local_time(at, zone));
        let label = match source {
            Some(job) => connections
                .get(&job)
                .map_or("Calendar event", |job| calendar_label(job)),
            None => "Togle · This device",
        };
        rows.push(AgendaRow {
            target: AgendaTarget::Saved(meeting.id),
            title: &meeting.title,
            label,
            source,
            starts,
            minutes: None,
            brief_ready: meeting.preparation_current,
            group: MeetingGroup::new(starts.as_ref().map(DateTime::date_naive), today),
        });
    }
    sort_agenda(&mut rows);
    rows
}

fn sort_agenda(rows: &mut [AgendaRow<'_>]) {
    rows.sort_by_key(|row| {
        let starts = row.starts.map(|value| value.timestamp());
        let order = if row.group == MeetingGroup::Recent {
            starts.map(i64::saturating_neg)
        } else {
            starts
        };
        (row.group, order, Reverse(row.target))
    });
}

fn scope_dot(ui: &mut egui::Ui, source: Option<u64>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 16.0), egui::Sense::hover());
    ui.painter().circle_filled(
        rect.center(),
        3.5,
        scope_color(theme::palette(ui.visuals()), source),
    );
}

fn dialog_title(ui: &mut egui::Ui) -> bool {
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 34.0).max(1.0);
        ui.allocate_ui_with_layout(
            egui::vec2(width, 28.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_min_width(width);
                ui.label(egui::RichText::new("Calendars").font(theme::semibold(18.0)));
            },
        );
        let close = ui.add(
            egui::Button::new(egui::RichText::new("×").size(18.0))
                .frame(false)
                .min_size(egui::vec2(24.0, 24.0)),
        );
        close.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close calendars")
        });
        close.on_hover_text("Close calendars").clicked()
    })
    .inner
}

fn section_separator(ui: &mut egui::Ui) {
    ui.add_space(15.0);
    ui.separator();
    ui.add_space(12.0);
}

fn visibility_row(
    ui: &mut egui::Ui,
    source: Option<u64>,
    checked: &mut bool,
    label: &str,
    sync: Option<String>,
) {
    ui.horizontal_wrapped(|ui| {
        scope_dot(ui, source);
        ui.checkbox(checked, label);
        if let Some(sync) = sync {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(sync).small().weak());
            });
        }
    });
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

fn local_time(at: i64, zone: Tz) -> Option<DateTime<Tz>> {
    DateTime::from_timestamp(at, 0).map(|at| at.with_timezone(&zone))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meeting(id: u64, title: &str, starts_at: Option<&str>) -> Meeting {
        let starts_at =
            starts_at.map(|date| DateTime::parse_from_rfc3339(date).unwrap().timestamp());
        serde_json::from_value(serde_json::json!({
            "id": id, "version": 1, "title": title, "starts_at": starts_at, "sources": [],
        }))
        .unwrap()
    }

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

    #[test]
    fn agenda_groups_and_filters_meetings_in_host_time() {
        let meetings = [
            meeting(1, "Review from last week", Some("2026-12-14T16:00:00Z")),
            meeting(2, "Evening review", Some("2026-12-22T00:15:00Z")),
            meeting(3, "Review tomorrow", Some("2026-12-22T18:00:00Z")),
            meeting(4, "Future review", Some("2026-12-24T18:00:00Z")),
            meeting(5, "Planning", Some("2026-12-20T22:30:00Z")),
            meeting(6, "Unscheduled review", None),
            meeting(7, "Recent review", Some("2026-12-19T16:00:00Z")),
        ];
        let today = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let connections = BTreeMap::new();
        let reports = BTreeMap::new();
        let rows = agenda_rows(
            &meetings,
            &connections,
            &reports,
            &CalendarVisibility::default(),
            chrono_tz::America::Los_Angeles,
            today,
        );
        let review_ids: Vec<_> = rows
            .iter()
            .filter(|row| row.title.to_lowercase().contains("review"))
            .map(|row| match row.target {
                AgendaTarget::Saved(id) => id,
                AgendaTarget::Shared(_) | AgendaTarget::Event(..) => unreachable!(),
            })
            .collect();
        assert_eq!(review_ids, [2, 3, 4, 7, 1, 6]);
        assert!(rows[0].group == MeetingGroup::Today);
        assert!(rows[1].group == MeetingGroup::Tomorrow);
        assert!(rows[6].group == MeetingGroup::Unscheduled);
        let dates = AgendaDates {
            day: Some(today),
            week: None,
        };
        let only_today: Vec<_> = rows
            .iter()
            .filter(|row| dates.includes(row.date()))
            .map(|row| row.title)
            .collect();
        assert_eq!(only_today, ["Evening review"]);
    }
}
