//! Match the Tasks, Agents, Inbox and Geni counters with reports visible on this
//! phone. A session key is unique only on its own host.
use super::{
    Phone, Project, ProjectPage, agents::Agents, navigation::Tab, task_feeds::Feeds,
    task_list::PersonalTasks,
};
use eframe::egui::{self, Rect, Stroke, StrokeKind, vec2};
use std::time::Instant;
use togle_native_terminal::{
    theme::{palette, semibold},
    ui::{SessionStatus, is_agent_report},
};

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Counts {
    tasks: usize,
    agents: usize,
    inbox: usize,
    geni: usize,
}

impl Counts {
    pub(super) fn current(phone: &Phone) -> Self {
        let mut result = Self::from_reports(
            &phone.agents,
            &phone.task_feeds,
            phone.personal_tasks.as_ref(),
            Instant::now(),
        );
        result.geni = phone.geni.unread(&phone.agents, Instant::now());
        if matches!(phone.project, Some(Project::Inbox)) {
            let now = Instant::now();
            for (host, current) in phone.services.feed.inbox_counts(now) {
                let original = phone
                    .agents
                    .report(host, now)
                    .filter(|r| r.project_inbox)
                    .and_then(|r| r.open_inbox)
                    .unwrap_or_default();
                result.inbox = result
                    .inbox
                    .saturating_sub(original)
                    .saturating_add(current);
            }
        }
        result
    }

    fn from_reports(
        agents: &Agents,
        feeds: &Feeds,
        personal: Option<&PersonalTasks>,
        now: Instant,
    ) -> Self {
        let mut result = Self::default();
        for (host, report) in agents.fresh_reports(now) {
            if report.project_inbox {
                result.inbox = result
                    .inbox
                    .saturating_add(report.open_inbox.unwrap_or_default());
            }
            // The shared report reader enforces one row per master and rejects
            // duplicate keys before the list becomes visible on either client.
            for task in &report.tasks {
                if !task.mine
                    || !is_agent_report(&task.agent, task.can_read)
                    || SessionStatus::from_report(&task.state, !task.pending.is_empty())
                        != SessionStatus::Waiting
                {
                    continue;
                }
                let shared = report.project_tasks
                    && task.linked_task
                    && task
                        .open_task
                        .unwrap_or_else(|| feeds.has_open_link(host, &task.key, now));
                if shared || personal.is_some_and(|tasks| tasks.has_open_link(host, &task.key)) {
                    result.tasks += 1;
                } else {
                    result.agents += 1;
                }
            }
        }
        result
    }

    pub(super) fn paint(&self, ui: &egui::Ui, tab: Tab, id: egui::Id, center: egui::Pos2) {
        let colors = palette(ui.visuals());
        let (count, fill, kind) = match tab {
            Tab::Agents => (self.agents, colors.wait, "waiting"),
            Tab::Geni => (self.geni, colors.accent, "unread"),
            Tab::Project(ProjectPage::Tasks) => (self.tasks, colors.wait, "waiting"),
            Tab::Project(ProjectPage::Inbox) => (self.inbox, colors.accent, "unhandled"),
            _ => return,
        };
        if count == 0 {
            return;
        }
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_description(format!("{count} {kind}"));
        });
        let text = togle_native_terminal::ui::compact_count(count);
        let painter = ui.painter();
        let label = painter.layout_no_wrap(text, semibold(10.), colors.surface);
        let size = vec2((label.size().x + 6.).max(16.), 16.);
        let rect = Rect::from_center_size(center + vec2(13., -7.), size);
        painter.rect(
            rect,
            8.,
            fill,
            Stroke::new(1.5_f32, colors.surface),
            StrokeKind::Outside,
        );
        painter.galley(rect.center() - label.size() * 0.5, label, colors.surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::{DeviceTasks, task_list::SessionLink};
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn waiting_follows_open_tasks_on_the_right_host_and_grants_expire() {
        let mut agents = Agents::default();
        let hosts = [
            ("desktop".into(), "Laptop".into()),
            ("vps".into(), "Server".into()),
        ];
        agents.configure(&hosts, &hosts, true);
        let mut report: DeviceTasks = serde_json::from_value(json!({
            "nativeProjectInbox":true, "nativeOpenInbox":3, "nativeProjectTasks":true,
            "tasks":[
                {"key":"1", "title":"Same", "folder":"A", "agent":"claude", "state":"waiting", "mine":true},
                {"key":"2", "title":"Same", "folder":"A", "agent":"claude", "state":"waiting", "mine":false},
                {"key":"3", "title":"Shell", "folder":"A", "agent":"terminal", "state":"waiting", "mine":true},
                {"key":"4", "title":"Same", "folder":"A", "agent":"claude", "state":"stopped", "mine":true}
            ]
        })).unwrap();
        let mut tasks = PersonalTasks::new("dev".into(), "account".into());
        tasks.load(None);
        assert!(tasks.link_session(
            "Session",
            SessionLink {
                host: "desktop".into(),
                session: "1".into()
            },
            |_| true
        ));
        let feeds = Feeds::default();
        let counts = |a: &Agents, at| Counts::from_reports(a, &feeds, Some(&tasks), at);
        agents.receive("desktop", &report);
        report.open_inbox = Some(9);
        report.tasks[0].linked_task = true;
        report.tasks[0].open_task = Some(false);
        agents.receive("vps", &report);
        assert_eq!(
            counts(&agents, Instant::now()),
            Counts {
                tasks: 1,
                agents: 1,
                geni: 0,
                inbox: 12
            }
        );
        report.tasks[0].open_task = Some(true);
        agents.receive("vps", &report);
        assert_eq!(
            counts(&agents, Instant::now()),
            Counts {
                tasks: 2,
                agents: 0,
                geni: 0,
                inbox: 12
            }
        );
        report.project_inbox = false;
        agents.receive("desktop", &report);
        assert_eq!(
            counts(&agents, Instant::now()),
            Counts {
                tasks: 2,
                agents: 0,
                geni: 0,
                inbox: 9
            }
        );
        report.project_tasks = false;
        agents.receive("vps", &report);
        assert_eq!(
            counts(&agents, Instant::now()),
            Counts {
                tasks: 1,
                agents: 1,
                geni: 0,
                inbox: 0
            }
        );
        assert_eq!(
            counts(&agents, Instant::now() + Duration::from_secs(25)),
            Counts::default()
        );
    }
}
