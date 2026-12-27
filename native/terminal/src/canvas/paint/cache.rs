//! Keep the last visible rows for one egui pass. Cursor blinks, focus,
//! the toolbar and other panes shouldn't make a terminal lay out every word.
use super::Style;
use crate::{Cell, Rgb, terminal_look::Palette};
use egui::{Galley, Id, Pos2, Shape, Ui, Vec2, cache::FramePublisher};
use std::{ops::Range, sync::Arc};
use togle_session::CellStyle;

pub(super) type Pages = FramePublisher<Id, Arc<Page>>;

pub(super) struct Page {
    /// The same glyph is looked up on every pass. egui recreates it when
    /// the font, pixel density or glyph atlas changes. Old texture coordinates
    /// must never be submitted against the new atlas.
    atlas: Arc<Galley>,
    palette: &'static Palette,
    origin: Pos2,
    cell: Vec2,
    first: usize,
    columns: Range<usize>,
    pub rows: Vec<Arc<Row>>,
}

impl Page {
    pub fn new(
        atlas: Arc<Galley>,
        style: &Style,
        origin: Pos2,
        lines: Range<usize>,
        columns: Range<usize>,
    ) -> Self {
        Self {
            atlas,
            palette: style.palette,
            origin,
            cell: style.cell,
            first: lines.start,
            columns,
            rows: Vec::with_capacity(lines.len()),
        }
    }

    pub fn current(ui: &Ui) -> Option<Arc<Self>> {
        let id = ui.next_auto_id();
        ui.memory_mut(|memory| memory.caches.cache::<Pages>().get(&id).cloned())
    }

    pub fn previous(&self, ui: &Ui) -> Option<Arc<Self>> {
        Self::current(ui).filter(|old| {
            Arc::ptr_eq(&old.atlas, &self.atlas)
                && std::ptr::eq(old.palette, self.palette)
                && old.origin.x == self.origin.x
                && old.cell == self.cell
                && old.columns == self.columns
        })
    }

    pub fn row(&self, y: usize) -> Option<&Arc<Row>> {
        self.rows.get(y.checked_sub(self.first)?)
    }

    pub fn publish(self, ui: &Ui) {
        let id = ui.next_auto_id();
        ui.memory_mut(|memory| memory.caches.cache::<Pages>().set(id, Arc::new(self)));
    }
}

/// Detect a scroll in either direction. Probe the old page at most once,
/// then check the same displacement for later rows. For an edit, a fixed
/// header or a cursor move, the unshifted row still wins on an exact match.
#[derive(Default)]
pub(super) struct Scroll {
    first_miss: Option<usize>,
    shift: isize,
}

impl Scroll {
    pub fn find<'a>(
        &mut self,
        page: &'a Page,
        y: usize,
        same: impl Fn(&Row) -> bool,
    ) -> Option<&'a Arc<Row>> {
        if self.shift != 0
            && let Some(line) = y
                .checked_add_signed(self.shift)
                .and_then(|old| page.row(old))
            && same(line)
        {
            return Some(line);
        }
        if let Some(line) = page.row(y)
            && same(line)
        {
            return Some(line);
        }
        if self.shift != 0 {
            return None;
        }
        let (old, line) = if let Some(first) = self.first_miss {
            (first, page.row(first).filter(|line| same(line))?)
        } else {
            self.first_miss = Some(y);
            let (index, line) = page.rows.iter().enumerate().find(|(_, line)| same(line))?;
            (page.first + index, line)
        };
        self.shift = old as isize - y as isize;
        Some(line)
    }
}

/// Store text once per row, without retaining a string allocation for every
/// cell. Offsets preserve wide tails, composed characters and empty cells.
pub(super) struct Row {
    cells: Vec<Mark>,
    words: String,
    top: f32,
    height: f32,
    pub shapes: Vec<Shape>,
    /// The glyphs and decorations follow the row backgrounds.
    pub ink_start: usize,
}

#[derive(PartialEq, Eq)]
struct Mark {
    style: CellStyle,
    foreground: Rgb,
    background: Rgb,
    selected: bool,
    end: usize,
}

impl Mark {
    fn new(cell: &Cell, selected: bool, end: usize) -> Self {
        Self {
            style: cell.style,
            foreground: cell.foreground,
            background: cell.background,
            selected,
            end,
        }
    }
}

fn visible(cell: &Cell) -> &str {
    if cell.style.has(CellStyle::HIDDEN) {
        ""
    } else {
        &cell.text
    }
}

impl Row {
    pub fn new(cells: &[Cell], selected: impl Fn(usize) -> bool, top: f32, height: f32) -> Self {
        let mut words = String::with_capacity(cells.len());
        let cells = cells
            .iter()
            .enumerate()
            .map(|(x, cell)| {
                words.push_str(visible(cell));
                Mark::new(cell, selected(x), words.len())
            })
            .collect();
        Self {
            cells,
            words,
            shapes: Vec::new(),
            ink_start: 0,
            top,
            height,
        }
    }

    pub fn matches(&self, cells: &[Cell], selected: impl Fn(usize) -> bool, height: f32) -> bool {
        // The height is the space between two rounded places. Unless the
        // scale is a whole number, its last digits differ from row to row,
        // and a line that only moved would lose its letters. A real change is
        // at least one pixel.
        const SAME: f32 = 0.01;
        if (self.height - height).abs() > SAME || self.cells.len() != cells.len() {
            return false;
        }
        let mut start = 0;
        for (x, (mark, cell)) in self.cells.iter().zip(cells).enumerate() {
            let text = visible(cell);
            if *mark != Mark::new(cell, selected(x), start + text.len())
                || self.words.as_bytes()[start..mark.end] != *text.as_bytes()
            {
                return false;
            }
            start = mark.end;
        }
        true
    }

    pub fn selected(&self, x: usize) -> bool {
        self.cells[x].selected
    }

    pub fn same_ink(&self, a: usize, b: usize) -> bool {
        let (first, second) = (&self.cells[a], &self.cells[b]);
        first.style == second.style
            && first.foreground == second.foreground
            && first.background == second.background
            && first.selected == second.selected
    }

    pub fn at(&self, top: f32) -> impl Iterator<Item = Shape> + '_ {
        let delta = top - self.top;
        self.shapes.iter().cloned().map(move |mut shape| {
            if delta != 0. {
                match &mut shape {
                    // Shape::translate would make a private copy of every
                    // glyph mesh even though only the baseline has moved.
                    Shape::Text(text) => text.pos.y += delta,
                    _ => shape.translate(Vec2::new(0., delta)),
                }
            }
            shape
        })
    }

    pub fn text(&self, columns: Range<usize>) -> &str {
        let start = columns
            .start
            .checked_sub(1)
            .map_or(0, |x| self.cells[x].end);
        &self.words[start..self.cells[columns.end - 1].end]
    }
}
