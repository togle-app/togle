use super::{CachedReport, ServiceDestination, ServicePanel, check_controls, connection_editor};
use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_native_terminal::ui::agenda::scope_color;
use togle_session::{
    Action, AgentProfile, CalendarConnectionRef, CalendarEvent, Reply, ScheduledJob, Service,
    ServiceRows,
    planner::{Keeper, PlannerCommand, PlannerResult, direct::DirectView},
};

mod shared;
mod sources;
pub(crate) use shared::{SharedEvent, SharedRow};
#[cfg(test)]
pub(crate) use sources::AgentCalendar;
pub(crate) use sources::Calendars;

#[derive(Default)]
pub(super) struct CalendarView {
    pub(super) settings_open: bool,
    ask_geni: Option<super::Suggestion>,
    reports: BTreeMap<u64, CachedReport>,
    visibility: Option<CalendarVisibility>,
    direct: DirectView,
    direct_unavailable: bool,
    generation: Option<u64>,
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
pub(crate) struct CalendarVisibility {
    direct: BTreeSet<Keeper>,
    hidden: BTreeSet<u64>,
    /// Opaque pairing scopes keep a calendar visibility choice on its owner.
    shared: BTreeMap<String, BTreeSet<u64>>,
    hide_local: bool,
}

impl CalendarVisibility {
    #[cfg(test)]
    pub(crate) fn hide_shared(&mut self, scope: &str, id: u64) {
        self.shared.entry(scope.to_owned()).or_default().insert(id);
    }

    pub(crate) fn hides_agent(&self, job: u64) -> bool {
        self.hidden.contains(&job)
    }

    pub(crate) fn hide_direct(&mut self, keeper: Keeper, hidden: bool) {
        if hidden {
            self.direct.insert(keeper);
        } else {
            self.direct.remove(&keeper);
        }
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
        ctx.request_repaint_after(interval);
        let generation = client.generation();
        if self.calendar.generation != Some(generation) {
            self.calendar.generation = Some(generation);
            self.calendar.reports.clear();
            self.calendar.direct = DirectView::default();
            self.refreshed = None;
        }
        if self.refreshed.is_some_and(|last| last.elapsed() < interval) {
            return;
        }
        self.refreshed = Some(Instant::now());
        let planner = client.supports_meeting_planner();
        let direct = planner.then(|| {
            client.call(Action::Planner {
                command: PlannerCommand::Calendars,
            })
        });
        self.calendar.direct_unavailable = planner;
        self.calendar.direct = match direct {
            Some(Ok(Reply::Planner(PlannerResult::Calendars(view)))) => {
                self.calendar.direct_unavailable = false;
                view
            }
            _ => DirectView::default(),
        };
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
                        for direct in self
                            .calendar
                            .direct
                            .calendars
                            .iter()
                            .filter(|c| c.state.connected())
                        {
                            section_separator(ui);
                            let label = match &direct.account {
                                Some(account) => format!("{} · {account}", direct.keeper.label()),
                                None => direct.keeper.label().into(),
                            };
                            let mut checked = !visibility.direct.contains(&direct.keeper);
                            ui.push_id(direct.keeper, |ui| {
                                visibility_row(
                                    ui,
                                    None,
                                    &mut checked,
                                    &label,
                                    direct.problem.clone(),
                                );
                            });
                            visibility.hide_direct(direct.keeper, !checked);
                        }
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
        if visibility.direct != initial_visibility.direct
            || visibility.hidden != initial_visibility.hidden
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
