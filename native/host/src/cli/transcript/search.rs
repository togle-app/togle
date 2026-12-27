//! When to look for the conversation of a session that has none confirmed.
//! Codex can leave a session like that for days: nobody has asked it
//! anything yet, or its workers hold locks as well.
use std::time::{Duration, Instant};

const FIRST: Duration = Duration::from_millis(400);
/// The longest pause. A conversation that nothing announces is found within
/// this time.
const LAST: Duration = Duration::from_secs(15);

/// A conversation can show up when one of these changes: a new program, a
/// turn that begins or ends, and Enter. A turn can be too short to be seen,
/// and `/new`, `/resume` and `/fork` begin none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Sign {
    pub pid: u32,
    pub entered: u64,
    /// The newest turn, and whether it still runs.
    pub turn: (Option<u64>, bool),
}

#[derive(Default)]
pub(super) struct Search {
    ended: Option<Instant>,
    /// It counts from the end of the last look, so a slow one never leads to
    /// the next at once.
    pause: Duration,
    sign: Sign,
    locks: Vec<String>,
}

impl Search {
    /// Whether it is time for the next look.
    pub fn due(&mut self, sign: Sign, now: Instant) -> bool {
        if self.sign != sign {
            self.sign = sign;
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
