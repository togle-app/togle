//! What the page keeps over a Dev update: where someone is, and the editor
//! that would otherwise be hidden. Edits are in-memory navigation only. They
//! are never written to reload.view.
use super::{Folds, TaskPanel, TaskTab, TaskTarget, dialogs::Question};

/// Where someone is on the page.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct TaskView {
    #[serde(with = "tab")]
    tab: TaskTab,
    selected: Option<u64>,
    #[serde(default)]
    session: Option<u64>,
    #[serde(default)]
    shared: Option<crate::devices::TaskReference>,
    review: bool,
    /// The groups of the list that someone closed.
    #[serde(default)]
    closed: Vec<String>,
    /// Tasks open with the terminal of their agent.
    #[serde(default)]
    terminals: bool,
}

/// The tab by its name.
mod tab {
    use super::TaskTab;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(tab: &TaskTab, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(tab.name())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<TaskTab, D::Error> {
        let name = String::deserialize(from)?;
        let mut tabs = TaskTab::ALL.into_iter();
        let tab = tabs.find(|tab| tab.name() == name);
        tab.ok_or_else(|| serde::de::Error::custom("no such tab"))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PendingEdit {
    New,
    Task(u64),
    Shared(String, u64),
    Schedule,
    Chat(u64),
    /// Words for an agent that the task doesn't have yet.
    Instructions(u64),
    Assignment(u64),
}

impl TaskPanel {
    pub(crate) fn view(&self) -> TaskView {
        let (selected, shared) = match &self.selected {
            Some(TaskTarget::Local(id)) => (Some(*id), None),
            Some(TaskTarget::Shared(device, id)) => {
                (None, self.paired.reference(&(device.clone(), *id)))
            }
            None => (None, None),
        };
        TaskView {
            tab: self.tab,
            selected,
            session: self.selected_session,
            shared: shared.or_else(|| self.restore_shared.clone()),
            review: self.review_on_narrow,
            closed: self.folds.closed().to_vec(),
            terminals: self.terminals,
        }
    }

    pub(crate) fn restore_view(&mut self, view: TaskView) {
        self.tab = view.tab;
        self.select(view.selected.map(TaskTarget::Local));
        self.selected_session = view.session;
        self.restore_shared = view.shared;
        self.review_on_narrow = view.review;
        // The window came back by itself. Nobody chose anything.
        self.chosen = false;
        self.folds = Folds::of(view.closed);
        self.terminals = view.terminals;
    }

    pub(crate) fn pending_edit(&self) -> Option<PendingEdit> {
        if self.adding.unfinished() {
            return Some(PendingEdit::New);
        }
        if let Some(task) = self
            .draft
            .iter()
            .chain(self.edits.values())
            .find(|draft| self.edit_changed(draft))
        {
            return Some(PendingEdit::Task(task.id));
        }
        if let Some((host, id)) = self.paired.pending_edit() {
            return Some(PendingEdit::Shared(host, id));
        }
        if self.jobs.has_unfinished_input() {
            return Some(PendingEdit::Schedule);
        }
        if let Some(session) = self.chats.unfinished() {
            return Some(PendingEdit::Chat(session));
        }
        let mut words = self.instructions.iter();
        if let Some((id, _)) = words.find(|(_, words)| !words.trim().is_empty()) {
            return Some(PendingEdit::Instructions(*id));
        }
        self.assignments
            .iter()
            .find(|(_, assignment)| assignment.has_unfinished_input())
            .map(|(id, _)| PendingEdit::Assignment(*id))
    }

    pub(crate) fn reveal_edit(&mut self, edit: PendingEdit) {
        match edit {
            PendingEdit::New => {
                self.tab = TaskTab::All;
                self.review_on_narrow = false;
                self.front.find.close();
                self.adding.open();
            }
            PendingEdit::Task(id) => {
                self.open_task(id);
                self.draft = self.draft.take().or_else(|| self.edits.remove(&id));
            }
            PendingEdit::Shared(host, id) => {
                if self.paired.name(&host, id).is_some() {
                    self.asks = Some(Question::rename(&host, id));
                }
                self.open_shared_task(host, id);
            }
            PendingEdit::Schedule => {
                self.open_scheduled();
                self.jobs.reveal_edit();
            }
            PendingEdit::Instructions(id) => self.open_task(id),
            PendingEdit::Assignment(id) => {
                self.open_task(id);
                self.open_assignment = Some(id);
            }
            PendingEdit::Chat(session) => {
                self.tab = TaskTab::All;
                if let Some(id) = self
                    .tasks
                    .iter()
                    .filter(|task| task.sessions.contains(&session))
                    .min_by_key(|task| {
                        let open = self.selected == Some(TaskTarget::Local(task.id));
                        (!open, task.done)
                    })
                    .map(|task| task.id)
                {
                    self.open_task(id);
                    self.selected_session = Some(session);
                }
            }
        }
    }
}
