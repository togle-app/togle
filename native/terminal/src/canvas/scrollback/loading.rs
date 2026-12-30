//! Which lines the host should send next. They come a screen at a time, and
//! one screen after another.
use super::{Load, page::Page};
use togle_session::NEW_DRAWING;

/// How many screens of lines wait above and below the reader.
const ABOVE: u64 = 3;
const BELOW: u64 = 2;
/// At the end nobody needs them yet. They come once the program has printed
/// nothing for so many seconds.
const QUIET: f64 = 1.5;
/// How long it waits after an answer without news.
const AGAIN: f64 = 1.;
/// The host counts at most this many rows back.
const FARTHEST: u64 = 50_000;

#[derive(Default)]
pub(super) struct Loading {
    /// How many lines had scrolled out when it asked last.
    asked: Option<u64>,
    asked_at: f64,
    /// How many more had when the answer came. With a program that prints a
    /// lot the next one will be as late.
    late: u64,
    /// The last answer had no news.
    vain: bool,
    again: f64,
    /// How many lines had scrolled out, and since when.
    seen: u64,
    seen_at: f64,
}

impl Loading {
    /// Where the next screen should begin.
    pub fn next(&mut self, page: &Page, now: f64) -> Option<Load> {
        let history = page.history();
        let drawing = page.drawing();
        if self.seen != history.end {
            (self.seen, self.seen_at) = (history.end, now);
        }
        if std::mem::take(&mut self.vain) {
            self.again = now + AGAIN;
        }
        if drawing == Some(NEW_DRAWING) {
            // Nothing is sure above a program at work, until someone goes up.
            let asks = page.wants_drawing() && self.asked.is_none() && now >= self.again;
            return asks.then(|| {
                self.asked = Some(history.end);
                self.asked_at = now;
                Load { rows: 0, drawing }
            });
        }
        let quiet = now - self.seen_at >= QUIET;
        if self.asked.is_some()
            || now < self.again
            || history.is_empty()
            || (page.at_end() && !quiet)
        {
            return None;
        }
        let (screen, view) = (page.screen(), page.in_view());
        let from = view.start.saturating_sub(ABOVE * screen).max(history.start);
        let all = from..(view.end + BELOW * screen).min(history.end);
        let lines = page.lines();
        // A line that left the live screen is most likely as it was there.
        let unsure = quiet || now - self.asked_at >= QUIET;
        let wanted = lines
            .wanted(all.clone(), view.clone(), false)
            .or_else(|| lines.wanted(all, view.clone(), true).filter(|_| unsure))?;
        let first = if wanted < view.start {
            // It is the last one of its screen, so the rest is new too.
            (wanted + 1).saturating_sub(screen).max(history.start)
        } else {
            wanted
        };
        self.asked = Some(history.end);
        self.asked_at = now;
        let rows = (history.end - first + self.late).min(FARTHEST) as u32;
        Some(Load { rows, drawing })
    }

    pub fn answered(&mut self, scrolled: u64, news: bool) {
        if let Some(asked) = self.asked.take() {
            self.late = scrolled.saturating_sub(asked);
            self.vain = !news;
        }
    }

    /// The seconds until it can ask, when nothing else happens before.
    pub fn waits(&self, page: &Page, now: f64) -> Option<f32> {
        let next = self.again.max(self.seen_at + QUIET) - now;
        let waits = self.asked.is_none() && !page.history().is_empty() && next > 0.;
        waits.then_some(next as f32)
    }
}
