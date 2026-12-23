//! When the phone reads a terminal again. Its host says nothing on its own.
use std::time::{Duration, Instant};

const CALM: Duration = Duration::from_millis(650);
/// The host confirms keys at once. What the program makes of them comes later.
const ECHO: Duration = Duration::from_millis(80);
/// Then the program can still be at it for a while.
const ANSWER: Duration = Duration::from_millis(220);
const ANSWERS: Duration = Duration::from_secs(2);

pub(super) struct Pace {
    /// When the live screen came last.
    read: Instant,
    typed: Option<Instant>,
}

impl Pace {
    pub fn new(now: Instant) -> Self {
        Self {
            read: now,
            typed: None,
        }
    }

    /// The host sent the live screen.
    pub fn read(&mut self, now: Instant) {
        self.read = now;
    }

    /// The program got keys.
    pub fn typed(&mut self, now: Instant) {
        self.read = now;
        self.typed = Some(now);
    }

    /// How long the connection is free for something else.
    pub fn wait(&self, now: Instant) -> Duration {
        let answers = |at: &Instant| now.saturating_duration_since(*at) < ANSWERS;
        let pause = match self.typed.filter(answers) {
            Some(typed) if self.read == typed => ECHO,
            Some(_) => ANSWER,
            None => CALM,
        };
        (self.read + pause).saturating_duration_since(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_to_keys_comes_soon_and_a_calm_terminal_is_read_less_often() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut pace = Pace::new(start);
        assert_eq!(pace.wait(start), CALM);
        // Something else took a while. The live screen is due all the same.
        assert_eq!(pace.wait(after(600)), Duration::from_millis(50));
        assert_eq!(pace.wait(after(900)), Duration::ZERO);

        pace.typed(after(900));
        assert_eq!(pace.wait(after(900)), ECHO);
        let mut reads = 0;
        let mut now = after(900);
        while now < after(900) + ANSWERS {
            now += pace.wait(now);
            pace.read(now);
            reads += 1;
        }
        assert!((8..=10).contains(&reads), "{reads}");
        assert_eq!(pace.wait(now), CALM);
    }
}
