//! Waiting agents are live links to the selected computer. They are never
//! added to the conversation or forwarded in a model request.
use super::super::agents::{Agents, program};
use super::{Availability, Command, DeviceGeniScope, Panel, Request, TOUCH};
use eframe::egui::Ui;
use std::time::Instant;
use togle_native_terminal::ui::assistant::{Notice, notice_list};

impl Panel {
    /// The computer whose waiting agents may show. They stay while it
    /// answers a question.
    pub(in crate::phone) fn live_host(&self) -> Option<&str> {
        let live = self.open && self.verified && !self.picking && self.live_scope.is_some();
        self.chosen.as_deref().filter(|_| live)
    }

    /// The computer that can take the next question or change.
    pub(in crate::phone) fn notice_host(&self) -> Option<&str> {
        self.live_host().filter(|_| self.ticket.is_none())
    }

    pub(in crate::phone) fn unread(&self, agents: &Agents, now: Instant) -> usize {
        if self.open {
            return 0;
        }
        self.hosts
            .iter()
            .filter(|(host, _)| {
                self.chosen.as_ref().is_none_or(|chosen| chosen == host)
                    && !matches!(
                        self.status.get(host),
                        Some(Availability::Denied | Availability::NoConnection)
                    )
            })
            .filter_map(|(host, _)| agents.report(host, now))
            .flat_map(|report| report.tasks.iter())
            .filter(|task| task.notice.is_some_and(|notice| notice.unread))
            .count()
    }

    // A background status or unread check can start between touch-down
    // and release. Preserve that tap only while the exact request is live.
    pub(super) fn review_ready(
        &mut self,
        agents: &Agents,
        desktop: &str,
        working: bool,
    ) -> Option<Command> {
        let id = self.pending_review?;
        let valid = self.live_host() == Some(desktop)
            && agents
                .report(desktop, Instant::now())
                .is_some_and(|report| {
                    report
                        .tasks
                        .iter()
                        .any(|task| task.notice.is_some_and(|notice| notice.id == id))
                });
        if valid && working {
            return None;
        }
        self.pending_review = None;
        valid.then(|| Command::Review(desktop.to_owned(), id))
    }

    /// The agents that wait on this computer. A row opens its agent.
    pub(super) fn waiting(&self, agents: &Agents) -> Vec<(togle_session::AttentionId, Notice)> {
        let Some((desktop, report)) = self
            .live_host()
            .and_then(|host| Some((host, agents.report(host, Instant::now())?)))
        else {
            return Vec::new();
        };
        let host = agents.host(desktop);
        report
            .tasks
            .iter()
            .filter_map(|task| {
                let notice = task.notice?;
                let detail = format!("{} · {}", host.title(task), host.name);
                let row = Notice::waiting(program(task), detail, notice.question);
                Some((notice.id, row))
            })
            .collect()
    }

    pub(super) fn notices(
        &self,
        ui: &mut Ui,
        agents: &Agents,
        desktop: &str,
        working: bool,
        scope: &DeviceGeniScope,
        waiting: &[(togle_session::AttentionId, Notice)],
    ) -> Option<Command> {
        let id = ui.id().with(("geni-notices", desktop));
        let free = !working || self.flight == super::Flight::Refresh || agents.reading();
        let (chosen, seen) = notice_list(ui, TOUCH, id, free, waiting);
        if let Some(id) = chosen {
            return Some(Command::Review(desktop.to_owned(), id));
        }
        if working {
            return None;
        }
        // Only rows on the screen count as read.
        let report = agents.report(desktop, Instant::now())?;
        let ids: Vec<_> = report
            .tasks
            .iter()
            .filter_map(|task| task.notice)
            .filter(|notice| notice.unread && seen.contains(&notice.id))
            .map(|notice| notice.id)
            .collect();
        (!ids.is_empty()).then(|| {
            let scope = scope.clone();
            Command::Request(desktop.to_owned(), Request::ReadAttention { scope, ids })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn unread_notices_follow_the_chosen_desktop_and_expire_with_its_report() {
        let mut agents = Agents::default();
        let hosts = vec![
            ("pc".into(), "Laptop".into()),
            ("other".into(), "Desktop".into()),
        ];
        agents.configure(&hosts, &hosts, true);
        let mut panel = Panel {
            hosts,
            ..Panel::default()
        };
        let report = serde_json::from_value(serde_json::json!({
            "tasks":[{"key":"7","title":"Same", "folder":"Project", "agent":"claude",
                "state":"waiting","mine":true,"remoteTerminal":true,
                "nativeNotice":{"id":{"session":7,"request":1},"question":false,"unread":true}}]
        }))
        .unwrap();
        agents.receive("pc", &report);
        agents.receive("other", &report);
        let now = Instant::now();
        assert_eq!(panel.unread(&agents, now), 2);
        panel.chosen = Some("pc".into());
        assert_eq!(panel.unread(&agents, now), 1);
        assert_eq!(panel.unread(&agents, now + Duration::from_secs(25)), 0);
        panel.open();
        assert_eq!(panel.unread(&agents, now), 0);
        assert_eq!(panel.notice_host(), None);
        panel.verified = true;
        panel.live_scope = Some(DeviceGeniScope {
            grant: "g".into(),
            connection: "c".into(),
        });
        assert_eq!(panel.notice_host(), Some("pc"));
        let id = togle_session::AttentionId {
            session: 7,
            request: 1,
        };
        panel.pending_review = Some(id);
        assert!(panel.review_ready(&agents, "pc", true).is_none());
        assert!(
            matches!(panel.review_ready(&agents, "pc", false), Some(Command::Review(host, selected)) if host == "pc" && selected == id)
        );
        assert!(panel.review_ready(&agents, "pc", false).is_none());
        panel.pending_review = Some(id);
        agents.acknowledge("pc", &[id], &[]);
        assert!(panel.review_ready(&agents, "pc", false).is_none());
        assert!(panel.pending_review.is_none());
        panel.pending_review = Some(id);
        panel.close();
        assert!(panel.pending_review.is_none());
        panel.open = true;
        panel.ticket = Some("a".into());
        assert_eq!(panel.notice_host(), None);
        panel.suspend();
        assert_eq!(panel.notice_host(), None);
        panel.open = false;
        panel.status.insert("pc".into(), Availability::Denied);
        assert_eq!(panel.unread(&agents, now), 0);
    }
}
