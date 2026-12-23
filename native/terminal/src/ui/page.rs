//! The parts that Togle's pages share: words, cards, rows, fields and
//! buttons. The phone has the sizes of `mobile/src/geni/Common.tsx` and the
//! desktop those of `src/renderer/src/geni/geni.css`.
use super::{Density, lines::Passage, paragraph, phone_gutter};
use crate::theme::{Palette, bold, display, palette, semibold};
use egui::{
    Color32, FontId, Frame, Id, Margin, Rect, Response, ScrollArea, Sense, Shape, Stroke,
    TopBottomPanel, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};

mod action;
mod field;
mod row;
mod setting;
pub use action::{ButtonStyle, Confirm, SmallStyle, actions, button, halves, small_button};
pub(crate) use action::{Compact, Face, with_buttons};
pub use field::{Field, Select, forget};
pub use row::{Item, Toggle, segments};
pub use setting::Setting;

/// One style of words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    Heading,
    /// The name of a card.
    Title,
    Body,
    Note,
    Small,
    Problem,
}

impl Words {
    fn style(self, density: Density, colors: &Palette) -> (FontId, Color32, f32) {
        let touch = density == Density::Touch;
        let plain = FontId::proportional;
        match (self, touch) {
            (Self::Heading, false) => (display(18.), colors.ink, 22.),
            (Self::Heading, true) => (display(20.), colors.ink, 24.),
            (Self::Title, false) => (semibold(13.), colors.ink, 19.),
            (Self::Title, true) => (semibold(15.), colors.ink, 20.),
            (Self::Body, false) => (plain(13.), colors.ink, 19.),
            (Self::Body, true) => (plain(15.), colors.ink, 22.),
            (Self::Note, false) => (plain(12.5), colors.muted, 18.5),
            (Self::Note, true) => (plain(13.), colors.muted, 20.),
            (Self::Small, _) => (plain(12.), colors.muted, 17.),
            (Self::Problem, _) => (plain(13.), colors.danger, 19.),
        }
    }

    pub fn show(self, ui: &mut Ui, density: Density, text: impl Into<String>) -> Response {
        let (font, color, line) = self.style(density, palette(ui.visuals()));
        paragraph(ui, text, font, color, line)
    }

    fn passage(self, ui: &Ui, density: Density, text: &str, width: f32) -> Passage {
        let (font, color, line) = self.style(density, palette(ui.visuals()));
        Passage::new(ui, text, font, color, line, width)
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

/// Actions that stay below a page while it scrolls. Draw them first.
pub fn sticky<R>(ui: &mut Ui, density: Density, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let line = Stroke::new(1_f32, palette(ui.visuals()).line);
    TopBottomPanel::bottom(id)
        .frame(Frame::NONE)
        .show_separator_line(false)
        .default_height(64.)
        .min_height(0.)
        .show_inside(ui, |ui| {
            column(ui, density, |ui| {
                let top = ui.max_rect();
                ui.painter().hline(top.x_range(), top.top() + 0.5, line);
                ui.add_space(12.);
                ui.spacing_mut().item_spacing.y = 6.;
                let inner = add(ui);
                ui.add_space(12.);
                inner
            })
        })
        .inner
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

/// The name of a page and, beside it, what it can add.
pub fn heading(ui: &mut Ui, density: Density, text: &str, add: Option<(&str, bool)>) -> bool {
    let face = add.map(|(label, enabled)| (action::Face::add(ui, density, label, true), enabled));
    beside(ui, density, Words::Heading, text, 0., face)
}

/// The name of a part of a page.
pub fn section(ui: &mut Ui, density: Density, text: &str, add: Option<(&str, bool)>) -> bool {
    let face = add.map(|(label, enabled)| (action::Face::add(ui, density, label, false), enabled));
    match density {
        Density::Touch => beside(ui, density, Words::Title, text, 0., face),
        Density::Desktop => {
            // The words are as quiet as a note and as heavy as a title.
            let (font, line) = (semibold(12.), 17.);
            let color = palette(ui.visuals()).muted;
            let room =
                ui.available_width() - face.as_ref().map_or(0., |(face, _)| face.size.x + 8.);
            let words = Passage::new(ui, text, font, color, line, room);
            pressed(aside(ui, words, 23., face))
        }
    }
}

/// Words and one small action at the end of the same row.
pub fn line(
    ui: &mut Ui,
    density: Density,
    (words, text): (Words, &str),
    action: Option<(&str, SmallStyle, bool)>,
) -> bool {
    let face = action
        .map(|(label, style, enabled)| (action::Face::small(ui, density, label, style), enabled));
    beside(ui, density, words, text, 0., face)
}

fn beside(
    ui: &mut Ui,
    density: Density,
    words: Words,
    text: &str,
    least: f32,
    face: Option<(action::Face, bool)>,
) -> bool {
    let room = ui.available_width() - face.as_ref().map_or(0., |(face, _)| face.size.x + 9.);
    let words = words.passage(ui, density, text, room);
    pressed(aside(ui, words, least, face))
}

fn pressed(action: Option<Response>) -> bool {
    action.is_some_and(|action| action.clicked())
}

/// Words at the left and one action at the right of the same row.
fn aside(
    ui: &mut Ui,
    words: Passage,
    least: f32,
    face: Option<(action::Face, bool)>,
) -> Option<Response> {
    let tall = face.as_ref().map_or(0., |(face, _)| face.size.y);
    let size = vec2(ui.available_width(), words.height().max(tall).max(least));
    let (id, row) = ui.allocate_space(size);
    let start = pos2(row.left(), row.center().y - words.height() / 2.);
    words.show(ui, start, id.with("words"));
    let (face, enabled) = face?;
    let corner = pos2(row.right() - face.size.x, row.center().y - face.size.y / 2.);
    let place = Rect::from_min_size(corner, face.size);
    Some(face.place(ui, id.with("action"), place, enabled))
}

/// What a screen reader says after the name of a control.
#[cfg_attr(not(feature = "terminal-accessibility"), allow(unused_variables))]
fn describe(ui: &Ui, control: Id, words: &str) {
    #[cfg(feature = "terminal-accessibility")]
    if !words.is_empty() {
        ui.ctx()
            .accesskit_node_builder(control, |node| node.set_description(words));
    }
}

/// A border around things that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    /// Words and their actions.
    Plain,
    /// The same for what matters now: tinted on the phone, with a line at
    /// its left on the desktop.
    Marked,
    /// Rows that each answer a press.
    Rows,
}

impl Card {
    pub fn show<R>(self, ui: &mut Ui, density: Density, add: impl FnOnce(&mut Ui) -> R) -> R {
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        if self == Self::Marked && !touch {
            return marked(ui, add);
        }
        let (radius, margin, gap) = match (touch, self) {
            (true, _) => (14, 14, 10.),
            (false, Self::Rows) => (10, 3, 0.),
            (false, _) => (11, 12, 8.),
        };
        let fill = if self == Self::Marked {
            colors.accent_soft
        } else {
            colors.surface
        };
        Frame::NONE
            .fill(fill)
            .stroke(Stroke::new(1_f32, colors.line))
            .corner_radius(radius)
            .inner_margin(Margin::same(margin))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8., gap);
                add(ui)
            })
            .inner
    }
}

/// Scrolls a part into view when it appears.
fn reveal(ui: &Ui, id: Id, place: Rect) {
    let pass = ui.ctx().cumulative_pass_nr();
    let seen: Option<u64> = ui.data(|data| data.get_temp(id));
    ui.data_mut(|data| data.insert_temp(id, pass));
    if seen.is_none_or(|seen| seen + 1 < pass) {
        ui.scroll_to_rect(place, None);
    }
}

fn marked<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let margin = Margin {
        left: 14,
        ..Margin::ZERO
    };
    let output = Frame::NONE.inner_margin(margin).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(8., 5.);
        add(ui)
    });
    let place = output.response.rect;
    let line = Stroke::new(2_f32, palette(ui.visuals()).accent);
    ui.painter().vline(place.left() + 1., place.y_range(), line);
    output.inner
}

/// A short remark in its own color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    /// Fills a place that has nothing to show yet.
    Empty,
    Note,
    Warning,
}

impl Tip {
    pub fn show(self, ui: &mut Ui, density: Density, text: impl Into<String>) {
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        if self == Self::Empty && !touch {
            Words::Note.show(ui, density, text);
            return;
        }
        let (fill, ink) = match (self, touch) {
            (Self::Warning, true) => (colors.wait_soft, colors.wait),
            (_, true) => (colors.raised, colors.muted),
            _ => (colors.accent_soft, colors.ink),
        };
        let (size, line, radius, margin) = if touch {
            (13., 20., 10, Margin::same(11))
        } else {
            (12., 17.5, 8, Margin::symmetric(12, 10))
        };
        Frame::NONE
            .fill(fill)
            .corner_radius(radius)
            .inner_margin(margin)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                paragraph(ui, text, FontId::proportional(size), ink, line);
            });
    }
}

#[cfg(test)]
mod tests;
