//! Find the editor that would otherwise be hidden by a Dev update. These
//! IDs are in-memory navigation only. They are never written to reload.view.
use super::{TaskPanel, TaskTab};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PendingEdit {
    New,
    Task(u64),
    Shared(String, u64),
    Schedule,
    Chat(u64),
    Assignment(u64),
}

impl TaskPanel {
    pub(crate) fn pending_edit(&self) -> Option<PendingEdit> {
        if !self.title.trim().is_empty() {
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
        if let Some((id, chat)) = &self.chat
            && chat.has_unfinished_input()
        {
            return Some(PendingEdit::Chat(*id));
        }
        if let Some(id) = self.chat_input.keys().next() {
            return Some(PendingEdit::Chat(*id));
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
                self.search.close();
                self.focus_title = true;
            }
            PendingEdit::Task(id) => self.open_task(id),
            PendingEdit::Shared(host, id) => self.open_shared_task(host, id),
            PendingEdit::Schedule => {
                self.open_scheduled();
                self.jobs.reveal_edit();
            }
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
                    .min_by_key(|task| (Some(task.id) != self.selected, task.done))
                    .map(|task| task.id)
                {
                    self.open_task(id);
                    self.selected_session = Some(session);
                }
            }
        }
    }
}
