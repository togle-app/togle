//! The agents that wait on the selected computer stand in the list of
//! decisions. They are never added to the conversation or forwarded in a model
//! request.
use super::super::agents::Agents;
use super::{Command, DeviceGeniScope, Panel, Request};
use std::time::Instant;

impl Panel {
    /// The computer whose waiting agents may show. They stay while it
    /// answers a question.
    pub(in crate::phone) fn live_host(&self) -> Option<&str> {
        let live = self.open && self.verified && self.live_scope.is_some();
        self.chosen.as_deref().filter(|_| live)
    }

    /// The computer that can take the next question or change.
    pub(in crate::phone) fn notice_host(&self) -> Option<&str> {
        self.live_host().filter(|_| self.ticket.is_none())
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

    /// The list of decisions shows every agent that waits, so its computer
    /// counts them as read.
    pub(super) fn read_waiting(
        &self,
        agents: &Agents,
        desktop: &str,
        scope: &DeviceGeniScope,
        working: bool,
    ) -> Option<Command> {
        if working {
            return None;
        }
        let report = agents.report(desktop, Instant::now())?;
        let notices = report.tasks.iter().filter_map(|task| task.notice);
        let ids: Vec<_> = notices
            .filter(|notice| notice.unread)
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

    #[test]
    fn a_tapped_notice_waits_only_while_its_computer_still_lists_it() {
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
        panel.chosen = Some("pc".into());
        panel.open();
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
    }
}
