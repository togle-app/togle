//! The phone and paired computers share one feed. The row key still identifies
//! the owning list, even with the same task number on every device.
use super::{DeviceFilter, PersonalTask, Report, Review};
use std::cmp::Reverse;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_reach::DeviceTask;
use togle_native_terminal::ui::{self, TaskActivity, TaskHistory, TaskStatus};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub(super) enum Key {
    Phone(u64),
    Shared(String, u64),
}

pub(super) struct Row {
    key: Key,
    title: String,
    device: String,
    pub activity: TaskActivity,
}

impl Row {
    pub fn review(&self) -> Review {
        match &self.key {
            Key::Phone(id) => Review::Personal(*id),
            Key::Shared(host, id) => Review::Shared(host.clone(), *id),
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The computer that keeps it, or "This phone".
    pub fn device(&self) -> &str {
        &self.device
    }
}

/// A row that changed moves up in its list.
pub(super) fn observe(history: &mut TaskHistory<Key>, rows: &mut [Row]) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    history.observe(
        rows.iter_mut()
            .map(|row| (row.key.clone(), &mut row.activity)),
        now,
    );
}

fn activity(done: bool, agent: Option<&DeviceTask>) -> TaskActivity {
    let Some(agent) = agent.filter(|row| {
        (row.can_read || row.remote_terminal) && ui::is_agent_report(&row.agent, row.can_read)
    }) else {
        return TaskActivity::plain(done);
    };
    let status = if done {
        TaskStatus::Resolved
    } else {
        TaskStatus::linked(&agent.state, !agent.pending.is_empty()).kept(agent.archived)
    };
    TaskActivity::agent(
        status,
        agent.updated_at,
        &agent.folder,
        &agent.title,
        agent.profile_label.as_deref(),
    )
}

pub(super) fn collect<'a>(
    reports: &[Report<'_>],
    personal: &[PersonalTask],
    agent: &impl Fn(&str, &str) -> Option<&'a DeviceTask>,
) -> Vec<Row> {
    let local = personal.iter().map(|item| {
        let link = item.link.as_ref();
        let row = link.and_then(|link| agent(&link.host, &link.session));
        Row {
            key: Key::Phone(item.id),
            title: item.title.clone(),
            device: "This phone".into(),
            activity: activity(item.done, row),
        }
    });
    let paired = reports.iter().flat_map(Report::rows).map(|row| {
        let linked = match row.task.agents.as_slice() {
            [key] => agent(row.device, key),
            _ => None,
        };
        Row {
            key: Key::Shared(row.device.into(), row.task.id),
            title: row.task.title.clone(),
            device: row.name.into(),
            activity: activity(row.task.done, linked),
        }
    });
    local.chain(paired).collect()
}

pub(super) fn groups(
    mut rows: Vec<Row>,
    filter: &DeviceFilter,
    query: &str,
) -> (Vec<Row>, Vec<Row>) {
    rows.retain(|row| {
        let device = match &row.key {
            Key::Phone(_) => None,
            Key::Shared(id, _) => Some(id.as_str()),
        };
        filter.includes(device)
            && row.activity.matches(
                &row.title,
                &row.device,
                query,
                filter.status,
                filter.project.as_deref(),
            )
    });
    // The newest change first, on whichever computer it was.
    rows.sort_by_key(|row| Reverse(row.activity.updated_at));
    rows.into_iter()
        .partition(|row| row.activity.status != TaskStatus::Resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::task_feeds::Feeds;

    #[test]
    fn matching_tasks_keep_their_origin_when_filters_and_permissions_change() {
        let report = serde_json::from_value(serde_json::json!({
            "tasks":[{"id":1,"title":"Plan the release","done":false,"agents":["7"]},
            {"id":2,"title":"Verify the Release","done":true},
            {"id":3,"title":"Meeting notes","done":true}],
            "scheduled":[]
        }))
        .unwrap();
        let feeds = Feeds::fixture(report);
        let reports = feeds.reports();
        let target = reports[0].device;
        let task: DeviceTask = serde_json::from_value(serde_json::json!({
            "key":"7","title":"Build","agent":"Claude","state":"running",
            "folder":"/private/Project","canRead":true,"nativeProfileLabel":"Work"
        }))
        .unwrap();
        let local = [PersonalTask {
            id: 1,
            expo_id: None,
            title: "Local release".into(),
            done: false,
            link: None,
            source: None,
            copy: None,
        }];
        let rows = || {
            collect(&reports, &local, &|host, key| {
                (host == target && key == "7").then_some(&task)
            })
        };
        let filtered = DeviceFilter::default();
        let (active, done) = groups(rows(), &filtered, "release");
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].key, Key::Phone(1));
        assert_eq!(active[1].key, Key::Shared(target.into(), 1));
        assert_eq!(active[1].activity.status, TaskStatus::Working);
        assert_eq!(done[0].title, "Verify the Release");
        let mut filter = DeviceFilter::remote(target, "Desktop");
        filter.project = Some("project".into());
        filter.status = Some(TaskStatus::Working);
        let (active, done) = groups(rows(), &filter, "work");
        assert_eq!(active.len(), 1);
        assert!(done.is_empty());
        assert!(
            groups(collect(&reports, &local, &|_, _| None), &filter, "")
                .0
                .is_empty()
        );
        filter.project = None;
        filter.status = Some(TaskStatus::Resolved);
        let (active, done) = groups(rows(), &filter, "release");
        assert!(active.is_empty());
        assert_eq!(done.len(), 1);
    }
}
