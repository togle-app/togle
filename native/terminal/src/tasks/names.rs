//! All tasks by their names, for Jump to.
use super::{TaskPanel, TaskStatus, TaskTarget};

pub(crate) struct Named {
    pub target: TaskTarget,
    pub title: String,
    /// The name of the paired computer that has it.
    pub computer: Option<String>,
}

impl TaskPanel {
    /// Open tasks come before the ones that are done.
    pub(crate) fn named(&self) -> Vec<Named> {
        let local = self.tasks.iter().map(|task| {
            let named = Named {
                target: TaskTarget::Local(task.id),
                title: task.title.clone(),
                computer: None,
            };
            (task.done, named)
        });
        let shared = self.shared.iter().map(|task| {
            let named = Named {
                target: task.key(),
                title: task.title.clone(),
                computer: Some(task.name.clone()),
            };
            (task.activity.status == TaskStatus::Resolved, named)
        });
        let mut rows: Vec<_> = local.chain(shared).collect();
        rows.sort_by_key(|(done, _)| *done);
        rows.into_iter().map(|(_, named)| named).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_tasks_come_first_in_the_order_of_the_host() {
        let task = |id, title: &str, done| togle_session::Task {
            id,
            version: 1,
            title: title.into(),
            notes: String::new(),
            done,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
            account: Default::default(),
        };
        let panel = TaskPanel {
            tasks: vec![
                task(1, "One", true),
                task(2, "Two", false),
                task(3, "Three", false),
            ],
            ..Default::default()
        };
        let named = panel.named();
        let titles: Vec<_> = named.iter().map(|task| task.title.as_str()).collect();
        assert_eq!(titles, ["Two", "Three", "One"]);
        assert_eq!(named[0].target, TaskTarget::Local(2));
    }
}
