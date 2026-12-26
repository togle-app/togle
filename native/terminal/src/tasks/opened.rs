//! The task that the Tasks page shows, for Geni beside it.
use super::{Session, TaskPanel, TaskTab, TaskTarget, active_agent};

pub(crate) struct OpenTask {
    pub key: TaskTarget,
    pub title: String,
    /// The paired computer that has it.
    pub device: Option<String>,
    /// The session of its agent, on the same computer.
    pub session: Option<u64>,
}

impl TaskPanel {
    /// A narrow window can show the list instead of it.
    pub(crate) fn opened(&self, narrow: bool, sessions: &[Session]) -> Option<OpenTask> {
        if self.tab != TaskTab::All || narrow && !self.review_on_narrow {
            return None;
        }
        let key = self.shown()?;
        let id = match key {
            TaskTarget::Shared(device, _) => {
                let mut tasks = self.shared.iter();
                let task = tasks.find(|task| task.key() == *key)?;
                return Some(OpenTask {
                    key: key.clone(),
                    title: task.title.clone(),
                    device: Some(device.clone()),
                    session: task.agent.as_ref().map(|(session, _)| *session),
                });
            }
            TaskTarget::Local(id) => *id,
        };
        let task = self.tasks.iter().find(|task| task.id == id)?;
        let mut agents = sessions.iter().filter(|row| {
            task.sessions.contains(&row.id) && row.parent.is_none() && row.agent_item()
        });
        let shown = |row: &&Session| Some(row.id) == self.selected_session;
        let session = agents
            .clone()
            .find(shown)
            .or_else(|| agents.clone().find(|row| active_agent(row)))
            .or_else(|| agents.next());
        Some(OpenTask {
            key: TaskTarget::Local(task.id),
            title: task.title.clone(),
            device: None,
            session: session.map(|row| row.id),
        })
    }

    /// The title of this one, while it is there.
    pub(crate) fn title(&self, key: &TaskTarget) -> Option<String> {
        match key {
            TaskTarget::Local(id) => {
                let task = self.tasks.iter().find(|task| task.id == *id)?;
                Some(task.title.clone())
            }
            TaskTarget::Shared(..) => {
                let task = self.shared.iter().find(|task| task.key() == *key)?;
                Some(task.title.clone())
            }
        }
    }

    /// The open task that this session works on.
    pub(crate) fn task_of(&self, device: Option<&str>, session: u64) -> Option<TaskTarget> {
        match device {
            None => {
                let mut tasks = self.tasks.iter();
                tasks
                    .find(|task| !task.done && task.sessions.contains(&session))
                    .map(|task| TaskTarget::Local(task.id))
            }
            Some(device) => {
                let mut tasks = self.shared.iter();
                let works =
                    |id: &Option<(u64, String)>| id.as_ref().is_some_and(|a| a.0 == session);
                tasks
                    .find(|task| task.host == device && works(&task.agent))
                    .map(super::SharedTask::key)
            }
        }
    }
}
