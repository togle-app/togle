//! Shared review controls for paired tasks on the desktop and phone.
use super::{
    Answer, Answers, Density, MenuItem, TaskStatus, menu,
    page::{ButtonStyle, Field, Words, button},
};
use crate::theme;
use egui::{RichText, Ui};
use togle_session::{PairedProjectTask, ProjectTaskChange, ProjectTaskEdit, ProjectTaskRevision};

#[derive(Default, Clone)]
pub struct ProjectTaskEditor {
    draft: Option<Rename>,
}

#[derive(Clone)]
struct Rename {
    device: String,
    task: u64,
    revision: ProjectTaskRevision,
    name: String,
    focus: bool,
}

impl ProjectTaskEditor {
    pub fn editing(&self) -> bool {
        self.draft.is_some()
    }

    pub fn begin_rename(&mut self, device: &str, task: &PairedProjectTask) {
        self.reconcile(device, task);
        if self.draft.is_none()
            && let Some(revision) = task.revision.as_ref().filter(|r| r.can_rename)
        {
            self.draft = Some(Rename {
                device: device.into(),
                task: task.id,
                revision: revision.clone(),
                name: task.title.clone(),
                focus: true,
            });
        }
    }

    pub fn clear(&mut self) {
        self.draft = None;
    }

    /// Never reuse an edit after a device switch or a new grant. A concurrent
    /// change on the same grant leaves the proposed title available for review.
    pub fn reconcile(&mut self, device: &str, task: &PairedProjectTask) {
        if let Some(draft) = &self.draft
            && (draft.device != device
                || task.id != draft.task
                || task
                    .revision
                    .as_ref()
                    .is_none_or(|r| !r.can_rename || r.grant != draft.revision.grant))
        {
            self.clear();
        }
    }

    /// Resolve a link only against the current device's session list. The task
    /// report by itself cannot open a terminal or make private text visible.
    pub fn open_agent<'a>(
        &self,
        ui: &mut Ui,
        density: Density,
        task: &PairedProjectTask,
        resolve: impl Fn(&str) -> Option<&'a str>,
    ) -> Option<String> {
        if self.editing() || task.agents.is_empty() {
            return None;
        }
        let mut selected = None;
        let choices = task
            .agents
            .iter()
            .filter_map(|key| resolve(key).map(|title| (key, title)))
            .collect::<Vec<_>>();
        ui.add_space(8.);
        match choices.as_slice() {
            [] => {
                ui.weak("The linked agent is unavailable.");
            }
            [(key, title)] if task.agents.len() == 1 => {
                ui.add(egui::Label::new(*title).truncate())
                    .on_hover_text(*title);
                if button(ui, density, "Open agent", ButtonStyle::Secondary, true).clicked() {
                    selected = Some((*key).clone());
                }
            }
            _ => {
                let open = button(ui, density, "Open agent", ButtonStyle::Secondary, true);
                menu(&open, |ui| {
                    for (key, title) in choices {
                        let label = format!("{title} · #{key}");
                        if MenuItem::new(&label).show(ui, true) {
                            selected = Some(key.clone());
                        }
                    }
                });
            }
        }
        selected
    }

    pub fn rename_field(
        &mut self,
        ui: &mut Ui,
        density: Density,
        device: &str,
        task: &PairedProjectTask,
    ) -> Option<ProjectTaskChange> {
        self.reconcile(device, task);
        let revision = task.revision.as_ref()?;
        ui.push_id(("shared-task", device, task.id, &revision.grant), |ui| {
            let draft = self.draft.as_mut()?;
            let field = Field::line("Task name", "", 180);
            let response = field.show(ui, density, &mut draft.name);
            if std::mem::take(&mut draft.focus) {
                response.request_focus();
            }
            let changed = &draft.revision != revision;
            let title = draft.name.trim();
            let suggestion = task
                .change(ProjectTaskEdit::Rename {
                    title: title.into(),
                })
                .filter(|_| title != task.title);
            if changed {
                let note = "The task changed. Review the current title above before saving.";
                Words::Note.show(ui, density, note);
            }
            let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let answers = if changed {
                Answers::new("Keep my edit on this version", ButtonStyle::Secondary)
            } else {
                Answers::new("Save", ButtonStyle::Primary).enabled(suggestion.is_some())
            };
            match answers.show(ui, density) {
                Some(Answer::Confirm) if changed => draft.revision = revision.clone(),
                Some(Answer::Confirm) => return suggestion,
                Some(_) => self.clear(),
                None if entered && !changed => return suggestion,
                None => (),
            }
            None
        })
        .inner
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        density: Density,
        device: &str,
        source: &str,
        task: &PairedProjectTask,
        saving: bool,
    ) -> Option<ProjectTaskChange> {
        self.reconcile(device, task);
        let status = if task.done {
            TaskStatus::Resolved
        } else {
            TaskStatus::Open
        };
        ui.label(
            RichText::new(&task.title).font(theme::display(match density {
                Density::Touch => 22.0,
                Density::Desktop => 29.0,
            })),
        );
        ui.horizontal(|ui| {
            status.mark(ui, 16.);
            ui.colored_label(status.color(ui), status.summary());
        });
        let Some(revision) = &task.revision else {
            ui.weak(format!("Shared by {source} · Read only"));
            return None;
        };
        ui.weak(format!("Shared by {source}"));
        ui.add_space(10.0);
        if saving {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Saving changes…");
            });
            return None;
        }
        if self.editing() {
            return self.rename_field(ui, density, device, task);
        }
        ui.push_id(("shared-task", device, task.id, &revision.grant), |ui| {
            let rename = revision.can_rename
                && button(ui, density, "Rename", ButtonStyle::Secondary, true).clicked();
            if rename {
                self.begin_rename(device, task);
            }
            let label = if task.done { "Reopen" } else { "Mark resolved" };
            let done = button(ui, density, label, ButtonStyle::Secondary, true);
            done.clicked()
                .then(|| task.change(ProjectTaskEdit::SetDone { done: !task.done }))
                .flatten()
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_name_never_moves_to_another_device_or_another_share() {
        let mut revision = ProjectTaskRevision {
            version: 1,
            links: 1,
            grant: "a".repeat(32),
            can_rename: true,
        };
        let draft = ProjectTaskEditor {
            draft: Some(Rename {
                device: "desktop".into(),
                task: 1,
                revision: revision.clone(),
                name: "Pending edit".into(),
                focus: true,
            }),
        };
        revision.version += 1;
        let mut task = PairedProjectTask {
            agents: Vec::new(),
            id: 1,
            title: "New title".into(),
            done: false,
            revision: Some(revision),
        };
        let mut editor = draft.clone();
        editor.reconcile("desktop", &task);
        assert!(editor.editing());
        assert_ne!(
            editor.draft.as_ref().unwrap().revision,
            *task.revision.as_ref().unwrap()
        );
        editor.reconcile("vps", &task);
        assert!(!editor.editing());
        let mut editor = draft;
        task.revision.as_mut().unwrap().grant = "b".repeat(32);
        editor.reconcile("desktop", &task);
        assert!(!editor.editing());
    }
}
