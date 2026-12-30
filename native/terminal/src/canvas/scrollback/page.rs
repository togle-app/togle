//! The rows of a terminal's page. It has no height of its own: most lines are
//! still on the host, and nobody knows yet how many rows they take here. So
//! the view holds on to a row, and rows are only counted near it.
mod search;

use super::{ScreenPlace, lines::Lines};
use crate::{
    Frame, Rgb,
    ahead::Edit,
    canvas::{
        cell_text, links,
        reflow::{Part, Reflow},
    },
};
use egui::Vec2;
use std::{borrow::Cow, ops::Range};
use togle_session::{NEW_DRAWING, TERMINAL_SIDE, TerminalMarks, Wheel, stands_still};

/// A program needs a few rows, even in a very low view.
const LEAST_ROWS: u16 = 4;

pub(super) use search::{Place, Step};

/// A line, or one part of a line that is wider than the view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Row {
    pub line: u64,
    pub part: usize,
}

/// The host can redraw a menu between touch-down and release. Retain only
/// the touched line, so updates elsewhere (or cursor blinks) allow the tap.
#[derive(PartialEq)]
pub(super) struct Target {
    pub mode: Wheel,
    pub cell: (u16, u16),
    line: u64,
    words: String,
    ends: Vec<usize>,
}

/// Where the top edge of the view is: in this row, and how much of the row
/// is above it.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub(super) struct Spot {
    pub row: Row,
    pub hidden: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Room {
    pub columns: usize,
    /// The height of a row and of the view, in points.
    pub row: f32,
    pub height: f32,
}

/// The live screen at the width of the view.
struct Fitted {
    page: Reflow,
    /// The row where each line begins, and the one after the last line.
    starts: Vec<usize>,
}

/// The only cells drawn locally while the host is catching up. Keeping
/// them separate prevents a guessed edit from entering real scrollback.
struct Preview {
    rows: Vec<(usize, Vec<crate::Cell>)>,
    cursor: Option<(u16, u16)>,
}

impl Preview {
    fn owned(edit: Edit<'_>) -> Self {
        Self {
            rows: edit.rows.to_vec(),
            cursor: edit.cursor,
        }
    }

    /// The row, if only one differs.
    fn only(&self) -> Option<usize> {
        match self.rows.as_slice() {
            [(row, _)] => Some(*row),
            _ => None,
        }
    }
}

impl Default for Fitted {
    fn default() -> Self {
        Self {
            page: Reflow::empty(Rgb::default()),
            starts: vec![0],
        }
    }
}

impl Fitted {
    fn new(live: &Frame, marks: &TerminalMarks, columns: usize, preview: Option<&Preview>) -> Self {
        let page = if let Some(edit) = preview {
            let mut edited = live.clone();
            for (row, cells) in &edit.rows {
                if let Some(target) = edited.rows.get_mut(*row) {
                    target.clone_from(cells);
                }
            }
            edited.cursor = edit.cursor;
            Reflow::fit_marked(&edited, marks, columns)
        } else {
            Reflow::fit_marked(live, marks, columns)
        };
        let ends = page.parts.iter().enumerate();
        let ends = ends.filter(|(_, part)| !part.continued);
        let starts = [0].into_iter().chain(ends.map(|(row, _)| row + 1));
        Self {
            starts: starts.collect(),
            page,
        }
    }

    fn lines(&self) -> usize {
        self.starts.len() - 1
    }

    fn rows(&self) -> usize {
        self.page.frame.rows.len()
    }

    fn parts(&self, line: usize) -> usize {
        match self.starts.get(line..line + 2) {
            Some(&[start, end]) => end - start,
            _ => 0,
        }
    }

    /// Replace a single source row, including any soft wraps on the phone.
    /// Fall back to a full fit for changes to the bottom padding or a cursor
    /// that moves between different source rows.
    fn edit(
        &mut self,
        row: usize,
        line: &[crate::Cell],
        cursor: Option<(u16, u16)>,
        columns: usize,
    ) -> bool {
        if self.page.source_line_count > 0 && self.starts.len() != self.page.source_line_count + 1 {
            return false;
        }
        let Some(&[start, end]) = self.starts.get(row..row + 2) else {
            return false;
        };
        if self
            .page
            .frame
            .cursor
            .is_some_and(|(_, y)| !(start..end).contains(&usize::from(y)))
            || cursor.is_some_and(|(_, y)| usize::from(y) != row)
        {
            return false;
        }
        let next = Reflow::fit_row(
            line,
            self.page.frame.background,
            cursor.map(|(x, _)| (x, 0)),
            columns,
        );
        if next.frame.rows.first().map_or(0, Vec::len) != columns
            || self.page.frame.rows.first().map_or(0, Vec::len) != columns
        {
            return false;
        }
        if row > 0 && row + 1 == self.lines() && next.parts[0].shown == 0 {
            return false;
        }
        let mut next_origins = next.origins;
        for orig_row in &mut next_origins {
            for cell in orig_row {
                if let Some((sx, _)) = cell {
                    *cell = Some((*sx, row as u16));
                }
            }
        }
        let next_source_rows = vec![row as u16; next.parts.len()];
        let count = next.parts.len();
        self.page.frame.cursor = next
            .frame
            .cursor
            .map(|(x, y)| (x, (start + usize::from(y)) as u16));
        self.page.frame.rows.splice(start..end, next.frame.rows);
        self.page.parts.splice(start..end, next.parts);
        self.page.origins.splice(start..end, next_origins);
        self.page.wrapped_out.splice(start..end, next.wrapped_out);
        self.page
            .joined_with_space
            .splice(start..end, next.joined_with_space);
        self.page.source_rows.splice(start..end, next_source_rows);
        if count != end - start {
            for index in &mut self.starts[row + 1..] {
                *index = *index - (end - start) + count;
            }
        }
        true
    }
}

/// The rows in view, ready to draw.
struct View {
    version: u64,
    count: usize,
    rows: Vec<Row>,
    page: Reflow,
}

impl Default for View {
    fn default() -> Self {
        Self {
            version: 0,
            count: 0,
            rows: Vec::new(),
            page: Reflow::empty(Rgb::default()),
        }
    }
}

/// A screen as the host sent it.
type Sent = (Frame, Option<ScreenPlace>, TerminalMarks);

#[derive(Default)]
pub(super) struct Page {
    /// The live screen. For someone who reads in a drawing it is the end of
    /// that drawing.
    live: Option<Frame>,
    marks: TerminalMarks,
    preview: Option<Preview>,
    place: Option<ScreenPlace>,
    /// The live screen that came meanwhile. The page stands still until they
    /// are back at its end.
    newest: Option<Box<Sent>>,
    /// The first line that the host still has.
    oldest: u64,
    lines: Lines,
    room: Room,
    fitted: Fitted,
    /// None is the end, and it stays there.
    stand: Option<Spot>,
    /// Counts everything that can change the rows in view.
    version: u64,
    view: View,
}

fn columns(frame: &Frame) -> usize {
    frame.rows.first().map_or(0, Vec::len)
}

/// The lines above this screen have the numbers of a drawing.
fn is_drawn(place: Option<ScreenPlace>) -> bool {
    place.is_some_and(|place| stands_still(place.drawing))
}

impl Page {
    pub fn is_empty(&self) -> bool {
        self.live.is_none()
    }

    /// The host numbers its lines, so it can send earlier ones by number.
    pub fn numbered(&self) -> bool {
        self.place.is_some()
    }

    pub fn wheel(&self) -> Wheel {
        self.place.map_or(Wheel::History, |place| place.wheel)
    }

    pub fn cursor(&self) -> togle_session::CursorShape {
        self.place.map(|place| place.cursor).unwrap_or_default()
    }

    pub fn first_live(&self) -> u64 {
        self.place.map_or(0, |place| place.scrolled)
    }

    /// Lines that the host can send. They begin at the oldest one it has.
    pub fn history(&self) -> Range<u64> {
        self.oldest..self.first_live()
    }

    pub fn lines(&self) -> &Lines {
        &self.lines
    }

    /// Where the host has these lines from.
    pub fn drawing(&self) -> Option<u64> {
        self.place?.drawing
    }

    /// Someone goes up although the program went on since its last drawing. The
    /// page needs the end of a new one first.
    pub fn wants_drawing(&self) -> bool {
        self.stand.is_some() && self.drawing() == Some(NEW_DRAWING)
    }

    /// How many lines the host sends at once.
    pub fn screen(&self) -> u64 {
        self.live.as_ref().map_or(0, |live| live.rows.len() as u64)
    }

    pub fn at_end(&self) -> bool {
        self.stand.is_none()
    }

    pub fn go_to_end(&mut self) {
        self.stand = None;
    }

    /// The end is out of view. A program that fills the screen has none.
    pub fn away(&self) -> bool {
        self.stand
            .is_some_and(|spot| self.wheel().is_history() || spot.row.line < self.first_live())
    }

    pub fn received(&self) -> Option<&Frame> {
        let newest = self.newest.as_ref().map(|newest| &newest.0);
        newest.or(self.live.as_ref())
    }

    /// Whether someone reads what this screen would take away: a drawing, or
    /// the lines of a larger screen if this one has a drawing of its own.
    fn holds(&self, next: Option<ScreenPlace>) -> bool {
        let reads = match self.drawing() {
            None | Some(NEW_DRAWING) => false,
            drawing => stands_still(drawing) || is_drawn(next),
        };
        reads && self.stand.is_some()
    }

    /// Back at the end there is what the host sent last.
    fn catch_up(&mut self) {
        if self.stand.is_none()
            && let Some(newest) = self.newest.take()
        {
            let (frame, place, marks) = *newest;
            self.receive(frame, place, marks, None);
        }
    }

    pub fn receive(
        &mut self,
        frame: Frame,
        place: Option<ScreenPlace>,
        marks: TerminalMarks,
        preview: Option<Edit<'_>>,
    ) {
        if self.holds(place) {
            self.newest = Some(Box::new((frame, place, marks)));
            return;
        }
        self.newest = None;
        let before = self.place;
        let drawn = is_drawn(place);
        let same = self.live.as_ref().is_some_and(|live| {
            // The numbers of a drawing count from its end, at any width.
            let numbers = drawn && is_drawn(before);
            let numbers = numbers || !drawn && columns(live) == columns(&frame);
            numbers && before.is_some() == place.is_some()
        });
        let other = drawn
            && before.and_then(|before| before.drawing) != place.and_then(|place| place.drawing);
        if !same {
            // The lines have other numbers now.
            self.stand = None;
        }
        let followed = self.at_end() || self.shows_cursor();
        self.change(|page| {
            let old = page.live.replace(frame);
            let old_marks = std::mem::replace(&mut page.marks, marks);
            page.preview = preview.map(Preview::owned);
            page.place = place;
            let place = place.unwrap_or_default();
            page.oldest = place.scrolled.saturating_sub(place.kept);
            if !same || other || place.kept == 0 {
                page.lines.clear();
            } else if drawn {
                // What stands above the end of a drawing is only in it.
            } else if let (Some(before), Some(old)) = (before, old)
                // Another program can have had the screen until now.
                && (before.kept > 0 || before.scrolled == 0)
            {
                let (first, end) = (before.scrolled, place.scrolled);
                page.lines.add(first, old, old_marks, end, false);
            }
            page.fitted = page.wrapped();
        });
        if followed && !self.wheel().is_history() {
            // An editor opened, or its cursor went on.
            self.show_cursor();
        }
        self.trim();
    }

    pub fn preview(&mut self, next: Option<Edit<'_>>) {
        if next.is_none() && self.preview.is_none() {
            return;
        }
        let followed = self.at_end() || self.shows_cursor();
        self.change(|page| {
            let before = std::mem::replace(&mut page.preview, next.map(Preview::owned));
            let current = &page.preview;
            let Some(live) = &page.live else { return };
            let Some(edit) = current.as_ref().or(before.as_ref()) else {
                return;
            };
            let only = edit.only();
            let same = before.as_ref().is_none_or(|old| old.only() == only);
            let Some(row) = only.filter(|_| same) else {
                page.fitted = page.wrapped();
                return;
            };
            let parts = page.fitted.parts(row);
            let adjusted = live.rows.get(row).is_some_and(|original| {
                let (cells, cursor) = current
                    .as_ref()
                    .map_or((original, live.cursor), |new| (&new.rows[0].1, new.cursor));
                page.fitted.edit(row, cells, cursor, page.room.columns)
            });
            if !adjusted {
                page.fitted = page.wrapped();
            } else if parts == page.fitted.parts(row) && page.view.version == page.version {
                // The same rows still fit in the viewport. Only the changed
                // line needs fresh copies for drawing and hit testing.
                let line = page.first_live() + row as u64;
                let start = page.fitted.starts[row];
                let fitted = &page.fitted.page;
                let view = &mut page.view;
                view.page.frame.cursor = None;
                for (index, source) in view.rows.iter().enumerate().filter(|(_, r)| r.line == line)
                {
                    let from = start + source.part;
                    view.page.frame.rows[index].clone_from(&fitted.frame.rows[from]);
                    view.page.parts[index] = fitted.parts[from];
                    view.page.origins[index].clone_from(&fitted.origins[from]);
                    view.page.wrapped_out[index] = fitted.wrapped_out[from];
                    view.page.joined_with_space[index] = fitted.joined_with_space[from];
                    view.page.source_rows[index] = fitted.source_rows[from];
                    if let Some((x, _)) =
                        fitted.frame.cursor.filter(|(_, y)| usize::from(*y) == from)
                    {
                        view.page.frame.cursor = Some((x, index as u16));
                    }
                }
                view.version += 1;
            }
        });
        if followed && !self.wheel().is_history() {
            self.show_cursor();
        }
    }

    /// The end of a new drawing takes the place of the live screen, for someone
    /// who goes up from there. They stay as far above the end.
    fn begin(&mut self, frame: Frame, place: ScreenPlace, marks: TerminalMarks) {
        let up = self.above_end();
        self.stand = None;
        self.receive(frame, Some(place), marks, None);
        self.move_by(-up, None);
    }

    /// How far the view is above the end, in points.
    fn above_end(&self) -> f32 {
        const MOST: usize = 5_000;
        let Some(spot) = self.stand else { return 0. };
        let end = self.end();
        let down = std::iter::successors(Some(spot.row), |row| self.below(*row));
        let rows = down.take(MOST).take_while(|row| *row < end.row).count();
        (rows as f32 * self.room.row + end.hidden - spot.hidden).max(0.)
    }

    /// Lines that the host sent. Returns whether one of them is news.
    pub fn add(&mut self, frame: Frame, place: ScreenPlace, marks: TerminalMarks) -> bool {
        if is_drawn(Some(place)) && self.drawing() != place.drawing {
            // Nobody reads any more, or the program did not draw.
            if self.stand.is_none() || place.drawing == Some(NEW_DRAWING) {
                return false;
            }
            if place.back == 0 {
                self.begin(frame, place, marks);
                return true;
            }
            // The host has forgotten the drawing that they were in.
            if let Some(now) = &mut self.place {
                now.drawing = Some(NEW_DRAWING);
            }
            return false;
        }
        let live = self.live.as_ref();
        if self.place.is_none() || live.is_none_or(|live| columns(live) != columns(&frame)) {
            return false;
        }
        let first = place.scrolled.saturating_sub(place.back.into());
        let mut news = false;
        self.change(|page| {
            let end = place.scrolled;
            news = page.lines.add(first, frame, marks, end, true);
        });
        self.trim();
        news
    }

    fn trim(&mut self) {
        let around = self.stand.map(|spot| {
            let near = 2 * self.screen();
            let end = self.in_view().end.max(spot.row.line);
            spot.row.line.saturating_sub(near)..end + near
        });
        let end = self.first_live();
        let around = around.unwrap_or(end..end);
        self.lines.trim(around, self.oldest, end);
    }

    fn wrapped(&self) -> Fitted {
        match &self.live {
            Some(live) if self.room.columns > 0 => {
                Fitted::new(live, &self.marks, self.room.columns, self.preview.as_ref())
            }
            _ => Fitted::default(),
        }
    }

    /// Changes the lines or the live screen. The words in view stay where
    /// they are.
    fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let anchor = self.anchor();
        change(self);
        self.version += 1;
        match anchor {
            Some((row, below)) if self.parts(row.line) > 0 => {
                let part = row.part.min(self.parts(row.line) - 1);
                self.stand = Some(Spot {
                    row: Row { part, ..row },
                    hidden: 0.,
                });
                self.move_by(-below, None);
            }
            _ => self.settle(),
        }
    }

    /// The first row in view whose words are here, and how far it is below
    /// the top edge.
    fn anchor(&self) -> Option<(Row, f32)> {
        let spot = self.stand?;
        let (mut row, mut below) = (spot.row, -spot.hidden);
        while below < self.room.height {
            if row.line >= self.first_live() || self.lines.has(row.line) {
                return Some((row, below));
            }
            row = self.below(row)?;
            below += self.room.row;
        }
        None
    }

    /// Takes the size of the view. Rows break at other places when it gets
    /// wider or its letters do. The first words in view stay.
    pub fn fit(&mut self, room: Room) {
        let first = self.stand.map(|spot| self.part(spot.row).start);
        let before = std::mem::replace(&mut self.room, room);
        let wraps = before.columns != room.columns;
        if wraps {
            self.version += 1;
            self.fitted = self.wrapped();
        }
        if let (Some(mut spot), Some(first)) = (self.stand, first) {
            if wraps {
                let parts = self.parts(spot.row.line);
                let rows = (0..parts).map(|part| Row { part, ..spot.row });
                let mut rows = rows.take_while(|row| self.part(*row).start <= first);
                spot.row = rows.by_ref().last().unwrap_or(spot.row);
            }
            if before.row > 0. {
                spot.hidden *= room.row / before.row;
            }
            self.stand = Some(spot);
        }
        self.settle();
    }

    /// The columns and the whole rows that the view has room for. None before
    /// it was drawn.
    pub fn size(&self) -> Option<(u16, u16)> {
        let Room {
            columns,
            row,
            height,
        } = self.room;
        (columns > 0 && row > 0.).then(|| {
            let rows = (height / row).floor().max(0.) as u16;
            (columns as u16, rows.clamp(LEAST_ROWS, TERMINAL_SIDE))
        })
    }

    /// The row at the top edge can be gone, and the end can be nearer now.
    fn settle(&mut self) {
        let Some(mut spot) = self.stand else { return };
        match self.parts(spot.row.line) {
            0 => {
                let Some(row) = self.below(spot.row) else {
                    self.stand = None;
                    return;
                };
                spot = Spot { row, hidden: 0. };
            }
            parts => spot.row.part = spot.row.part.min(parts - 1),
        }
        self.stand = Some(spot).filter(|spot| *spot < self.end());
    }

    /// How many rows a line takes. One that is still on its way takes one,
    /// and one that the host has forgotten takes none.
    fn parts(&self, line: u64) -> usize {
        if let Some(line) = line.checked_sub(self.first_live()) {
            return self.fitted.parts(line as usize);
        }
        let rows = self.lines.rows(line, self.room.columns);
        rows.unwrap_or(usize::from(line >= self.oldest))
    }

    /// The cells of a line that a row shows.
    fn part(&self, row: Row) -> Part {
        let part = match row.line.checked_sub(self.first_live()) {
            Some(line) => {
                let first = self.fitted.starts.get(line as usize);
                first.and_then(|first| self.fitted.page.parts.get(first + row.part).copied())
            }
            None => {
                let parts = self.lines.parts(row.line, self.room.columns);
                parts.get(row.part).copied()
            }
        };
        part.unwrap_or_default()
    }

    fn above(&self, row: Row) -> Option<Row> {
        if let Some(part) = row.part.checked_sub(1) {
            return Some(Row { part, ..row });
        }
        let mut line = row.line;
        loop {
            line = match line.checked_sub(1)? {
                before if before >= self.oldest => before,
                _ => self.lines.before(line)?,
            };
            if let Some(part) = self.parts(line).checked_sub(1) {
                return Some(Row { line, part });
            }
        }
    }

    fn below(&self, row: Row) -> Option<Row> {
        if row.part + 1 < self.parts(row.line) {
            let part = row.part + 1;
            return Some(Row { part, ..row });
        }
        let end = self.first_live() + self.fitted.lines() as u64;
        let mut line = row.line;
        loop {
            line = if line + 1 >= self.oldest {
                line + 1
            } else {
                let next = self.lines.after(line).unwrap_or(self.oldest);
                next.min(self.oldest)
            };
            if line >= end {
                return None;
            }
            if self.parts(line) > 0 {
                return Some(Row { line, part: 0 });
            }
        }
    }

    /// The top edge of a view of the end. The live screen fills at least one
    /// view, so nothing above it shows there.
    fn end(&self) -> Spot {
        let over = self.fitted.rows() as f32 * self.room.row - self.room.height;
        let index = if over > 0. {
            (over / self.room.row).floor() as usize
        } else {
            0
        };
        let after = self.fitted.starts.partition_point(|start| *start <= index);
        let line = after - 1;
        Spot {
            row: Row {
                line: self.first_live() + line as u64,
                part: index - self.fitted.starts[line],
            },
            hidden: (over - index as f32 * self.room.row).max(0.),
        }
    }

    /// Moves the view down by so many points, or up below zero. Returns what
    /// is left of that at the end or at the first row. A program that takes
    /// the wheel keeps the reader on its own screen.
    pub fn swipe(&mut self, by: f32, program: bool) -> f32 {
        let first = Row {
            line: self.first_live(),
            part: 0,
        };
        self.move_by(by, program.then_some(first))
    }

    fn move_by(&mut self, by: f32, first: Option<Row>) -> f32 {
        let (end, high) = (self.end(), self.room.row);
        if high <= 0. {
            return by;
        }
        let mut spot = self.stand.unwrap_or(end);
        spot.hidden += by;
        while spot.hidden < 0. {
            let above = Some(spot.row).filter(|row| Some(*row) != first);
            let Some(row) = above.and_then(|row| self.above(row)) else {
                let left = spot.hidden;
                spot.hidden = 0.;
                self.stand = Some(spot).filter(|spot| *spot < end);
                return left;
            };
            spot = Spot {
                row,
                hidden: spot.hidden + high,
            };
        }
        while spot < end && spot.hidden >= high {
            let Some(row) = self.below(spot.row) else {
                break;
            };
            spot = Spot {
                row,
                hidden: spot.hidden - high,
            };
        }
        if spot < end {
            self.stand = Some(spot);
            return 0.;
        }
        self.stand = None;
        if spot.row == end.row {
            (spot.hidden - end.hidden).min(by.max(0.))
        } else {
            by.max(0.)
        }
    }

    /// The rows in view, and how much of the first one is above it.
    pub fn look(&mut self) -> (&Frame, f32) {
        self.catch_up();
        let spot = self.stand.unwrap_or_else(|| self.end());
        let count = (self.room.height / self.room.row).ceil() as usize + 1;
        let view = &self.view;
        let same = view.version == self.version && view.count == count;
        if !same || view.rows.first() != Some(&spot.row) {
            let previous = (view.version == self.version).then(|| std::mem::take(&mut self.view));
            let (rows, page) = self.rows(spot.row, count, previous);
            self.view = View {
                version: self.version,
                count,
                rows,
                page,
            };
        }
        (&self.view.page.frame, spot.hidden)
    }

    /// The rows from this one on. During a swipe the two views overlap.
    /// Move those rows intact, including their reflow and cursor, so only
    /// newly exposed rows need to be unpacked or cloned.
    fn rows(&self, first: Row, count: usize, mut previous: Option<View>) -> (Vec<Row>, Reflow) {
        let live = &self.fitted.page;
        let (columns, background) = (self.room.columns, live.frame.background);
        let mut rows = Vec::with_capacity(count);
        let mut page = Reflow::empty(background);
        let mut line = (None, Vec::new(), Vec::new());
        let mut next = (self.fitted.rows() > 0).then_some(first);
        let mut from = previous
            .as_ref()
            .map_or(0, |view| view.rows.partition_point(|row| *row < first));
        while let Some(row) = next.filter(|_| rows.len() < count) {
            if let Some(view) = &mut previous
                && view.rows.get(from) == Some(&row)
            {
                let frame = &mut view.page.frame;
                if let Some((x, _)) = frame.cursor.filter(|(_, y)| usize::from(*y) == from) {
                    page.frame.cursor = Some((x, rows.len() as u16));
                }
                page.frame.rows.push(std::mem::take(&mut frame.rows[from]));
                page.parts.push(view.page.parts[from]);
                page.origins
                    .push(std::mem::take(&mut view.page.origins[from]));
                page.wrapped_out.push(view.page.wrapped_out[from]);
                page.joined_with_space
                    .push(view.page.joined_with_space[from]);
                page.source_rows.push(view.page.source_rows[from]);
                rows.push(row);
                from += 1;
                next = view.rows.get(from).copied().or_else(|| self.below(row));
                continue;
            }
            next = self.below(row);
            let (cells, part, origins, wrapped, jws, src_row) =
                match row.line.checked_sub(self.first_live()) {
                    Some(y) => {
                        let index = self.fitted.starts[y as usize] + row.part;
                        let cursor = live.frame.cursor;
                        if let Some((x, _)) = cursor.filter(|(_, y)| usize::from(*y) == index) {
                            page.frame.cursor = Some((x, rows.len() as u16));
                        }
                        (
                            live.frame.rows[index].clone(),
                            live.parts[index],
                            live.origins
                                .get(index)
                                .cloned()
                                .unwrap_or_else(|| vec![None; columns]),
                            live.wrapped_out.get(index).copied().unwrap_or(false),
                            live.joined_with_space.get(index).copied().unwrap_or(false),
                            live.source_rows.get(index).copied().unwrap_or(0),
                        )
                    }
                    None => {
                        if line.0 != Some(row.line) {
                            let cells = self.lines.cells(row.line).unwrap_or_default();
                            line = (Some(row.line), cells, self.lines.parts(row.line, columns));
                        }
                        let part = line.2.get(row.part).copied().unwrap_or_default();
                        (
                            part.cells(&line.1, columns, background),
                            part,
                            vec![None; columns],
                            part.continued,
                            false,
                            0,
                        )
                    }
                };
            page.frame.rows.push(cells);
            page.parts.push(part);
            page.origins.push(origins);
            page.wrapped_out.push(wrapped);
            page.joined_with_space.push(jws);
            page.source_rows.push(src_row);
            rows.push(row);
        }
        (rows, page)
    }

    /// The lines that the view shows.
    pub fn in_view(&self) -> Range<u64> {
        match (self.view.rows.first(), self.view.rows.last()) {
            (Some(first), Some(last)) => first.line..last.line + 1,
            _ => self.first_live()..self.first_live(),
        }
    }

    /// The rows in view as they are now, with the ones below them up to this
    /// height, and how much of the first one is above the view. At the end it
    /// is the whole live screen.
    pub fn copy(&self, tallest: f32) -> Option<(Reflow, Option<f32>)> {
        if self.fitted.rows() == 0 {
            return None;
        }
        Some(match self.stand {
            Some(spot) => {
                let count = (tallest / self.room.row).ceil() as usize + 1;
                (self.rows(spot.row, count, None).1, Some(spot.hidden))
            }
            None => {
                let first = Row {
                    line: self.first_live(),
                    part: 0,
                };
                (self.rows(first, self.fitted.rows(), None).1, None)
            }
        })
    }

    /// The cell of the program's screen at this place in the view.
    pub fn cell_at(&self, at: Vec2, width: f32) -> (u16, u16) {
        let hidden = self.stand.unwrap_or_else(|| self.end()).hidden;
        let index = ((at.y + hidden) / self.room.row).max(0.) as usize;
        let row = self.view.rows.get(index).or(self.view.rows.last());
        let row = row.copied().unwrap_or_default();
        let part = self.part(row);
        let most = if part.continued {
            part.shown
        } else {
            self.room.columns
        };
        let column = part.start + ((at.x / width).max(0.) as usize).min(most.max(1) - 1);
        let last = self.live.as_ref().map_or(1, columns).max(1) - 1;
        let line = row.line.saturating_sub(self.first_live());
        (column.min(last) as u16, line as u16)
    }

    /// Use host columns for links, even where a phone wrapped one line
    /// into several parts. Guessed input must never move a link target.
    pub fn link_at(&self, x: usize, y: usize) -> Option<links::Link> {
        let first = self.first_live();
        let view_row = self.view.rows.get(y)?.line;
        let (row, col) = if view_row >= first {
            let (sx, sy) = self.view.page.source_cell(x, y)?;
            (first + u64::from(sy), usize::from(sx))
        } else {
            let part = self.view.page.parts.get(y)?;
            if x >= part.shown {
                return None;
            }
            (view_row, part.start + x)
        };
        let live = self.live.as_ref()?;
        let index = |line: u64| usize::try_from(line.checked_sub(first)?).ok();
        let spans = match index(row) {
            Some(_) => self.marks.links.as_slice(),
            None => self.lines.links(row),
        };
        let set = spans.iter().find(|link| {
            index(row).is_none_or(|y| usize::from(link.row) == y)
                && (link.from..link.to).contains(&(col as u16))
        });
        let cells = |line| match index(line) {
            Some(y) if self.edits(y) => None,
            Some(y) => live.rows.get(y).map(|row| Cow::Borrowed(row.as_slice())),
            None => self.lines.cells(line).map(Cow::Owned),
        };
        let wraps = |line| match index(line) {
            Some(y) => self.marks.wrapped.contains(&(y as u16)),
            None => self.lines.wrapped(line),
        };
        links::locate(row, col, columns(live), set, cells, wraps)
    }

    /// Unlike a wheel turn, a click must have an exact destination. History,
    /// padding inserted by wrapping and the space below the last row have none.
    pub fn click_at(&self, x: usize, y: usize) -> Option<Target> {
        let place = self.place?;
        let row = *self.view.rows.get(y)?;
        let first = self.first_live();
        if row.line < first || place.back != 0 || self.away() {
            return None;
        }
        let (sx, sy) = self.view.page.source_cell(x, y)?;
        let line = usize::from(sy);
        let col = usize::from(sx);
        let target_line = first + u64::from(sy);
        let cells = self.live.as_ref()?.rows.get(line)?;
        cells.get(col)?;
        let mode = place.mouse?;
        // A label can move into an empty cell without changing its letters.
        // Keep the column boundaries, excluding any concealed text.
        let mut words = String::with_capacity(cells.len());
        let mut ends = Vec::with_capacity(cells.len());
        for x in 0..cells.len() {
            words.push_str(cell_text(cells, x));
            ends.push(words.len());
        }
        Some(Target {
            mode,
            cell: (col as u16, line as u16),
            line: target_line,
            words,
            ends,
        })
    }

    /// At the end the frozen screen includes live rows above the viewport.
    pub fn copy_index(&self, x: usize, y: usize) -> Option<usize> {
        if x >= self.view.page.parts.get(y)?.shown {
            return None;
        }
        let offset = if self.at_end() {
            self.live_row(self.end())?
        } else {
            0
        };
        Some((offset + y) * self.room.columns + x)
    }

    /// How many rows a line of the live screen takes here on average.
    pub fn rows_per_line(&self) -> f32 {
        self.fitted.rows().max(1) as f32 / self.fitted.lines().max(1) as f32
    }

    /// The row of the live screen at the top edge. None among the lines above.
    fn live_row(&self, spot: Spot) -> Option<usize> {
        let line = spot.row.line.checked_sub(self.first_live())?;
        Some(self.fitted.starts.get(line as usize)? + spot.row.part)
    }

    /// How many whole rows fit the view.
    fn shown(&self) -> usize {
        (self.room.height / self.room.row.max(1.)).max(1.) as usize
    }

    fn shows_cursor(&self) -> bool {
        let spot = self.stand.unwrap_or_else(|| self.end());
        let (Some(top), Some((_, y))) = (self.live_row(spot), self.fitted.page.frame.cursor) else {
            return false;
        };
        let first = top + usize::from(spot.hidden > 0.);
        (first..top + self.shown()).contains(&y.into())
    }

    /// Brings the cursor of the program into view, with some rows above it.
    pub fn show_cursor(&mut self) {
        let Some((_, y)) = self.fitted.page.frame.cursor else {
            return;
        };
        let end = self.live_row(self.end());
        if let Some(end) = end.filter(|_| !self.shows_cursor()) {
            let top = usize::from(y).saturating_sub(self.shown() / 3);
            self.stand = None;
            self.move_by(-(end.saturating_sub(top) as f32 * self.room.row), None);
        }
    }

    /// The part of all lines that is in view, from 0 to 1.
    pub fn share(&self) -> (f32, f32) {
        let end = self.first_live() + self.fitted.lines() as u64;
        let view = self.in_view();
        let first = self.oldest.min(view.start);
        let all = end.saturating_sub(first).max(1) as f32;
        let from_first = |line: u64| (line - first) as f32 / all;
        let part = self.view.rows.first().map_or(0., |row| {
            row.part as f32 / self.parts(row.line).max(1) as f32 / all
        });
        (from_first(view.start) + part, from_first(view.end.min(end)))
    }

    #[cfg(test)]
    pub fn row_height(&self) -> f32 {
        self.room.row
    }

    /// Whether typed letters change this row before the host shows them.
    fn edits(&self, row: usize) -> bool {
        let edit = self.preview.iter();
        edit.flat_map(|edit| &edit.rows).any(|(y, _)| *y == row)
    }

    #[cfg(test)]
    pub fn columns(&self) -> usize {
        self.room.columns
    }

    /// Puts it away. What it shows can be old when someone comes back.
    pub fn rest(&mut self, lines: usize) {
        self.stand = None;
        self.preview = None;
        self.lines.rest(lines);
        self.room = Room::default();
        self.fitted = Fitted::default();
        self.view = View::default();
        self.version += 1;
    }
}
