//! The button that leads back to the end of a conversation.
use crate::{
    theme::{palette, semibold},
    ui::{Density, Icon, shadow::Shadow},
};
use egui::{FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};

/// Stands at the foot of a conversation while its end is out of view.
#[cfg(feature = "window")]
pub(in crate::ui) fn latest(ui: &mut Ui, density: Density, pane: Rect) -> bool {
    to_end(ui, density, pane, "Latest", "Go to the latest")
}

/// The same button with these words. A screen reader says the name.
pub(crate) fn to_end(ui: &mut Ui, density: Density, pane: Rect, words: &str, name: &str) -> bool {
    let colors = palette(ui.visuals());
    let desktop = density == Density::Desktop;
    let (font, ink, arrow, side, gap, height) = if desktop {
        (FontId::proportional(12.), colors.ink, 13., 10., 6., 28.)
    } else {
        (semibold(13.), colors.accent, 14., 16., 6., 48.)
    };
    let words = ui.painter().layout_no_wrap(words.into(), font, ink);
    let after = if desktop { 12. } else { side };
    let size = vec2(side + arrow + gap + words.size().x + after, height);
    let corner = pos2(pane.center().x - size.x / 2., pane.bottom() - 12. - size.y);
    let place = Rect::from_min_size(corner, size);
    let id = ui.id().with("latest-message");
    let response = ui.interact(place, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    let edge = if response.has_focus() {
        colors.accent
    } else if response.hovered() && desktop {
        colors.muted
    } else {
        colors.line
    };
    let fill = match (desktop, response.is_pointer_button_down_on()) {
        (true, _) | (false, true) => colors.raised,
        (false, false) => colors.surface,
    };
    let paint = ui.painter();
    let radius = height / 2.;
    if desktop {
        let shadow = Shadow {
            y: 10.,
            blur: 24.,
            spread: -10.,
        };
        paint.add(shadow.under(place, radius, ui.visuals().popup_shadow.color));
    }
    let line = Stroke::new(1_f32, edge);
    paint.rect(place, radius as u8, fill, line, StrokeKind::Inside);
    let middle = place.center().y;
    let mark = pos2(place.left() + side + arrow / 2., middle);
    Icon::Down.paint(ui, Rect::from_center_size(mark, Vec2::splat(arrow)), ink);
    let start = pos2(
        place.left() + side + arrow + gap,
        middle - words.size().y / 2.,
    );
    ui.painter().galley(start, words, ink);
    response.clicked()
}
