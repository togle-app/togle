//! Typed words show at once, before the other device does.
use super::Pane;
use std::time::{Duration, Instant};
use togle_native_terminal::{Cell, Frame};

/// The row that takes the place of a real one while a frame is drawn.
pub(super) struct Row {
    place: usize,
    cells: Vec<Cell>,
    cursor: Option<(u16, u16)>,
}

impl Row {
    /// Puts the row on the screen. The same again takes it away.
    pub(super) fn swap(&mut self, screen: &mut Option<Frame>) {
        if let Some(frame) = screen
            && let Some(real) = frame.rows.get_mut(self.place)
        {
            std::mem::swap(real, &mut self.cells);
            std::mem::swap(&mut frame.cursor, &mut self.cursor);
        }
    }
}

impl Pane {
    /// The screen shows the newest real line, or the program has read more of
    /// the keys.
    pub(super) fn real(&mut self) {
        if self.history == 0
            && let Some(frame) = &self.screen.frame
        {
            self.ahead.came(frame, self.live.taken, Instant::now());
        }
    }

    /// Follows the waiting words that are new. They all pass here before they
    /// go out, because the other device counts them too.
    pub(super) fn foresee(&mut self) {
        let live =
            self.handle.is_some() && !self.read_only && self.history == 0 && self.position() == 0;
        let new = &self.input[self.told..];
        if live
            && !new.is_empty()
            && let Some(frame) = &self.screen.frame
        {
            self.ahead.typed(frame, new, Instant::now());
            self.told = self.input.len();
        }
    }

    /// These words are on their way.
    pub(super) fn sent(&mut self, bytes: usize) {
        self.told = self.told.saturating_sub(bytes);
    }

    /// What to draw in place of a real row, and when that changes by itself.
    pub(super) fn ahead(&self) -> (Option<Row>, Option<Duration>) {
        let live = self.history == 0 && self.position() == 0;
        let Some(frame) = self.screen.frame.as_ref().filter(|_| live) else {
            return (None, None);
        };
        let now = Instant::now();
        let row = self.ahead.line(frame, now).map(|line| Row {
            place: line.row,
            cells: line.cells.to_vec(),
            cursor: line.cursor,
        });
        (row, self.ahead.changes_in(now))
    }
}
