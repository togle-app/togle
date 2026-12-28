//! Paint the same fixed cells for desktop, touch and paired views.
mod cache;
#[cfg(test)]
mod tests;

use super::{colors::Colors, shapes};
use crate::{Cell, Frame, terminal_look::Palette};
use cache::{Page, Row, Scroll};
use egui::{
    Color32, FontId, Painter, Rect, Shape, Stroke, StrokeKind, Vec2, emath::GuiRounding as _,
};
use std::{ops::Range, sync::Arc};
use togle_session::{CellStyle, CursorShape};
use unicode_width::UnicodeWidthChar;

/// Keep layout changes local to a short stretch of an edited line.
const RUN_CELLS: usize = 64;

/// How the letters and the cursor look on this screen.
pub(super) struct Style {
    pub palette: &'static Palette,
    pub font: FontId,
    pub cell: Vec2,
    pub shape: CursorShape,
    /// The keys go here. Elsewhere the cursor is only an outline.
    pub solid: bool,
    /// A blink hides only the cursor, without changing the terminal frame.
    pub show_cursor: bool,
}

impl Style {
    /// A light line, as thick as the ones of a box.
    fn thin(&self, scale: f32) -> f32 {
        (self.cell.x * scale / 8.).round().max(1.) / scale
    }
}

pub(super) fn grid(
    ui: &egui::Ui,
    rect: Rect,
    frame: &Frame,
    position_in_grid: Option<(u16, u16)>,
    style: &Style,
    selected: impl Fn(usize, usize, bool) -> bool,
) {
    let painter = ui.painter_at(rect);
    let clip = painter.clip_rect();
    if !painter.is_visible() || !clip.is_positive() {
        return;
    }
    let scale = ui.pixels_per_point();
    let size = style.cell;
    let mut colors = Colors::new(style.palette);
    painter.rect_filled(rect, 0.0, style.palette.background);
    let letters = Letters::new(ui, &painter, style);
    // Whole pixels, so that neighbors share an edge and letters stay sharp.
    let position = |x: usize, y: usize| {
        let at = rect.min + Vec2::new(x as f32 * size.x, y as f32 * size.y);
        at.round_to_pixels(scale)
    };
    let cursor = position_in_grid
        .filter(|_| style.show_cursor)
        .and_then(|(x, y)| {
            let (x, y) = (usize::from(x), usize::from(y));
            let row = frame.rows.get(y).filter(|row| x < row.len())?;
            Some((span(row, x), y))
        });
    let filled = style.solid && style.shape == CursorShape::Block;
    // Keep a neighboring cell for wide letters, italics and pixel rounding.
    let from = (clip.min - rect.min) / size;
    let to = (clip.max - rect.min) / size;
    // Always start on the same text boundary. With fractional cell widths
    // this keeps glyphs from jumping a pixel as the left clip edge moves.
    let first = (from.x as usize).saturating_sub(1) / RUN_CELLS * RUN_CELLS;
    let columns = first..(to.x.ceil() as usize).saturating_add(1);
    let bottom = (to.y.ceil() as usize)
        .saturating_add(1)
        .min(frame.rows.len());
    let lines = (from.y as usize).saturating_sub(1)..bottom;
    let atlas = painter.layout_no_wrap("M".into(), style.font.clone(), Color32::WHITE);
    let mut page = Page::new(atlas, style, rect.min, lines.clone(), columns.clone());
    let previous = page.previous(ui);
    let mut scroll = Scroll::default();
    for y in lines.clone() {
        let row = &frame.rows[y];
        let start = columns.start.min(row.len());
        let cells = &row[start..columns.end.min(row.len())];
        let marked = |x: usize| selected(start + x, y, cells[x].selected);
        let cells = &cells[..painted_len(cells, marked)];
        let top = position(0, y).y;
        let height = position(0, y + 1).y - top;
        if let Some(previous) = &previous
            && let Some(old) = scroll.find(previous, y, |row| row.matches(cells, marked, height))
        {
            page.rows.push(old.clone());
            continue;
        }
        let mut line = Row::new(cells, marked, top, height);
        (line.shapes, line.ink_start) = letters.row(cells, &line, &mut colors, |left, right| {
            Rect::from_min_max(position(start + left, y), position(start + right, y + 1))
        });
        page.rows.push(Arc::new(line));
    }
    painter.extend(
        lines
            .zip(&page.rows)
            .flat_map(|(y, row)| row.at(position(0, y).y)),
    );
    if let Some((span, y)) = cursor {
        let place = Rect::from_min_max(position(span.start, y), position(span.end, y + 1));
        if clip.intersects(place)
            && let Some(row) = page.row(y)
        {
            let cursor = painter.with_clip_rect(place);
            if filled {
                block(
                    &cursor,
                    row,
                    place,
                    style.palette.cursor,
                    colors.on_cursor(),
                );
            } else {
                outline(&cursor, place, style, scale);
            }
        }
    }
    page.publish(ui);
}

/// One row of cells over what stands at `place`.
pub(super) fn row(ui: &egui::Ui, place: Rect, cells: &[Cell], style: &Style) {
    let painter = ui.painter_at(place);
    if !painter.is_visible() || !painter.clip_rect().is_positive() {
        return;
    }
    let scale = ui.pixels_per_point();
    let mut colors = Colors::new(style.palette);
    painter.rect_filled(place, 0, style.palette.background);
    let letters = Letters::new(ui, &painter, style);
    let line = Row::new(cells, |_| false, place.top(), place.height());
    let (shapes, _) = letters.row(cells, &line, &mut colors, |left, right| {
        let at = |x: usize| (place.left() + x as f32 * style.cell.x).round_to_pixels(scale);
        Rect::from_x_y_ranges(at(left)..=at(right), place.y_range())
    });
    painter.extend(shapes);
}

/// Reuse the original glyphs at their exact coordinates. Changing a glyph's
/// ink during layout would also recolor the part of a bold or slanted letter
/// that extends past the cell. The painter clips this overlay to the caret.
fn block(painter: &Painter, row: &Row, place: Rect, paper: Color32, ink: Color32) {
    painter.rect_filled(place, 0, paper);
    let shapes = row.at(place.top()).skip(row.ink_start);
    painter.extend(shapes.filter_map(|mut shape| {
        if !shape.visual_bounding_rect().intersects(place) {
            return None;
        }
        if let Shape::Text(text) = &mut shape {
            // Preserve the shared galley and font atlas.
            text.override_text_color = Some(ink);
        } else {
            egui::epaint::shape_transform::adjust_colors(&mut shape, move |color| {
                if *color != Color32::TRANSPARENT {
                    *color = ink;
                }
            });
        }
        Some(shape)
    }));
}

/// The cursor beside or around the letter. The letter stays as it is.
fn outline(painter: &Painter, place: Rect, style: &Style, scale: f32) {
    let color = style.palette.cursor;
    let thin = style.thin(scale);
    let part = match style.shape {
        CursorShape::Bar if style.solid => place.with_max_x(place.left() + 2. * thin),
        CursorShape::Underline if style.solid => place.with_min_y(place.bottom() - 2. * thin),
        _ => {
            let line = Stroke::new(thin, color);
            painter.rect_stroke(place, 0, line, StrokeKind::Inside);
            return;
        }
    };
    painter.rect_filled(part, 0, color);
}

/// A line under the address that a press would open.
pub(super) fn underline(
    ui: &egui::Ui,
    rect: Rect,
    cols: usize,
    style: &Style,
    cells: Range<usize>,
) {
    let size = style.cell;
    let painter = ui.painter_at(rect);
    for row in cells.start / cols..=(cells.end - 1) / cols {
        let from = cells.start.max(row * cols) - row * cols;
        let to = cells.end.min((row + 1) * cols) - row * cols;
        let y = rect.top() + (row + 1) as f32 * size.y - 1.;
        let line = rect.left() + from as f32 * size.x..=rect.left() + to as f32 * size.x;
        painter.hline(line, y, Stroke::new(1.0_f32, style.palette.foreground));
    }
}

/// The cells of the letter at this place. A wide one takes two.
fn span(row: &[Cell], x: usize) -> Range<usize> {
    let wide = |x: usize| {
        let letter = row[x].text.chars().next();
        letter.and_then(UnicodeWidthChar::width) == Some(2)
    };
    let start = if x > 0 && row[x].text.is_empty() && wide(x - 1) {
        x - 1
    } else {
        x
    };
    let end = if wide(start) { start + 2 } else { start + 1 };
    start..end.min(row.len())
}

/// One letter that is exactly one cell wide in the terminal's own font.
fn plain(cell: &Cell) -> bool {
    matches!(cell.text.as_bytes(), [b' '..=b'~'])
}

/// Don't cache or lay out the untouched part of a wide screen. A blank
/// carrying a background or a decoration still needs painting.
fn painted_len(cells: &[Cell], marked: impl Fn(usize) -> bool) -> usize {
    let mut n = cells.len();
    while n > 0 {
        let cell = &cells[n - 1];
        if !matches!(cell.text.as_str(), "" | " ") || !cell.style.is_default() || marked(n - 1) {
            break;
        }
        n -= 1;
    }
    // Keep the second half of a wide letter, including its decorations.
    if n > 0 && n < cells.len() {
        span(cells, n - 1).end
    } else {
        n
    }
}

struct Letters<'a> {
    painter: &'a Painter,
    style: &'a Style,
    /// Added after each letter, so that it is as wide as its cell.
    spacing: f32,
    /// Puts the letters in the middle of their row.
    drop: f32,
    /// A second copy this far to the right makes bold letters.
    weight: f32,
    /// How thick the lines under and through letters are.
    line: f32,
}

impl<'a> Letters<'a> {
    fn new(ui: &egui::Ui, painter: &'a Painter, style: &'a Style) -> Self {
        let font = &style.font;
        let scale = ui.pixels_per_point();
        let (advance, height) =
            ui.fonts_mut(|fonts| (fonts.glyph_width(font, 'M'), fonts.row_height(font)));
        Self {
            painter,
            style,
            spacing: style.cell.x - advance,
            drop: ((style.cell.y - height) / 2.).round_to_pixels(scale),
            weight: (font.size * scale * 0.05).round().max(1.) / scale,
            line: style.thin(scale),
        }
    }

    fn row(
        &self,
        cells: &[Cell],
        line: &Row,
        colors: &mut Colors,
        place: impl Fn(usize, usize) -> Rect,
    ) -> (Vec<Shape>, usize) {
        let mut output = Vec::new();
        // One rectangle per run keeps even full-screen selections cheap.
        let background = |x: usize| colors.background(&cells[x], line.selected(x));
        let mut left = 0;
        while left < cells.len() {
            let color = background(left);
            let mut right = left + 1;
            while right < cells.len() && background(right) == color {
                right += 1;
            }
            if color != self.style.palette.background {
                output.push(Shape::rect_filled(place(left, right), 0, color));
            }
            left = right;
        }
        let ink_start = output.len();
        let mut foreground = |x: usize| colors.foreground(&cells[x], line.selected(x));
        let mut changes = Vec::new();
        let mut x = 0;
        while x < cells.len() {
            let (start, part) = (x, &cells[x]);
            x += 1;
            if part.text.is_empty() || part.style.has(CellStyle::HIDDEN) {
                continue;
            }
            let color = foreground(start);
            changes.clear();
            // A run of plain letters has one layout job. Resolve the color
            // once when all cells have the same ink and selection.
            if plain(part) {
                // Stable boundaries keep a change near the prompt from
                // invalidating the layout of a long, otherwise unchanged line.
                let mut ink = color;
                while !x.is_multiple_of(RUN_CELLS)
                    && let Some(next) = cells.get(x)
                    && plain(next)
                    && next.style.flags == part.style.flags
                {
                    if !line.same_ink(x - 1, x)
                        && let next_ink = foreground(x)
                        && next_ink != ink
                    {
                        changes.push((x - start, next_ink));
                        ink = next_ink;
                    }
                    x += 1;
                }
            } else {
                let mut only = part.text.chars();
                if let (Some(letter), None) = (only.next(), only.next())
                    && shapes::draw(
                        &mut output,
                        place(start, x),
                        letter,
                        color,
                        self.painter.pixels_per_point(),
                    )
                {
                    continue;
                }
            }
            let end = if plain(part) {
                x
            } else {
                span(cells, start).end
            };
            // Keep the same glyph origins across a cursor blink, even when
            // the ink changes halfway along an underline.
            if part
                .style
                .has(CellStyle::UNDERLINE | CellStyle::STRIKE | CellStyle::OVERLINE)
            {
                let (mut from, mut ink) = (start, color);
                for &(at, next) in &changes {
                    self.decorate(&mut output, place(from, start + at), part.style, ink);
                    (from, ink) = (start + at, next);
                }
                self.decorate(&mut output, place(from, end), part.style, ink);
            }
            let words = line.text(start..x).trim_end_matches(' ');
            self.draw(
                &mut output,
                place(start, end),
                part.style,
                words,
                color,
                &changes,
            );
        }
        (output, ink_start)
    }

    fn decorate(&self, output: &mut Vec<Shape>, place: Rect, look: CellStyle, color: Color32) {
        // These lines stay in the row. The font would put them below it,
        // where the next row covers them.
        for (line, top) in [
            (CellStyle::UNDERLINE, place.bottom() - self.line),
            (CellStyle::STRIKE, place.center().y),
            (CellStyle::OVERLINE, place.top()),
        ] {
            if look.has(line) {
                let top = top.round_to_pixels(self.painter.pixels_per_point());
                let line = Rect::from_x_y_ranges(place.x_range(), top..=top + self.line);
                output.push(Shape::rect_filled(line, 0, color));
            }
        }
    }

    /// `place` is all cells of these words.
    fn draw(
        &self,
        output: &mut Vec<Shape>,
        place: Rect,
        look: CellStyle,
        words: &str,
        color: Color32,
        changes: &[(usize, Color32)],
    ) {
        if words.is_empty() {
            return;
        }
        let font = self.style.font.clone();
        let mut job = egui::text::LayoutJob::simple(words.to_owned(), font, color, f32::INFINITY);
        let format = &mut job.sections[0].format;
        format.extra_letter_spacing = self.spacing;
        format.italics = look.has(CellStyle::ITALIC);
        // A changing ink color needn't split a run into lots of little text
        // shapes. Each section starts a new sequence of letter spacing.
        for &(start, color) in changes {
            if start >= words.len() {
                break;
            }
            let previous = job.sections.last_mut().unwrap();
            let mut next = previous.clone();
            previous.byte_range.end = start;
            next.byte_range.start = start;
            next.leading_space = self.spacing;
            next.format.color = color;
            job.sections.push(next);
        }
        let at = place.min + Vec2::new(0., self.drop);
        let galley = self.painter.layout_job(job);
        // The embedded face has one weight. The advance stays the same.
        if look.has(CellStyle::BOLD) {
            let beside = at + Vec2::new(self.weight, 0.);
            output.push(Shape::galley(beside, galley.clone(), color));
        }
        output.push(Shape::galley(at, galley, color));
    }
}
