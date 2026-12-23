//! A new Quick Task is visible only together with its originating master.
//! Stage the link before publishing the task. Recovery already drops links
//! whose task is absent, including a crash between these two file writes.
use super::{Result, Task, TaskLinks, Workspace, ensure, now};

impl Workspace {
    pub(crate) fn task_for_agent(&self, session: u64) -> Option<Task> {
        self.records
            .tasks
            .iter()
            .filter(|row| {
                self.links
                    .get(&row.id)
                    .is_some_and(|link| link.sessions.contains(&session))
            })
            .min_by_key(|task| task.done)
            .cloned()
            .map(|task| self.with_links(task))
    }

    pub(crate) fn add_agent_task(&mut self, session: u64, title: String) -> Result<Task> {
        if let Some(existing) = self.task_for_agent(session) {
            return Ok(existing);
        }
        ensure!(
            !title.is_empty() && title.len() <= 2000 && !title.chars().any(char::is_control),
            "Invalid agent task title"
        );
        let mut records = self.records.clone();
        let task = Self::insert_task(
            &mut records,
            Task {
                id: 0,
                version: 1,
                title,
                notes: String::new(),
                done: false,
                updated_at: None,
                sessions: vec![],
                links_version: None,
            },
        )?;
        let mut links = self.links.clone();
        links.insert(
            task.id,
            TaskLinks {
                version: 1,
                sessions: vec![session],
                updated_at: Some(now()),
            },
        );
        self.persist_links(&links)?;
        if let Err(error) = self.persist(&records) {
            // A later save must purge the orphan before that ID can be reused.
            self.links_need_save = true;
            self.persist_pending_links()?;
            return Err(error);
        }
        self.links = links;
        self.records = records;
        self.links_need_save = false;
        Ok(self.with_links(task))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_link_reuses_the_original_task_and_survives_reopen() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut workspace = Workspace::open(temp.path())?;
        let one = workspace.add_agent_task(71, "Test a change".into())?;
        let two = workspace.add_agent_task(85, "Test a change".into())?;
        assert_ne!(one.id, two.id);
        assert_eq!(one.sessions, [71]);
        assert_eq!(two.sessions, [85]);
        assert_eq!(one.links_version, Some(1));
        let mut reopened = Workspace::open(temp.path())?;
        assert_eq!(
            reopened.add_agent_task(71, "Do not retitle".into())?.id,
            one.id
        );
        assert_eq!(reopened.tasks().len(), 2);
        assert_eq!(reopened.task_for_agent(71).unwrap().title, "Test a change");
        Ok(())
    }

    #[test]
    fn an_interrupted_create_cannot_attach_a_future_task_to_the_agent() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut workspace = Workspace::open(temp.path())?;
        let one = workspace.add_agent_task(71, "Before".into())?;
        let mut staged = workspace.links.clone();
        staged.insert(
            one.id + 1,
            TaskLinks {
                version: 1,
                sessions: vec![92],
                updated_at: None,
            },
        );
        workspace.persist_links(&staged)?;
        let mut reopened = Workspace::open(temp.path())?;
        assert!(reopened.task_for_agent(92).is_none());
        let next = reopened.save_task(None, None, "Another task".into(), String::new(), false)?;
        assert_eq!(next.id, one.id + 1);
        assert!(next.sessions.is_empty());
        let recovered = Workspace::open(temp.path())?;
        assert_eq!(recovered.task_for_agent(71).unwrap().id, one.id);
        assert!(recovered.task_for_agent(92).is_none());
        Ok(())
    }

    #[test]
    fn failed_link_storage_does_not_publish_an_unlinked_task() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut workspace = Workspace::open(temp.path())?;
        std::fs::create_dir(temp.path().join("task-links.json"))?;
        assert!(workspace.add_agent_task(71, "Before".into()).is_err());
        assert!(workspace.tasks().is_empty());
        assert!(!temp.path().join("workspace.json").exists());
        Ok(())
    }
}
