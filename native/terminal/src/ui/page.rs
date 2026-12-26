//! What some pages still share from before the design: words, a field,
//! buttons and the frame with Back. The phone and the desktop have sizes of
//! their own. New pages take their parts from [`crate::view`].
use super::{Density, lines::Passage, paragraph, phone_gutter};
use crate::theme::{Palette, bold, display, palette, semibold};
use egui::{
    Color32, FontId, Id, Rect, Response, ScrollArea, Sense, Shape, Stroke, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};

mod action;
mod field;
pub use action::{ButtonStyle, SmallStyle, actions, button};
pub(crate) use action::{Compact, Face};
pub use field::Field;

/// One style of words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    Heading,
    /// The name of a card.
    Title,
    Note,
    Problem,
}

impl Words {
    fn style(self, density: Density, colors: &Palette) -> (FontId, Color32, f32) {
        let touch = density == Density::Touch;
        let plain = FontId::proportional;
        match (self, touch) {
            (Self::Heading, false) => (display(18.), colors.ink, 22.),
            (Self::Heading, true) => (display(19.), colors.ink, 22.4),
            (Self::Title, false) => (semibold(13.), colors.ink, 19.),
            (Self::Title, true) => (semibold(15.), colors.ink, 20.),
            (Self::Note, false) => (plain(12.5), colors.muted, 18.5),
            (Self::Note, true) => (plain(13.), colors.muted, 20.),
            (Self::Problem, _) => (plain(13.), colors.danger, 19.),
        }
    }

    /// How wide these words are on one line.
    pub(super) fn width(self, ui: &Ui, density: Density, text: &str) -> f32 {
        let (font, color, _) = self.style(density, palette(ui.visuals()));
        let words = ui.painter().layout_no_wrap(text.to_owned(), font, color);
        words.size().x
    }

    pub fn show(self, ui: &mut Ui, density: Density, text: impl Into<String>) -> Response {
        let (font, color, line) = self.style(density, palette(ui.visuals()));
        paragraph(ui, text, font, color, line)
    }
}

/// A page with Back at its top. The rest scrolls below it.
pub struct Page<'a> {
    pub density: Density,
    /// Every page keeps its own scroll position.
    pub id: Id,
    /// What a screen reader says for Back.
    pub back: &'a str,
    /// Back waits while a change is being saved.
    pub locked: bool,
    pub busy: bool,
}

impl Page<'_> {
    /// Returns whether someone pressed Back, and what the content returned.
    pub fn show<R>(self, ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> (bool, R) {
        let density = self.density;
        let (gap, end) = match density {
            Density::Desktop => (12., 40.),
            Density::Touch => (10., 24.),
        };
        let back = ui
            .scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                column(ui, density, |ui| self.top(ui))
            })
            .inner;
        let output = ScrollArea::vertical()
            .id_salt(self.id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                column(ui, density, |ui| {
                    ui.spacing_mut().item_spacing = vec2(8., gap);
                    ui.set_min_width(ui.available_width());
                    let inner = content(ui);
                    ui.add_space(end);
                    inner
                })
            });
        (back, output.inner)
    }

    fn top(&self, ui: &mut Ui) -> bool {
        let colors = palette(ui.visuals());
        let (above, height, below, font, arrow) = match self.density {
            Density::Desktop => (10., 22., 13., FontId::proportional(12.), 9.),
            Density::Touch => (4., 44., 2., bold(14.), 12.),
        };
        ui.add_space(above);
        let words = Passage::new(ui, "Back", font, colors.accent, 19., f32::INFINITY);
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let place = Rect::from_min_size(row.min, vec2(arrow + 6. + words.width() + 6., height));
        let mut link = ui.new_child(UiBuilder::new().max_rect(place).id_salt("back"));
        if self.locked {
            link.disable();
        }
        let id = link.id().with("back");
        let response = link.interact(place, id, Sense::click());
        response
            .widget_info(|| WidgetInfo::labeled(WidgetType::Button, link.is_enabled(), self.back));
        let middle = place.center().y;
        let from = pos2(place.left(), middle);
        let stroke = Stroke::new(1.5_f32, colors.accent);
        let head = arrow * 0.42;
        link.painter()
            .line_segment([from, from + vec2(arrow, 0.)], stroke);
        let tip = vec![from + vec2(head, -head), from, from + vec2(head, head)];
        link.painter().add(Shape::line(tip, stroke));
        let start = pos2(place.left() + arrow + 6., middle - words.height() / 2.);
        let under = words.width();
        words.paint(&link, start);
        if response.has_focus() || (response.hovered() && self.density == Density::Desktop) {
            let line = start.x..=start.x + under;
            link.painter()
                .hline(line, middle + 8., Stroke::new(1_f32, colors.accent));
        }
        if self.busy {
            let side = 14.;
            let spot = Rect::from_center_size(pos2(row.right() - side, middle), vec2(side, side));
            egui::Spinner::new().size(side).paint_at(ui, spot);
        }
        ui.add_space(below);
        super::arrow_back(&link, self.density, response).clicked()
    }
}

/// A long line is hard to read, so a page stays in the middle of a wide
/// window.
fn column<R>(ui: &mut Ui, density: Density, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (side, most) = match density {
        Density::Desktop => (12., 656.),
        Density::Touch => (phone_gutter(ui.ctx()), 660.),
    };
    let space = ui.available_rect_before_wrap();
    let width = (space.width() - 2. * side).clamp(1., most);
    let left = space.left() + ((space.width() - width) / 2.).floor();
    let place = Rect::from_min_size(pos2(left, space.top()), vec2(width, space.height()));
    ui.scope_builder(UiBuilder::new().max_rect(place), add)
        .inner
}

/// Scrolls a part into view when it appears.
pub fn reveal(ui: &Ui, id: Id, place: Rect) {
    let pass = ui.ctx().cumulative_pass_nr();
    let seen: Option<u64> = ui.data(|data| data.get_temp(id));
    ui.data_mut(|data| data.insert_temp(id, pass));
    if seen.is_none_or(|seen| seen + 1 < pass) {
        ui.scroll_to_rect(place, None);
    }
}

#[cfg(test)]
mod tests;
