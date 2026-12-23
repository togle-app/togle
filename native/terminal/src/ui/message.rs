//! Message cards and actions that Ask Geni and Inbox share.
use super::{Density, Icon, glyph::Glyph};
use crate::theme::{Palette, palette, semibold};
use egui::{
    Color32, CornerRadius, Frame, Margin, Rect, Response, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2,
};

/// Remembers for two seconds that an answer was copied.
pub(crate) struct Copied(egui::Id);

impl Copied {
    fn new(ui: &mut Ui) -> Self {
        Self(ui.make_persistent_id("copied"))
    }

    /// The same for the answer with this id, wherever its button stands.
    pub fn of(answer: egui::Id) -> Self {
        Self(answer.with("copied"))
    }

    pub fn copy(&self, ui: &Ui, text: &str) {
        let now = ui.input(|input| input.time);
        ui.ctx().copy_text(text.to_owned());
        ui.data_mut(|data| data.insert_temp(self.0, now));
    }

    pub fn recent(&self, ui: &Ui) -> bool {
        let now = ui.input(|input| input.time);
        let at = ui.data(|data| data.get_temp::<f64>(self.0));
        let Some(left) = at.map(|at| 2. - (now - at)).filter(|left| *left > 0.) else {
            return false;
        };
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(left));
        true
    }
}

/// Copies an answer and says so. The other actions of the answer sit between
/// the button and the confirmation.
pub(crate) fn copy_answer(ui: &mut Ui, density: Density, text: &str, others: impl FnOnce(&mut Ui)) {
    let copied = Copied::new(ui);
    if tool(ui, density, Mark::Copy, "Copy the answer").clicked() {
        copied.copy(ui, text);
    }
    others(ui);
    if copied.recent(ui) {
        let muted = palette(ui.visuals()).muted;
        ui.label(RichText::new("Copied").size(11.).color(muted));
    }
}

/// The small Copy of a Geni answer. `shown` is false while the pointer is
/// elsewhere. The keyboard and a screen reader can always reach it.
pub(crate) fn copy_link(ui: &mut Ui, text: &str, shown: bool) {
    let copied = Copied::new(ui);
    let recent = copied.recent(ui);
    let label = if recent { "Copied" } else { "Copy" };
    let colors = palette(ui.visuals());
    let font = egui::FontId::proportional(11.);
    let words = ui
        .painter()
        .layout_no_wrap(label.into(), font, Color32::PLACEHOLDER);
    let size = vec2(words.size().x + 31., 23.);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if response.clicked() {
        copied.copy(ui, text);
    }
    let active = response.hovered() || response.has_focus();
    if !(shown || active || recent) {
        return;
    }
    if active {
        ui.painter().rect_filled(rect, 7, colors.raised);
    }
    let ink = if active { colors.ink } else { colors.muted };
    let mark = Rect::from_center_size(rect.left_center() + vec2(13., 0.), vec2(14., 14.));
    if recent {
        Icon::Check.paint(ui, mark, ink);
    } else {
        Glyph::Copy.paint(ui.painter(), mark, ink);
    }
    let at = pos2(rect.left() + 25., rect.center().y - words.size().y / 2.);
    ui.painter().galley(at, words, ink);
}

/// The same action on a phone, as a bordered chip.
pub(crate) fn copy_chip(ui: &mut Ui, text: &str) {
    let copied = Copied::new(ui);
    let pressed = if copied.recent(ui) {
        chip(ui, Some(Mark::Icon(Icon::Check)), "Copied", true)
    } else {
        chip(ui, Some(Mark::Copy), "Copy", true)
    };
    if pressed.clicked() {
        copied.copy(ui, text);
    }
}

/// A person's own words on a soft card, with the accent along its left edge.
/// Returns its place, so the current question can stay above its answer.
pub(crate) fn prompt_card(ui: &mut Ui, margin: Margin, contents: impl FnOnce(&mut Ui)) -> Rect {
    // The height is known after the text, so its place is kept until then.
    let back = [0; 2].map(|_| ui.painter().add(Shape::Noop));
    let rect = Frame::new()
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            contents(ui);
        })
        .response
        .rect;
    let colors = palette(ui.visuals());
    for (place, shape) in back.into_iter().zip(prompt_shapes(rect, colors)) {
        ui.painter().set(place, shape);
    }
    rect
}

/// The card of a question.
pub(crate) fn prompt_shapes(rect: Rect, colors: &Palette) -> [Shape; 2] {
    edged(rect, [10, 10], colors.accent, colors.accent_soft)
}

/// A soft card. Its 3 px edge follows the rounded left corners.
pub(crate) fn edged(
    rect: Rect,
    [left, right]: [u8; 2],
    edge: Color32,
    fill: Color32,
) -> [Shape; 2] {
    let corners = |left, right| CornerRadius {
        nw: left,
        sw: left,
        ne: right,
        se: right,
    };
    let strip = Rect::from_min_size(rect.min, vec2(14., rect.height()));
    let inner = Rect::from_min_max(rect.min + vec2(3., 0.), rect.max);
    [
        Shape::rect_filled(strip, corners(left, 0), edge),
        Shape::rect_filled(inner, corners(left - 2, right), fill),
    ]
}

/// A card with a thin line around it and a 3 px edge at its left side. The two
/// meet inside the round corners, like the borders of a style sheet.
pub(crate) fn framed(
    rect: Rect,
    radius: u8,
    edge: Color32,
    line: Color32,
    fill: Color32,
) -> [Shape; 3] {
    let inner = Rect::from_min_max(rect.min + vec2(3., 1.), rect.max - vec2(1., 1.));
    let corners = CornerRadius {
        nw: radius - 2,
        sw: radius - 2,
        ne: radius - 1,
        se: radius - 1,
    };
    // The line from the outer to the inner corner crosses the curve here.
    const MEET: f32 = 57.7;
    let round = f32::from(radius).min(rect.height() / 2.);
    let curve = |step: i32| {
        let turn = (MEET * step as f32 / 8.).to_radians();
        round * vec2(1. - turn.cos(), 1. - turn.sin())
    };
    let above = (0..=8).rev().map(|step| rect.min + curve(step));
    let below = (0..=8).map(|step| rect.left_bottom() + curve(step) * vec2(1., -1.));
    let side = above.chain(below).collect();
    [
        Shape::rect_filled(rect, radius, line),
        Shape::convex_polygon(side, edge, Stroke::NONE),
        Shape::rect_filled(inner, corners, fill),
    ]
}

#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Icon(Icon),
    Copy,
    Quote,
}

impl Mark {
    fn paint(self, ui: &Ui, density: Density, at: Rect, ink: Color32) {
        match self {
            Self::Copy => Glyph::Copy.paint(ui.painter(), at, ink),
            // The phone app draws its own opening quotes.
            Self::Quote if density == Density::Touch => Icon::Quote.paint(ui, at, ink),
            Self::Quote => Glyph::Quote.paint(ui.painter(), at, ink),
            Self::Icon(icon) => icon.paint(ui, at, ink),
        }
    }
}

/// A borderless icon with its accessible name and hover text.
pub(crate) fn tool(ui: &mut Ui, density: Density, mark: Mark, label: &str) -> Response {
    let colors = palette(ui.visuals());
    let (side, glyph) = if density == Density::Touch {
        (44., 20.)
    } else {
        (26., 16.)
    };
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let active = response.hovered() || response.has_focus();
    if active {
        ui.painter().rect_filled(rect, 8, colors.raised);
    }
    let ink = if active || density == Density::Touch {
        colors.ink
    } else {
        colors.muted
    };
    let at = Rect::from_center_size(rect.center(), vec2(glyph, glyph));
    mark.paint(ui, density, at, ink);
    response.on_hover_text(label)
}

/// An icon and words without a border, for the less common action in a row.
pub(crate) fn quiet_button(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let colors = palette(ui.visuals());
        let text = ui
            .painter()
            .layout_no_wrap(label.into(), semibold(12.), Color32::PLACEHOLDER);
        let size = vec2(text.size().x + 14. + 18., 30.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
        let active = response.hovered() || response.has_focus();
        let ink = if active { colors.ink } else { colors.muted };
        if active {
            ui.painter().rect_filled(rect, 8, colors.raised);
        }
        let mark = Rect::from_center_size(rect.left_center() + vec2(14., 0.), vec2(14., 14.));
        icon.paint(ui, mark, ink);
        ui.painter().galley(
            pos2(rect.left() + 25., rect.center().y - text.size().y / 2.),
            text,
            ink,
        );
        response
    })
    .inner
}

/// The phone's bordered action. Several share a row and wrap.
pub(crate) fn chip(ui: &mut Ui, mark: Option<Mark>, label: &str, enabled: bool) -> Response {
    ui.add_enabled_ui(enabled, |ui| {
        let colors = palette(ui.visuals());
        let text = ui
            .painter()
            .layout_no_wrap(label.into(), semibold(13.), colors.ink);
        let lead = if mark.is_some() { 22. } else { 0. };
        let size = vec2(text.size().x + 26. + lead, 41.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
        let pressed = response.is_pointer_button_down_on();
        ui.painter().rect(
            rect,
            12,
            if pressed {
                colors.accent_soft
            } else {
                colors.surface
            },
            Stroke::new(
                1_f32,
                if response.has_focus() {
                    colors.accent
                } else {
                    colors.line
                },
            ),
            StrokeKind::Inside,
        );
        if let Some(mark) = mark {
            let at = Rect::from_center_size(rect.left_center() + vec2(21., 0.), vec2(16., 16.));
            mark.paint(ui, Density::Touch, at, colors.ink);
        }
        ui.painter().galley(
            pos2(
                rect.left() + 13. + lead,
                rect.center().y - text.size().y / 2.,
            ),
            text,
            colors.ink,
        );
        response
    })
    .inner
}
