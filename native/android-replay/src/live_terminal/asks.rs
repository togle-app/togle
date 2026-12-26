//! What the agent of a terminal waits for. The terminal says only that it
//! waits. The requests come with the list of its computer, and later with its
//! conversation, where someone decides or answers.
use super::LiveTerminal;
use std::time::{Duration, Instant};
use togle_native_reach::{DeviceChat, DevicePrompt, DeviceTask};
use togle_native_terminal::pages::session::Waits;
use togle_session::AgentStatus;

/// How soon the phone reads again what a waiting agent asks.
const AGAIN: Duration = Duration::from_secs(5);

/// A command or a change of files that this phone may decide.
pub(in crate::phone) fn permission(row: &DeviceTask) -> Option<Waits> {
    let mut pending = row.pending.iter();
    pending.find_map(|request| match request.prompt {
        _ if request.review().is_none() => None,
        DevicePrompt::Command(_) => Some(Waits::Command),
        DevicePrompt::Edit(_) => Some(Waits::Edits),
        DevicePrompt::Question { .. } | DevicePrompt::Other => None,
    })
}

/// A question that stops the agent. It goes on with its work beside one that
/// takes its own answer, and a sign-in is no question.
fn question(row: &DeviceTask) -> bool {
    let first = row.pending.first().filter(|_| row.accepts_replies());
    first.is_some_and(|request| {
        request.answer_token().is_none()
            && matches!(request.prompt, DevicePrompt::Question { app: None, .. })
    })
}

impl LiveTerminal {
    fn agent_waits(&self) -> bool {
        self.task.can_read && self.task.state == AgentStatus::Waiting.as_str()
    }

    /// What the line above the terminals says.
    pub(super) fn waits_for(&self) -> Option<Waits> {
        if !self.agent_waits() || self.stopped_master() {
            return None;
        }
        permission(&self.task).or_else(|| question(&self.task).then_some(Waits::Question))
    }

    /// True each time the phone should read what the agent asks.
    pub(in crate::phone) fn reads_requests(&mut self, now: Instant) -> bool {
        let due = |at: Instant| now.saturating_duration_since(at) >= AGAIN;
        let reads = self.agent_waits()
            && self.live
            && self.error.is_none()
            && self.requests_read.is_none_or(due);
        if reads {
            self.requests_read = Some(now);
        }
        reads
    }

    /// The conversation came. The terminal can tell first that the agent goes
    /// on, and then nothing waits any more.
    pub(in crate::phone) fn heard(&mut self, chat: &DeviceChat) {
        if !self.agent_waits() {
            return;
        }
        if let Some(pending) = &chat.pending {
            self.task.pending.clone_from(pending);
        }
        if let Some(can_send) = chat.can_send {
            self.task.can_send = can_send;
        }
    }
}
