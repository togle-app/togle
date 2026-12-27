//! Changes that are on their way to the host. The window does not wait for
//! them, but the program does for a moment when it ends.
use std::{
    sync::{Condvar, Mutex},
    time::Duration,
};
use togle_native_terminal::lend::lock;

static OPEN: Mutex<usize> = Mutex::new(0);
static DONE: Condvar = Condvar::new();

/// A change that the host has not answered yet.
pub(crate) struct Open(());

impl Open {
    pub fn new() -> Self {
        *lock(&OPEN) += 1;
        Self(())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        *lock(&OPEN) -= 1;
        DONE.notify_all();
    }
}

/// Gives the host the last changes before the program ends. A change that waits
/// for another one is open from the press on, so this also waits for a chain of
/// them. After the limit, what the host did not get is lost.
pub(crate) fn finish(limit: Duration) {
    let open = lock(&OPEN);
    let _ = DONE.wait_timeout_while(open, limit, |open| *open > 0);
}
