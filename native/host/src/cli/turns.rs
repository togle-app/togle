//! Only an observed turn going back to the CLI prompt is new work.
//! An initial ready screen, redraw or trust prompt is not a completed turn.
use super::{Journal, prompt::Prompt};

/// What a device reads when it acts on a turn that is over.
pub(super) const OVER: &str = "That turn is over. Check the conversation and try again.";

#[derive(Default)]
pub(super) struct Turns {
    active: bool,
    finished: bool,
    /// When the newest turn was first seen, in milliseconds since 1970. No
    /// other turn of this agent has the same one.
    began: Option<u64>,
}

impl Turns {
    /// Whether a turn was seen that hasn't come back to the prompt.
    pub(super) const fn active(&self) -> bool {
        self.active
    }

    /// When the newest turn began, and whether it still runs.
    pub(super) const fn newest(&self) -> (Option<u64>, bool) {
        (self.began, self.active)
    }

    /// Names the newest turn, for devices that act on what they saw. It keeps
    /// this name after its end.
    pub(super) fn name(&self) -> Option<String> {
        self.began.map(|began| began.to_string())
    }

    /// Refuses what a device meant for an earlier turn. A device with an
    /// earlier version names none, so it has to ask after the turn began.
    #[cfg(any(feature = "reach-setup", test))]
    pub(super) fn meant(&self, turn: Option<&str>, asked: u64) -> anyhow::Result<()> {
        let newest = match turn {
            Some(turn) => self.name().as_deref() == Some(turn),
            None => self.began.is_none_or(|began| began <= asked),
        };
        anyhow::ensure!(newest, OVER);
        Ok(())
    }

    /// `rested` is set when the agent says itself that it has nothing to do.
    /// One of its pages can cover the prompt then.
    pub(super) fn observe(&mut self, state: Prompt, rested: bool) {
        if state == Prompt::Working {
            if !std::mem::replace(&mut self.active, true) {
                let next = self.began.map_or(0, |began| began + 1);
                self.began = Some(super::transcript::now().max(next));
            }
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
    fn a_turn_keeps_its_name_until_the_next_one_begins() {
        let mut turns = Turns::default();
        turns.observe(Prompt::Ready, false);
        assert_eq!(turns.name(), None);
        turns.observe(Prompt::Working, false);
        let first = turns.name().unwrap();
        for state in [Prompt::Waiting, Prompt::Working, Prompt::Ready] {
            turns.observe(state, false);
            assert_eq!(turns.name().as_ref(), Some(&first));
        }
        turns.meant(Some(&first), 0).unwrap();
        // The next one can begin in the same millisecond.
        turns.observe(Prompt::Working, false);
        let second = turns.name().unwrap();
        assert_ne!(first, second);
        turns.meant(Some(&second), 0).unwrap();
        let refused = turns.meant(Some(&first), u64::MAX).unwrap_err();
        assert_eq!(refused.to_string(), OVER);
        // A device that names no turn can only mean one that it could see.
        let began = second.parse().unwrap();
        turns.meant(None, began).unwrap();
        assert!(turns.meant(None, began - 1).is_err());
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
