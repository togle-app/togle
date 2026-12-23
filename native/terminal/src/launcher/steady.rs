//! A host from before `agent_states` knows what an agent does only from its
//! screen, which is drawn piece by piece. During a turn it says again and
//! again for a moment that the agent is idle. The window waits until that
//! stays, or its lists and buttons would jump.
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use togle_session::Session;

/// How long an agent has to be idle in a list before that counts.
const LIST: Duration = Duration::from_secs(5);
/// The same for an open chat, which is read several times a second.
const CHAT: Duration = Duration::from_millis(2_500);

/// When each running agent was last seen at work.
#[derive(Default)]
pub struct Steady(HashMap<(u64, u32), Instant>);

impl Steady {
    pub fn settle(&mut self, sessions: &mut [Session], now: Instant) {
        let before = std::mem::take(&mut self.0);
        for session in sessions.iter_mut().filter(|session| !session.ended) {
            let agent = (session.id, session.pid);
            if session.working {
                self.0.insert(agent, now);
            } else if session.waiting == 0
                && let Some(seen) = before.get(&agent)
                && now.saturating_duration_since(*seen) < LIST
            {
                self.0.insert(agent, *seen);
                session.working = true;
                session.new_turn = None;
            }
        }
    }
}

/// The same for the chat of one agent.
#[derive(Default)]
pub struct Working {
    seen: Option<Instant>,
    progress: Option<String>,
    can_interrupt: bool,
}

impl Working {
    pub fn settle(&mut self, view: &mut togle_session::Chat, now: Instant) {
        if view.working {
            self.seen = Some(now);
            self.progress.clone_from(&view.progress);
            self.can_interrupt = view.can_interrupt;
        } else if view.disconnected || !view.pending.is_empty() || view.asks.is_some() {
            self.seen = None;
        } else if self
            .seen
            .is_some_and(|seen| now.saturating_duration_since(seen) < CHAT)
        {
            view.working = true;
            view.progress.clone_from(&self.progress);
            view.can_interrupt = self.can_interrupt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: u64, working: bool) -> Session {
        serde_json::from_value(serde_json::json!({
            "id": id, "pid": 7, "folder": "/work", "parent": null, "ended": false,
            "working": working, "new_turn": (!working).then_some(3)
        }))
        .unwrap()
    }

    #[test]
    fn an_agent_is_idle_once_that_stays() {
        let start = Instant::now();
        let mut steady = Steady::default();
        let mut look = |seconds: u64, session: Session| {
            let mut rows = [session];
            steady.settle(&mut rows, start + Duration::from_secs(seconds));
            let [row] = rows;
            (row.working, row.new_turn)
        };
        assert_eq!(look(0, agent(1, false)), (false, Some(3)), "it was idle");
        assert_eq!(look(1, agent(1, true)), (true, None));
        for second in 2..6 {
            assert_eq!(look(second, agent(1, false)), (true, None));
        }
        assert_eq!(look(6, agent(1, false)), (false, Some(3)));
        assert_eq!(look(7, agent(1, false)), (false, Some(3)));
        // A question shows at once, and so does the end of the program.
        look(8, agent(1, true));
        let asks = Session {
            waiting: 1,
            ..agent(1, false)
        };
        assert!(!look(9, asks).0);
        assert!(!look(10, agent(1, false)).0);
        look(11, agent(1, true));
        let ended = Session {
            ended: true,
            ..agent(1, false)
        };
        assert!(!look(12, ended).0);
        // The same session in another program starts anew.
        look(13, agent(1, true));
        let next = Session {
            pid: 8,
            ..agent(1, false)
        };
        assert!(!look(14, next).0);
    }
}
