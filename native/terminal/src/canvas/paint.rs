//! Paint the same fixed cells for desktop, touch and paired views.
use super::{colors::Colors, shapes};
use crate::{Cell, Frame, terminal_look::Palette};
use egui::{Color32, FontId, Painter, Rect, Stroke, StrokeKind, Vec2, emath::GuiRounding as _};
use std::{borrow::Cow, ops::Range};
use togle_session::{CellStyle, CursorShape};
use unicode_width::UnicodeWidthChar;

/// How the letters and the cursor look on this screen.
pub(super) struct Style {
    pub palette: &'static Palette,
    pub font: FontId,
    pub cell: Vec2,
    pub shape: CursorShape,
    /// The keys go here. Elsewhere the cursor is only an outline.
    pub solid: bool,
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
    style: &Style,
    selected: impl Fn(usize, usize, bool) -> bool,
) {
    let painter = ui.painter_at(rect);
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
    let cursor = frame.cursor.and_then(|(x, y)| {
        let (x, y) = (usize::from(x), usize::from(y));
        let row = frame.rows.get(y).filter(|row| x < row.len())?;
        Some((span(row, x), y))
    });
    let filled = style.solid && style.shape == CursorShape::Block;
    let on_cursor = |x: usize, y: usize| {
        filled && matches!(&cursor, Some((span, row)) if *row == y && span.contains(&x))
    };
    for (y, row) in frame.rows.iter().enumerate() {
        if position(0, y).y > painter.clip_rect().bottom()
            || position(0, y + 1).y < painter.clip_rect().top()
        {
            continue;
        }
        // One rectangle per run keeps even full-screen selections cheap.
        let background = |x: usize| {
            if on_cursor(x, y) {
                style.palette.cursor
            } else {
                colors.background(&row[x], selected(x, y, row[x].selected))
            }
        };
        let mut left = 0;
        while left < row.len() {
            let color = background(left);
            let mut right = left + 1;
            while right < row.len() && background(right) == color {
                right += 1;
            }
            if color != style.palette.background {
                let run = Rect::from_min_max(position(left, y), position(right, y + 1));
                painter.rect_filled(run, 0.0, color);
            }
            left = right;
        }
        let mut foreground = |x: usize| {
            if on_cursor(x, y) {
                colors.on_cursor()
            } else {
                colors.foreground(&row[x], selected(x, y, row[x].selected))
            }
        };
        let mut x = 0;
        while x < row.len() {
            let (start, part) = (x, &row[x]);
            x += 1;
            if part.text.is_empty() || part.style.has(CellStyle::HIDDEN) {
                continue;
            }
            let color = foreground(start);
            let mut words = Cow::Borrowed(part.text.as_str());
            // Plain letters of one look are one piece. A large screen would
            // otherwise lay out thousands of them for each picture.
            while plain(part)
                && let Some(next) = row.get(x)
                && plain(next)
                && next.style == part.style
                && foreground(x) == color
            {
                words.to_mut().push_str(&next.text);
                x += 1;
            }
            let mut only = part.text.chars();
            if let (Some(letter), None) = (only.next(), only.next()) {
                let cell = Rect::from_min_max(position(start, y), position(start + 1, y + 1));
                if shapes::draw(&painter, cell, letter, color, scale) {
                    continue;
                }
            }
            let end = span(row, start).end.max(x);
            let place = Rect::from_min_max(position(start, y), position(end, y + 1));
            letters.draw(place, part.style, &words, color);
        }
    }
    if let Some((span, y)) = cursor
        && !filled
    {
        let place = Rect::from_min_max(position(span.start, y), position(span.end, y + 1));
        outline(&painter, place, style, scale);
    }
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

    /// `place` is all cells of these words.
    fn draw(&self, place: Rect, look: CellStyle, words: &str, color: Color32) {
        let font = self.style.font.clone();
        let mut job = egui::text::LayoutJob::simple(words.to_owned(), font, color, f32::INFINITY);
        let format = &mut job.sections[0].format;
        format.extra_letter_spacing = self.spacing;
        format.italics = look.has(CellStyle::ITALIC);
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
                self.painter.rect_filled(line, 0, color);
            }
        }
        let at = place.min + Vec2::new(0., self.drop);
        let galley = self.painter.layout_job(job);
        // The embedded face has one weight. The advance stays the same.
        if look.has(CellStyle::BOLD) {
            let beside = at + Vec2::new(self.weight, 0.);
            self.painter.galley(beside, galley.clone(), color);
        }
        self.painter.galley(at, galley, color);
    }
}
