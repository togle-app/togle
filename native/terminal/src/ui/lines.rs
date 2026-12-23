//! Words in lines taller than their font. egui leaves the spare height below
//! the words. The design splits it evenly, and smaller words share the
//! baseline of the others.
use egui::{
    Align, Color32, FontId, Galley, Id, Label, Pos2, Rangef, Rect, Response, Sense, Stroke, Ui,
    Vec2, WidgetInfo, WidgetType,
    emath::GuiRounding as _,
    epaint::text::Row,
    text::{LayoutJob, TextFormat},
    text_selection::LabelSelectionState,
    vec2,
};
use std::{ops::Range, sync::Arc};

/// Every format of one passage starts at the top of its line, so
/// [`Lines::place`] knows how far to move it.
pub(crate) fn format(font: FontId, color: Color32, line: f32) -> TextFormat {
    TextFormat {
        font_id: font,
        color,
        line_height: Some(line),
        valign: Align::TOP,
        ..Default::default()
    }
}

/// Words with a place in the layout that are not painted yet.
pub(crate) struct Lines {
    pub pos: Pos2,
    pub galley: Arc<Galley>,
    pub response: Response,
    base: Metrics,
}

impl Lines {
    /// `base` is the font that sits in the middle of a line.
    pub fn place(ui: &mut Ui, label: Label, base: &FontId) -> Self {
        let (pos, galley, response) = label.layout_in_ui(ui);
        response
            .widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), galley.text()));
        let base = Metrics::of(ui, base);
        Self {
            pos,
            galley: base.settle(ui, pos, galley),
            response,
            base,
        }
    }

    /// Where the words of one line stand.
    pub fn baseline(&self, line: usize) -> f32 {
        let row = &self.galley.rows[line];
        self.pos.y + row.pos.y + self.base.baseline(row.height())
    }

    /// The place of the words between two edges, without the spare height of
    /// their line.
    pub fn words(&self, line: usize, between: Rangef) -> Option<Rect> {
        let row = &self.galley.rows[line];
        let origin = self.pos + row.pos.to_vec2();
        let glyph = row
            .glyphs
            .iter()
            .find(|glyph| origin.x + glyph.pos.x >= between.min)?;
        let top = origin.y + glyph.pos.y - glyph.font_ascent;
        Some(Rect::from_x_y_ranges(
            between,
            top..=top + glyph.font_height,
        ))
    }

    pub fn visible(&self, ui: &Ui) -> bool {
        ui.is_rect_visible(self.response.rect)
    }

    /// Paints the words. Someone can select and copy them.
    pub fn paint(self, ui: &Ui) -> Response {
        if self.visible(ui) {
            LabelSelectionState::label_text_selection(
                ui,
                &self.response,
                self.pos,
                self.galley,
                ui.visuals().text_color(),
                Stroke::NONE,
            );
        }
        self.response
    }
}

/// Wrapped words of one style.
pub fn paragraph(
    ui: &mut Ui,
    text: impl Into<String>,
    font: FontId,
    color: Color32,
    line: f32,
) -> Response {
    let job = LayoutJob::single_section(text.into(), format(font.clone(), color, line));
    let label = Label::new(job).wrap().selectable(true);
    Lines::place(ui, label, &font).paint(ui)
}

/// Wrapped words of one style that a row paints itself, once its height is
/// known.
pub(crate) struct Passage {
    galley: Arc<Galley>,
    font: FontId,
    color: Color32,
}

impl Passage {
    pub fn new(
        ui: &Ui,
        text: impl Into<String>,
        font: FontId,
        color: Color32,
        line: f32,
        width: f32,
    ) -> Self {
        Self::clamped(ui, text, font, color, line, width, usize::MAX)
    }

    /// Ends with an ellipsis when the words need more lines than `most`.
    pub fn clamped(
        ui: &Ui,
        text: impl Into<String>,
        font: FontId,
        color: Color32,
        line: f32,
        width: f32,
        most: usize,
    ) -> Self {
        let mut job = LayoutJob::single_section(text.into(), format(font.clone(), color, line));
        job.wrap.max_width = width.max(1.);
        job.wrap.max_rows = most;
        // One line shows as much as it can, also of a long address.
        job.wrap.break_anywhere = most == 1;
        Self::styled(ui, job, font, color)
    }

    /// Words of several styles. `base` is the font that sits in the middle.
    pub fn styled(ui: &Ui, job: LayoutJob, base: FontId, color: Color32) -> Self {
        Self {
            galley: ui.painter().layout_job(job),
            font: base,
            color,
        }
    }

    /// The color of words that were laid out with `Color32::PLACEHOLDER`.
    pub fn tinted(self, color: Color32) -> Self {
        Self { color, ..self }
    }

    pub fn width(&self) -> f32 {
        self.galley.size().x
    }

    pub fn height(&self) -> f32 {
        self.galley.size().y
    }

    /// Where the last line ends, at the middle of its height.
    pub fn end(&self) -> Vec2 {
        self.galley.rows.last().map_or(Vec2::ZERO, |row| {
            let place = row.rect();
            vec2(place.right(), place.center().y)
        })
    }

    pub fn paint(self, ui: &Ui, pos: Pos2) {
        let font = self.font.clone();
        self.paint_on(ui, pos, &font);
    }

    /// Paints the words on the baseline of `base` in the same line.
    pub fn paint_on(self, ui: &Ui, pos: Pos2, base: &FontId) {
        let words = settle(ui, pos, self.galley, base);
        ui.painter().galley(pos, words, self.color);
    }

    /// Paints the words, which a screen reader can also read on their own.
    pub fn show(self, ui: &Ui, pos: Pos2, id: Id) {
        let place = Rect::from_min_size(pos, self.galley.size());
        let response = ui.interact(place, id, Sense::hover());
        response.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), self.galley.text())
        });
        self.paint(ui, pos);
    }
}

/// Puts words that are painted by hand in the middle of their lines.
pub(crate) fn settle(ui: &Ui, pos: Pos2, galley: Arc<Galley>, base: &FontId) -> Arc<Galley> {
    Metrics::of(ui, base).settle(ui, pos, galley)
}

#[derive(Clone, Copy)]
struct Metrics {
    height: f32,
    ascent: f32,
}

impl Metrics {
    fn of(ui: &Ui, font: &FontId) -> Self {
        let sample = ui
            .painter()
            .layout_no_wrap("x".into(), font.clone(), Color32::PLACEHOLDER);
        let glyph = sample.rows.first().and_then(|row| row.glyphs.first());
        Self {
            height: glyph.map_or(font.size, |glyph| glyph.font_height),
            ascent: glyph.map_or(font.size, |glyph| glyph.font_ascent),
        }
    }

    /// The baseline that centers this font in a line of `height`.
    fn baseline(self, height: f32) -> f32 {
        (height - self.height) / 2. + self.ascent
    }

    /// Moves the words of every line on screen onto its baseline. The other
    /// lines stay as they are, so a long reply costs nothing.
    fn settle(self, ui: &Ui, pos: Pos2, mut galley: Arc<Galley>) -> Arc<Galley> {
        let view = ui.clip_rect().y_range();
        let shown = |row: Rect| view.intersects(row.translate(pos.to_vec2()).y_range());
        if !shown(galley.rect) {
            return galley;
        }
        let scale = ui.pixels_per_point();
        let own = Arc::make_mut(&mut galley);
        for placed in &mut own.rows {
            if !shown(placed.rect()) {
                continue;
            }
            let baseline = self.baseline(placed.height()).round_to_pixels(scale);
            let Row {
                glyphs, visuals, ..
            } = Arc::make_mut(&mut placed.row);
            for glyph in glyphs {
                let down = baseline - glyph.pos.y;
                glyph.pos.y += down;
                if !glyph.uv_rect.is_nothing() {
                    let corner = glyph.first_vertex as usize;
                    for vertex in &mut visuals.mesh.vertices[corner..corner + 4] {
                        vertex.pos.y += down;
                    }
                }
            }
            visuals.mesh_bounds = visuals.mesh.calc_bounds();
            own.mesh_bounds |= visuals.mesh_bounds.translate(placed.pos.to_vec2());
        }
        galley
    }
}

/// Visits the part of every line that a range of characters covers. The
/// ranges are in order and never overlap.
pub(crate) fn spans(
    pos: Pos2,
    galley: &Galley,
    ranges: impl IntoIterator<Item = Range<usize>>,
    mut visit: impl FnMut(usize, usize, Rect),
) {
    let mut ranges = ranges.into_iter().enumerate().peekable();
    let mut start = 0;
    for (line, row) in galley.rows.iter().enumerate() {
        let end = start + row.char_count_excluding_newline();
        while let Some((index, range)) = ranges.peek() {
            if range.start >= end {
                break;
            }
            if range.end > start {
                let first = &row.glyphs[range.start.saturating_sub(start)];
                let last = &row.glyphs[range.end.min(end) - start - 1];
                let origin = pos + row.pos.to_vec2();
                let rect = Rect::from_min_max(
                    origin + vec2(first.pos.x, 0.),
                    origin + vec2(last.max_x(), row.height()),
                );
                if rect.is_positive() {
                    visit(*index, line, rect);
                }
            }
            if range.end > end {
                break;
            }
            ranges.next();
        }
        start += row.char_count_including_newline();
    }
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;

    fn draw(contents: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let mut contents = contents;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, &mut contents);
        });
    }

    #[test]
    fn words_sit_in_the_middle_of_a_tall_line() {
        draw(|ui| {
            let font = FontId::proportional(14.);
            let job = LayoutJob::single_section(
                "First line\nSecond line".into(),
                format(font.clone(), Color32::BLACK, 30.),
            );
            let lines = Lines::place(ui, Label::new(job).wrap(), &font);
            for row in &lines.galley.rows {
                let glyph = &row.glyphs[0];
                let above = glyph.pos.y - glyph.font_ascent;
                let below = row.height() - above - glyph.font_height;
                assert!((above - below).abs() <= 1., "{above} above, {below} below");
                assert!(above > 5.);
                let ink = row.visuals.mesh.vertices[glyph.first_vertex as usize].pos.y;
                assert!((ink - glyph.pos.y - glyph.uv_rect.offset.y).abs() <= 1.);
            }
        });
    }

    #[test]
    fn smaller_words_share_the_baseline() {
        draw(|ui| {
            let base = FontId::proportional(14.);
            let mut job = LayoutJob::default();
            job.append("Run ", 0., format(base.clone(), Color32::BLACK, 22.));
            job.append(
                "cargo",
                4.,
                format(FontId::monospace(11.), Color32::BLACK, 22.),
            );
            let lines = Lines::place(ui, Label::new(job).wrap(), &base);
            let glyphs = &lines.galley.rows[0].glyphs;
            let (first, last) = (glyphs[0].pos.y, glyphs[glyphs.len() - 1].pos.y);
            assert!((first - last).abs() <= 1., "{first} and {last}");
        });
    }

    #[test]
    fn a_range_covers_only_its_own_characters_on_every_line() {
        draw(|ui| {
            let text = "ab cd\nef gh";
            let font = FontId::monospace(12.);
            let galley = ui
                .painter()
                .layout_no_wrap(text.into(), font, Color32::BLACK);
            let mut found = Vec::new();
            spans(Pos2::ZERO, &galley, [3..5, 6..11], |index, line, rect| {
                let words: String = galley.rows[line]
                    .glyphs
                    .iter()
                    .filter(|glyph| rect.x_range().contains(glyph.pos.x + 1.))
                    .map(|glyph| glyph.chr)
                    .collect();
                found.push((index, line, words));
            });
            assert_eq!(found, [(0, 0, "cd".into()), (1, 1, "ef gh".into())]);
        });
    }
}
