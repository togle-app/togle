//! A new Quick Task is visible only together with its originating master.
//! Stage the link before publishing the task. Recovery already drops links
//! whose task is absent, including a crash between these two file writes.
use super::{Result, Task, TaskLinks, Workspace, ensure, now};
use togle_session::TaskAccount;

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

    pub(crate) fn add_agent_task(
        &mut self,
        session: u64,
        title: String,
        account: TaskAccount,
    ) -> Result<Task> {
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
                account,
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
        self.replace_with(records, links)?;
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
        let one = workspace.add_agent_task(71, "Test a change".into(), TaskAccount::Work)?;
        let two = workspace.add_agent_task(85, "Test a change".into(), TaskAccount::Personal)?;
        assert_ne!(one.id, two.id);
        assert_eq!(one.sessions, [71]);
        assert_eq!(two.sessions, [85]);
        assert_eq!(one.links_version, Some(1));
        let mut reopened = Workspace::open(temp.path())?;
        assert_eq!(
            reopened
                .add_agent_task(71, "Do not retitle".into(), TaskAccount::Work)?
                .id,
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
        let one = workspace.add_agent_task(71, "Before".into(), TaskAccount::Work)?;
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
    fn the_links_of_a_task_reach_the_disk_before_the_task() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut workspace = Workspace::open(temp.path())?;
        workspace.add_agent_task(71, "Before".into(), TaskAccount::Work)?;
        let on_disk = || {
            let read = |name: &str| std::fs::read(temp.path().join(name)).unwrap_or_default();
            (read("workspace.json"), read("workspace.changes"))
        };
        let before = on_disk();
        // The disk is still busy with older links.
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let (began, begins) = std::sync::mpsc::channel();
        let wait = std::sync::Mutex::new(wait);
        let older = serde_json::to_vec(&workspace.links)?;
        let scope = crate::save::Scope::open();
        crate::save::file(&temp.path().join("task-links.json"), move || {
            let _ = began.send(());
            let _ = wait.lock().unwrap().recv();
            Ok(older.clone())
        })?;
        // A write that has not begun gives its place to the next one.
        begins.recv_timeout(std::time::Duration::from_secs(20))?;
        workspace.add_agent_task(85, "After".into(), TaskAccount::Work)?;
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert!(on_disk() == before, "the task went first");
        drop(go);
        scope.wait()?;
        let reopened = Workspace::open(temp.path())?;
        assert_eq!(reopened.task_for_agent(85).unwrap().title, "After");
        Ok(())
    }

    #[test]
    fn failed_link_storage_does_not_publish_an_unlinked_task() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut workspace = Workspace::open(temp.path())?;
        std::fs::create_dir(temp.path().join("task-links.json"))?;
        assert!(
            workspace
                .add_agent_task(71, "Before".into(), TaskAccount::Work)
                .is_err()
        );
        assert!(workspace.tasks().is_empty());
        assert!(!temp.path().join("workspace.json").exists());
        Ok(())
    }
}
