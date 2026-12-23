use super::{
    CachedReport, Connect, Form, ServiceDestination, ServicePanel, check_controls, removal,
};
use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    Density, Dialog, ToolbarIcon,
    meetings::{Tint, show_calendar},
    page::{ButtonStyle, SmallStyle, Words, button, small_button},
};
use togle_session::{
    Action, AgentProfile, CalendarEvent, Reply, ScheduledJob, Service, ServiceRows,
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
    unavailable: bool,
}

impl CalendarView {
    /// Drops what the removed agents read.
    pub(super) fn keep(&mut self, exists: impl Fn(u64) -> bool) {
        self.reports.retain(|id, _| exists(*id));
    }
}

const DESKTOP: Density = Density::Desktop;
/// The words of a calendar start here, after its box.
const INDENT: i8 = 25;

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
        // What a failed read leaves out stays from the last one that worked.
        self.calendar.direct_unavailable = false;
        match direct {
            Some(Ok(Reply::Planner(PlannerResult::Calendars(view)))) => self.calendar.direct = view,
            Some(_) => self.calendar.direct_unavailable = true,
            None => self.calendar.direct = DirectView::default(),
        }
        let reply = client.call(Action::ScheduledJobs);
        self.offline = !matches!(reply, Ok(Reply::ScheduledJobs(_)));
        let Ok(Reply::ScheduledJobs(jobs)) = reply else {
            self.calendar.unavailable = true;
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
                _ => {
                    self.calendar.unavailable = true;
                    continue;
                }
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

    /// Someone without an agent for calendars gets the form for one.
    pub fn open_calendar_settings(&mut self) {
        let jobs = self.jobs.as_ref();
        let first = jobs.is_some_and(|jobs| !jobs.jobs.iter().any(calendar_job));
        if first && self.editor.is_none() {
            self.configure(Service::Calendar);
        }
        self.calendar.settings_open = true;
        self.error = None;
    }

    /// Nothing stays behind a closed dialog. A form that nobody sees would keep the window from taking a new version.
    fn close_calendar_settings(&mut self) {
        self.calendar.settings_open = false;
        self.removing = None;
        self.editor = None;
        self.error = None;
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
        if self.removing.is_some() {
            self.ask_removal(ctx, client);
            return None;
        }
        let shared_sources = self.shared_sources();
        let saved = self.calendar.visibility.clone().unwrap_or_default();
        let mut visibility = saved.clone();
        let mut action = None;
        let mut destination = None;
        let mut connect = None;
        let dialog = Dialog::new(egui::Id::new("calendar-connections"), DESKTOP).sheet(410.);
        let shown = dialog.show(ctx, |ui| {
            let close = dialog_title(ui);
            for ((scope, id), (_, label)) in &shared_sources {
                let hidden = visibility.shared.entry(scope.clone()).or_default();
                let mut checked = !hidden.contains(id);
                let note = Some("Shared calendar");
                ui.push_id((scope, id), |ui| {
                    calendar_row(ui, Tint::Agent, label, note, &mut checked, |_| ());
                });
                if checked {
                    hidden.remove(id);
                } else {
                    hidden.insert(*id);
                }
            }
            visibility.shared.retain(|_, ids| !ids.is_empty());
            let direct = self.calendar.direct.calendars.iter();
            for direct in direct.filter(|calendar| calendar.state.connected()) {
                let label = match &direct.account {
                    Some(account) => format!("{} · {account}", direct.keeper.label()),
                    None => direct.keeper.label().into(),
                };
                let mut checked = !visibility.direct.contains(&direct.keeper);
                ui.push_id(direct.keeper, |ui| {
                    let (tint, problem) = (direct.keeper.into(), direct.problem.as_deref());
                    calendar_row(ui, tint, &label, problem, &mut checked, |_| ());
                });
                visibility.hide_direct(direct.keeper, !checked);
            }
            if let Some(jobs) = &self.jobs {
                let zone = jobs.timezone.parse::<Tz>().unwrap_or(chrono_tz::UTC);
                for job in jobs.jobs.iter().filter(|job| calendar_job(job)) {
                    let mut checked = !visibility.hidden.contains(&job.id);
                    let cached = self.calendar.reports.get(&job.id);
                    let synced = cached
                        .and_then(|cache| cache.report.as_ref())
                        .and_then(|report| DateTime::from_timestamp(report.updated_at, 0))
                        .map(|at| {
                            at.with_timezone(&zone)
                                .format("Synced %-I:%M %p")
                                .to_string()
                        });
                    let name = calendar_label(job);
                    let removes = ui.push_id(job.id, |ui| {
                        let note = synced.as_deref();
                        calendar_row(ui, Tint::Agent, name, note, &mut checked, |ui| {
                            let (check, run) = check_controls(ui, job, true);
                            action = check.or(action.take());
                            destination = run.or(destination.take());
                            if removal::request(jobs, job).is_none() {
                                return false;
                            }
                            let able = !self.offline && !removal::busy(job);
                            let words = removal::label(job);
                            let button = small_button(ui, DESKTOP, words, SmallStyle::Quiet, able);
                            button.widget_info(|| {
                                let label = format!("{words}: {name}");
                                egui::WidgetInfo::labeled(egui::WidgetType::Button, able, label)
                            });
                            button.clicked()
                        })
                    });
                    if removes.inner {
                        self.removing = Some(removal::Question::new(job));
                    }
                    if checked {
                        visibility.hidden.remove(&job.id);
                    } else {
                        visibility.hidden.insert(job.id);
                    }
                }
            }
            let mut checked = !visibility.hide_local;
            let note = Some("Local meetings have no invitations.");
            let name = "Togle · This device";
            calendar_row(ui, Tint::Togle, name, note, &mut checked, |_| ());
            visibility.hide_local = !checked;
            rule(ui);
            if let Some(draft) = &mut self.editor {
                let form = Form {
                    workers,
                    folder,
                    timezone: self.jobs.as_ref().map_or("UTC", |jobs| &jobs.timezone),
                };
                connect = draft.show(ui, form);
                rule(ui);
            }
            if let Some(error) = &self.error {
                Words::Problem.show(ui, DESKTOP, error);
            } else if self.calendar.unavailable {
                let text = "Could not read your calendars. Trying again.";
                Words::Note.show(ui, DESKTOP, text);
            }
            let ends = egui::Layout::right_to_left(egui::Align::Center);
            let row = egui::vec2(ui.available_width(), 29.);
            let done = ui.allocate_ui_with_layout(row, ends, |ui| {
                let done = button(ui, DESKTOP, "Done", ButtonStyle::Primary, true).clicked();
                let rest = egui::Layout::left_to_right(egui::Align::Center);
                ui.with_layout(rest, |ui| {
                    let words = "Use an agent’s calendar";
                    if self.editor.is_none()
                        && small_button(ui, DESKTOP, words, SmallStyle::Plain, !self.offline)
                            .clicked()
                    {
                        self.configure(Service::Calendar);
                    }
                });
                done
            });
            close || done.inner
        });
        if visibility.differs(&saved) {
            if visibility.save() {
                self.calendar.visibility = Some(visibility);
                self.error = None;
                ctx.request_repaint();
            } else {
                self.error = Some("Could not save calendar visibility.".into());
            }
        }
        match connect {
            None => {}
            Some(Connect::Check(check)) => action = Some(*check),
            Some(Connect::Profiles) => destination = Some(ServiceDestination::Profiles),
            Some(Connect::Cancel) => self.editor = None,
        }
        if self.removing.is_some() {
            ctx.request_repaint();
        } else if shown.inner || destination.is_some() || shown.should_close() {
            self.close_calendar_settings();
        }
        if let Some(action) = action {
            self.apply(ctx, client, action);
        }
        destination
    }
}

/// Returns whether someone closes the dialog.
fn dialog_title(ui: &mut egui::Ui) -> bool {
    let row = egui::vec2(ui.available_width(), 30.);
    let ends = egui::Layout::right_to_left(egui::Align::Center);
    let shown = ui.allocate_ui_with_layout(row, ends, |ui| {
        let close = ToolbarIcon::Close.show(ui, DESKTOP, false, "Close calendars");
        let rest = egui::Layout::left_to_right(egui::Align::Center);
        ui.with_layout(rest, |ui| Words::Heading.show(ui, DESKTOP, "Calendars"));
        close.clicked()
    });
    shown.inner
}

/// A calendar with its box, one quiet line under its name and what else
/// `more` adds there.
fn calendar_row<R>(
    ui: &mut egui::Ui,
    tint: Tint,
    label: &str,
    note: Option<&str>,
    shown: &mut bool,
    more: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    rule(ui);
    let row = ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.;
        show_calendar(ui, tint, label, shown);
        let inset = egui::Margin {
            left: INDENT,
            ..egui::Margin::ZERO
        };
        let below = egui::Frame::NONE.inner_margin(inset).show(ui, |ui| {
            if let Some(note) = note {
                Words::Small.show(ui, DESKTOP, note);
                ui.add_space(4.);
            }
            more(ui)
        });
        below.inner
    });
    row.inner
}

/// A line between two calendars.
fn rule(ui: &mut egui::Ui) {
    let size = egui::vec2(ui.available_width(), 1.);
    let (line, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let ink = togle_native_terminal::theme::palette(ui.visuals()).line;
    ui.painter().hline(
        line.x_range(),
        line.center().y,
        egui::Stroke::new(1_f32, ink),
    );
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
