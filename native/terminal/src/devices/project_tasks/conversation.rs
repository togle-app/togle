//! A task can name a conversation, but it cannot grant access to Chat.
//! Rejoin the task and session lists on every frame. Use the same chat state
//! as Agents so switching screens never duplicates a send or a draft.
use super::{Instant, PairedTasks, ProjectTaskEdit, ProjectTaskEditor, Source};
use crate::devices::{PairedSelection, PairedSessions};
use eframe::egui;
use togle_native_host::Client;
use togle_native_terminal::ui::{
    self, Density, ReviewAction, TaskIntro, TaskPage, TaskStatus, ToolbarIcon, page::Words,
    review_actions, task_column,
};
use togle_session::{PairedProjectTask, ProjectTaskChange, SharedSession};

pub(crate) struct Conversation<'a> {
    source: &'a mut Source,
    device: &'a str,
    task: PairedProjectTask,
    account: String,
    status: TaskStatus,
    /// The page took the place of the list.
    alone: bool,
    rename: bool,
    name_change: Option<ProjectTaskChange>,
    updated_at: u64,
    toggle: bool,
}

fn linked_agent<'a>(
    directory: &'a PairedSessions,
    device: &str,
    scope: &str,
    task: &PairedProjectTask,
    now: Instant,
) -> Option<&'a SharedSession> {
    let [key] = task.agents.as_slice() else {
        return None;
    };
    let entry = directory.catalog.entries.get(device)?;
    if entry.host.project_task_scope.as_deref() != Some(scope) {
        return None;
    }
    let mut matching = entry
        .current(now)?
        .rows
        .iter()
        .filter(|row| row.key == *key);
    let row = matching.next()?;
    (matching.next().is_none() && row.can_read && ui::is_agent_report(&row.agent, row.can_read))
        .then_some(row)
}

fn status(task: &PairedProjectTask, row: Option<&SharedSession>) -> TaskStatus {
    if task.done {
        TaskStatus::Resolved
    } else if let Some(row) = row {
        TaskStatus::linked(&row.state, row.waiting)
    } else {
        TaskStatus::Open
    }
}

fn account(row: &SharedSession) -> String {
    ui::provider_for(&row.agent).map_or_else(
        || {
            row.profile_label
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Agent".into())
        },
        |provider| ui::agent_caption(provider, row.profile_label.as_deref()),
    )
}

impl PairedTasks {
    pub(crate) fn activity(
        &self,
        device: &str,
        task: &PairedProjectTask,
        directory: &PairedSessions,
    ) -> ui::TaskActivity {
        let row = self.sources.get(device).and_then(|source| {
            linked_agent(directory, device, &source.scope, task, Instant::now())
        });
        match row {
            Some(agent) => ui::TaskActivity::agent(
                status(task, Some(agent)),
                agent.updated_at,
                &agent.folder,
                &agent.title,
                agent.profile_label.as_deref(),
            ),
            None => ui::TaskActivity::plain(task.done),
        }
    }

    /// The session that works on a task, and the account that it uses.
    pub(crate) fn agent(
        &self,
        device: &str,
        task: &PairedProjectTask,
        directory: &PairedSessions,
    ) -> Option<(u64, String)> {
        let scope = &self.sources.get(device)?.scope;
        let row = linked_agent(directory, device, scope, task, Instant::now())?;
        Some((row.key.parse().ok()?, account(row)))
    }

    pub(crate) fn conversation<'a>(
        &'a mut self,
        device: &'a str,
        id: u64,
        directory: &PairedSessions,
        alone: bool,
    ) -> Option<Conversation<'a>> {
        let source = self.sources.get_mut(device)?;
        let now = Instant::now();
        let task = source
            .fresh(now)?
            .iter()
            .find(|task| task.id == id && task.valid())?
            .clone();
        let row = linked_agent(directory, device, &source.scope, &task, now)?;
        row.key.parse::<u64>().ok()?;
        let status = status(&task, Some(row));
        let account = account(row);
        Some(Conversation {
            source,
            device,
            task,
            account,
            status,
            alone,
            rename: false,
            name_change: None,
            updated_at: row.updated_at,
            toggle: false,
        })
    }
}

impl Conversation<'_> {
    pub(crate) fn can_open(&self, directory: &PairedSessions) -> bool {
        directory.matches_selection(self.device, &self.task.agents[0])
            || (!directory.setup_in_progress() && !directory.finishing_input())
    }

    pub(crate) fn can_mark(&self) -> bool {
        self.source.saving.is_none()
            && self.task.revision.is_some()
            && !self
                .source
                .editors
                .get(&self.task.id)
                .is_some_and(ProjectTaskEditor::editing)
    }

    pub(crate) fn toggle(&mut self, ui: &egui::Ui, client: &mut Client) {
        if self.can_mark()
            && let Some(change) = self.task.change(ProjectTaskEdit::SetDone {
                done: !self.task.done,
            })
        {
            self.source.save(self.device, client, change);
            ui.ctx().request_repaint();
        }
    }

    /// Returns whether someone asked for the agent's own screen.
    pub(crate) fn show(
        mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        directory: &mut PairedSessions,
    ) -> bool {
        let key = &self.task.agents[0];
        if !directory.matches_selection(self.device, key) {
            if directory.setup_in_progress() {
                let text = "Finish setting up the agent in Agents to open this conversation.";
                self.alone_with(ui, text);
                return false;
            }
            if directory.finishing_input() {
                self.alone_with(ui, "Finishing the previous request…");
                return false;
            }
            directory.visit(
                client,
                PairedSelection::Open(self.device.into(), key.clone()),
            );
        }
        if !directory.matches_selection(self.device, key) {
            self.alone_with(ui, "Refreshing the linked agent…");
            return false;
        }
        directory.refresh_chat(ui.ctx(), client);
        let opens = directory.chat_body(ui, client, Some(&mut self));
        if let Some(change) = self.name_change.take() {
            self.source.save(self.device, client, change);
            ui.ctx().request_repaint();
        } else if self.rename && self.can_mark() {
            self.source
                .editors
                .entry(self.task.id)
                .or_default()
                .begin_rename(self.device, &self.task);
            ui.ctx().request_repaint();
        } else if self.toggle {
            self.toggle(ui, client);
        }
        opens
    }

    /// The page before its conversation can show.
    fn alone_with(&mut self, ui: &mut egui::Ui, text: &str) {
        let pane = ui.available_width();
        task_column(ui, |ui| {
            ui.add_space(23.);
            self.heading(ui, TaskPage::of(pane), None);
            Words::Note.show(ui, Density::Desktop, text);
        });
    }

    /// `brief` is the opening request, when it is short and plain.
    pub(in crate::devices) fn heading(
        &mut self,
        ui: &mut egui::Ui,
        page: TaskPage,
        brief: Option<&str>,
    ) {
        let saving = self.source.saving.as_ref();
        let saves = saving.is_some_and(|(_, change)| change.id == self.task.id);
        let age = crate::tasks::task_age(Some((self.updated_at / 1000) as i64));
        let intro = TaskIntro {
            title: &self.task.title,
            brief,
            status: self.status,
            age: age.as_deref(),
            note: if saves {
                Some("Saving changes…")
            } else {
                self.task.revision.is_none().then_some("Read only")
            },
            account: (self.alone || page != TaskPage::Wide)
                .then_some((&self.source.name, &self.account)),
        };
        let renames = self.task.revision.as_ref().is_some_and(|r| r.can_rename);
        if let Some(editor) = self
            .source
            .editors
            .get_mut(&self.task.id)
            .filter(|editor| editor.editing() && saving.is_none())
        {
            self.name_change = intro.edit(ui, page, |ui| {
                editor.rename_field(ui, Density::Desktop, self.device, &self.task)
            });
            return;
        }
        let can_rename = renames && self.can_mark();
        intro.show(ui, page, |ui| {
            if can_rename {
                self.rename = ToolbarIcon::Edit
                    .show(ui, Density::Desktop, false, "Edit task")
                    .clicked();
            }
        });
    }

    pub(in crate::devices) fn resolved(&self) -> bool {
        self.task.done
    }

    /// An agent that works or waits needs an answer, not a decision.
    pub(in crate::devices) fn decides(&self) -> bool {
        self.task.revision.is_some()
            && !matches!(self.status, TaskStatus::Working | TaskStatus::NeedsInput)
    }

    pub(in crate::devices) fn actions(&mut self, ui: &mut egui::Ui) {
        let toggle = ReviewAction::toggle(self.task.done);
        let enabled = self.can_mark();
        self.toggle = review_actions(ui, |ui| {
            toggle.button(ui, Density::Desktop, enabled).clicked()
        });
    }
}
