//! When to look for the conversation of a session that has none confirmed.
//! Codex can leave a session like that for days: nobody has asked it
//! anything yet, or its workers hold locks as well.
use std::time::{Duration, Instant};

const FIRST: Duration = Duration::from_millis(400);
/// The longest pause. A conversation that nothing announces is found within
/// this time.
const LAST: Duration = Duration::from_secs(15);

/// The number of its program, and its newest turn.
pub(super) type Turn = (u32, (Option<u64>, bool));

#[derive(Default)]
pub(super) struct Search {
    ended: Option<Instant>,
    /// It counts from the end of the last look, so a slow one never leads to
    /// the next at once.
    pause: Duration,
    turn: Turn,
    locks: Vec<String>,
}

impl Search {
    /// Whether it is time for the next look. A new program and a turn that
    /// begins or ends are the moments when a conversation can show up.
    pub fn due(&mut self, turn: Turn, now: Instant) -> bool {
        if self.turn != turn {
            self.turn = turn;
            self.pause = Duration::ZERO;
        }
        self.ended
            .is_none_or(|ended| now.saturating_duration_since(ended) >= self.pause.max(FIRST))
    }

    /// The last look brought nothing. The pause grows while it always sees
    /// the same locks.
    pub fn ended(&mut self, at: Instant, locks: Vec<String>) {
        self.ended = Some(at);
        self.pause = if self.locks == locks {
            (self.pause * 2).clamp(FIRST, LAST)
        } else {
            FIRST
        };
        self.locks = locks;
    }
}

#[cfg(test)]
mod tests;
