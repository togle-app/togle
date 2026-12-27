//! The screens of the agents, read before someone takes the session table.
//!
//! A renderer needs a moment for a burst of output or a new size. Whoever only
//! shows what the agents do asks all of them first and waits beside the table.
//! With the table in hand it takes what is there and waits for no renderer.
//! Whoever types reads the screen of that moment, as before.
use super::{Line, Transcript};
use crate::renderer::Snapshot;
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
    let before = ONLY.replace(true);
    let done = work();
    ONLY.set(before);
    done
}

pub(crate) fn waits() -> bool {
    !ONLY.get()
}

/// A screen that its renderer was asked for.
pub(crate) struct Look {
    transcript: Arc<Mutex<Transcript>>,
    revision: u64,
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
        drop(output);
        Some(Look {
            transcript: self.transcript.clone(),
            revision,
            picture: self.renderer.as_ref()?.ask(None, 0, false).ok()?,
        })
    }

    /// How many hold what this terminal wrote.
    #[cfg(test)]
    pub(crate) fn holders(&self) -> usize {
        Arc::strong_count(&self.transcript)
    }
}

impl Look {
    /// Only a screen that is still the newest one counts.
    pub(crate) fn keep(self, until: Instant) {
        let left = until.saturating_duration_since(Instant::now());
        if let Ok(Ok(picture)) = self.picture.recv_timeout(left) {
            let mut output = self.transcript.lock().unwrap();
            if output.still(self.revision) {
                output.looked = Some((self.revision, Some(picture)));
            }
        }
    }
}
