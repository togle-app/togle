//! The part of a message that a reply answers, above the reply box.
use crate::{
    theme::{palette, semibold},
    ui::{Density, glyph::Glyph, lines::Passage, message::edged},
};
use egui::{FontId, Id, Key, Modifiers, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};
use togle_session::Quote;

/// The quote over the reply box `field` on a computer. Esc in the box removes
/// it as well. Returns whether it is gone, with the keys back in the box.
pub fn reply_quote(ui: &mut Ui, field: Id, quote: &mut Option<Quote>) -> bool {
    let Some(shown) = quote.as_ref() else {
        return false;
    };
    let pressed = quote_bar(ui, Density::Desktop, shown);
    let escape = ui.memory(|memory| memory.has_focus(field))
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    if pressed || escape {
        *quote = None;
        ui.memory_mut(|memory| memory.request_focus(field));
    }
    pressed || escape
}

/// Returns true only when someone presses the cross.
pub fn quote_bar(ui: &mut Ui, density: Density, quote: &Quote) -> bool {
    let colors = palette(ui.visuals());
    let desktop = density == Density::Desktop;
    let width = ui.available_width();
    // The 3 px edge comes before the space.
    let (left, right, above, side, cross) = if desktop {
        (13., 12., 6., 20., 12.)
    } else {
        (13., 0., 0., 44., 18.)
    };
    let room = width - left - right - side;
    let quoted = |size, color, line| {
        let font = FontId::proportional(size);
        Passage::clamped(ui, quote.as_str(), font, color, line, room, 2)
    };
    let (head, words) = if desktop {
        let name = Passage::new(ui, "Replying to", semibold(11.), colors.accent, 15.4, room);
        (Some(name), quoted(12., colors.ink, 16.8))
    } else {
        (None, quoted(13., colors.muted, 20.))
    };
    let top = head.as_ref().map_or(0., |head| head.height() + 1.);
    let height = (top + words.height()).max(side) + 2. * above;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let corners = if desktop { [4, 8] } else { [6, 6] };
    let back = edged(rect, corners, colors.accent, colors.accent_soft);
    ui.painter().extend(back);
    let id = response.id;
    let start = pos2(
        rect.left() + left,
        rect.center().y - (top + words.height()) / 2.,
    );
    if let Some(head) = head {
        head.show(ui, start, id.with("head"));
    }
    words.show(ui, start + vec2(0., top), id.with("words"));
    let corner = if desktop {
        pos2(rect.right() - 4. - side, rect.top() + above)
    } else {
        pos2(rect.right() - side, rect.center().y - side / 2.)
    };
    let place = Rect::from_min_size(corner, Vec2::splat(side));
    let remove = ui.interact(place, id.with("remove"), Sense::click());
    let label = if desktop {
        "Remove the quote"
    } else {
        "Remove quote"
    };
    remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    let ink = if remove.hovered() || remove.has_focus() {
        colors.ink
    } else {
        colors.muted
    };
    let mark = Rect::from_center_size(place.center(), Vec2::splat(cross));
    Glyph::Close.paint(ui.painter(), mark, ink);
    if desktop {
        ui.add_space((6. - ui.spacing().item_spacing.y).max(0.));
        remove.on_hover_text("Remove the quote (Esc)").clicked()
    } else {
        remove.clicked()
    }
}
