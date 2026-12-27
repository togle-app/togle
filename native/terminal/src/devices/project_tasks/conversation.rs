//! A task can name a conversation, but it cannot grant access to Chat.
//! Rejoin the task and session lists on every frame. Use the same chat state
//! as Sessions so switching screens never duplicates a send or a draft.
use super::{Instant, PairedTasks, ProjectTaskEdit, ProjectTaskEditor};
use crate::{
    devices::{PairedSelection, PairedSessions},
    tasks::{About, Answered},
};
use eframe::egui::{self, Id};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::tasks::{Conversation, TasksAction, Turn},
    ui::{self, TaskStatus},
};
use togle_session::{PairedProjectTask, SharedSession};

/// What someone can do with a shared task now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Can {
    /// Mark it as done, or open it again.
    pub mark: bool,
    pub rename: bool,
    /// Its computer shares it only for reading.
    pub reads: bool,
    /// A change of it is on its way.
    pub saves: bool,
    /// The agents that work on it, each with its key and its name.
    pub agents: Vec<(String, String)>,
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
        TaskStatus::linked(&row.state, row.waiting).kept(row.archived)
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

    /// None until its computer has sent it again.
    pub(crate) fn can(&self, device: &str, id: u64, directory: &PairedSessions) -> Option<Can> {
        let source = self.sources.get(device)?;
        let now = Instant::now();
        let task = source.fresh(now)?.iter().find(|task| task.id == id)?;
        let saving = source.saving.as_ref();
        let editor = source.editors.get(&id);
        let mark = saving.is_none()
            && task.revision.is_some()
            && !editor.is_some_and(ProjectTaskEditor::editing);
        // The task names its agents. Only the list of its computer can open
        // one of them.
        let entry = directory.catalog.entries.get(device);
        let entry =
            entry.filter(|entry| entry.host.project_task_scope.as_ref() == Some(&source.scope));
        let report = entry.and_then(|entry| entry.current(now));
        let rows = report.map_or(&[][..], |report| &report.rows);
        let agents = task.agents.iter().filter_map(|key| {
            let row = rows.iter().find(|row| {
                row.key == *key
                    && (row.can_read || row.terminal)
                    && ui::is_agent_report(&row.agent, row.can_read)
            })?;
            Some((key.clone(), row.title.clone()))
        });
        Some(Can {
            mark,
            rename: mark && task.revision.as_ref().is_some_and(|r| r.can_rename),
            reads: task.revision.is_none(),
            saves: saving.is_some_and(|(_, change)| change.id == id),
            agents: agents.collect(),
        })
    }

    /// Marks a task as done, or opens it again.
    pub(crate) fn toggle(&mut self, client: &mut Client, device: &str, id: u64) {
        let Some(source) = self.sources.get_mut(device) else {
            return;
        };
        let rows = source.fresh(Instant::now()).unwrap_or_default();
        let task = rows.iter().find(|task| task.id == id);
        let change = task.and_then(|task| {
            let done = !task.done;
            task.change(ProjectTaskEdit::SetDone { done })
        });
        if let Some(change) = change {
            source.save(device, client, change);
        }
    }

    /// Someone gives a task another name.
    pub(crate) fn begin_rename(&mut self, device: &str, id: u64) {
        if let Some((task, editor, _)) = self.editor(device, id) {
            editor.begin_rename(device, &task);
        }
    }

    /// The name that someone writes, and whether the task changed since then.
    pub(crate) fn name(&mut self, device: &str, id: u64) -> Option<(&mut String, bool)> {
        let (task, editor, _) = self.editor(device, id)?;
        editor.name(&task)
    }

    /// Someone confirms the name. A task that changed since then takes one
    /// more look first.
    pub(crate) fn rename(&mut self, client: &mut Client, device: &str, id: u64) {
        let Some((task, editor, saves)) = self.editor(device, id) else {
            return;
        };
        if saves {
            return;
        }
        let change = editor.confirm(&task);
        if let Some((change, source)) = change.zip(self.sources.get_mut(device)) {
            source.save(device, client, change);
        }
    }

    pub(crate) fn drop_name(&mut self, device: &str, id: u64) {
        if let Some((_, editor, _)) = self.editor(device, id) {
            editor.clear();
        }
    }

    /// The task, who writes its name, and whether its computer still saves
    /// another change.
    fn editor(
        &mut self,
        device: &str,
        id: u64,
    ) -> Option<(PairedProjectTask, &mut ProjectTaskEditor, bool)> {
        let source = self.sources.get_mut(device)?;
        let mut rows = source.fresh(Instant::now())?.iter();
        let task = rows.find(|task| task.id == id)?.clone();
        let saves = source.saving.is_some();
        Some((task, source.editors.entry(id).or_default(), saves))
    }
}

impl PairedSessions {
    /// Hands the conversation with the agent of a task to `draw`, which puts
    /// it on the page of that task and returns what someone pressed there.
    pub(crate) fn on_page(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        (device, key): (&str, &str),
        about: About<'_>,
        draw: impl FnOnce(&mut egui::Ui, Conversation<'_>) -> Vec<TasksAction>,
    ) -> Answered {
        let notes = about.notes;
        let mut draw = Some(draw);
        let waits = self.reach(client, device, key);
        if waits.is_none() {
            let field = Id::new(("reply to a shared task", device, key));
            self.refresh_chat(ui.ctx(), client);
            let shown = self.talk(ui, client, |ui, pane| {
                let (pressed, answered) = pane.on_page(ui, field, about, |ui, talk| {
                    draw.take().map_or_else(Vec::new, |draw| draw(ui, talk))
                });
                (pressed, answered)
            });
            if let Some((_, answered)) = shown {
                return answered;
            }
        }
        let words = waits.unwrap_or("Refreshing the linked agent…");
        let empty = Conversation {
            text: notes.trim().to_owned(),
            turns: vec![Turn::Note(words.to_owned())],
            ..Conversation::default()
        };
        Answered {
            actions: draw.map_or_else(Vec::new, |draw| draw(ui, empty)),
            ..Answered::default()
        }
    }

    /// Goes to the agent of a task. Says why that has to wait.
    fn reach(&mut self, client: &mut Client, device: &str, key: &str) -> Option<&'static str> {
        if self.matches_selection(device, key) {
            return None;
        }
        if self.finishing_input() {
            return Some("Finishing the previous request…");
        }
        self.visit(client, PairedSelection::of(device, key));
        let there = self.matches_selection(device, key);
        (!there).then_some("Refreshing the linked agent…")
    }

    /// Whether the agent of a task can open now.
    pub(crate) fn can_open(&self, device: &str, key: &str) -> bool {
        self.matches_selection(device, key) || !self.finishing_input()
    }
}
