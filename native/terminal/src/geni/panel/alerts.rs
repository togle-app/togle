//! The badge and the panel share one set of host insights. Local requests
//! keep their own identifiers so a review still checks the exact request.
use super::{AttentionId, Geni, Notice, SessionNames};
use togle_session::geni_work::{Place, Show};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(in crate::geni) enum Alert {
    Agent(AttentionId),
    Work(String),
}

impl Geni {
    pub(super) fn alerts(&self, names: &SessionNames, host: &str) -> Vec<(Alert, Notice)> {
        let agents = self.attention.iter().map(|alert| {
            let agent = alert.provider.map_or("An agent", |program| program.label());
            let title = names.display(&alert.id.session.to_string(), &alert.label);
            let detail = [title.trim(), host.trim()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            (
                Alert::Agent(alert.id),
                Notice::waiting(agent, detail, alert.question),
            )
        });
        let work = self.work_notices().into_iter().map(|row| {
            let action = match (&row.wish, &row.show) {
                (
                    None,
                    Some(Show::Open {
                        place: Place::Usage,
                        ..
                    }),
                ) => "Usage",
                (None, Some(_)) => "Open",
                _ => "Review",
            };
            let notice = Notice {
                title: row.title.clone(),
                detail: row.detail.clone(),
                action,
            };
            (Alert::Work(row.id.clone()), notice)
        });
        agents.chain(work).collect()
    }

    /// Work queues its own receipts. The caller tells the host about the
    /// local requests that this returns.
    pub(super) fn read_alerts(&mut self, seen: Vec<Alert>) -> Vec<AttentionId> {
        let mut work = Vec::new();
        let mut agents = Vec::new();
        for alert in seen {
            match alert {
                Alert::Work(id) => work.push(id),
                Alert::Agent(id) => {
                    if self.attention.iter().any(|row| row.id == id && row.unread) {
                        agents.push(id);
                    }
                }
            }
        }
        if !work.is_empty() {
            self.work.read(work);
        }
        agents
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use togle_native_terminal::ui::assistant::work::Go;
    use togle_session::{
        Attention, Provider,
        geni_work::{Delegated, Insight, InsightKind, Overview, Request, Response, Wish},
        goals::{GoalSession, GoalState, GoalTarget},
    };

    const AGE: Duration = Duration::from_secs(20);

    fn panel(insights: Vec<Insight>) -> Geni {
        let mut panel = Geni::default();
        panel.work.configure(true);
        assert_eq!(panel.work.take_request(AGE), Some(Request::Overview));
        panel.work.receive(Response::Overview {
            overview: Box::new(Overview {
                insights,
                ..Overview::default()
            }),
        });
        panel
    }

    #[test]
    fn what_someone_saw_shows_at_once_and_goes_out_once() {
        use crate::made_up_host::Held;
        use togle_session::Reply;
        let host = Held::start(|_| Some(Reply::Error("Not now.".into())));
        let (mut client, _window) = host.client();
        let id = AttentionId {
            session: 3,
            request: 1,
        };
        let waits = || Attention {
            id,
            label: "Session 3".into(),
            provider: None,
            question: true,
            unread: true,
        };
        let mut panel = Geni {
            attention: vec![waits()],
            ..Geni::default()
        };
        for _ in 0..3 {
            panel.mark_read(&mut client, vec![Alert::Agent(id)]);
        }
        assert!(!panel.attention[0].unread);
        // A list from before the host noted it.
        panel.attention = vec![waits()];
        panel.show_seen();
        assert!(!panel.attention[0].unread);
        host.hold(false);
        Held::until(|| {
            panel.seen_answer(&client);
            panel.seen_sent.is_empty().then_some(())
        });
        // The host did not note it, so it is new again. Only a press sends it
        // once more.
        assert!(panel.attention[0].unread);
        assert_eq!(panel.seen_lost, [id]);
        assert_eq!(host.asked(), ["ReadAttention"]);
    }

    fn capacity(id: &str) -> Insight {
        Insight {
            id: id.into(),
            kind: InsightKind::Capacity,
            priority: 5,
            title: "Codex · Company on Office · 0% left".into(),
            detail: "Keep the remaining allowance for urgent work.".into(),
            action: "Compare usage".into(),
            show: Some(Show::open(Place::Usage)),
            sources: Vec::new(),
            wish: None,
            later: None,
            unread: true,
        }
    }

    #[test]
    fn same_alerts_as_the_badge_and_only_visible_receipts() {
        let mut panel = panel(vec![
            capacity("empty"),
            Insight {
                priority: 7,
                ..capacity("later")
            },
            capacity("below-fold"),
        ]);
        let rows = panel.alerts(&SessionNames::default(), "");
        assert_eq!(rows.len(), 2);
        assert_eq!(panel.unread(), 2);
        assert_eq!(rows[0].1.title, "Codex · Company on Office · 0% left");
        assert_eq!(rows[0].1.action, "Usage");
        assert!(panel.read_alerts(vec![rows[0].0.clone()]).is_empty());
        assert_eq!(panel.unread(), 1);
        assert_eq!(
            panel.work.take_request(AGE),
            Some(Request::Read {
                insights: vec!["empty".into()]
            })
        );
        assert!(matches!(
            panel.work.insight("empty"),
            Some(Go::Show(Show::Open {
                place: Place::Usage,
                ..
            }))
        ));
        assert!(!panel.work.writing());
    }

    #[test]
    fn a_low_allowance_with_a_replacement_can_only_prepare_a_review() {
        let wish = Wish::Delegate {
            kind: Delegated::Release,
            sources: Vec::new(),
            text: None,
        };
        let mut panel = panel(vec![Insight {
            wish: Some(wish.clone()),
            ..capacity("alternative")
        }]);
        let rows = panel.alerts(&SessionNames::default(), "Studio");
        assert_eq!(rows[0].1.action, "Review");
        assert!(panel.work.take_request(AGE).is_none());
        assert!(panel.work.insight("alternative").is_none());
        assert_eq!(
            panel.work.take_request(AGE),
            Some(Request::Prepare { wish })
        );
        assert!(!panel.work.writing());
    }

    #[test]
    fn a_local_question_hides_only_its_own_insight() {
        let waiting = |id: &str, host: Option<&str>| Insight {
            kind: InsightKind::Question,
            title: "Codex needs an answer".into(),
            show: None,
            sources: vec![GoalSession {
                target: GoalTarget {
                    host: host.map(str::to_owned),
                    session: 7,
                    version: "v".into(),
                },
                title: "Report".into(),
                project: "Demo".into(),
                agent: Provider::Codex,
                state: GoalState::Waiting,
                review: None,
                can_send: false,
            }],
            ..capacity(id)
        };
        let mut panel = panel(vec![waiting("local", None), waiting("other", Some("peer"))]);
        let id = AttentionId {
            session: 7,
            request: 8,
        };
        panel.attention.push(Attention {
            id,
            provider: Some(Provider::Codex),
            label: "Report".into(),
            question: true,
            unread: true,
        });
        let rows = panel.alerts(&SessionNames::default(), "");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, Alert::Agent(id));
        assert_eq!(rows[0].1.detail, "Report");
        assert_eq!(rows[0].1.action, "Answer");
        assert_eq!(rows[1].0, Alert::Work("other".into()));
        assert_eq!(panel.read_alerts(vec![rows[0].0.clone()]), [id]);
        assert_eq!(panel.unread(), 2);
        assert!(panel.work.take_request(AGE).is_none());
        assert!(
            matches!(panel.work.insight("other"), Some(Go::Session(target))
            if target.host.as_deref() == Some("peer") && target.session == 7)
        );
    }
}
