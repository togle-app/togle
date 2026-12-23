//! A short message over the foot of a page, with one thing to do about it.
use super::{lines::Passage, shadow::Shadow};
use crate::theme::{palette, semibold};
use egui::{
    Align2, Area, Color32, Context, FontId, Id, Order, Rect, Sense, Stroke, WidgetInfo, WidgetType,
    pos2, vec2,
};

/// Stands over the reply box in the middle of `page`. Returns whether someone
/// pressed `action`.
pub fn toast(ctx: &Context, id: Id, page: Rect, text: &str, action: Option<&str>) -> bool {
    let colors = palette(&ctx.style().visuals);
    let place = pos2(page.center().x, page.bottom() - 86.);
    let area = Area::new(id)
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(place)
        .constrain_to(page);
    let shown = area.show(ctx, |ui| {
        let ink = colors.surface;
        let button = action.map(|action| {
            let font = semibold(13.);
            Passage::new(ui, action, font, ink, 18.2, f32::INFINITY)
        });
        // The words give way to the button.
        let end = button.as_ref().map_or(0., |button| button.width() + 20.);
        let room = (page.width() * 0.94 - 28. - end).max(40.);
        let words = Passage::new(ui, text, FontId::proportional(13.), ink, 18.2, room);
        let size = vec2(words.width() + end + 28., words.height().max(24.) + 20.);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let color = |alpha| Color32::from_rgba_unmultiplied(15, 30, 70, alpha);
        for (y, blur, color) in [(5., 24., color(18)), (1., 4., color(11))] {
            let shadow = Shadow {
                y,
                blur,
                spread: 0.,
            };
            ui.painter().add(shadow.under(rect, 14., color));
        }
        ui.painter().rect_filled(rect, 14, colors.ink);
        let top = rect.center().y - words.height() / 2.;
        let at = pos2(rect.left() + 14., top);
        // A screen reader says it without being asked.
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
        words.show(ui, at, response.id.with("words"));
        let Some((button, action)) = button.zip(action) else {
            return false;
        };
        let half = vec2(button.width() / 2. + 6., 12.);
        let center = pos2(rect.right() - 14. - half.x, rect.center().y);
        let spot = Rect::from_center_size(center, half * 2.);
        let press = ui.interact(spot, response.id.with("action"), Sense::click());
        press.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), action));
        if press.has_focus() {
            let ring = Stroke::new(1.5_f32, ink);
            ui.painter()
                .rect_stroke(spot, 6, ring, egui::StrokeKind::Inside);
        }
        let below = center.y + 8.;
        let line = center.x - button.width() / 2.0..=center.x + button.width() / 2.0;
        ui.painter().hline(line, below, Stroke::new(1_f32, ink));
        let corner = center - vec2(button.width(), button.height()) / 2.;
        button.paint(ui, corner);
        press.clicked()
    });
    shown.inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};

    #[test]
    fn its_action_can_be_pressed_and_long_words_stay_on_the_page() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let page = Rect::from_min_size(egui::Pos2::ZERO, vec2(300., 500.));
        let long = "The change was not confirmed. Check Tasks before retrying. ".repeat(3);
        let mut pressed = false;
        let mut events = Vec::new();
        for _ in 0..4 {
            let input = RawInput {
                screen_rect: Some(page),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut place = None;
            let _ = ctx.run(input, |ctx| {
                let id = Id::new("message");
                pressed |= toast(ctx, id, page, &long, Some("Dismiss"));
                place = ctx.memory(|memory| memory.area_rect(id));
            });
            let place = place.expect("the message has a place");
            assert!(page.contains_rect(place), "{place:?}");
            let spot = pos2(place.right() - 30., place.center().y);
            let click = |pressed| Event::PointerButton {
                pos: spot,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            events = vec![Event::PointerMoved(spot), click(true), click(false)];
        }
        assert!(pressed);
    }
}
