//! Shared review controls for paired tasks on the desktop and phone.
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

    /// The new name while someone writes it, and whether the task changed
    /// since they began.
    pub fn name(&mut self, task: &PairedProjectTask) -> Option<(&mut String, bool)> {
        let draft = self.draft.as_mut()?;
        let changed = task.revision.as_ref() != Some(&draft.revision);
        Some((&mut draft.name, changed))
    }

    /// Someone confirms the new name. When the task changed since they began,
    /// this only takes the new version, so they see it before anything goes
    /// out. An unchanged name ends the edit.
    pub fn confirm(&mut self, task: &PairedProjectTask) -> Option<ProjectTaskChange> {
        let revision = task.revision.as_ref()?;
        let draft = self.draft.as_mut()?;
        if draft.revision != *revision {
            draft.revision = revision.clone();
            return None;
        }
        let title = draft.name.trim().to_owned();
        if title == task.title {
            self.clear();
            return None;
        }
        task.change(ProjectTaskEdit::Rename { title })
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
