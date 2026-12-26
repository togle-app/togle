//! To-dos that a phone added here. A task without a session stays on this
//! computer, unless a phone put it into a folder that this computer shares.
use super::{Result, Task, TaskLinks, Workspace, now};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use togle_session::{InboxTarget, ProjectTaskAdd, TASK_NOTES_LIMIT};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Copied {
    /// The shared folder that the phone added it in.
    folder: String,
    /// The phone and its name for the request, so that a second one adds nothing.
    device: String,
    key: String,
}

impl Workspace {
    /// Each task that a phone added, with the folder it went into.
    pub(crate) fn phone_tasks(&self) -> impl Iterator<Item = (u64, &str)> {
        let copied = self.records.copied.iter();
        copied.map(|(id, copy)| (*id, copy.folder.as_str()))
    }

    /// The task that this phone added under this name before.
    pub(crate) fn phone_task(&self, device: &str, key: &str) -> Option<u64> {
        let (id, _) = self
            .records
            .copied
            .iter()
            .find(|(_, copy)| copy.device == device && copy.key == key)?;
        let mut tasks = self.records.tasks.iter();
        tasks.any(|task| task.id == *id).then_some(*id)
    }

    /// Adds a to-do for a phone. `letter` is the shared message that it comes
    /// from. None when that message has a task already.
    pub(crate) fn add_phone_task(
        &mut self,
        folder: &str,
        device: &str,
        add: &ProjectTaskAdd,
        letter: Option<InboxTarget>,
    ) -> Result<Option<u64>> {
        if let Some(id) = self.phone_task(device, &add.key) {
            return Ok(Some(id));
        }
        let letter = match letter {
            Some(target) => match self.letter_for_task(target)? {
                Some(letter) => Some(letter),
                None => return Ok(None),
            },
            None => None,
        };
        let mut notes = add.notes.clone();
        let mut account = add.account;
        // The message keeps its own account, and its next step is the detail.
        if let Some(letter) = &letter {
            account = letter.account;
            if notes.is_empty() {
                notes.clone_from(&letter.next);
                let mut end = notes.len().min(TASK_NOTES_LIMIT);
                while !notes.is_char_boundary(end) {
                    end -= 1;
                }
                notes.truncate(end);
            }
        }
        let mut records = self.records.clone();
        let task = Self::insert_task(
            &mut records,
            Task {
                id: 0,
                version: 1,
                title: add.title.trim().to_owned(),
                notes,
                done: false,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
                account,
            },
        )?;
        let tasks: BTreeSet<_> = records.tasks.iter().map(|task| task.id).collect();
        records.copied.retain(|id, _| tasks.contains(id));
        records.copied.insert(
            task.id,
            Copied {
                folder: folder.into(),
                device: device.into(),
                key: add.key.clone(),
            },
        );
        if let Some(letter) = letter {
            records.inbox.link(letter.channel, letter.job, task.id);
        }
        // Another device can only change a task whose links have a version.
        let mut links = self.links.clone();
        links.insert(
            task.id,
            TaskLinks {
                version: 1,
                sessions: Vec::new(),
                updated_at: Some(now()),
            },
        );
        self.replace_with(records, links)?;
        Ok(Some(task.id))
    }
}

#[cfg(test)]
mod tests {
    use super::super::inbox::tests::{fixture, publish, target};
    use super::*;
    use togle_session::TaskAccount;

    fn add(key: &str) -> ProjectTaskAdd {
        ProjectTaskAdd {
            grant: "0".repeat(32),
            key: key.into(),
            title: "Check the launch copy".into(),
            notes: "Compare it with the draft.".into(),
            account: TaskAccount::Personal,
            source: None,
        }
    }

    #[test]
    fn a_phone_adds_one_task_however_often_it_asks() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut workspace = Workspace::open(temp.path())?;
        let asked = add("1a2b3c4d");
        let one = workspace.add_phone_task("/shared", "phone", &asked, None)?;
        let again = workspace.add_phone_task("/shared", "phone", &asked, None)?;
        assert_eq!(one, again);
        let mut reopened = Workspace::open(temp.path())?;
        assert_eq!(
            reopened.add_phone_task("/shared", "phone", &asked, None)?,
            one
        );
        let task = reopened.task(one.unwrap()).unwrap();
        assert_eq!(task.notes, "Compare it with the draft.");
        assert_eq!(task.account, TaskAccount::Personal);
        assert_eq!(task.links_version, Some(1));
        assert!(task.sessions.is_empty());
        // Another phone, or another name, is another task.
        let other = reopened.add_phone_task("/shared", "tablet", &asked, None)?;
        assert_ne!(other, one);
        assert_eq!(reopened.tasks().len(), 2);
        assert_eq!(reopened.phone_tasks().count(), 2);
        // A removed task is gone for good, so the same request makes a new one.
        reopened.remove_task(one.unwrap(), task.version, task.links_version)?;
        assert_eq!(reopened.phone_task("phone", "1a2b3c4d"), None);
        Ok(())
    }

    #[test]
    fn a_message_gets_one_task_that_keeps_its_next_step() -> Result<()> {
        let (_root, mut workspace, job) = fixture()?;
        publish(
            &mut workspace,
            job,
            &[("sofia", "Answer Sofia about the demo")],
        )?;
        let letter = target(&workspace, job, Some(0));
        let mut asked = add("5e6f7a8b");
        asked.notes.clear();
        let added = workspace.add_phone_task("/shared", "phone", &asked, Some(letter))?;
        let task = workspace.task(added.unwrap()).unwrap();
        assert_eq!(task.notes, "Answer Sofia about the demo");
        assert_eq!(task.account, workspace.records.job_account(job));
        assert_eq!(workspace.inbox_discussion(letter)?.task, added);
        // The same request finds its task. A new one adds nothing.
        let again = workspace.add_phone_task("/shared", "phone", &asked, Some(letter))?;
        assert_eq!(again, added);
        let other = add("9c0d1e2f");
        let second = workspace.add_phone_task("/shared", "phone", &other, Some(letter))?;
        assert_eq!(second, None);
        assert_eq!(workspace.tasks().len(), 1);
        Ok(())
    }
}
