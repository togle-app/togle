//! Only an observed turn going back to the CLI prompt is new work.
//! An initial ready screen, redraw or trust prompt is not a completed turn.
use super::{Journal, prompt::Prompt};

#[derive(Default)]
pub(super) struct Turns {
    active: bool,
    finished: bool,
}

impl Turns {
    /// Whether a turn was seen that hasn't come back to the prompt.
    pub(super) const fn active(&self) -> bool {
        self.active
    }

    pub(super) fn observe(&mut self, state: Prompt) {
        match state {
            Prompt::Working => self.active = true,
            Prompt::Ready if self.active => {
                self.active = false;
                self.finished = true;
            }
            _ => {}
        }
    }
}

impl Journal {
    /// The host already samples jobs once a second. Use only changed
    /// screens, and never wait behind an in-progress paste for a badge.
    pub(crate) fn take_finished_turn(&self) -> bool {
        if self.port.ended() {
            return false;
        }
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        if state.observed != Some(self.port.activity().0) {
            state.status(&self.port);
        }
        std::mem::take(&mut state.turns.finished)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_finishing_observed_work_marks_a_turn_and_redraws_do_not_repeat_it() {
        let mut turns = Turns::default();
        for state in [
            Prompt::Ready,
            Prompt::Waiting,
            Prompt::Unknown,
            Prompt::Ready,
        ] {
            turns.observe(state);
            assert!(!turns.finished);
        }
        for state in [
            Prompt::Working,
            Prompt::Unknown,
            Prompt::Working,
            Prompt::Waiting,
        ] {
            turns.observe(state);
            assert!(!turns.finished);
        }
        turns.observe(Prompt::Ready);
        assert!(std::mem::take(&mut turns.finished));
        turns.observe(Prompt::Ready);
        assert!(!turns.finished);
    }
}
