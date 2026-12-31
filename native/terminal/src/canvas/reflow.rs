//! Shows the lines of a terminal in a narrower view, without resizing the
//! program behind it. It does what a terminal does when its own window gets
//! narrower: a line breaks at the edge, and nothing else changes. That is the
//! same for every program, whatever it prints.
//!
//! A program that fills the screen puts each cell in its place itself. Its
//! rows never break. What has no room is cut off.
use super::{Frame, Selection, row_text};
use crate::{Cell, Rgb};
use togle_session::{CellStyle, ColorSource, TerminalLink, TerminalMarks};
use unicode_width::UnicodeWidthChar;

/// The column and the row of a cell in the program's own picture.
type Place = (u16, u16);

pub struct Reflow {
    pub frame: Frame,
    /// Where each row comes from.
    pub(super) parts: Vec<Part>,
    /// The first row of the picture that is in each row here.
    pub(super) source_rows: Vec<u16>,
    /// Where each cell comes from. None is room that the view added.
    pub(super) origins: Vec<Vec<Option<Place>>>,
    /// How many rows of the picture are in it.
    pub(super) source_line_count: usize,
}

/// One row of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Part {
    /// The cell of the line that it begins with.
    pub start: usize,
    /// How many cells of the line are in it. The others are blank.
    pub shown: usize,
    /// The line goes on in the next row.
    pub continued: bool,
}

/// What a line has in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Content {
    /// The cells up to the last one that shows something.
    end: usize,
    /// The letters that take two cells.
    wide: Vec<u16>,
}

/// Its letter takes two cells. The second one has no text.
fn wide(cell: &Cell) -> bool {
    let letter = cell.text.chars().next();
    letter.is_some_and(|letter| letter.width() == Some(2))
}

/// Someone sees that the program put something there: a letter or a color.
fn shows(cell: &Cell, background: Rgb) -> bool {
    !cell.text.trim().is_empty()
        || cell.background != background
        || cell.style.background != ColorSource::Default
        || cell.style.has(CellStyle::INVERSE)
        || cell.selected
}

fn used(line: &[Cell], background: Rgb) -> usize {
    let last = line.iter().rposition(|cell| shows(cell, background));
    last.map_or(0, |last| last + 1)
}

/// Where the rows of a line with so many cells begin and end. A letter of two
/// cells does not break in half.
fn breaks(cells: usize, columns: usize, wide: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let columns = columns.max(1);
    let (mut rows, mut start) = (Vec::new(), 0);
    loop {
        let edge = start + columns;
        if edge >= cells {
            rows.push((start, cells));
            return rows;
        }
        let end = edge - usize::from(columns > 1 && wide(edge - 1));
        rows.push((start, end));
        start = end;
    }
}

impl Content {
    pub fn of(line: &[Cell], background: Rgb) -> Self {
        let end = used(line, background);
        let wide = (line[..end].iter().enumerate()).filter(|(_, cell)| wide(cell));
        Self {
            end,
            wide: wide.map(|(x, _)| x as u16).collect(),
        }
    }

    pub fn parts(&self, columns: usize) -> Vec<Part> {
        let wide = |x: usize| self.wide.binary_search(&(x as u16)).is_ok();
        let rows = breaks(self.end, columns, wide);
        let last = rows.len() - 1;
        let rows = rows.into_iter().enumerate();
        rows.map(|(row, (start, end))| Part {
            start,
            shown: end - start,
            continued: row < last,
        })
        .collect()
    }

    pub fn rows(&self, columns: usize) -> usize {
        match self.wide.is_empty() {
            true => self.end.div_ceil(columns.max(1)).max(1),
            false => self.parts(columns).len(),
        }
    }
}

fn room(background: Rgb) -> Cell {
    Cell {
        style: CellStyle::default(),
        text: String::new(),
        foreground: Rgb::default(),
        background,
        selected: false,
    }
}

impl Part {
    /// Its cells of the line, and blank ones up to the edge of the view.
    pub fn cells(&self, line: &[Cell], columns: usize, background: Rgb) -> Vec<Cell> {
        let end = (self.start + self.shown).min(line.len());
        let mut cells = line.get(self.start..end).unwrap_or_default().to_vec();
        cells.resize(columns, room(background));
        cells
    }
}

impl Reflow {
    pub(super) fn empty(background: Rgb) -> Self {
        Self {
            frame: Frame {
                rows: Vec::new(),
                background,
                cursor: None,
            },
            parts: Vec::new(),
            source_rows: Vec::new(),
            origins: Vec::new(),
            source_line_count: 0,
        }
    }

    pub fn fit(source: &Frame, columns: usize) -> Self {
        Self::fit_marked(source, &TerminalMarks::default(), columns)
    }

    /// Breaks the lines at the edge of the view. `marks` say which rows of the
    /// picture are one line that the terminal has broken already.
    pub fn fit_marked(source: &Frame, marks: &TerminalMarks, columns: usize) -> Self {
        let mut view = Self::empty(source.background);
        let count = kept(source);
        let mut y = 0;
        while y < count {
            let mut line: Vec<Place> = Vec::new();
            while y + 1 < count && marks.wrapped.contains(&(y as u16)) {
                let (row, next) = (&source.rows[y], &source.rows[y + 1]);
                // Before a letter of two cells, the last one can be left over.
                let over = matches!(row.as_slice(), [.., before, last]
                    if last.text.is_empty() && !wide(before))
                    && next.first().is_some_and(wide);
                let cells = row.len() - usize::from(over);
                line.extend((0..cells).map(|x| (x as u16, y as u16)));
                y += 1;
            }
            line.extend((0..filled(source, y)).map(|x| (x as u16, y as u16)));
            view.put(source, &line, y, columns);
            y += 1;
        }
        view.done(count, columns)
    }

    /// The part of the picture that has room, with the cursor in it. No row
    /// breaks. A program that fills the screen draws it like that.
    pub(super) fn cut(source: &Frame, columns: usize) -> Self {
        let mut view = Self::empty(source.background);
        let count = kept(source);
        let left = source.cursor.map_or(0, |(x, _)| usize::from(x) + 1);
        let left = left.saturating_sub(columns);
        for y in 0..count {
            let (cells, edge) = (&source.rows[y], left + columns);
            let mut end = filled(source, y).min(edge);
            // Nobody can read half of a letter.
            if end == edge && edge < cells.len() && wide(&cells[edge - 1]) {
                end -= 1;
            }
            let line: Vec<Place> = (left..end).map(|x| (x as u16, y as u16)).collect();
            view.put(source, &line, y, columns);
            if let Some(part) = view.parts.last_mut() {
                part.start = left;
            }
        }
        view.done(count, columns)
    }

    /// The rows of one line. An empty one takes a row too.
    fn put(&mut self, source: &Frame, line: &[Place], y: usize, columns: usize) {
        let cell = |(x, y): Place| &source.rows[usize::from(y)][usize::from(x)];
        let rows = breaks(line.len(), columns, |at| wide(cell(line[at])));
        let last = rows.len() - 1;
        for (index, (start, end)) in rows.into_iter().enumerate() {
            let places = &line[start..end];
            let row = self.parts.len() as u16;
            if let Some(x) = places.iter().position(|at| source.cursor == Some(*at)) {
                self.frame.cursor = Some((x as u16, row));
            }
            let mut cells: Vec<Cell> = places.iter().map(|at| cell(*at).clone()).collect();
            cells.resize(columns.max(1), room(source.background));
            self.frame.rows.push(cells);
            let first = places.first().copied().unwrap_or((0, y as u16));
            self.source_rows.push(first.1);
            self.parts.push(Part {
                start: first.0.into(),
                shown: places.len(),
                continued: index < last,
            });
            let mut origins: Vec<_> = places.iter().copied().map(Some).collect();
            origins.resize(columns.max(1), None);
            self.origins.push(origins);
        }
    }

    fn done(mut self, count: usize, columns: usize) -> Self {
        if self.parts.is_empty() {
            self.frame
                .rows
                .push(vec![room(self.frame.background); columns.max(1)]);
            self.parts.push(Part::default());
            self.source_rows.push(0);
            self.origins.push(vec![None; columns.max(1)]);
        }
        self.source_line_count = count;
        self
    }

    /// A single row, as `fit_marked` would show it.
    pub(super) fn fit_row(
        line: &[Cell],
        background: Rgb,
        cursor: Option<Place>,
        columns: usize,
    ) -> Self {
        let frame = Frame {
            rows: vec![line.to_vec()],
            background,
            cursor,
        };
        Self::fit(&frame, columns)
    }

    /// The breaks and the links of the picture, at their places in this view.
    pub fn marks(&self, source: &TerminalMarks) -> TerminalMarks {
        let mut marks = TerminalMarks::default();
        for (y, (row, part)) in self.origins.iter().zip(&self.parts).enumerate() {
            let last = row.iter().rev().find_map(|at| at.map(|(_, y)| y));
            if part.continued || last.is_some_and(|last| source.wrapped.contains(&last)) {
                marks.wrapped.push(y as u16);
            }
            for (x, at) in row.iter().enumerate() {
                let Some((from, line)) = *at else { continue };
                let holds =
                    |link: &&TerminalLink| link.row == line && (link.from..link.to).contains(&from);
                let Some(link) = source.links.iter().find(holds) else {
                    continue;
                };
                let (row, from) = (y as u16, x as u16);
                match marks.links.last_mut() {
                    Some(last) if (last.row, last.to) == (row, from) && last.url == link.url => {
                        last.to += 1;
                    }
                    _ => marks.links.push(TerminalLink {
                        row,
                        from,
                        to: from + 1,
                        url: link.url.clone(),
                    }),
                }
            }
        }
        marks
    }

    /// The cell of the program's picture. None in the room that this view added.
    pub fn source_cell(&self, x: usize, y: usize) -> Option<Place> {
        self.origins.get(y)?.get(x).copied().flatten()
    }

    /// Where a cell of the picture is here.
    pub fn cell_of(&self, x: u16, y: u16) -> Option<Place> {
        let mut rows = self.origins.iter().enumerate();
        rows.find_map(|(row, cells)| {
            let column = cells.iter().position(|at| *at == Some((x, y)))?;
            Some((column as u16, row as u16))
        })
    }

    /// The first row here with something of this row of the picture.
    pub fn row_of_source(&self, y: usize) -> Option<usize> {
        let of = |at: &Option<Place>| at.is_some_and(|(_, row)| usize::from(row) == y);
        let shown = self.origins.iter().position(|row| row.iter().any(of));
        shown.or_else(|| (self.source_rows.iter()).position(|row| usize::from(*row) == y))
    }

    /// The marked words as the program printed them, without the breaks that
    /// this view added.
    pub fn selected_text(&self, selection: &Selection) -> String {
        let columns = self.frame.rows.first().map_or(0, Vec::len);
        let mut text = String::new();
        let mut goes_on = None;
        for (y, (row, part)) in self.frame.rows.iter().zip(&self.parts).enumerate() {
            let marked = |x: usize| selection.selected(y * columns + x);
            if !(0..columns).any(marked) {
                continue;
            }
            if goes_on == Some(false) {
                text.truncate(text.trim_end_matches(' ').len());
                text.push('\n');
            }
            text += &row_text(&row[..part.shown.min(row.len())], marked);
            goes_on = Some(part.continued);
        }
        text.truncate(text.trim_end_matches(' ').len());
        text
    }
}

/// How many cells of this row the view needs. The cursor shows wherever it is.
fn filled(source: &Frame, y: usize) -> usize {
    let row = &source.rows[y];
    let cursor = source.cursor.filter(|(_, at)| usize::from(*at) == y);
    let cursor = cursor.map_or(0, |(x, _)| usize::from(x) + 1);
    used(row, source.background).max(cursor).min(row.len())
}

/// Blank rows at the end would only push the prompt out of a view of the end.
fn kept(source: &Frame) -> usize {
    let last = (0..source.rows.len()).rposition(|y| filled(source, y) > 0);
    last.map_or(0, |last| last + 1)
}

#[cfg(test)]
mod tests;
