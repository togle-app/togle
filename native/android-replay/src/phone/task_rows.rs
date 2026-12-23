//! The phone and paired computers share one feed. The row key still identifies
//! the owning list, even with the same task number on every device.
use super::{DeviceFilter, PersonalTask, Report, SessionLink, TaskList};
use eframe::egui;
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_reach::DeviceTask;
use togle_native_terminal::ui::{
    self, Density, OwnedTask, TaskActivity, TaskControls, TaskDevices, TaskOwner, TaskRow,
    TaskRowAction, TaskStatus, sort_tasks,
};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub(super) enum Key {
    Phone(u64),
    Shared(String, u64),
}

pub(super) struct Row {
    key: Key,
    title: String,
    device: String,
    server: bool,
    controls: TaskControls,
    pub activity: TaskActivity,
    /// The agent that works on it, while its terminal can open.
    agent: Option<SessionLink>,
}

/// What someone pressed that the list itself can't do.
pub(super) enum Pressed {
    /// This phone's task is done, or open again.
    Check(u64, bool),
    Agent(SessionLink),
}

impl OwnedTask for Row {
    fn owner(&self) -> TaskOwner<'_> {
        match &self.key {
            Key::Phone(_) => TaskOwner::ThisPhone,
            Key::Shared(id, _) => TaskOwner::Paired {
                id,
                name: &self.device,
                server: self.server,
            },
        }
    }
    fn updated_at(&self) -> u64 {
        self.activity.updated_at
    }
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
        TaskStatus::linked(&agent.state, !agent.pending.is_empty())
    };
    TaskActivity::agent(
        status,
        agent.updated_at,
        &agent.folder,
        &agent.title,
        agent.profile_label.as_deref(),
    )
}

/// The way into the terminal of an agent.
fn terminal(host: &str, agent: Option<&DeviceTask>) -> Option<SessionLink> {
    let agent = agent.filter(|row| row.remote_terminal && row.state != "offline")?;
    Some(SessionLink {
        host: host.to_owned(),
        session: agent.key.clone(),
    })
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
            server: false,
            controls: if item.link.is_some() {
                TaskControls::Options
            } else {
                TaskControls::Check
            },
            activity: activity(item.done, row),
            agent: link.and_then(|link| terminal(&link.host, row)),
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
            server: row.server,
            controls: TaskControls::Open,
            activity: activity(row.task.done, linked),
            agent: terminal(row.device, linked),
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
    sort_tasks(&mut rows);
    rows.into_iter()
        .partition(|row| row.activity.status != TaskStatus::Resolved)
}

impl TaskList {
    pub(super) fn show_tasks(
        &mut self,
        ui: &mut egui::Ui,
        mut rows: Vec<Row>,
        query: &str,
    ) -> Option<Pressed> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        self.history.observe(
            rows.iter_mut()
                .map(|row| (row.key.clone(), &mut row.activity)),
            now,
        );
        let (important, resolved) = groups(rows, &self.filter, query);
        let filter = self.filter.filter_id(query);
        let [important_open, resolved_open] = self.folds.headings(filter);
        if important.is_empty() && resolved.is_empty() {
            ui.weak(if filter.is_some() {
                "No matching tasks."
            } else {
                "Nothing on your list. Add a task to get started."
            });
            return None;
        }
        ui.spacing_mut().item_spacing.y = 0.;
        let mut pressed = None;
        let paired = |rows: &[Row]| rows.iter().any(|row| row.owner().paired());
        // The filter's own label already names a chosen device.
        let grouped = self.filter.all_devices() && (paired(&important) || paired(&resolved));
        for (label, rows, open) in [
            ("Important", important, important_open),
            ("Resolved", resolved, resolved_open),
        ] {
            let count = rows.len();
            if count == 0 {
                continue;
            }
            if ui::task_group_heading(ui, Density::Touch, label, count, *open).clicked() {
                *open = !*open;
            }
            if *open {
                let mut devices = TaskDevices::new(grouped);
                for row in rows {
                    let owner = row.owner();
                    devices.heading(ui, Density::Touch, owner);
                    let project = row.activity.project.as_deref();
                    let selected = match &row.key {
                        Key::Phone(id) => self.selected == Some(*id),
                        Key::Shared(host, id) => self
                            .shared
                            .selected
                            .as_ref()
                            .is_some_and(|(h, k)| h == host && k == id),
                    };
                    let age = ui::task_age(row.activity.updated_at, now);
                    let action = ui
                        .push_id(&row.key, |ui| {
                            TaskRow {
                                title: &row.title,
                                detail: project.filter(|_| owner.paired()),
                                status: row.activity.status,
                                age: age.as_deref(),
                                selected,
                                owner: Some(owner),
                                controls: row.controls,
                            }
                            .show(ui, Density::Touch)
                        })
                        .inner;
                    let opens = action == Some(TaskRowAction::Open);
                    if let Some(agent) = row.agent.filter(|_| opens) {
                        pressed = Some(Pressed::Agent(agent));
                        continue;
                    }
                    match (action, row.key) {
                        (Some(TaskRowAction::Toggle), Key::Phone(id)) => {
                            let done = row.activity.status != TaskStatus::Resolved;
                            pressed = Some(Pressed::Check(id, done));
                        }
                        (Some(action), Key::Phone(id)) => {
                            self.selected = Some(id);
                            self.edit = None;
                            self.confirm_remove = false;
                            self.review_menu = action == TaskRowAction::Options;
                        }
                        (Some(_), Key::Shared(host, id)) => {
                            self.shared.selected = Some((host, id));
                        }
                        (None, _) => {}
                    }
                }
            }
            ui.add_space(16.);
        }
        pressed
    }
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
        }];
        let rows = || {
            collect(&reports, &local, &|host, key| {
                (host == target && key == "7").then_some(&task)
            })
        };
        let view = TaskList::default();
        let (active, done) = groups(rows(), &view.filter, "release");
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
        // A tap leads to the terminal of its agent, while that can open.
        let way = |task: &DeviceTask| {
            let rows = collect(&reports, &local, &|host, key| {
                (host == target && key == "7").then_some(task)
            });
            let mut ways = rows
                .into_iter()
                .filter_map(|row| Some((row.key, row.agent?)));
            let way = ways.next();
            assert!(ways.next().is_none());
            way
        };
        assert!(way(&task).is_none(), "only its conversation");
        let mut shown = task.clone();
        shown.remote_terminal = true;
        let link = SessionLink {
            host: target.into(),
            session: "7".into(),
        };
        assert_eq!(way(&shown), Some((Key::Shared(target.into(), 1), link)));
        shown.go_offline();
        assert!(way(&shown).is_none());
        filter.project = None;
        filter.status = Some(TaskStatus::Resolved);
        let (active, done) = groups(rows(), &filter, "release");
        assert!(active.is_empty());
        assert_eq!(done.len(), 1);
        assert!(view.folds.important_open && !view.folds.resolved_open);
    }
}
