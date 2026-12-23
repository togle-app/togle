//! What the `togle` command or a second Togle asks of the open window. The
//! window looks here a few times a second.
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_session::WindowRequest;

/// A window that has not looked for this long is closed or stuck.
const OPEN: Duration = Duration::from_secs(3);
/// Nobody expects a box that opens this late.
const KEPT: Duration = Duration::from_secs(10);

struct Open {
    client: u64,
    program: PathBuf,
    looked: Instant,
}

#[derive(Default)]
pub(super) struct Windows {
    open: Option<Open>,
    request: Option<(WindowRequest, Instant)>,
}

impl Windows {
    /// Leaves the request for the open window. False if none is open, or if
    /// `program` names another build of Togle than the open one.
    pub fn ask(&mut self, request: WindowRequest, program: Option<PathBuf>, now: Instant) -> bool {
        let there = self.is_open(now)
            && program.is_none_or(|program| {
                self.open
                    .as_ref()
                    .is_some_and(|open| open.program == program)
            });
        if there {
            self.request = Some((request, now));
        }
        there
    }

    pub fn is_open(&self, now: Instant) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| now.duration_since(open.looked) < OPEN)
    }

    /// Whether the window has not yet seen the last request.
    pub fn waits(&self) -> bool {
        self.request.is_some()
    }

    pub fn take(&mut self, client: u64, program: PathBuf, now: Instant) -> Option<WindowRequest> {
        self.open = Some(Open {
            client,
            program,
            looked: now,
        });
        self.request
            .take()
            .filter(|(_, asked)| now.duration_since(*asked) < KEPT)
            .map(|(request, _)| request)
    }

    pub fn disconnect(&mut self, client: u64) {
        if self.open.as_ref().is_some_and(|open| open.client == client) {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_open_window_of_the_same_build_comes_to_the_front() {
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);
        let mut windows = Windows::default();
        assert!(!windows.ask(WindowRequest::Show, None, start));

        assert_eq!(windows.take(4, "new/togle".into(), start), None);
        assert!(!windows.ask(WindowRequest::Show, Some("old/togle".into()), start));
        assert!(windows.ask(WindowRequest::Show, Some("new/togle".into()), later(1)));
        assert!(windows.waits());
        assert_eq!(
            windows.take(4, "new/togle".into(), later(2)),
            Some(WindowRequest::Show)
        );
        assert!(!windows.waits());
        assert_eq!(windows.take(4, "new/togle".into(), later(2)), None);

        // It hangs, and what someone asked is too old when it goes on.
        assert!(windows.ask(WindowRequest::Show, None, later(3)));
        assert!(!windows.ask(WindowRequest::Show, None, later(6)));
        assert_eq!(windows.take(4, "new/togle".into(), later(20)), None);

        // Another program's connection says nothing about the window.
        windows.disconnect(9);
        assert!(windows.ask(WindowRequest::Show, None, later(21)));
        windows.disconnect(4);
        assert!(!windows.ask(WindowRequest::Show, None, later(21)));
        assert!(!windows.waits());
    }
}
