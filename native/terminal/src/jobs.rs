mod history;
mod paired;
mod report;
pub(crate) use report::RunSession;

use chrono::TimeDelta;
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_native_terminal::ui::schedule::{date_label, local_stamp, repeat_label, state_label};
use togle_native_terminal::ui::{
    self as components, Density, Dialog, Listed, MenuItem, StartPane, ToolbarIcon,
    page::{ButtonStyle, button},
};
use togle_session::{
    Action, AgentProfile, Provider, Repeat, Reply, Schedule, ScheduledJob, ScheduledJobs,
    schedules::agent::{self, Place},
};

#[derive(Default)]
pub struct JobPanel {
    report: Option<ScheduledJobs>,
    refreshed: Option<Instant>,
    editor: Option<(Option<u64>, Option<u64>, Schedule)>,
    group: paired::Group,
    error: Option<String>,
    read_error: Option<String>,
    history: Option<u64>,
    removing: Option<(u64, u64)>,
    selected_report: Option<report::Report>,
    reveal: Option<u64>,
    searching: bool,
    query: String,
    enabled: Option<bool>,
}

fn profile_names(profiles: &[&AgentProfile]) -> Vec<String> {
    profiles.iter().map(|profile| profile.label()).collect()
}

impl JobPanel {
    pub(crate) fn sync(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        directory: &crate::devices::PairedSessions,
        active: bool,
    ) {
        self.group.sync(ctx, client, directory, active);
    }

    /// Scrolls to one job and focuses it, without its editor or history.
    pub(crate) fn reveal(&mut self, job: u64) {
        self.history = None;
        self.searching = false;
        self.query.clear();
        self.enabled = None;
        self.group.filter = None;
        self.reveal = Some(job);
    }

    pub(crate) fn propose(&mut self, instructions: String, from_geni: bool) {
        if self.editor.is_some() || self.group.editing() || self.group.panel.active() {
            self.error = Some("Finish the open schedule before starting another one.".into());
            return;
        }
        self.removing = None;
        self.history = None;
        self.selected_report = None;
        self.searching = false;
        self.query.clear();
        self.enabled = None;
        self.group.filter = None;
        self.refreshed = None;
        self.error = None;
        if from_geni {
            self.group
                .panel
                .propose_from_geni("", "this computer", instructions)
        } else {
            self.group.panel.propose(None, instructions);
        }
    }

    fn schedule(
        report: &ScheduledJobs,
        profiles: &[&AgentProfile],
        folder: &str,
        prompt: String,
        computer: &str,
    ) -> Schedule {
        let at = chrono::Utc::now().timestamp();
        let suggested = (at + 600 + 899).div_euclid(900) * 900;
        let local = local_stamp(suggested, &report.timezone);
        let first_day = local
            .as_ref()
            .map_or_else(|| report.today.clone(), |at| at.date_naive().to_string());
        let time = local.map_or_else(|| "09:00".into(), |at| at.format("%H:%M").to_string());
        let mut chosen = profiles.first();
        let parsed = components::schedule::proposal(&prompt, &report.timezone, at);
        let (title, instructions, first_day, time, repeat) = if let Some(p) = parsed {
            let place = Place {
                name: computer,
                server: false,
                runs_geni: true,
            };
            let names = profile_names(profiles);
            let work = agent::assign(&p.instructions, place, names.iter().map(String::as_str));
            let task = if let Some(work) = work {
                chosen = work.agents.first().and_then(|index| profiles.get(*index));
                work.task
            } else {
                p.instructions
            };
            (task.clone(), task, p.first_day, p.time, p.repeat)
        } else {
            (String::new(), prompt, first_day, time, Repeat::Once)
        };
        Schedule {
            title,
            instructions,
            profile: chosen
                .map(|profile| profile.schedule_key())
                .unwrap_or_default(),
            folder: PathBuf::from(folder),
            first_day,
            time,
            timezone: report.timezone.clone(),
            repeat,
            service: None,
            meeting: None,
        }
    }
    pub fn has_unfinished_input(&self) -> bool {
        self.group.editing()
            || self.editor.as_ref().is_some_and(|(id, _, draft)| {
                if let Some(id) = id {
                    self.report
                        .as_ref()
                        .and_then(|report| report.jobs.iter().find(|job| job.id == *id))
                        .is_none_or(|job| draft != &job.schedule)
                } else {
                    !draft.title.trim().is_empty() || !draft.instructions.trim().is_empty()
                }
            })
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        profiles: &[&AgentProfile],
        sessions: &[togle_session::Session],
        folder: &str,
        tabs: impl FnOnce(&mut egui::Ui),
    ) -> Option<RunSession> {
        let interval = Duration::from_secs(1);
        ui.ctx().request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            self.read_error = match client.call(Action::ScheduledJobs) {
                Ok(Reply::ScheduledJobs(report)) => {
                    self.report = Some(report);
                    None
                }
                Ok(Reply::Error(error)) => Some(error),
                _ => Some("Could not read scheduled tasks.".into()),
            };
        }
        let split = ui.ctx().content_rect().width() > 760.0 && ui.available_width() >= 590.0;
        let colors = theme::palette(ui.visuals());
        let mut action = if split {
            let side = egui::SidePanel::left("scheduled-task-feed")
                .default_width(332.0)
                .width_range(238.0..=370.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(12).fill(colors.surface))
                .show_inside(ui, |ui| self.feed(ui, profiles, folder, tabs));
            let edge = side.response.rect;
            let workspace = ui.ctx().available_rect();
            ui.ctx()
                .layer_painter(ui.layer_id())
                .with_clip_rect(workspace)
                .line_segment(
                    [
                        egui::pos2(edge.right(), workspace.top()),
                        egui::pos2(edge.right(), workspace.bottom()),
                    ],
                    egui::Stroke::new(1.0_f32, colors.line),
                );
            side.inner
        } else {
            self.feed(ui, profiles, folder, tabs)
        };
        self.group.submit(client);
        if let Some((id, version, schedule)) = &mut self.editor {
            let mut cancel = false;
            let draw = |ui: &mut egui::Ui| {
                ui.heading(if id.is_some() {
                    "Edit schedule"
                } else {
                    "Schedule a task"
                });
                ui.add_space(6.0);
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if id.is_some_and(|id| {
                    self.report
                        .as_ref()
                        .is_some_and(|r| r.phone_jobs.contains(&id))
                }) {
                    ui.label("Saving here transfers ownership to this computer. Removing the other device’s access will no longer pause the job.");
                }
                if self.group.has_hosts() {
                    ui.weak(format!("Run on this computer · {}", schedule.timezone));
                }
                if profiles.is_empty() {
                    ui.weak("Add an agent profile in Agents to save this schedule.");
                }
                ui.add(egui::TextEdit::singleline(&mut schedule.title).hint_text("Task title"));
                ui.add(
                    egui::TextEdit::multiline(&mut schedule.instructions)
                        .hint_text("What should the agent do?")
                        .desired_rows(3),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Profile");
                    let name = profiles
                        .iter()
                        .find(|profile| profile.schedule_key() == schedule.profile)
                        .map_or_else(|| "Choose a profile".into(), |profile| profile.label());
                    egui::ComboBox::from_id_salt("job-profile")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for profile in profiles {
                                ui.selectable_value(
                                    &mut schedule.profile,
                                    profile.schedule_key(),
                                    profile.label(),
                                );
                            }
                        });
                    let folder = schedule.folder.display().to_string();
                    if ui.button("Project folder").on_hover_text(&folder).clicked()
                        && let Some(chosen) = rfd::FileDialog::new()
                            .set_directory(&schedule.folder)
                            .pick_folder()
                    {
                        schedule.folder = chosen;
                    }
                    ui.small(folder);
                });
                components::schedule::time_fields(
                    ui,
                    Density::Desktop,
                    &mut schedule.first_day,
                    &mut schedule.time,
                    &schedule.timezone,
                    &mut schedule.repeat,
                );
                ui.horizontal(|ui| {
                    let profile = profiles
                        .iter()
                        .find(|profile| profile.schedule_key() == schedule.profile);
                    let save = ("Save schedule", ButtonStyle::Primary);
                    if button(ui, Density::Desktop, save.0, save.1, profile.is_some()).clicked()
                    {
                        action = Some(Action::SaveScheduledJob {
                            id: *id,
                            version: *version,
                            schedule: schedule.clone(),
                        });
                    }
                    cancel = ui.button("Cancel").clicked();
                    if profile.is_some_and(|profile| profile.provider != Provider::Codex) {
                        ui.small("This profile has no verified subscription allowance. Use Run now for a manual run. Billing may apply.");
                    }
                });
            };
            if split {
                egui::ScrollArea::vertical()
                    .id_salt("scheduled-editor")
                    .show(ui, draw);
            } else {
                let editor = Dialog::new(egui::Id::new("scheduled-editor"), Density::Desktop);
                let response = editor.form().show(ui.ctx(), draw);
                cancel |= response.should_close();
            }
            if cancel {
                self.editor = None;
                self.error = None;
            }
        } else if split {
            StartPane {
                listed: Listed::Tasks,
                title: "Scheduled tasks",
                text: "Select a schedule to see its history.",
                action: None,
            }
            .show(ui);
        }
        if self.removing.is_some() {
            action = self.removal(ui.ctx());
        }
        if let Some(action) = action {
            self.refreshed = None;
            let save = matches!(action, Action::SaveScheduledJob { .. });
            self.error = match client.call(action) {
                Ok(Reply::ScheduledJob(_)) => {
                    if save {
                        self.editor = None;
                    }
                    None
                }
                Ok(Reply::JobRun(_) | Reply::Ok) => None,
                Ok(Reply::Error(error)) => Some(error),
                _ => Some("Could not update the scheduled task.".into()),
            };
            ui.ctx().request_repaint();
        }
        self.show_history(ui.ctx(), profiles, sessions, client)
    }

    fn feed(
        &mut self,
        ui: &mut egui::Ui,
        profiles: &[&AgentProfile],
        folder: &str,
        tabs: impl FnOnce(&mut egui::Ui),
    ) -> Option<Action> {
        let compact = ui.ctx().content_rect().width() <= 560.0;
        ui.label(egui::RichText::new("Tasks").font(theme::display(22.0)));
        ui.add_space(if compact { 6.0 } else { 9.0 });
        let mut focus_search = false;
        ui.horizontal(|ui| {
            tabs(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ToolbarIcon::search(ui, Density::Desktop, self.searching, "Search schedules")
                    .clicked()
                {
                    self.searching = !self.searching;
                    self.query.clear();
                    focus_search = self.searching;
                }
                let filter = ToolbarIcon::Filter.show(
                    ui,
                    Density::Desktop,
                    self.enabled.is_some() || self.group.filter.is_some(),
                    "Filter schedules",
                );
                components::menu(&filter, |ui| {
                    for (enabled, label) in [
                        (None, "All statuses"),
                        (Some(true), "Active"),
                        (Some(false), "Paused"),
                    ] {
                        let item = MenuItem::new(label).checked(self.enabled == enabled);
                        if item.show(ui, true) {
                            self.enabled = enabled;
                        }
                    }
                    self.group.filter_menu(ui);
                });
            });
        });
        if self.searching {
            let search = components::search_field(
                ui,
                Density::Desktop,
                egui::TextEdit::singleline(&mut self.query),
                "Search schedules",
            );
            if focus_search {
                search.request_focus();
            }
        }
        if let Some(enabled) = self.enabled
            && ui
                .small_button(if enabled { "Active ×" } else { "Paused ×" })
                .clicked()
        {
            self.enabled = None;
        }
        self.group.filter_tag(ui);
        ui.add_space(if compact { 9.0 } else { 13.0 });
        if let Some(error) = self.read_error.as_ref().or(self.error.as_ref()) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let report = self.report.as_ref()?;
        let online = self.read_error.is_none();
        if !self.searching
            && ui
                .add_enabled(
                    online
                        && self.group.can_start(!profiles.is_empty())
                        && self.editor.is_none()
                        && !self.group.panel.active()
                        && !self.group.editing(),
                    egui::Button::new(
                        egui::RichText::new("+  Schedule a task")
                            .font(egui::FontId::proportional(14.0)),
                    )
                    .min_size(egui::vec2(ui.available_width(), 40.0)),
                )
                .clicked()
        {
            self.group.start();
            self.error = None;
        }

        let query = self.query.trim().to_lowercase();
        let mut jobs: Vec<_> = report
            .jobs
            .iter()
            .filter(|job| {
                self.group.local()
                    && job.schedule.meeting.is_none()
                    && self
                        .enabled
                        .is_none_or(|enabled| !completed(job) && job.enabled == enabled)
                    && (query.is_empty() || job_search_text(job, profiles).contains(&query))
            })
            .collect();
        jobs.sort_by_key(|job| {
            (
                completed(job),
                job.next_at.unwrap_or(i64::MAX),
                std::cmp::Reverse(job.latest.as_ref().map(|run| run.at)),
                job.id,
            )
        });
        ui.add_space(7.0);
        let mut past = report
            .past_jobs
            .iter()
            .filter_map(|(&id, title)| {
                let last = report.history.get(&id)?.last()?;
                let caption = format!(
                    "{} · {}",
                    state_label(last.state),
                    date_label(last.at, &report.timezone)
                );
                (self.group.local()
                    && self.enabled.is_none()
                    && (query.is_empty()
                        || title.to_lowercase().contains(&query)
                        || caption.to_lowercase().contains(&query)))
                .then_some((id, title, caption, last.at))
            })
            .collect::<Vec<_>>();
        past.sort_by_key(|(_, _, _, at)| std::cmp::Reverse(*at));
        if jobs.is_empty() && past.is_empty() && !self.group.rows() {
            ui.weak(
                if !query.is_empty() || self.enabled.is_some() || self.group.filter.is_some() {
                    "No matching schedules."
                } else if profiles.is_empty() {
                    "Add an agent profile to schedule a task."
                } else {
                    "No schedules yet. Ask Geni to schedule a task."
                },
            );
        }
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt("scheduled-task-list")
            .show(ui, |ui| {
                let computer = self.group.computer.clone();
                let local = components::schedule::paired::Local {
                    name: &computer,
                    agents: profile_names(profiles),
                    alone: !self.group.has_hosts() || self.group.filter.is_some(),
                    ready: online && !profiles.is_empty(),
                    timezone: &report.timezone,
                };
                if self.editor.is_none()
                    && let Some(prompt) = self.group.show(ui, &query, self.enabled, local)
                {
                    let draft = Self::schedule(report, profiles, folder, prompt, &computer);
                    self.editor = Some((None, None, draft));
                    self.error = None;
                }
                if self.group.rows()
                    && (!jobs.is_empty() || !past.is_empty())
                    && self.editor.is_none()
                {
                    ui.add_space(9.);
                    ui.strong("This computer");
                }
                let mut recent = false;
                for job in jobs {
                    if !recent && completed(job) {
                        ui.strong("Recent runs");
                        recent = true;
                    }
                    ui.push_id(job.id, |ui| {
                        let caption = row_caption(job, report);
                        ui.horizontal(|ui| {
                            let colors = theme::palette(ui.visuals());
                            let space = ui.available_width();
                            let options_size = if compact {
                                egui::vec2(40.0, 42.0)
                            } else {
                                egui::vec2(28.0, 38.0)
                            };
                            let background = ui.painter().add(egui::Shape::Noop);
                            let row_width =
                                (space - options_size.x - ui.spacing().item_spacing.x).max(1.0);
                            let open = scheduled_row(
                                ui,
                                &job.schedule.title,
                                Some(job.enabled),
                                &caption,
                                row_width,
                            );
                            if self.reveal == Some(job.id) {
                                self.reveal = None;
                                open.request_focus();
                                open.scroll_to_me(Some(egui::Align::Center));
                            }
                            if open.clicked() {
                                self.history = Some(job.id);
                            }
                            let (more, options) =
                                ui.allocate_exact_size(options_size, egui::Sense::click());
                            let options = options
                                .on_hover_text(format!("Options for {}", job.schedule.title));
                            options.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::WidgetType::Button,
                                    true,
                                    format!("Options for {}", job.schedule.title),
                                )
                            });
                            let row = open.rect.union(more);
                            let menu_width = if compact { 254.0 } else { 224.0 };
                            let popup = egui::Popup::menu(&options)
                                .anchor(more)
                                .align(egui::RectAlign::BOTTOM_END)
                                .gap(5.0)
                                .width(menu_width)
                                .frame(
                                    egui::Frame::popup(ui.style())
                                        .inner_margin(6)
                                        .corner_radius(14),
                                );
                            let highlighted = open.hovered()
                                || open.has_focus()
                                || options.hovered()
                                || options.has_focus()
                                || popup.is_open();
                            if highlighted {
                                ui.painter().set(
                                    background,
                                    egui::Shape::rect_filled(row, 11.0, colors.raised),
                                );
                            }
                            if highlighted || compact {
                                for x in [-4.0, 0.0, 4.0] {
                                    ui.painter().circle_filled(
                                        more.center() + egui::vec2(x, 0.0),
                                        0.9,
                                        colors.ink,
                                    );
                                }
                            }
                            if options.has_focus() {
                                ui.painter().rect_stroke(
                                    more,
                                    7,
                                    egui::Stroke::new(1.0_f32, colors.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            popup.show(|ui| {
                                ui.set_min_width(menu_width - 14.0);
                                let busy =
                                    job.latest.as_ref().is_some_and(|run| run.state.active());
                                egui::Frame::NONE
                                    .inner_margin(egui::Margin::symmetric(9, 3))
                                    .show(ui, |ui| {
                                        ui.weak(timing(job));
                                        ui.weak(next_run(job, report, false));
                                        ui.weak(job.latest.as_ref().map_or_else(
                                            || "No runs yet".into(),
                                            |run| {
                                                format!(
                                                    "Last ran {}",
                                                    date_label(run.at, &report.timezone)
                                                )
                                            },
                                        ));
                                    });
                                ui.separator();
                                let run = menu_action(
                                    ui,
                                    JobIcon::Play,
                                    "Run now",
                                    online && !busy,
                                    false,
                                );
                                if run.clicked() {
                                    action = Some(Action::RunScheduledJob {
                                        id: job.id,
                                        version: job.version,
                                    });
                                    ui.close();
                                }
                                let history =
                                    menu_action(ui, JobIcon::History, "View history", true, false);
                                if history.clicked() {
                                    self.history = Some(job.id);
                                    ui.close();
                                }
                                ui.separator();
                                let pause = (!completed(job)).then(|| {
                                    menu_action(
                                        ui,
                                        if job.enabled {
                                            JobIcon::Pause
                                        } else {
                                            JobIcon::Play
                                        },
                                        if job.enabled { "Pause" } else { "Resume" },
                                        online,
                                        job.enabled,
                                    )
                                });
                                if pause.as_ref().is_some_and(egui::Response::clicked) {
                                    action = Some(Action::SetScheduleEnabled {
                                        id: job.id,
                                        version: job.version,
                                        enabled: !job.enabled,
                                    });
                                    ui.close();
                                }
                                let edit = menu_action(
                                    ui,
                                    JobIcon::Edit,
                                    "Edit schedule",
                                    online && !busy && self.editor.is_none(),
                                    false,
                                );
                                if edit.clicked() {
                                    self.editor = Some((
                                        Some(job.id),
                                        Some(job.version),
                                        job.schedule.clone(),
                                    ));
                                    self.error = None;
                                    ui.close();
                                }
                                let remove = (report.schedule_removal
                                    && job.schedule.service.is_none())
                                .then(|| {
                                    menu_action(
                                        ui,
                                        JobIcon::Close,
                                        "Remove schedule",
                                        online && !busy && self.editor.is_none(),
                                        true,
                                    )
                                });
                                if remove.as_ref().is_some_and(egui::Response::clicked) {
                                    self.removing = Some((job.id, job.version));
                                    self.error = None;
                                    ui.close();
                                }
                                menu_keyboard(
                                    ui,
                                    &options,
                                    [Some(run), Some(history), pause, Some(edit), remove],
                                );
                            });
                        });
                    });
                }
                if !recent && !past.is_empty() {
                    ui.strong("Recent runs");
                }
                for (id, title, caption, _) in past {
                    ui.push_id(id, |ui| {
                        if scheduled_row(ui, title, None, &caption, ui.available_width()).clicked()
                        {
                            self.history = Some(id);
                        }
                    });
                }
            });
        action
    }
}

fn completed(job: &ScheduledJob) -> bool {
    job.next_at.is_none() && job.latest.as_ref().is_some_and(|run| !run.state.active())
}

fn profile_label(job: &ScheduledJob, profiles: &[&AgentProfile]) -> String {
    profiles
        .iter()
        .find(|profile| profile.schedule_key() == job.schedule.profile)
        .map_or_else(|| "Profile unavailable".into(), |profile| profile.label())
}

fn job_search_text(job: &ScheduledJob, profiles: &[&AgentProfile]) -> String {
    format!(
        "{} {} {} {} {}",
        job.schedule.title,
        job.schedule.instructions,
        timing(job),
        profile_label(job, profiles),
        job.schedule.folder.display()
    )
    .to_lowercase()
}

fn timing(job: &ScheduledJob) -> String {
    components::schedule::timing(job.schedule.repeat, &job.schedule.time)
}

fn row_caption(job: &ScheduledJob, report: &ScheduledJobs) -> String {
    let schedule = if job.schedule.repeat == Repeat::Every30Minutes {
        repeat_label(job.schedule.repeat).to_owned()
    } else {
        timing(job)
    };
    if let Some(run) = job
        .latest
        .as_ref()
        .filter(|run| run.state.active() || completed(job))
    {
        return format!("{} · {schedule}", state_label(run.state));
    }
    format!("{schedule} · {}", next_run(job, report, true))
}

fn next_run(job: &ScheduledJob, report: &ScheduledJobs, compact: bool) -> String {
    if !job.enabled {
        return "Paused".into();
    }
    let Some(at) = job.next_at.and_then(|at| local_stamp(at, &report.timezone)) else {
        return "No next run".into();
    };
    let today = chrono::NaiveDate::parse_from_str(&report.today, "%Y-%m-%d").ok();
    let day = at.date_naive();
    let relative = match today {
        Some(today) if day == today => "today".into(),
        Some(today) if Some(day) == today.checked_add_signed(TimeDelta::days(1)) => {
            "tomorrow".into()
        }
        _ => at.format("%b %-d").to_string(),
    };
    if compact {
        relative
    } else {
        format!("Next run {relative} at {}", at.format("%-I:%M %p"))
    }
}

fn scheduled_row(
    ui: &mut egui::Ui,
    title: &str,
    enabled: Option<bool>,
    caption: &str,
    width: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 55.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("History for {title}"),
        )
    });
    let colors = theme::palette(ui.visuals());
    let icon = rect.left_center() + egui::vec2(17.0, 0.0);
    ui.painter().rect_filled(
        egui::Rect::from_center_size(icon, egui::vec2(28.0, 28.0)),
        9.0,
        colors.bg,
    );
    if enabled.is_none() {
        draw_job_icon(ui, icon, JobIcon::History, colors.muted);
    } else if enabled == Some(true) {
        draw_clock(ui, icon, 7.0, colors.muted);
    } else {
        let stroke = egui::Stroke::new(1.5_f32, colors.muted);
        for x in [-2.0, 2.0] {
            ui.painter().line_segment(
                [icon + egui::vec2(x, -5.0), icon + egui::vec2(x, 5.0)],
                stroke,
            );
        }
    }
    let painter = ui.painter().with_clip_rect(rect);
    for (text, size, y, color) in [
        (title, 14.0, 10.0, colors.ink),
        (caption, 12.5, 29.0, colors.muted),
    ] {
        let mut line = egui::text::LayoutJob::simple_singleline(
            text.into(),
            egui::FontId::proportional(size),
            color,
        );
        line.wrap.max_rows = 1;
        line.wrap.max_width = (rect.width() - 45.0).max(1.0);
        let line = ui.fonts_mut(|fonts| fonts.layout_job(line));
        painter.galley(rect.left_top() + egui::vec2(41.0, y), line, color);
    }
    response.on_hover_text(format!("{title} · {caption}"))
}

#[derive(Clone, Copy)]
enum JobIcon {
    Play,
    History,
    Pause,
    Edit,
    Close,
    Check,
}

fn menu_action(
    ui: &mut egui::Ui,
    icon: JobIcon,
    label: &str,
    enabled: bool,
    danger: bool,
) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| {
        let height = if ui.ctx().content_rect().width() <= 560.0 {
            42.0
        } else {
            28.0
        };
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click(),
        );
        let colors = theme::palette(ui.visuals());
        let ink = if !enabled {
            colors.muted
        } else if danger {
            colors.danger
        } else {
            colors.ink
        };
        if response.hovered() {
            ui.painter().rect_filled(rect, 7.0, colors.raised);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                7.0,
                egui::Stroke::new(1.0_f32, colors.accent),
                egui::StrokeKind::Inside,
            );
        }
        draw_job_icon(ui, rect.left_center() + egui::vec2(15.0, 0.0), icon, ink);
        ui.painter().text(
            rect.left_center() + egui::vec2(31.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(14.0),
            ink,
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
        response
    })
    .inner
}

fn menu_keyboard(ui: &mut egui::Ui, opener: &egui::Response, actions: [Option<egui::Response>; 5]) {
    let (down, up, escape, tab) = ui.input_mut(|input| {
        let modifiers = egui::Modifiers::NONE;
        (
            input.consume_key(modifiers, egui::Key::ArrowDown),
            input.consume_key(modifiers, egui::Key::ArrowUp),
            input.consume_key(modifiers, egui::Key::Escape),
            input.consume_key(modifiers, egui::Key::Tab)
                || input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab),
        )
    });
    if escape || tab {
        if escape {
            opener.request_focus();
        }
        ui.close();
        return;
    }
    let enabled: Vec<_> = actions
        .iter()
        .flatten()
        .filter(|response| response.enabled())
        .collect();
    if enabled.is_empty() {
        return;
    }
    let focus = enabled.iter().position(|response| response.has_focus());
    if focus.is_some() && !up && !down {
        return;
    }
    let selected = match focus {
        Some(index) if down => (index + 1) % enabled.len(),
        Some(index) if up => (index + enabled.len() - 1) % enabled.len(),
        None if up => enabled.len() - 1,
        _ => 0,
    };
    ui.memory_mut(|memory| {
        memory.move_focus(egui::FocusDirection::None);
        memory.request_focus(enabled[selected].id);
    });
}

fn draw_job_icon(ui: &egui::Ui, center: egui::Pos2, icon: JobIcon, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.25_f32, color);
    let path = |points: &[(f32, f32)]| {
        ui.painter().add(egui::Shape::line(
            points
                .iter()
                .map(|&(x, y)| center + egui::vec2(x, y))
                .collect(),
            stroke,
        ));
    };
    match icon {
        JobIcon::Play => path(&[(-4.0, -5.5), (-4.0, 5.5), (5.0, 0.0), (-4.0, -5.5)]),
        JobIcon::History => {
            path(&[(-6.0, -4.0), (-6.0, -1.0), (-3.0, -1.0)]);
            path(&[
                (-6.0, -1.0),
                (-4.5, -4.5),
                (-1.0, -6.0),
                (3.0, -5.5),
                (5.5, -3.0),
                (6.0, 1.0),
                (4.0, 4.5),
                (0.0, 6.0),
                (-3.0, 5.2),
            ]);
            path(&[(0.0, -3.0), (0.0, 0.0), (2.0, 1.5)]);
        }
        JobIcon::Pause => {
            for x in [-4.0, 1.0] {
                path(&[
                    (x, -5.0),
                    (x + 3.0, -5.0),
                    (x + 3.0, 5.0),
                    (x, 5.0),
                    (x, -5.0),
                ]);
            }
        }
        JobIcon::Edit => path(&[
            (-6.0, 6.0),
            (-5.0, 2.0),
            (3.0, -6.0),
            (6.0, -3.0),
            (-2.0, 5.0),
            (-6.0, 6.0),
        ]),
        JobIcon::Close => {
            path(&[(-4.5, -4.5), (4.5, 4.5)]);
            path(&[(-4.5, 4.5), (4.5, -4.5)]);
        }
        JobIcon::Check => {
            ui.painter().circle_stroke(center, 6.0, stroke);
            path(&[(-2.5, 0.0), (-0.5, 2.0), (2.8, -1.7)]);
        }
    }
}

fn draw_clock(ui: &egui::Ui, center: egui::Pos2, radius: f32, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.5_f32, color);
    let painter = ui.painter();
    painter.circle_stroke(center, radius, stroke);
    painter.line_segment([center, center - egui::vec2(0.0, radius * 0.53)], stroke);
    painter.line_segment(
        [center, center + egui::vec2(radius * 0.34, radius * 0.2)],
        stroke,
    );
}
