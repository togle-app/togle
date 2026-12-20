use chrono::DateTime;
use chrono_tz::Tz;
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{
    Action, AgentProfile, JobState, MeetingCalendar, Reply, ScheduledJobs, Service, ServiceReport,
    ServiceRows,
};

pub enum ServiceDestination {
    Profiles,
    Run(u64),
    Prepare(MeetingCalendar),
}

struct ConnectionDraft {
    service: Service,
    profile: String,
    recurring: bool,
}

#[derive(Default)]
pub struct ServicePanel {
    jobs: Option<ScheduledJobs>,
    report: Option<ServiceReport>,
    selected: Option<u64>,
    refreshed: Option<Instant>,
    editor: Option<ConnectionDraft>,
    error: Option<String>,
}

impl ServicePanel {
    pub fn configure(&mut self, service: Service) {
        self.editor = Some(ConnectionDraft {
            service,
            profile: String::new(),
            recurring: false,
        });
        self.error = None;
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        workers: &[&AgentProfile],
        folder: &str,
        calendar: bool,
    ) -> Option<ServiceDestination> {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            if let Ok(Reply::ScheduledJobs(report)) = client.call(Action::ScheduledJobs) {
                self.jobs = Some(report);
            }
            if let Some(job) = self.selected
                && let Ok(Reply::ServiceReports(mut reports)) =
                    client.call(Action::ServiceReports { job })
            {
                self.report = reports.pop();
            }
        }
        let mut action = None;
        let mut destination = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(jobs) = &self.jobs else {
                ui.label("Loading connections…");
                return;
            };
            let connections: Vec<_> = jobs
                .jobs
                .iter()
                .filter(|job| {
                    job.schedule
                        .service
                        .is_some_and(|service| (service == Service::Calendar) == calendar)
                })
                .collect();
            if self.selected.is_none()
                && let Some(first) = connections.first()
            {
                self.selected = Some(first.id);
                self.refreshed = None;
            }
            ui.horizontal_wrapped(|ui| {
                for job in &connections {
                    if ui
                        .selectable_value(&mut self.selected, Some(job.id), &job.schedule.title)
                        .clicked()
                    {
                        self.report = None;
                        self.refreshed = None;
                    }
                }
                if ui.button("Add connection").clicked() {
                    if !workers.is_empty() {
                        self.editor = Some(ConnectionDraft {
                            service: if calendar {
                                Service::Calendar
                            } else {
                                Service::Email
                            },
                            profile: String::new(),
                            recurring: false,
                        });
                        self.error = None;
                    } else {
                        destination = Some(ServiceDestination::Profiles);
                    }
                }
            });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if let Some(ConnectionDraft {
                service,
                profile,
                recurring,
            }) = &mut self.editor
            {
                if profile.is_empty()
                    && let [worker] = workers
                {
                    *profile = worker.schedule_key();
                }
                let mut cancel = false;
                ui.group(|ui| {
                    if !calendar {
                        ui.horizontal_wrapped(|ui| {
                            for kind in [Service::Email, Service::Slack, Service::Jira] {
                                ui.selectable_value(service, kind, kind.label());
                            }
                        });
                    }
                    ui.label("Use a profile with an authorized MCP connection.");
                    if workers.is_empty() && ui.button("Set up an agent profile").clicked() {
                        destination = Some(ServiceDestination::Profiles);
                    }
                    egui::ComboBox::from_id_salt("service-profile")
                        .selected_text(
                            workers
                                .iter()
                                .find(|worker| worker.schedule_key() == *profile)
                                .map_or_else(|| "Choose a profile".into(), |worker| worker.label()),
                        )
                        .show_ui(ui, |ui| {
                            for worker in workers {
                                ui.selectable_value(profile, worker.schedule_key(), worker.label());
                            }
                        });
                    ui.checkbox(
                        recurring,
                        if calendar {
                            "Check every 30 minutes after setup"
                        } else {
                            "Check at 9:00 on weekdays after setup"
                        },
                    )
                    .on_hover_text(format!(
                        "{} · Uses the selected profile’s configured model and billing",
                        jobs.timezone
                    ));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                workers
                                    .iter()
                                    .any(|worker| worker.schedule_key() == *profile),
                                egui::Button::new("Connect and check"),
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
                    self.editor = None;
                }
            }
            let Some(job) = connections.iter().find(|job| self.selected == Some(job.id)) else {
                if self.editor.is_none() {
                    ui.label(if calendar {
                        "Add an agent to read your calendar."
                    } else {
                        "Add an agent to check email, Slack, or Jira."
                    });
                }
                return;
            };
            ui.separator();
            let busy = job.latest.as_ref().is_some_and(|run| run.state.active());
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if calendar {
                            "Check calendar"
                        } else {
                            "Check now"
                        }),
                    )
                    .clicked()
                {
                    action = Some(Action::RunScheduledJob {
                        id: job.id,
                        version: job.version,
                    });
                }
                let label = if job.enable_on_success {
                    "Cancel recurring setup"
                } else if job.enabled {
                    "Pause checks"
                } else if calendar {
                    "Check every 30 minutes"
                } else {
                    "Check on weekdays"
                };
                if ui.button(label).clicked() {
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
            if let Some(report) = self.report.as_ref().filter(|report| report.job == job.id) {
                let zone = job
                    .schedule
                    .timezone
                    .parse::<Tz>()
                    .unwrap_or(chrono_tz::UTC);
                if let Some(event) = egui::ScrollArea::vertical()
                    .show(ui, |ui| display(ui, report, zone))
                    .inner
                {
                    destination = Some(ServiceDestination::Prepare(MeetingCalendar {
                        job: job.id,
                        event,
                    }));
                }
            }
        });
        if let Some(action) = action {
            self.refreshed = None;
            self.error = match client.call(action) {
                Ok(Reply::ServiceConnected { job, run }) => {
                    self.selected = Some(job);
                    self.editor = None;
                    run.notice
                }
                Ok(Reply::JobRun(_) | Reply::ScheduledJob(_)) => None,
                Ok(Reply::Error(error)) => Some(error),
                _ => Some("Could not update the service connection.".into()),
            };
            ctx.request_repaint();
        }
        destination
    }
}

fn display(ui: &mut egui::Ui, report: &ServiceReport, zone: Tz) -> Option<String> {
    let mut prepare = None;
    match &report.rows {
        ServiceRows::Inbox { items } => {
            if items.is_empty() {
                ui.label("No decisions found in the latest check.");
            }
            for item in items {
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&item.title);
                        if item.urgent {
                            ui.small("Urgent");
                        }
                        if let Some(sender) = &item.sender {
                            ui.small(sender);
                        }
                        if let Some(due) = &item.due {
                            ui.small(format!("Due {due}"));
                        }
                    });
                    ui.label(&item.next);
                    if let Some(draft) = &item.draft {
                        ui.collapsing("Private draft", |ui| {
                            ui.label(draft);
                        });
                    }
                });
            }
        }
        ServiceRows::Calendar { events, complete } => {
            if !complete {
                ui.label("The latest calendar check was partial.");
            }
            if events.is_empty() {
                ui.label("No meetings found.");
            }
            for event in events {
                ui.group(|ui| {
                    ui.strong(&event.title);
                    if let Some(start) = DateTime::from_timestamp(event.start, 0) {
                        ui.label(
                            start
                                .with_timezone(&zone)
                                .format("%a %b %e · %H:%M %Z")
                                .to_string(),
                        );
                    }
                    if ui.button("Prepare").clicked() {
                        prepare = Some(event.remote.clone());
                    }
                });
            }
        }
    }
    prepare
}
