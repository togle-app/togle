//! Paint the same fixed cells for desktop, touch and paired views.
use super::colors::Colors;
use crate::{Cell, Frame};
use egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, Vec2};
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
        for (x, part) in row.iter().enumerate() {
            if part.text.is_empty() || part.style.has(CellStyle::HIDDEN) {
                continue;
            }
            let color = palette.foreground(part, selected(x, y, part.selected));
            glyph(&painter, position(x, y), part, font, size, color);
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

fn glyph(painter: &Painter, pos: Pos2, part: &Cell, font: &FontId, size: Vec2, color: Color32) {
    let style = part.style;
    if style.flags & !(CellStyle::INVERSE | CellStyle::FAINT) == 0 {
        painter.text(pos, egui::Align2::LEFT_TOP, &part.text, font.clone(), color);
        return;
    }
    let mut job =
        egui::text::LayoutJob::simple(part.text.clone(), font.clone(), color, f32::INFINITY);
    let format = &mut job.sections[0].format;
    format.italics = style.has(CellStyle::ITALIC);
    if style.has(CellStyle::STRIKE) {
        format.strikethrough = Stroke::new(1.0_f32, color);
    }
    if style.has(CellStyle::UNDERLINE) {
        format.underline = Stroke::new(1.0_f32, color);
    }
    if style.has(CellStyle::OVERLINE) {
        painter.hline(pos.x..=pos.x + size.x, pos.y, Stroke::new(1.0_f32, color));
    }
    let galley = painter.layout_job(job);
    // Keep the same fixed advance when synthesizing weight for the
    // embedded monospace face, including on high-density screens.
    if style.has(CellStyle::BOLD) {
        painter.galley(pos + Vec2::new(0.6, 0.0), galley.clone(), color);
    }
    painter.galley(pos, galley, color);
}
