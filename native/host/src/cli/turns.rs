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

    /// `rested` is set when the agent says itself that it has nothing to do.
    /// One of its pages can cover the prompt then.
    pub(super) fn observe(&mut self, state: Prompt, rested: bool) {
        if state == Prompt::Working {
            self.active = true;
        } else if state.rests() || rested {
            self.finished |= std::mem::take(&mut self.active);
        }
    }
}

impl Journal {
    /// The host already samples jobs once a second. Never wait behind an
    /// in-progress paste for a badge.
    pub(crate) fn take_finished_turn(&self) -> bool {
        if self.port.ended() {
            return false;
        }
        let Ok(mut state) = self.state.try_lock() else {
            return false;
        };
        state.sample(&self.port, self.session.pid);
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
            turns.observe(state, false);
            assert!(!turns.finished);
        }
        for state in [
            Prompt::Working,
            Prompt::Unknown,
            Prompt::Working,
            Prompt::Waiting,
        ] {
            turns.observe(state, false);
            assert!(!turns.finished);
        }
        turns.observe(Prompt::Ready, false);
        assert!(std::mem::take(&mut turns.finished));
        turns.observe(Prompt::Ready, false);
        assert!(!turns.finished);
    }

    #[test]
    fn a_turn_also_ends_behind_a_draft_or_a_page() {
        for (state, rested) in [(Prompt::Typed, false), (Prompt::Unknown, true)] {
            let mut turns = Turns::default();
            turns.observe(state, rested);
            assert!(!turns.finished, "no turn was seen");
            turns.observe(Prompt::Working, false);
            assert!(!turns.finished && turns.active());
            turns.observe(state, rested);
            assert!(std::mem::take(&mut turns.finished) && !turns.active());
            turns.observe(state, rested);
            assert!(!turns.finished);
        }
    }
}
