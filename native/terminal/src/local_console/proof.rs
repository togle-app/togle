//! What the host proved about the terminal that the viewer is attached to. The
//! host proves it from the start each time, and that can take seconds. So
//! looking and typing ask in two ways that can't be mixed up.
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};

/// A program and when it began.
pub(super) type Owner = (u32, u64);

/// The screen goes on for this long without a new proof, or for ten times as
/// long as the last one took. It can show a terminal whose conversation just
/// went to another one until then.
const SHOWN: Duration = Duration::from_secs(10);
/// Keys that come this soon after a proof share it, so that a word doesn't
/// need one for each letter.
pub(super) const BURST: Duration = Duration::from_millis(250);

pub(super) struct Proof<F> {
    ask: F,
    owner: Owner,
    ended: Instant,
    took: Duration,
}

/// The right to type into this terminal once. Only `Proof::for_input` gives it.
pub(super) struct Proven<'a>(&'a Owner);

impl Proven<'_> {
    pub fn owner(&self) -> Owner {
        *self.0
    }
}

impl<F: FnMut() -> Result<Owner>> Proof<F> {
    pub fn new(mut ask: F) -> Result<Self> {
        let start = Instant::now();
        let owner = ask()?;
        Ok(Self {
            ask,
            owner,
            ended: Instant::now(),
            took: start.elapsed(),
        })
    }

    pub fn owner(&self) -> Owner {
        self.owner
    }

    fn renew(&mut self) -> Result<()> {
        let start = Instant::now();
        ensure!(
            (self.ask)()? == self.owner,
            "The conversation is in another terminal now."
        );
        self.ended = Instant::now();
        self.took = start.elapsed();
        Ok(())
    }

    /// Only for showing the screen and for whether the terminal is there.
    pub fn for_display(&mut self) -> Result<()> {
        if self.ended.elapsed() >= SHOWN.max(self.took * 10) {
            self.renew()?;
        }
        Ok(())
    }

    /// Before keys. Without a proof from now there is nothing to type with.
    pub fn for_input(&mut self) -> Result<Proven<'_>> {
        if self.ended.elapsed() >= BURST {
            self.renew()?;
        }
        Ok(Proven(&self.owner))
    }

    #[cfg(test)]
    pub fn later(&mut self, by: Duration) {
        self.ended = self.ended.checked_sub(by).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_screen_waits_for_the_next_proof_and_keys_never_do() -> Result<()> {
        let (owner, asked) = (Cell::new((7, 70)), Cell::new(0));
        let mut proof = Proof::new(|| {
            asked.set(asked.get() + 1);
            Ok(owner.get())
        })?;
        proof.later(SHOWN / 2);
        proof.for_display()?;
        assert_eq!(asked.get(), 1);
        assert_eq!(proof.for_input()?.owner(), (7, 70));
        assert_eq!(asked.get(), 2);
        // A proof that took long stands longer, but only for the screen.
        proof.took = SHOWN;
        proof.later(SHOWN * 9);
        proof.for_display()?;
        assert_eq!(asked.get(), 2);
        owner.set((8, 80));
        proof.for_display()?;
        assert!(proof.for_input().is_err());
        assert_eq!(asked.get(), 3);
        proof.later(SHOWN);
        assert!(proof.for_display().is_err(), "the next proof");
        // It never takes over another terminal.
        assert!(proof.for_input().is_err());
        Ok(())
    }
}
