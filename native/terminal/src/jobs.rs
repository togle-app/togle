use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{
    Action, AgentProfile, JobState, Provider, Repeat, Reply, Schedule, ScheduledJob, ScheduledJobs,
};

#[derive(Default)]
pub struct JobPanel {
    report: Option<ScheduledJobs>,
    refreshed: Option<Instant>,
    editor: Option<(Option<u64>, Option<u64>, Schedule)>,
    error: Option<String>,
}

impl JobPanel {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        profiles: &[&AgentProfile],
        folder: &str,
    ) -> Option<u64> {
        let interval = Duration::from_secs(1);
        ui.ctx().request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            match client.call(Action::ScheduledJobs) {
                Ok(Reply::ScheduledJobs(report)) => self.report = Some(report),
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not read scheduled jobs.".into()),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let report = self.report.as_ref()?;
        if self.editor.is_none()
            && ui
                .add_enabled(!profiles.is_empty(), egui::Button::new("Schedule a job"))
                .clicked()
        {
            self.editor = Some((
                None,
                None,
                Schedule {
                    title: String::new(),
                    instructions: String::new(),
                    profile: profiles[0].schedule_key(),
                    folder: PathBuf::from(folder),
                    first_day: report.today.clone(),
                    time: "09:00".into(),
                    timezone: report.timezone.clone(),
                    repeat: Repeat::Once,
                    service: None,
                    meeting: None,
                },
            ));
            self.error = None;
        }
        let mut action = None;
        let mut open = None;
        if let Some((id, version, schedule)) = &mut self.editor {
            let mut cancel = false;
            ui.group(|ui| {
                ui.add(egui::TextEdit::singleline(&mut schedule.title).hint_text("Job title"));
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
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut schedule.first_day)
                            .hint_text("YYYY-MM-DD")
                            .desired_width(100.0),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut schedule.time)
                            .hint_text("HH:MM")
                            .desired_width(60.0),
                    );
                    egui::ComboBox::from_id_salt("job-repeat")
                        .selected_text(repeat_label(schedule.repeat))
                        .show_ui(ui, |ui| {
                            for repeat in [Repeat::Once, Repeat::Daily, Repeat::Weekdays] {
                                ui.selectable_value(
                                    &mut schedule.repeat,
                                    repeat,
                                    repeat_label(repeat),
                                );
                            }
                        });
                    ui.small(&schedule.timezone);
                });
                ui.horizontal(|ui| {
                    let profile = profiles
                        .iter()
                        .find(|profile| profile.schedule_key() == schedule.profile);
                    if ui
                        .add_enabled(profile.is_some(), egui::Button::new("Save schedule"))
                        .clicked()
                    {
                        action = Some(Action::SaveScheduledJob {
                            id: *id,
                            version: *version,
                            schedule: schedule.clone(),
                        });
                    }
                    cancel = ui.button("Cancel").clicked();
                    if profile.is_some_and(|profile| profile.provider != Provider::Codex) {
                        ui.small("Runs use this profile’s configured model and billing.");
                    }
                });
            });
            if cancel {
                self.editor = None;
                self.error = None;
            }
        }
        ui.separator();
        if report.jobs.is_empty() {
            ui.label(if profiles.is_empty() {
                "Add an agent profile to schedule a job."
            } else {
                "No scheduled jobs yet"
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for job in report
                .jobs
                .iter()
                .rev()
                .filter(|job| job.schedule.meeting.is_none())
            {
                ui.push_id(job.id, |ui| {
                    let profile = profiles
                        .iter()
                        .find(|profile| profile.schedule_key() == job.schedule.profile)
                        .map_or_else(|| "Profile unavailable".into(), |profile| profile.label());
                    ui.strong(&job.schedule.title);
                    ui.small(format!(
                        "{profile} · {} at {} · {}",
                        repeat_label(job.schedule.repeat),
                        job.schedule.time,
                        job.schedule.timezone
                    ));
                    let busy = job.latest.as_ref().is_some_and(|run| run.state.active());
                    if let Some(run) = &job.latest {
                        ui.small(
                            run.notice
                                .as_deref()
                                .unwrap_or_else(|| state_label(job, run.state)),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Button::new("Run now"))
                            .clicked()
                        {
                            action = Some(Action::RunScheduledJob {
                                id: job.id,
                                version: job.version,
                            });
                        }
                        if ui
                            .button(if job.enabled { "Pause" } else { "Resume" })
                            .clicked()
                        {
                            action = Some(Action::SetScheduleEnabled {
                                id: job.id,
                                version: job.version,
                                enabled: !job.enabled,
                            });
                        }
                        if ui.add_enabled(!busy, egui::Button::new("Edit")).clicked() {
                            self.editor =
                                Some((Some(job.id), Some(job.version), job.schedule.clone()));
                        }
                        if let Some(session) = job.latest.as_ref().and_then(|run| run.session)
                            && ui.button("Open run").clicked()
                        {
                            open = Some(session);
                        }
                    });
                });
                ui.separator();
            }
        });
        if let Some(action) = action {
            self.refreshed = None;
            self.error = match client.call(action) {
                Ok(Reply::ScheduledJob(_)) => {
                    self.editor = None;
                    None
                }
                Ok(Reply::JobRun(_)) => None,
                Ok(Reply::Error(error)) => Some(error),
                _ => Some("Could not update the scheduled job.".into()),
            };
            ui.ctx().request_repaint();
        }
        open
    }
}

fn repeat_label(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Once => "Once",
        Repeat::Daily => "Daily",
        Repeat::Weekdays => "Weekdays",
        Repeat::Every30Minutes => "Every 30 minutes",
    }
}

fn state_label(job: &ScheduledJob, state: JobState) -> &'static str {
    match state {
        JobState::Starting => "Starting",
        JobState::Working => "Working",
        JobState::Finished if job.enabled && job.next_at.is_some() => "Last run finished",
        JobState::Finished => "Finished",
        JobState::Failed => "Run failed",
        JobState::Interrupted => "Interrupted",
        JobState::Skipped => "Skipped",
    }
}
