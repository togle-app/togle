use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::theme;
use togle_session::{Action, Reply, TaskSuggestion};

#[derive(Default)]
pub(super) struct SuggestedPanel {
    rows: Vec<TaskSuggestion>,
    checked: Option<Instant>,
    search: String,
    meeting: Option<u64>,
    error: Option<String>,
    notice: Option<&'static str>,
}

impl SuggestedPanel {
    pub(super) fn take_meeting(&mut self) -> Option<u64> {
        self.meeting.take()
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, client: &mut Client) {
        if !client.supports_task_suggestions() {
            ui.weak("Update the Native host to see meeting follow-ups.");
            return;
        }
        let interval = Duration::from_secs(1);
        ui.ctx().request_repaint_after(interval);
        if self.checked.is_none_or(|last| last.elapsed() >= interval) {
            self.checked = Some(Instant::now());
            if let Ok(Reply::TaskSuggestions(rows)) = client.call(Action::TaskSuggestions) {
                self.rows = rows;
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        } else if let Some(notice) = self.notice {
            ui.weak(notice);
        }
        if self.rows.is_empty() {
            ui.weak("No suggested tasks yet. Meeting follow-ups will appear here.");
            return;
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search suggested tasks")
                .char_limit(240),
        );
        let query = self.search.trim().to_lowercase();
        let mut change = None;
        let mut matches = false;
        egui::ScrollArea::vertical()
            .id_salt("suggested-tasks")
            .show(ui, |ui| {
                for row in &self.rows {
                    if !query.is_empty()
                        && !row.text.to_lowercase().contains(&query)
                        && !row.meeting_title.to_lowercase().contains(&query)
                    {
                        continue;
                    }
                    matches = true;
                    ui.push_id(row.id, |ui| {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(&row.text).font(theme::semibold(14.0)));
                        if ui
                            .link(&row.meeting_title)
                            .on_hover_text("Open meeting")
                            .clicked()
                        {
                            self.meeting = Some(row.meeting);
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Add to Tasks").clicked() {
                                change = Some((row.id, true));
                            }
                            if ui.link("Dismiss").clicked() {
                                change = Some((row.id, false));
                            }
                        });
                        ui.separator();
                    });
                }
                if !matches {
                    ui.weak("No matching suggested tasks");
                }
            });
        if let Some((id, add)) = change {
            self.checked = None;
            self.notice = None;
            self.error = match client.call(Action::ResolveTaskSuggestion { id, add }) {
                Ok(Reply::TaskSuggestionResolved { task }) => {
                    self.rows.retain(|row| row.id != id);
                    self.notice = Some(if task.is_some() {
                        "Added to Tasks."
                    } else {
                        "Suggestion removed."
                    });
                    None
                }
                Ok(Reply::Error(error)) => Some(error),
                _ => Some("Could not update this suggestion.".into()),
            };
            ui.ctx().request_repaint();
        }
    }
}
