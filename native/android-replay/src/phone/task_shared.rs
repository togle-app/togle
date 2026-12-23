//! Shared task actions. Every row is scoped to a particular
//! host even if the same numeric task ID is visible on another computer.
use super::{Feeds, Navigation, PersonalTasks, Report, title_matches, valid_title};
use eframe::egui;
use togle_native_terminal::ui::{
    self, Density, ProjectTaskEditor,
    page::{ButtonStyle, SmallStyle, Words, actions, button, small_button},
};

#[derive(Default, Clone)]
pub(super) struct SharedReview {
    pub(super) selected: Option<(String, u64)>,
    pub editor: ProjectTaskEditor,
}

impl SharedReview {
    pub fn review<'a>(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        feeds: &Feeds,
        agent: impl Fn(&str, &str) -> Option<&'a str>,
    ) -> Option<Navigation> {
        let (device, task_id) = self.selected.as_ref()?;
        // A Dev checkpoint stores the device and ID only. Wait for the
        // first fresh report before deciding whether the review is valid.
        if !feeds.checked(device) && !self.editor.editing() {
            return None;
        }
        let Some(row) = feeds
            .reports()
            .iter()
            .flat_map(|report| report.rows())
            .find(|row| row.device == device && row.task.id == *task_id)
        else {
            *self = Self::default();
            return None;
        };
        let mut close = false;
        let mut open = None;
        let dialog = ui::dialog(
            ctx,
            id.with(("task-review", device, task_id)),
            Density::Touch,
            |ui| {
                let change = self.editor.show(
                    ui,
                    Density::Touch,
                    device,
                    row.name,
                    row.task,
                    feeds.saving(),
                );
                if !self.editor.editing() && !feeds.saving() {
                    open = self
                        .editor
                        .open_agent(ui, Density::Touch, row.task, |key| agent(device, key));
                    let end = button(ui, Density::Touch, "Close", ButtonStyle::Link, true);
                    close = end.clicked();
                }
                change
            },
        );
        if let Some(session) = open {
            let host = device.clone();
            *self = Self::default();
            return Some(Navigation::OpenSession(super::SessionLink {
                host,
                session,
            }));
        }
        let result = dialog
            .inner
            .clone()
            .map(|change| Navigation::Change(device.clone(), change.into()));
        if close || (dialog.should_close() && !feeds.saving() && !self.editor.editing()) {
            *self = Self::default();
        }
        result
    }
}

pub(super) fn suggestions(
    ui: &mut egui::Ui,
    reports: &[&Report<'_>],
    query: &str,
    personal: Option<&mut PersonalTasks>,
    save: &mut impl FnMut(&str) -> bool,
) {
    let density = Density::Touch;
    let Some(personal) = personal else {
        Words::Note.show(ui, density, "Sign in to review suggestions.");
        return;
    };
    let mut any = false;
    for report in reports {
        if report.suggestions_due {
            let text = format!("Checking {} for suggestions…", report.name);
            Words::Note.show(ui, density, text);
            any = true;
        } else if report.suggestions_failed {
            let text = format!("Couldn’t check Inbox on {}. Retrying…", report.name);
            Words::Note.show(ui, density, text);
            any = true;
        }
        for item in report.suggestions {
            if !title_matches(&item.title, query) && !title_matches(&item.next, query) {
                continue;
            }
            let key = togle_native_reach::inbox_suggestion_key(item, report.device);
            let reviewed = personal
                .data
                .as_ref()
                .and_then(|store| {
                    store
                        .accounts
                        .iter()
                        .find(|list| list.scope == personal.scope)
                })
                .is_some_and(|list| list.reviewed.contains(&key));
            if reviewed {
                continue;
            }
            any = true;
            ui.push_id(&key, |ui| {
                let title = item.next.split_whitespace().collect::<Vec<_>>().join(" ");
                Words::Title.show(ui, density, &title);
                let source = format!("{} · {}", item.title, report.name);
                Words::Note.show(ui, density, source);
                let [add, dismiss] = actions(ui, density, |ui| {
                    [("Add to Tasks", valid_title(&title)), ("Dismiss", true)].map(
                        |(label, enabled)| {
                            small_button(ui, density, label, SmallStyle::Plain, enabled).clicked()
                        },
                    )
                });
                if add || dismiss {
                    personal.edit(
                        |list| {
                            if add && !list.add(title, false, None) {
                                return false;
                            }
                            list.reviewed.push(key.clone());
                            if list.reviewed.len() > 512 {
                                list.reviewed.remove(0);
                            }
                            true
                        },
                        &mut *save,
                    );
                }
                ui.separator();
            });
        }
    }
    if !any {
        let text = if query.is_empty() {
            "No suggested tasks from shared Inbox updates."
        } else {
            "No matching suggested tasks."
        };
        Words::Note.show(ui, density, text);
    }
    if let Some(error) = personal.error {
        Words::Problem.show(ui, density, error);
    }
}
