//! Paint the same fixed cells for desktop, touch and paired views.
use super::colors::Colors;
use crate::{Cell, Frame};
use egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
use std::{borrow::Cow, ops::Range};
use togle_session::CellStyle;

pub(super) fn grid(
    ui: &egui::Ui,
    rect: Rect,
    frame: &Frame,
    font: &FontId,
    size: Vec2,
    selected: impl Fn(usize, usize, bool) -> bool,
) {
    let painter = ui.painter_at(rect);
    let advance = ui.fonts_mut(|fonts| fonts.glyph_width(font, 'M'));
    let spacing = if advance - size.x > 0.05 {
        size.x - advance
    } else {
        0.
    };
    let mut palette = Colors::new(ui.visuals().dark_mode);
    painter.rect_filled(rect, 0.0, palette.background);
    let position = |x: usize, y: usize| rect.min + egui::vec2(x as f32 * size.x, y as f32 * size.y);
    for (y, row) in frame.rows.iter().enumerate() {
        if position(0, y).y > painter.clip_rect().bottom()
            || position(0, y + 1).y < painter.clip_rect().top()
        {
            continue;
        }
        // One rectangle per run keeps even full-screen selections cheap.
        let background = |x: usize| palette.background(&row[x], selected(x, y, row[x].selected));
        let mut left = 0;
        while left < row.len() {
            let color = background(left);
            let mut right = left + 1;
            while right < row.len() && background(right) == color {
                right += 1;
            }
            if color != palette.background {
                painter.rect_filled(
                    Rect::from_min_max(position(left, y), position(right, y + 1)),
                    0.0,
                    color,
                );
            }
            left = right;
        }
        let mut x = 0;
        while x < row.len() {
            let (start, part) = (x, &row[x]);
            x += 1;
            if part.text.is_empty() || part.style.has(CellStyle::HIDDEN) {
                continue;
            }
            let color = palette.foreground(part, selected(start, y, part.selected));
            let mut words = Cow::Borrowed(part.text.as_str());
            // Plain letters of one look are one piece. A large screen would
            // otherwise lay out thousands of them for each picture.
            while plain(part)
                && let Some(next) = row.get(x)
                && plain(next)
                && next.style == part.style
                && palette.foreground(next, selected(x, y, next.selected)) == color
            {
                words.to_mut().push_str(&next.text);
                x += 1;
            }
            glyph(
                &painter,
                position(start, y),
                (part.style, &words, spacing),
                font,
                size,
                color,
            );
        }
    }
    if let Some((x, y)) = frame.cursor {
        let base = position(x.into(), y.into()) + Vec2::new(0.0, size.y - 2.0);
        painter.rect_filled(
            Rect::from_min_size(base, Vec2::new(size.x, 2.0)),
            0.0,
            palette.cursor,
        );
    }
}

/// A line under the address that a press would open.
pub(super) fn underline(ui: &egui::Ui, rect: Rect, cols: usize, size: Vec2, cells: Range<usize>) {
    let color = Colors::new(ui.visuals().dark_mode).cursor;
    let painter = ui.painter_at(rect);
    for row in cells.start / cols..=(cells.end - 1) / cols {
        let from = cells.start.max(row * cols) - row * cols;
        let to = cells.end.min((row + 1) * cols) - row * cols;
        let y = rect.top() + (row + 1) as f32 * size.y - 1.;
        let line = rect.left() + from as f32 * size.x..=rect.left() + to as f32 * size.x;
        painter.hline(line, y, Stroke::new(1.0_f32, color));
    }
}

/// One letter that is exactly one cell wide in the terminal's own font.
fn plain(cell: &Cell) -> bool {
    matches!(cell.text.as_bytes(), [b' '..=b'~'])
}

fn glyph(
    painter: &Painter,
    pos: Pos2,
    (style, words, spacing): (CellStyle, &str, f32),
    font: &FontId,
    size: Vec2,
    color: Color32,
) {
    if spacing == 0. && style.flags & !(CellStyle::INVERSE | CellStyle::FAINT) == 0 {
        painter.text(pos, egui::Align2::LEFT_TOP, words, font.clone(), color);
        return;
    }
    let mut job =
        egui::text::LayoutJob::simple(words.to_owned(), font.clone(), color, f32::INFINITY);
    let format = &mut job.sections[0].format;
    format.extra_letter_spacing = spacing;
    format.italics = style.has(CellStyle::ITALIC);
    if style.has(CellStyle::STRIKE) {
        format.strikethrough = Stroke::new(1.0_f32, color);
    }
    if style.has(CellStyle::UNDERLINE) {
        format.underline = Stroke::new(1.0_f32, color);
    }
    if style.has(CellStyle::OVERLINE) {
        let width = size.x * words.chars().count() as f32;
        painter.hline(pos.x..=pos.x + width, pos.y, Stroke::new(1.0_f32, color));
    }
    let galley = painter.layout_job(job);
    // Keep the same fixed advance when synthesizing weight for the
    // embedded monospace face, including on high-density screens.
    if style.has(CellStyle::BOLD) {
        painter.galley(pos + Vec2::new(0.6, 0.0), galley.clone(), color);
    }
    painter.galley(pos, galley, color);
}
