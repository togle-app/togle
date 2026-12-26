//! Looks for words in the lines of a terminal, the ones on the host included.
use super::{Page, Row, Spot, columns};
use crate::{Frame, canvas::search};
use std::ops::Range;

/// A line of the terminal and a column in it.
pub(in super::super) type Place = (u64, usize);

pub(in super::super) enum Step {
    Found(Place),
    /// The next lines are still on the host. The view stands at them, so the
    /// page asks for them.
    Loads,
    Nothing,
}

/// How many lines it reads before the next frame.
const LINES: usize = 400;
/// The rows of one line that a place can go over.
const LONGEST: u64 = 40;

impl Page {
    pub fn stand(&self) -> Option<Spot> {
        self.stand
    }

    pub fn go_to(&mut self, stand: Option<Spot>) {
        self.stand = stand;
        self.settle();
    }

    /// Goes on from the line `next`, or from the place where someone is.
    /// Nothing means that more lines wait for the next frame.
    pub fn seek(
        &mut self,
        words: &str,
        here: Option<Place>,
        later: bool,
        next: &mut Option<u64>,
    ) -> Option<Step> {
        let end = self.live_end();
        // The lines above a program that fills the screen are not its own.
        let first = if self.wheel().is_history() {
            self.oldest
        } else {
            self.first_live()
        };
        for _ in 0..LINES {
            let line = next.or(here.map(|(line, _)| line)).or(end.checked_sub(1));
            let Some(line) = line.filter(|line| (first..end).contains(line)) else {
                return Some(Step::Nothing);
            };
            if !self.has(line) {
                *next = Some(line);
                // Right above the view, a whole screen of lines comes with it.
                let line = if later { line } else { line + 1 };
                self.stand = Some(Spot {
                    row: Row { line, part: 0 },
                    hidden: 0.,
                });
                return Some(Step::Loads);
            }
            let (top, frame) = self.whole(line);
            let mut places = places(top, &frame, words).map(|(place, _)| place);
            let found = match (here, later) {
                (None, _) => places.last(),
                (Some(here), false) => places.filter(|place| *place < here).last(),
                (Some(here), true) => places.find(|place| *place > here),
            };
            if let Some(place) = found {
                self.reveal(place);
                return Some(Step::Found(place));
            }
            if later {
                *next = Some(top + frame.rows.len() as u64);
            } else {
                match top.checked_sub(1) {
                    Some(before) => *next = Some(before),
                    None => return Some(Step::Nothing),
                }
            }
        }
        None
    }

    /// The rows in view with every place marked. Nothing when there is none.
    pub fn marked(&self, words: &str, here: Option<Place>) -> Option<Frame> {
        let view = &self.view;
        let mut found: Vec<(Place, usize, bool)> = Vec::new();
        let mut read = None;
        for row in &view.rows {
            if read.is_some_and(|read| row.line <= read) || !self.has(row.line) {
                continue;
            }
            let (top, frame) = self.whole(row.line);
            let places = places(top, &frame, words);
            found.extend(places.map(|(place, len)| (place, len, here == Some(place))));
            read = Some(top + frame.rows.len() as u64 - 1);
        }
        if found.is_empty() {
            return None;
        }
        let wide = self.live.as_ref().map_or(1, columns).max(1) as u64;
        let mut marks: Vec<(Range<usize>, bool)> = Vec::new();
        for (y, (row, part)) in view.rows.iter().zip(&view.page.parts).enumerate() {
            let begin = row.line * wide + part.start as u64;
            let end = begin + part.shown as u64;
            for ((line, col), len, own) in &found {
                let from = line * wide + *col as u64;
                let cells = from.max(begin)..(from + *len as u64).min(end);
                if !cells.is_empty() {
                    let at = |cell: u64| y * self.room.columns + (cell - begin) as usize;
                    marks.push((at(cells.start)..at(cells.end), *own));
                }
            }
        }
        Some(search::marked(&view.page.frame, marks))
    }

    fn live_end(&self) -> u64 {
        let rows = self.live.as_ref().map_or(0, |live| live.rows.len());
        self.first_live() + rows as u64
    }

    fn has(&self, line: u64) -> bool {
        (self.first_live()..self.live_end()).contains(&line) || self.lines.has(line)
    }

    /// The program's line goes on in the next row of its screen.
    fn goes_on(&self, line: u64) -> bool {
        match line.checked_sub(self.first_live()) {
            Some(row) => self.marks.wrapped.contains(&(row as u16)),
            None => self.lines.wrapped(line),
        }
    }

    /// All rows of the program's line that has this one, and the first of them.
    fn whole(&self, line: u64) -> (u64, Frame) {
        let (mut top, mut last) = (line, line);
        while line - top < LONGEST && top > 0 && self.has(top - 1) && self.goes_on(top - 1) {
            top -= 1;
        }
        while last - line < LONGEST && self.goes_on(last) && self.has(last + 1) {
            last += 1;
        }
        let cells = |line: u64| match (line.checked_sub(self.first_live()), &self.live) {
            (Some(row), Some(live)) => live.rows[row as usize].clone(),
            _ => self.lines.cells(line).unwrap_or_default(),
        };
        let frame = Frame {
            rows: (top..=last).map(cells).collect(),
            background: self.fitted.page.frame.background,
            cursor: None,
        };
        (top, frame)
    }

    /// Brings a place into view, unless it is there already.
    pub fn reveal(&mut self, (line, col): Place) {
        let mut parts = (0..self.parts(line)).map(|part| Row { line, part });
        let row = parts.rfind(|row| self.part(*row).start <= col);
        let row = row.unwrap_or(Row { line, part: 0 });
        let (high, tall) = (self.room.row, self.room.height);
        let spot = self.stand.unwrap_or_else(|| self.end());
        let (mut at, mut below) = (Some(spot.row), -spot.hidden);
        while let Some(one) = at.filter(|_| high > 0. && below + high <= tall) {
            if one == row && below >= 0. {
                return;
            }
            at = self.below(one);
            below += high;
        }
        self.stand = Some(Spot { row, hidden: 0. });
        // Some lines above it say where it stands.
        self.move_by(-(tall / 3. / high.max(1.)).floor() * high, None);
    }
}

/// The places in the rows of one line, with their lengths.
fn places(top: u64, frame: &Frame, words: &str) -> impl Iterator<Item = (Place, usize)> {
    let cols = columns(frame).max(1);
    let found = search::find(frame, words, |_| true);
    let place = move |cells: Range<usize>| {
        let line = top + (cells.start / cols) as u64;
        ((line, cells.start % cols), cells.len())
    };
    found.into_iter().map(place)
}
