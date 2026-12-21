use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, AgentProfile, Reply, Session, Task};

#[derive(Default)]
pub struct TaskPanel {
    tasks: Vec<Task>,
    refreshed: Option<Instant>,
    draft: Option<Task>,
    confirm_remove: bool,
    show_done: bool,
    scheduled: bool,
    jobs: crate::jobs::JobPanel,
    error: Option<String>,
}

impl TaskPanel {
    pub fn open_scheduled(&mut self) {
        self.scheduled = true;
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        profiles: &[&AgentProfile],
        folder: &str,
        sessions: &[Session],
    ) -> Option<u64> {
        egui::TopBottomPanel::top("task-filters").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(!self.scheduled && !self.show_done, "Open")
                    .clicked()
                {
                    self.scheduled = false;
                    self.show_done = false;
                }
                if ui
                    .selectable_label(!self.scheduled && self.show_done, "Done")
                    .clicked()
                {
                    self.scheduled = false;
                    self.show_done = true;
                }
                ui.selectable_value(&mut self.scheduled, true, "Scheduled");
            });
        });
        if self.scheduled {
            return egui::CentralPanel::default()
                .show(ctx, |ui| self.jobs.show(ui, client, profiles, folder))
                .inner;
        }
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            match client.call(Action::Tasks) {
                Ok(Reply::Tasks(tasks)) => self.tasks = tasks,
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not read Tasks.".into()),
            }
        }

        let mut save = None;
        let mut link = None;
        let mut remove = None;
        let mut open = None;
        if !client.supports_task_removal() {
            self.confirm_remove = false;
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.draft.is_none() && ui.button("New task").clicked() {
                    self.draft = Some(Task {
                        id: 0,
                        version: 0,
                        title: String::new(),
                        notes: String::new(),
                        done: false,
                        sessions: Vec::new(),
                        links_version: None,
                    });
                    self.error = None;
                }
            });
            let mut cancel = false;
            if let Some(task) = &mut self.draft {
                ui.group(|ui| {
                    if self.confirm_remove {
                        ui.label(format!("Remove “{}”?", task.title));
                        ui.horizontal(|ui| {
                            if ui.button("Remove task").clicked() {
                                remove = Some((task.id, task.version, task.links_version));
                            }
                            if ui.button("Cancel").clicked() {
                                self.confirm_remove = false;
                            }
                        });
                        return;
                    }
                    ui.add(egui::TextEdit::singleline(&mut task.title).hint_text("Task title"));
                    ui.add(
                        egui::TextEdit::multiline(&mut task.notes)
                            .hint_text("Notes")
                            .desired_rows(3),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!task.title.trim().is_empty(), egui::Button::new("Save"))
                            .clicked()
                        {
                            save = Some((task.clone(), true));
                        }
                        cancel = ui.button("Cancel").clicked();
                        if task.id != 0
                            && client.supports_task_removal()
                            && ui.button("Remove…").clicked()
                        {
                            self.confirm_remove = true;
                            self.error = None;
                        }
                    });
                    if task.id != 0 {
                        egui::ComboBox::from_id_salt(("link-agent-session", task.id))
                            .selected_text("Link an agent session")
                            .show_ui(ui, |ui| {
                                for session in sessions.iter().filter(|session| {
                                    session.has_chat()
                                        && session.background_job.is_none()
                                        && !task.sessions.contains(&session.id)
                                }) {
                                    let name = session.label.as_deref().unwrap_or("Codex");
                                    if ui
                                        .button(format!("{name} · {}", session.folder.display()))
                                        .clicked()
                                    {
                                        link = Some((
                                            task.id,
                                            task.version,
                                            task.links_version,
                                            session.id,
                                            true,
                                        ));
                                        ui.close();
                                    }
                                }
                            });
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                });
            } else if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if cancel {
                self.draft = None;
                self.confirm_remove = false;
                self.error = None;
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                let mut matching = self
                    .tasks
                    .iter()
                    .rev()
                    .filter(|task| task.done == self.show_done)
                    .peekable();
                if matching.peek().is_none() {
                    ui.label(if self.show_done {
                        "No completed tasks"
                    } else {
                        "No open tasks"
                    });
                }
                for task in matching {
                    ui.push_id(task.id, |ui| {
                        ui.horizontal(|ui| {
                            let mut done = task.done;
                            if ui
                                .checkbox(&mut done, "")
                                .on_hover_text("Mark task done or reopen")
                                .changed()
                            {
                                let mut updated = task.clone();
                                updated.done = done;
                                save = Some((updated, false));
                            }
                            if ui
                                .selectable_label(
                                    self.draft.as_ref().is_some_and(|draft| draft.id == task.id),
                                    &task.title,
                                )
                                .clicked()
                            {
                                self.draft = Some(task.clone());
                                self.confirm_remove = false;
                                self.error = None;
                            }
                        });
                        if !task.notes.is_empty() {
                            ui.label(&task.notes);
                        }
                        for id in &task.sessions {
                            ui.horizontal_wrapped(|ui| {
                                let session = sessions.iter().find(|session| session.id == *id);
                                let label = session
                                    .and_then(|session| session.label.as_deref())
                                    .unwrap_or("Saved agent session");
                                if ui
                                    .add_enabled(session.is_some(), egui::Button::new(label))
                                    .clicked()
                                {
                                    open = Some(*id);
                                }
                                if ui.small_button("Unlink").clicked() {
                                    link = Some((
                                        task.id,
                                        task.version,
                                        task.links_version,
                                        *id,
                                        false,
                                    ));
                                }
                            });
                        }
                    });
                    ui.separator();
                }
            });
        });
        if let Some((task, close_editor)) = save {
            match client.call(Action::SaveTask {
                id: (task.id != 0).then_some(task.id),
                version: (task.id != 0).then_some(task.version),
                title: task.title,
                notes: task.notes,
                done: task.done,
            }) {
                Ok(Reply::Task(_)) => {
                    self.refreshed = None;
                    self.error = None;
                    if close_editor {
                        self.draft = None;
                    }
                    ctx.request_repaint();
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not save the task.".into()),
            }
        }
        if let Some((id, version, links_version)) = remove {
            self.confirm_remove = false;
            self.refreshed = None;
            match client.call(Action::RemoveTask {
                id,
                version,
                links_version,
            }) {
                Ok(Reply::Ok) => {
                    self.draft = None;
                    self.error = None;
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not confirm the task removal.".into()),
            }
            ctx.request_repaint();
        }
        if let Some((task, version, links_version, session, linked)) = link {
            match client.call(Action::LinkTaskSession {
                task,
                version,
                links_version,
                session,
                linked,
            }) {
                Ok(Reply::Task(updated)) => {
                    if let Some(draft) = self
                        .draft
                        .as_mut()
                        .filter(|draft| draft.id == updated.id && draft.version == version)
                    {
                        draft.sessions = updated.sessions;
                        draft.links_version = updated.links_version;
                    }
                    self.refreshed = None;
                    self.error = None;
                }
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not update the linked session".into()),
            }
        }
        open
    }
}
