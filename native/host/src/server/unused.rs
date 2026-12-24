//! An agent opens when someone selects it, so that they can type at once. One
//! that nobody typed into ends again and frees its memory. Its conversation
//! goes on from the same place the next time.
use super::Host;
use std::{
    cmp::Reverse,
    thread,
    time::{Duration, Instant},
};

/// Nobody looked at it for this long.
const LEFT: Duration = Duration::from_secs(5 * 60);
/// A window that shows it asks for the screen many times in this time.
const LOOKING: Duration = Duration::from_secs(10);
/// How many can stay at once.
const MOST: usize = 6;

/// A resumed CLI can be waiting for a confirmation before anyone has typed
/// into it. Leave its actual prompt intact, even under memory pressure.
fn reclaimable(agent: &togle_session::Session) -> bool {
    use togle_session::AgentStatus::{Idle, Ready};
    !agent.commands_running && matches!(agent.agent_status(), Idle | Ready)
}

/// The ones that end now. They come with the longest unseen first.
fn over(unused: &[(u64, Duration)]) -> Vec<u64> {
    let extra = unused.len().saturating_sub(MOST);
    let ends = |(index, (_, left)): &(usize, &(u64, Duration))| *index < extra || *left >= LEFT;
    let ended = unused.iter().enumerate().filter(ends);
    ended.map(|(_, (id, _))| *id).collect()
}

impl Host {
    fn unused(&self) -> Vec<(u64, Duration)> {
        let mut unused: Vec<_> = self
            .sessions
            .iter()
            .filter(|(_, state)| state.resumed && state.owner.is_none())
            .filter_map(|(&id, state)| Some((id, state.process.unused_for()?)))
            .filter(|(id, left)| *left >= LOOKING && self.rests(*id))
            .collect();
        unused.sort_by_key(|(_, left)| Reverse(*left));
        unused
    }

    /// The agent does nothing, and no other terminal is open beside it.
    fn rests(&self, id: u64) -> bool {
        let beside = self
            .sessions
            .values()
            .any(|state| state.process.session.parent == Some(id) && !state.process.ended());
        let agent = self.cli.get(&id).map(crate::cli::Journal::live);
        !beside && agent.as_ref().is_some_and(reclaimable)
    }

    pub(super) fn end_unused(&mut self) {
        for id in over(&self.unused()) {
            let _ = self.stop_terminal(id);
        }
    }

    /// Another session needs its place, so it ends before its time.
    pub(super) fn end_longest_unused(&mut self) -> Option<u64> {
        let (id, _) = *self.unused().first()?;
        self.stop_terminal(id).ok()?;
        let process = &self.sessions.get(&id)?.process;
        let started = Instant::now();
        while !process.ended() {
            if started.elapsed() > Duration::from_secs(2) {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_prompt_needing_attention_does_not_count_as_unused() {
        use togle_session::AgentStatus::*;
        let mut agent: togle_session::Session =
            serde_json::from_value(serde_json::json!({"id": 3, "pid": 8, "folder": "."})).unwrap();
        for status in [Waiting, Failed, Working, Watching, Offline, Stopped] {
            agent.set_agent_status(status);
            assert!(!reclaimable(&agent), "{status:?}");
        }
        for status in [Idle, Ready] {
            agent.set_agent_status(status);
            agent.commands_running = false;
            assert!(reclaimable(&agent));
            agent.commands_running = true;
            assert!(!reclaimable(&agent));
        }
    }

    #[test]
    fn unused_agents_end_after_a_while_or_when_there_are_too_many() {
        let left = |id, seconds| (id, Duration::from_secs(seconds));
        assert!(over(&[]).is_empty());
        assert!(over(&[left(1, 299), left(2, 20)]).is_empty());
        assert_eq!(over(&[left(4, 900), left(1, 300), left(2, 20)]), [4, 1]);
        let many: Vec<_> = (0..9).map(|id| left(id, 100 - id)).collect();
        assert_eq!(over(&many), [0, 1, 2]);
    }
}
