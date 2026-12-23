//! Confirm removal and view the previous runs by their original job and session IDs.
use super::{
    JobIcon, JobPanel, RunSession, draw_job_icon, next_run, profile_label, report, timing,
};
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_native_terminal::ui::{
    self as components, Answer, Answers, Density,
    page::{ButtonStyle, Words},
    schedule::{date_label, state_label},
};
use togle_session::{Action, AgentProfile, JobState};
impl JobPanel {
    pub(super) fn removal(&mut self, ctx: &egui::Context) -> Option<Action> {
        let (id, version) = self.removing?;
        let Some(job) = self
            .report
            .as_ref()
            .filter(|report| report.schedule_removal)
            .and_then(|report| {
                report
                    .jobs
                    .iter()
                    .find(|job| job.id == id && job.version == version)
            })
            .filter(|job| {
                job.schedule.service.is_none()
                    && job.schedule.meeting.is_none()
                    && !job.latest.as_ref().is_some_and(|run| run.state.active())
            })
        else {
            self.removing = None;
            self.error =
                Some("The schedule changed. Check the latest version before removing it.".into());
            return None;
        };
        let density = Density::Desktop;
        let question = egui::Id::new(("remove-schedule", id, version));
        let dialog = components::dialog(ctx, question, density, |ui| {
            Words::Title.show(ui, density, "Remove this schedule?");
            Words::Body.show(ui, density, &job.schedule.title);
            Words::Note.show(ui, density, timing(job));
            Words::Note.show(
                ui,
                density,
                "Future runs will stop. Previous results will stay in Recent runs.",
            );
            Answers::new("Remove schedule", ButtonStyle::Danger)
                .enabled(self.read_error.is_none())
                .show(ui, density)
        });
        if dialog.should_close() || dialog.inner.is_some() {
            self.removing = None;
        }
        (dialog.inner == Some(Answer::Confirm) && !dialog.should_close())
            .then_some(Action::RemoveScheduledJob { id, version })
    }

    pub(super) fn show_history(
        &mut self,
        ctx: &egui::Context,
        profiles: &[&AgentProfile],
        sessions: &[togle_session::Session],
        client: &mut Client,
    ) -> Option<RunSession> {
        let id = self.history?;
        let report = self.report.as_ref()?;
        let job = report.jobs.iter().find(|job| job.id == id);
        let Some(title) = job
            .map(|job| &job.schedule.title)
            .or_else(|| report.past_jobs.get(&id))
        else {
            self.history = None;
            self.selected_report = None;
            return None;
        };
        let latest = job.and_then(|job| job.latest.as_ref());
        let runs = latest
            .into_iter()
            .chain(report.history.get(&id).into_iter().flatten().rev());
        let mut open = None;
        let mut back = false;
        let mut close = false;
        let compact = ctx.content_rect().width() <= 560.0;
        let padding = if compact { 16 } else { 24 };
        let width = (ctx.content_rect().width() - 32.0).clamp(120.0, 520.0);
        let frame = egui::Frame::popup(&ctx.style())
            .inner_margin(egui::Margin {
                left: padding,
                right: padding,
                top: 16,
                bottom: 18,
            })
            .corner_radius(20);
        let dialog = egui::Modal::new(egui::Id::new(("scheduled-history", id)))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width((width - f32::from(padding) * 2.0 - 2.0).max(1.0));
                ui.horizontal(|ui| {
                    let available = (ui.available_width() - 34.0).max(1.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(available, 26.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(available);
                            ui.label(egui::RichText::new(title).font(theme::semibold(20.0)));
                        },
                    );
                    close |= history_close(ui);
                });
                if let Some(job) = job {
                    ui.weak(format!(
                        "{} · {}",
                        timing(job),
                        next_run(job, report, false)
                    ));
                    ui.weak(profile_label(job, profiles));
                } else {
                    ui.weak("Schedule removed");
                }
                ui.add_space(16.0);
                if latest.is_none() && !report.history.contains_key(&id) {
                    ui.label("No runs yet.");
                }
                if self.selected_report.is_some() {
                    back = ui.link("Back to history").clicked();
                    ui.add_space(8.0);
                }
                egui::ScrollArea::vertical()
                    .id_salt((
                        "scheduled-runs",
                        id,
                        self.selected_report.as_ref().map(report::Report::id),
                    ))
                    .max_height((ctx.content_rect().height() - 200.0).clamp(90.0, 400.0))
                    .show(ui, |ui| {
                        if let Some(selected) = self.selected_report.as_mut() {
                            if let Some(run) =
                                runs.into_iter().find(|run| selected.matches(id, run))
                            {
                                open = selected.show(ui, run, &report.timezone, sessions, client);
                            } else {
                                ui.weak("This result is no longer in the run history.");
                            }
                            return;
                        }
                        for run in runs {
                            let fill = theme::palette(ui.visuals()).bg;
                            egui::Frame::new()
                                .fill(fill)
                                .corner_radius(9)
                                .inner_margin(10)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        let (icon, _) = ui.allocate_exact_size(
                                            egui::vec2(14.0, 14.0),
                                            egui::Sense::hover(),
                                        );
                                        let colors = theme::palette(ui.visuals());
                                        let (glyph, ink) = match run.state {
                                            JobState::Finished => (JobIcon::Check, colors.muted),
                                            JobState::Failed => (JobIcon::Close, colors.danger),
                                            _ => (JobIcon::History, colors.muted),
                                        };
                                        draw_job_icon(ui, icon.center(), glyph, ink);
                                        ui.vertical(|ui| {
                                            ui.weak(format!(
                                                "{} · {}",
                                                date_label(run.at, &report.timezone),
                                                state_label(run.state)
                                            ));
                                            if let Some(notice) = &run.notice {
                                                ui.label(notice);
                                            }
                                            if run.session.is_some()
                                                && ui.link("View result").clicked()
                                            {
                                                self.selected_report =
                                                    report::Report::select(id, run);
                                            }
                                        });
                                    });
                                });
                        }
                    });
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Button::new("Close")
                            .min_size(egui::vec2(56.0, if compact { 38.0 } else { 28.0 })),
                    )
                    .clicked()
                })
                .inner
            });
        if open.is_some() || close || dialog.inner || dialog.should_close() {
            self.history = None;
        }
        if back || self.history.is_none() {
            self.selected_report = None;
        }
        open
    }
}
fn history_close(ui: &mut egui::Ui) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    let colors = theme::palette(ui.visuals());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, 7.0, colors.raised);
    }
    draw_job_icon(ui, rect.center(), JobIcon::Close, colors.muted);
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Close history"));
    response.on_hover_text("Close history").clicked()
}
