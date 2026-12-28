//! The tasks that wait for a person, for pages other than Tasks.
use super::{
    Session, SessionSources, SharedTask, TaskPanel, TaskStatus, TaskTab, TaskTarget, active_agent,
    saved_time, task_order,
};
use eframe::egui;
use std::cmp::Reverse;
use togle_native_host::Client;
use togle_session::Attention;

/// A task that someone has to answer or look at.
pub(crate) struct Pending {
    pub target: TaskTarget,
    pub title: String,
    /// The name of the paired computer that has it.
    pub computer: Option<String>,
    /// That computer does not answer now.
    pub offline: bool,
    /// The session of the agent that works on it.
    pub session: Option<u64>,
    /// What the agent and its account are called, on a paired computer.
    pub account: Option<String>,
    /// The agent asks something. Without that its work is ready for review.
    pub waits: bool,
}

/// A task that is done.
pub(crate) struct Finished {
    pub target: TaskTarget,
    pub title: String,
}

impl TaskPanel {
    /// Keeps the tasks current behind a page that doesn't list them.
    pub(crate) fn follow(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        sources: &SessionSources<'_>,
        attention: &[Attention],
    ) {
        self.load(ctx, client, sources, attention);
    }

    /// Questions first, then what is ready for review. Both have the order of
    /// the list in Tasks.
    pub(crate) fn pending(&self, sessions: &[Session]) -> Vec<Pending> {
        let local = self.tasks.iter().filter_map(|task| {
            let status = self.status(&TaskTarget::Local(task.id), sessions)?;
            let waits = waits(status)?;
            let order = task_order(task, self.status_stamps.get(&task.id));
            Some((waits, order, Pending::local(task, waits, sessions)))
        });
        let shared = self.shared.iter().filter_map(|task| {
            // A question stays with someone while its computer is away.
            let offline = self.paired.lapsed(&task.host);
            let status = if offline {
                task.reported
            } else {
                task.activity.status
            };
            let waits = waits(status)?;
            Some((
                waits,
                task.activity.moved_at,
                Pending::shared(task, waits, offline),
            ))
        });
        let mut rows: Vec<_> = local.chain(shared).collect();
        rows.sort_by_key(|(waits, order, _)| (!waits, Reverse(*order)));
        rows.into_iter().map(|(_, _, row)| row).collect()
    }

    /// What someone finished since then, the last one first. `since` counts
    /// milliseconds.
    pub(crate) fn finished(&self, since: u64) -> Vec<Finished> {
        let local = self.tasks.iter().filter(|task| task.done).map(|task| {
            let target = TaskTarget::Local(task.id);
            (saved_time(task), target, &task.title)
        });
        let shared = self.shared.iter().filter_map(|task| {
            let done = task.activity.status == TaskStatus::Resolved;
            done.then(|| (task.activity.updated_at, task.key(), &task.title))
        });
        let mut rows: Vec<_> = local.chain(shared).filter(|row| row.0 >= since).collect();
        rows.sort_by_key(|row| Reverse(row.0));
        rows.into_iter()
            .map(|(_, target, title)| Finished {
                target,
                title: title.clone(),
            })
            .collect()
    }

    /// Whether an open task has this session, here or on a paired computer.
    pub(crate) fn has_open_task(&self, device: Option<&str>, session: u64) -> bool {
        match device {
            None => self.has_open_linked_task(session),
            Some(device) => self.shared.iter().any(|task| {
                task.host == device
                    && task.activity.status != TaskStatus::Resolved
                    && task.agent.as_ref().is_some_and(|(id, _)| *id == session)
            }),
        }
    }

    /// Every session that has an open task, with its computer. This is all
    /// that [`Self::has_open_task`] looks at.
    pub(crate) fn open_sessions(&self) -> impl Iterator<Item = (Option<&str>, u64)> {
        let here = self.tasks.iter().filter(|task| !task.done);
        let here = here.flat_map(|task| &task.sessions);
        let there = self.shared.iter().filter_map(|task| {
            let (session, _) = task.agent.as_ref()?;
            let open = task.activity.status != TaskStatus::Resolved;
            open.then_some((Some(task.host.as_str()), *session))
        });
        here.map(|session| (None, *session)).chain(there)
    }

    /// Whether someone archived this session here.
    pub(crate) fn is_archived(&self, session: u64) -> bool {
        self.archived.contains(&session)
    }

    /// The open task that an agent works on, with its title.
    pub(crate) fn linked(
        &self,
        device: Option<&str>,
        session: u64,
    ) -> Option<(TaskTarget, String)> {
        match device {
            None => {
                let mut tasks = self.tasks.iter();
                let task = tasks.find(|task| !task.done && task.sessions.contains(&session))?;
                Some((TaskTarget::Local(task.id), task.title.clone()))
            }
            Some(device) => {
                let task = self.shared.iter().find(|task| {
                    task.host == device
                        && task.activity.status != TaskStatus::Resolved
                        && task.agent.as_ref().is_some_and(|(id, _)| *id == session)
                })?;
                let target = TaskTarget::Shared(task.host.clone(), task.id);
                Some((target, task.title.clone()))
            }
        }
    }

    /// The schedules of this computer, read again when they are due.
    pub(crate) fn schedules(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
    ) -> &crate::jobs::JobPanel {
        self.jobs.refresh(ctx, client);
        &self.jobs
    }

    /// Whether Tasks shows this one now, in the list of all tasks.
    pub(crate) fn shows(&self, target: &TaskTarget) -> bool {
        self.tab == TaskTab::All && self.shown() == Some(target)
    }

    /// Shows it on the Tasks page.
    pub(crate) fn open_target(&mut self, target: TaskTarget) {
        match target {
            TaskTarget::Local(id) => self.open_task(id),
            TaskTarget::Shared(device, id) => self.open_shared_task(device, id),
        }
    }
}

/// Whether someone has to answer it. None when it needs nobody now.
fn waits(status: TaskStatus) -> Option<bool> {
    match status {
        TaskStatus::NeedsInput => Some(true),
        TaskStatus::Ready => Some(false),
        _ => None,
    }
}

impl Pending {
    fn local(task: &togle_session::Task, waits: bool, sessions: &[Session]) -> Self {
        let agents = || {
            let linked = sessions
                .iter()
                .filter(|row| task.sessions.contains(&row.id));
            linked.filter(|row| active_agent(row))
        };
        let asks = agents().find(|row| row.waiting > 0).filter(|_| waits);
        Self {
            target: TaskTarget::Local(task.id),
            title: task.title.clone(),
            computer: None,
            offline: false,
            session: asks.or_else(|| agents().next()).map(|row| row.id),
            account: None,
            waits,
        }
    }

    fn shared(task: &SharedTask, waits: bool, offline: bool) -> Self {
        let (session, account) = task.agent.clone().unzip();
        Self {
            target: task.key(),
            title: task.title.clone(),
            computer: Some(task.name.clone()),
            offline,
            session,
            account,
            waits,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_terminal::ui::TaskActivity;

    fn agent(id: u64, waiting: u16, working: bool) -> Session {
        let row = serde_json::json!({
            "id": id, "pid": id, "folder": "/fixture", "waiting": waiting, "working": working,
            "cli": {"provider": "codex", "id": "work", "name": "Work"},
        });
        serde_json::from_value(row).unwrap()
    }

    fn task(id: u64, sessions: &[u64], done: bool, at: i64) -> togle_session::Task {
        togle_session::Task {
            id,
            version: 1,
            title: format!("Task {id}"),
            notes: String::new(),
            done,
            updated_at: Some(at),
            sessions: sessions.to_vec(),
            links_version: None,
            account: Default::default(),
        }
    }

    fn shared(id: u64, status: TaskStatus, at: u64) -> SharedTask {
        SharedTask {
            host: "server".into(),
            name: "Fixture server".into(),
            server: true,
            id,
            title: format!("Shared {id}"),
            activity: TaskActivity::agent(status, at, "/fixture", "Agent", None),
            reported: status,
            agent: Some((40 + id, "Codex · work".into())),
        }
    }

    impl TaskPanel {
        /// An open task for a session of this computer, and one for a session
        /// of a paired computer.
        pub(crate) fn linking(here: u64, device: &str, there: u64) -> Self {
            let mut far = shared(2, TaskStatus::Working, 100);
            far.host = device.into();
            far.agent = Some((there, String::new()));
            Self {
                tasks: vec![task(1, &[here], false, 100)],
                shared: vec![far],
                ..Default::default()
            }
        }
    }

    #[test]
    fn questions_come_before_reviews_and_the_rest_stays_in_tasks() {
        let panel = TaskPanel {
            tasks: vec![
                task(1, &[11], false, 100),
                task(2, &[12, 13], false, 90),
                task(3, &[14], false, 300),
                task(4, &[], false, 400),
                task(5, &[11], true, 500),
            ],
            shared: vec![
                shared(6, TaskStatus::NeedsInput, 95_000),
                shared(7, TaskStatus::Working, 900_000),
            ],
            ..Default::default()
        };
        let sessions = [
            agent(11, 0, false),
            agent(12, 0, false),
            agent(13, 1, false),
            agent(14, 0, true),
        ];
        let rows = panel.pending(&sessions);
        let seen: Vec<_> = rows
            .iter()
            .map(|row| (row.title.as_str(), row.waits, row.session))
            .collect();
        assert_eq!(
            seen,
            [
                ("Shared 6", true, Some(46)),
                ("Task 2", true, Some(13)),
                ("Task 1", false, Some(11)),
            ]
        );
        assert_eq!(rows[0].computer.as_deref(), Some("Fixture server"));
        assert!(!rows[0].offline && rows[1].computer.is_none());
        assert!(panel.has_open_task(Some("server"), 46));
        assert!(!panel.has_open_task(Some("other"), 46));
        assert!(panel.has_open_task(None, 13) && !panel.has_open_task(None, 46));
    }

    #[test]
    fn a_task_of_an_archived_session_needs_nobody() {
        let mut panel = TaskPanel {
            tasks: vec![
                task(1, &[11], false, 100),
                task(2, &[12, 13], false, 90),
                task(3, &[14], false, 80),
            ],
            ..Default::default()
        };
        let sessions = [
            agent(11, 0, false),
            agent(12, 0, false),
            agent(13, 1, false),
            agent(14, 0, true),
        ];
        let seen = |panel: &TaskPanel| -> Vec<_> {
            let rows = panel.pending(&sessions).into_iter();
            rows.map(|row| (row.title, row.waits, row.session))
                .collect()
        };
        assert_eq!(seen(&panel).len(), 2);
        // Its other session still has a result.
        panel.archived = [11, 13].into();
        assert_eq!(seen(&panel), [("Task 2".into(), false, Some(12))]);
        panel.archived = [11, 12, 13, 14].into();
        assert!(seen(&panel).is_empty());
        let status = |id| panel.status(&TaskTarget::Local(id), &sessions);
        assert_eq!(status(1), Some(TaskStatus::Open));
        assert_eq!(status(3), Some(TaskStatus::Working));
        panel.archived.clear();
        assert_eq!(seen(&panel).len(), 2);
    }

    #[test]
    fn done_today_starts_with_the_last_one_and_leaves_out_yesterday() {
        let panel = TaskPanel {
            tasks: vec![
                task(1, &[], true, 100),
                task(2, &[], true, 200),
                task(3, &[], false, 300),
            ],
            shared: vec![shared(4, TaskStatus::Resolved, 150_000)],
            ..Default::default()
        };
        let titles = |since| -> Vec<_> {
            let rows = panel.finished(since).into_iter();
            rows.map(|row| row.title).collect()
        };
        assert_eq!(titles(100_000), ["Task 2", "Shared 4", "Task 1"]);
        assert_eq!(titles(100_001), ["Task 2", "Shared 4"]);
        assert!(titles(300_000).is_empty());
    }
}
