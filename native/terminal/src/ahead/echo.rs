//! Some programs echo a burst a letter at a time, and briefly erase the row
//! while repainting it. Keep track of the part we have actually seen them add.
use super::{Ahead, BUSY, DRAWS, Key, Open, Spot, spot};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) struct Echo {
    /// The first column that the program filled in this run.
    start: usize,
    /// Last byte of the letters already pending at that point.
    through: u64,
    /// When the last new letter appeared, independent of receipt traffic.
    at: Instant,
}

impl Ahead {
    /// Keep a confirmed edit through the brief redraw that can follow it.
    pub fn recent_echo(&self, now: Instant) -> bool {
        self.echo.is_some_and(|echo| now < echo.at + DRAWS)
    }

    /// A new letter buys time for the rest of that burst. Identical screens,
    /// receipts and later keystrokes can't extend it.
    pub(super) fn echo_limit(&self, open: &Open, limit: Instant) -> Instant {
        match self.echo {
            Some(echo) if open.end <= echo.through => {
                limit.max(echo.at + self.pace.confirmed().max(BUSY + DRAWS))
            }
            _ => limit,
        }
    }

    fn same_input(&self, old: &Spot, new: &Spot) -> bool {
        if old.row != new.row
            || old.size != new.size
            || old.cells.len() != new.cells.len()
            || !old.words.after.is_empty()
            || !new.words.after.is_empty()
        {
            return false;
        }
        match (old.place(), new.place()) {
            (Some(a), Some(b)) => {
                self.trusts(old)
                    && self.trusts(new)
                    && a.top == b.top
                    && a.bottom == b.bottom
                    && a.top + 1 == a.bottom
                    && a.left == b.left
                    && a.shell == b.shell
                    && !a.cut
                    && !b.cut
                    && !b.hint
            }
            (None, None) => {
                self.proven == Some(self.run)
                    && !self.doubts()
                    && old.last
                    && new.last
                    && !old.secret()
                    && !new.secret()
            }
            _ => false,
        }
    }

    /// Only a literal append to a known prompt qualifies. The general
    /// matcher can also accept commands, moved words and whitespace changes.
    pub(super) fn confirmed(
        &self,
        old: &Spot,
        new: &Spot,
        used: usize,
        now: Instant,
    ) -> Option<Echo> {
        if used == 0 && self.echo.is_none() {
            return None;
        }
        let from = old.col?;
        let to = new.col?;
        if to != from + used || !self.same_input(old, new) || !same_prefix(old, new, from) {
            return None;
        }
        if used == 0 {
            return self.echo;
        }
        let added = self.open.range(..used).zip(new.cells.get(from..to)?);
        for (open, cell) in added {
            let Key::Letter(letter) = open.key(old) else {
                return None;
            };
            if !cell.text.chars().eq([letter]) && !(letter == ' ' && spot::blank(cell)) {
                return None;
            }
        }
        let start = self
            .echo
            .filter(|echo| {
                let first = self.open[0];
                first.end <= echo.through || first.at < echo.at + DRAWS
            })
            .map_or(from, |echo| echo.start);
        let through = self
            .open
            .range(used..)
            .take_while(|open| matches!(open.key(new), Key::Letter(_)))
            .last()
            .unwrap_or(&self.open[used - 1])
            .end;
        Some(Echo {
            start,
            through,
            at: now,
        })
    }

    /// A shorter prefix can be the middle of a redraw. Never cover a new
    /// prompt, a changed word, or an edit that might have erased the text.
    pub(super) fn redrawing(&self, old: &Spot, new: &Spot, now: Instant) -> bool {
        let (Some(echo), Some(end)) = (self.echo, old.col) else {
            return false;
        };
        if !self.same_input(old, new)
            || (now >= echo.at + DRAWS
                && (self.guess.is_none() || self.until.is_some_and(|at| now >= at)))
        {
            return false;
        }
        // An agent can repaint a shorter prefix while our Enter is still
        // in transit. That redraw is not an acknowledgement of submission.
        // A confirmed empty editor or an actual edit always wins.
        for (index, open) in self.open.iter().enumerate() {
            match open.key(old) {
                Key::Letter(_) => {}
                Key::Enter
                    if old.place().is_some()
                        && index + 1 == self.open.len()
                        && (!new.words.is_empty()
                            || index != 0 && self.shown.is_none_or(|shown| shown < open.end)) => {}
                _ => return false,
            }
        }
        let left = new.place().map_or(0, |place| place.left);
        let col = new.col.unwrap_or_else(|| spot::end(&new.cells).max(left));
        (echo.start..end).contains(&col)
            && same_prefix(old, new, col)
            && new.cells[col..].iter().all(spot::blank)
            && old
                .cells
                .get(end..)
                .is_some_and(|tail| tail.iter().all(spot::blank))
    }
}

fn same_prefix(old: &Spot, new: &Spot, end: usize) -> bool {
    end <= old.cells.len()
        && end <= new.cells.len()
        && old.cells[..end]
            .iter()
            .zip(&new.cells[..end])
            .all(|(a, b)| a.text == b.text)
}
