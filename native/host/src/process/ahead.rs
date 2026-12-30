//! The screens of the agents, read before someone takes the session table.
//!
//! A renderer needs a moment for a burst of output or a new size. Whoever only
//! shows what the agents do asks all of them first and waits beside the table.
//! With the table in hand it takes what is there and waits for no renderer.
//! Whoever types reads the screen of that moment, as before.
use super::{Line, Transcript};
use crate::renderer::{Snapshot, Want};
use anyhow::Result;
use std::{
    cell::Cell,
    sync::{Arc, Mutex, mpsc::Receiver},
    time::Instant,
};

thread_local!(static ONLY: Cell<bool> = const { Cell::new(false) });

/// `work` waits for no renderer. An agent that drew something since the last
/// look keeps its state for a moment.
pub(crate) fn only<T>(work: impl FnOnce() -> T) -> T {
    struct Back(bool);
    impl Drop for Back {
        fn drop(&mut self) {
            ONLY.set(self.0);
        }
    }
    let _back = Back(ONLY.replace(true));
    work()
}

#[cfg(test)]
#[test]
fn work_that_fails_leaves_nobody_without_a_wait() {
    let work = || only::<()>(|| std::panic::resume_unwind(Box::new(())));
    assert!(std::panic::catch_unwind(work).is_err());
    assert!(waits());
}

pub(crate) fn waits() -> bool {
    !ONLY.get()
}

/// A screen that its renderer was asked for.
pub(crate) struct Look {
    transcript: Arc<Mutex<Transcript>>,
    revision: u64,
    typed: u64,
    picture: Receiver<Result<Snapshot>>,
}

impl Line {
    /// Asks for the screen if nobody has read it since it changed.
    pub(crate) fn ask(&self) -> Option<Look> {
        let output = self.transcript.lock().unwrap();
        let revision = output.revision;
        let known = output
            .looked
            .as_ref()
            .is_some_and(|look| look.0 == revision);
        if known || !output.still(revision) {
            return None;
        }
        let typed = output.typed;
        drop(output);
        Some(Look {
            transcript: self.transcript.clone(),
            revision,
            typed,
            picture: (self.renderer.as_ref()?.ask_for(Want::default())).ok()?,
        })
    }

    /// How many hold what this terminal wrote.
    #[cfg(test)]
    pub(crate) fn holders(&self) -> usize {
        Arc::strong_count(&self.transcript)
    }
}

impl Look {
    /// A screen counts until a newer one comes, or until someone types.
    pub(crate) fn keep(self, until: Instant) {
        let left = until.saturating_duration_since(Instant::now());
        if let Ok(Ok(picture)) = self.picture.recv_timeout(left) {
            let mut output = self.transcript.lock().unwrap();
            let newer = output
                .looked
                .as_ref()
                .is_none_or(|look| look.0 < self.revision);
            if newer && output.typed == self.typed {
                output.looked = Some((self.revision, Some(picture)));
            }
        }
    }
}
