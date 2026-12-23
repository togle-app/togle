//! Connect the Tasks screen to local storage and paired reports.
use super::{
    Operation, Phone, Project, Record, Vault, connection::restore_personal_tasks, task_list,
};
use eframe::egui;
use std::time::{Duration, Instant};

impl Phone {
    pub(super) fn open_phone_tasks(&mut self) {
        self.project = Some(Project::Tasks);
        self.services = Default::default();
        self.new_session = false;
        self.task_feeds.refresh();
    }

    /// Capture the active master before hiding Terminal or Chat. The
    /// selected shell and a cached stream in the background aren't targets.
    pub(super) fn visible_task_link(&self, ctx: &egui::Context) -> Option<task_list::SessionLink> {
        let host = self.active.as_ref()?;
        let personal = self.personal_tasks.as_ref();
        let (session, action) = if self.terminal_visible {
            let terminal = self.terminal.as_ref()?;
            let (device, task) = terminal.session();
            if &device != host {
                return None;
            }
            (task.key, terminal.task_action(ctx, personal))
        } else if self.project.is_none() && !self.geni.open {
            let (_, open) = self.contact.of()?;
            let task = self.tasks.iter().find(|task| task.key == open)?;
            (
                task.key.clone(),
                task_list::session_action(ctx, personal, host, task),
            )
        } else {
            return None;
        };
        (action == Some(task_list::SessionAction::Open)).then(|| task_list::SessionLink {
            host: host.clone(),
            session,
        })
    }

    /// Both Chat and every terminal tab link the agent's root on this host.
    /// Save before leaving so a storage error cannot strand the active view.
    pub(super) fn session_task(
        &mut self,
        ctx: &egui::Context,
        host: String,
        task: togle_native_reach::DeviceTask,
        action: task_list::SessionAction,
    ) {
        if self.active.as_ref() != Some(&host)
            || (self.pending.is_some() && !self.refresh_in_background)
            || task_list::session_action(ctx, self.personal_tasks.as_ref(), &host, &task)
                != Some(action)
        {
            return;
        }
        if action == task_list::SessionAction::Make {
            let vault = Vault::new(self.store.clone());
            let link = task_list::SessionLink {
                host: host.clone(),
                session: task.key.clone(),
            };
            if !self.personal_tasks.as_mut().is_some_and(|personal| {
                personal.link_session(&task.title, link, |data| {
                    vault.save(Record::PersonalTasks, data).is_ok()
                })
            }) {
                let message = "Could not save the task on this phone. Try again.";
                if let Some(terminal) = self.terminal.as_mut().filter(|_| self.terminal_visible) {
                    terminal.show_notice(message);
                } else {
                    self.error = Some(message.into());
                }
                return;
            }
        }
        if self.terminal_visible {
            self.leave_terminal();
        }
        self.leave_chat();
        self.open_phone_tasks();
        task_list::select_review(
            ctx,
            self.personal_tasks.as_ref(),
            Some(task_list::SessionLink {
                host,
                session: task.key,
            }),
        );
    }

    pub(super) fn show_phone_tasks(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        if self.active.is_none() && ui.link("Connect this phone").clicked() {
            self.project = None;
            return;
        }
        if !self.show_linked_review(ui, frame) {
            // A revoked link, stale session report or device change must
            // remove the transcript before the list can be drawn.
            if self.contact.is_open() {
                self.leave_chat();
            }
            self.show_task_list(ui);
        }
        if !matches!(self.project, Some(Project::Tasks)) {
            return;
        }
        self.refresh_task_feeds(ui.ctx());
    }

    fn show_task_list(&mut self, ui: &mut egui::Ui) {
        if self.show_task_transfer(ui) {
            return;
        }
        self.task_feeds
            .roles(|device| self.agents.is_server(device));
        let vault = Vault::new(self.store.clone());
        let navigation = task_list::show(
            ui,
            &self.task_feeds,
            self.personal_tasks.as_mut(),
            |host, key| self.agents.task_agent(host, key),
            |data| vault.save(Record::PersonalTasks, data).is_ok(),
        );
        self.task_feeds
            .include_suggestions(task_list::suggested(ui.ctx(), self.personal_tasks.as_ref()));
        match navigation {
            Some(task_list::Navigation::Change(device, change)) => {
                self.task_feeds.queue(device, change)
            }
            Some(task_list::Navigation::Refresh) => self.task_feeds.refresh(),
            Some(task_list::Navigation::Retry) => {
                if let Some(tasks) = &mut self.personal_tasks {
                    restore_personal_tasks(&vault, tasks);
                }
            }
            Some(task_list::Navigation::OpenSession(link)) => {
                if self.agents.open_task_agent(link.host, link.session) {
                    self.project = None;
                    self.new_session = false;
                    self.geni.close();
                    ui.ctx().request_repaint();
                } else {
                    self.error = Some(
                        "The linked agent is unavailable. Refresh Tasks and try again.".into(),
                    );
                }
            }
            _ => {}
        }
    }

    fn refresh_task_feeds(&mut self, ctx: &egui::Context) {
        if self.pending.is_none()
            && let Some(operation) = self.task_feeds.next_for_review(
                &self.devices,
                self.active.as_deref(),
                Instant::now(),
                task_list::scheduling(ctx, self.personal_tasks.as_ref()),
            )
        {
            let reading = matches!(&operation, Operation::TaskFeed(..));
            self.run(operation);
            if self.pending.is_none() {
                self.task_feeds.failed("Could not start the task request.");
            }
            self.refresh_in_background = reading && self.pending.is_some();
        }
        if !self.devices.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}
