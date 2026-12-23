//! Tasks, the review pager and the filtered view share one display order.
use super::{SharedTask, TaskRows, TaskStamp, TaskStatus, TaskTarget};
use std::collections::BTreeMap;
use togle_native_terminal::ui::{OwnedTask, TaskOwner, sort_tasks};

pub(super) struct FeedRow<'a> {
    pub key: TaskTarget,
    pub title: &'a str,
    pub detail: Option<&'a str>,
    pub status: TaskStatus,
    pub updated: u64,
    pub owner: TaskOwner<'a>,
}

impl OwnedTask for FeedRow<'_> {
    fn owner(&self) -> TaskOwner<'_> {
        self.owner
    }
    fn updated_at(&self) -> u64 {
        self.updated
    }
}

/// One group's tasks, by device and then by time.
pub(super) fn combined<'a>(
    local: TaskRows<'a>,
    shared: Vec<&'a SharedTask>,
    stamps: &BTreeMap<u64, TaskStamp>,
) -> Vec<FeedRow<'a>> {
    let local = local.into_iter().map(|(task, status)| {
        let at = task
            .updated_at
            .max(stamps.get(&task.id).and_then(|stamp| stamp.at));
        FeedRow {
            key: TaskTarget::Local(task.id),
            title: &task.title,
            detail: task.notes.lines().next(),
            status,
            updated: (at.unwrap_or(0).max(0) as u64).saturating_mul(1000),
            owner: TaskOwner::ThisComputer,
        }
    });
    let shared = shared.into_iter().map(|task| FeedRow {
        key: task.key(),
        title: &task.title,
        detail: task.activity.project.as_deref(),
        status: task.activity.status,
        updated: task.activity.updated_at,
        owner: task.owner(),
    });
    // The sort is stable, so equal times keep each list's own order.
    let mut all: Vec<_> = local.chain(shared).collect();
    sort_tasks(&mut all);
    all
}
