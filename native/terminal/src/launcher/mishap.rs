//! What the window does after a frame that panicked. The agents run in the host
//! and notice nothing, so the window drops the frame and goes on.
use super::{Launcher, Page};
use eframe::egui::Context;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_native_terminal::view;

/// A page that fails so often in a row stays broken. Today opens in its place.
const LEAVE: u32 = 3;
/// The window can't go on when that didn't help.
const END: u32 = 7;
/// Failures that come one by one, between good frames, are too many here.
const MOST: usize = 40;
const SPAN: Duration = Duration::from_secs(60);
/// How long the words stay.
const READ: Duration = Duration::from_secs(12);

const SKIPPED: &str = "Togle skipped a step that failed. Your agents keep running.";
const LEFT: &str = "Togle closed a page that failed. Your agents keep running.";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    GoOn,
    LeavePage,
    End,
}

#[derive(Default)]
pub(super) struct Mishap {
    last: VecDeque<Instant>,
    says: Option<(&'static str, Instant)>,
}

impl Mishap {
    pub fn next(&mut self, in_a_row: u32, now: Instant) -> Next {
        let old = |at: &Instant| now.saturating_duration_since(*at) >= SPAN;
        while self.last.front().is_some_and(old) {
            self.last.pop_front();
        }
        self.last.push_back(now);
        if in_a_row >= END || self.last.len() > MOST {
            return Next::End;
        }
        let leaves = in_a_row >= LEAVE;
        self.says = Some((if leaves { LEFT } else { SKIPPED }, now + READ));
        match in_a_row == LEAVE {
            true => Next::LeavePage,
            false => Next::GoOn,
        }
    }

    pub fn show(&mut self, ctx: &Context) {
        let Some((words, until)) = self.says else {
            return;
        };
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            self.says = None;
            ctx.request_repaint();
            return;
        };
        ctx.request_repaint_after(left);
        let seen = view::toast(ctx, view::narrow(ctx), words, None, ());
        if !seen.actions.is_empty() {
            self.says = None;
        }
    }
}

impl Launcher {
    /// Goes to a page without a terminal. What lay over the page is closed,
    /// because it can be what failed. A task that someone writes there stays
    /// in its box.
    pub(super) fn leave_failing_page(&mut self) {
        self.page = Page::Today;
        self.behind = Page::Today;
        self.settings.open = false;
        self.around.over = None;
        self.geni.open = false;
        if self.quick_task.is_open() {
            self.quick_task.toggle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failing_page_is_left_before_the_window_gives_up() {
        let mut mishap = Mishap::default();
        let now = Instant::now();
        let steps: Vec<_> = (1..=7).map(|nth| mishap.next(nth, now)).collect();
        use Next::*;
        assert_eq!(steps, [GoOn, GoOn, LeavePage, GoOn, GoOn, GoOn, End]);
    }

    #[test]
    fn single_failures_end_the_window_only_when_they_are_many() {
        let mut mishap = Mishap::default();
        let start = Instant::now();
        // One every two seconds goes on for as long as someone likes.
        for nth in 0..200 {
            let at = start + Duration::from_secs(nth * 2);
            assert_eq!(mishap.next(1, at), Next::GoOn);
        }
        let mut mishap = Mishap::default();
        let step = |nth: u64| start + Duration::from_millis(nth * 100);
        let ends = (0..100).position(|nth| mishap.next(1, step(nth)) == Next::End);
        assert_eq!(ends, Some(MOST));
    }
}
