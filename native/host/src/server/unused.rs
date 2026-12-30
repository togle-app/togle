//! A temporary account view can give its terminal back to the scheduled check.
//! Ordinary agent sessions stay alive until stopped, including idle teammates.
//! Mail, assignments and listeners can all be active without a single keystroke.
use super::Host;
use std::{cmp::Reverse, time::Duration};

/// Nobody looked at it for this long.
const LEFT: Duration = Duration::from_secs(5 * 60);
/// A window that shows it asks for the screen many times in this time.
pub(super) const LOOKING: Duration = Duration::from_secs(10);
/// How many of them can stay at once. An agent that someone typed into, or
/// that has work, never counts.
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
    fn disposable_account(&self, id: u64) -> bool {
        self.sessions.get(&id).is_some_and(|state| {
            state.resumed_account
                && state.process.session.account_agent
                && !state.entry.hold().has_viewers()
        })
    }

    fn unused(&self) -> Vec<(u64, Duration)> {
        let mut unused: Vec<_> = self
            .sessions
            .iter()
            .filter(|(id, _)| self.disposable_account(**id))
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
        let rests = |agent: &crate::cli::Journal| reclaimable(&agent.live()) && !agent.unread();
        !beside && self.cli.get(&id).is_some_and(rests)
    }

    pub(super) fn end_unused(&mut self) {
        for id in over(&self.unused()) {
            // Someone can open it while the others are looked at.
            if self.disposable_account(id) && self.rests(id) {
                let _ = self.stop_terminal(id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_team_terminal_never_competes_for_an_account_slot() -> crate::server::Result<()> {
        use crate::cli::scripted;
        let root = tempfile::tempdir()?;
        let cli = scripted::Cli::new(scripted::Mode::Idle);
        let (mut host, _program) = crate::server::interactive::host_with(root.path(), cli)?;
        assert!(!host.disposable_account(7));
        // Even a stale cleanup candidate must never end an ordinary CLI.
        host.session(7)?.resumed_account = true;
        assert!(!host.disposable_account(7));
        host.session(7)?.process.session.account_agent = true;
        assert!(host.disposable_account(7));
        Ok(())
    }

    #[test]
    fn an_agent_that_drew_something_unread_does_not_end() -> crate::server::Result<()> {
        use crate::{cli::scripted, process::ahead};
        let root = tempfile::tempdir()?;
        let cli = scripted::Cli::new(scripted::Mode::Idle);
        let (host, _program) = crate::server::interactive::host_with(root.path(), cli)?;
        assert!(ahead::only(|| host.rests(7)));
        // It can be a question.
        host.sessions[&7].process.prints(b"more");
        assert!(!ahead::only(|| host.rests(7)));
        host.terminals.look_ahead(None);
        assert!(ahead::only(|| host.rests(7)));
        Ok(())
    }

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
    fn unused_account_views_end_after_a_while_or_when_there_are_too_many() {
        let left = |id, seconds| (id, Duration::from_secs(seconds));
        assert!(over(&[]).is_empty());
        assert!(over(&[left(1, 299), left(2, 20)]).is_empty());
        assert_eq!(over(&[left(4, 900), left(1, 300), left(2, 20)]), [4, 1]);
        let many: Vec<_> = (0..9).map(|id| left(id, 100 - id)).collect();
        assert_eq!(over(&many), [0, 1, 2]);
    }
}
