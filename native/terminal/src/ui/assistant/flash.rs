//! One line about the last action. The desktop keeps it above the composer
//! and the phone keeps it below the heading.
use super::sides;
use crate::{
    theme::palette,
    ui::{Density, ToolbarIcon, lines::Passage},
};
use egui::{
    Align, Color32, FontId, Frame, Id, Label, Layout, Margin, ScrollArea, Sense, TopBottomPanel,
    Ui, WidgetInfo, WidgetType, vec2,
};

/// Returns true when the person dismisses the line.
pub fn flash(ui: &mut Ui, density: Density, id: Id, text: &str, problem: bool) -> bool {
    let colors = palette(ui.visuals());
    match (density, problem) {
        (Density::Desktop, true) => strip(ui, id, text, colors.danger_soft, colors.danger),
        (Density::Desktop, false) => strip(ui, id, text, colors.accent_soft, colors.ink),
        (Density::Touch, true) => band(ui, id, text, colors.danger_soft, colors.danger),
        (Density::Touch, false) => band(ui, id, text, colors.ok_soft, colors.ok),
    }
}

fn strip(ui: &mut Ui, id: Id, text: &str, fill: Color32, ink: Color32) -> bool {
    let around = Margin {
        left: 16,
        right: 16,
        top: 0,
        bottom: 12,
    };
    let inside = Margin {
        left: 11,
        right: 5,
        top: 5,
        bottom: 5,
    };
    TopBottomPanel::bottom(id)
        .frame(Frame::NONE.inner_margin(around))
        .show_separator_line(false)
        .default_height(48.)
        .min_height(0.)
        .show_inside(ui, |ui| {
            Frame::new()
                .fill(fill)
                .corner_radius(8)
                .inner_margin(inside)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        let closed = ToolbarIcon::Close
                            .show(ui, Density::Desktop, false, "Dismiss notice")
                            .clicked();
                        ui.with_layout(Layout::top_down(Align::Min), |ui| words(ui, id, text, ink));
                        closed
                    })
                    .inner
                })
                .inner
        })
        .inner
}

/// A single line sits beside the middle of the button.
fn words(ui: &mut Ui, id: Id, text: &str, ink: Color32) {
    ui.spacing_mut().item_spacing.y = 0.;
    let font = FontId::proportional(12.);
    let words = ui
        .painter()
        .layout(text.to_owned(), font, ink, ui.available_width());
    let side = ToolbarIcon::side(Density::Desktop);
    ui.add_space(((side - words.size().y) / 2.).max(6.));
    ScrollArea::vertical()
        .id_salt(id.with("text"))
        .max_height(100.)
        .auto_shrink([false, true])
        .show(ui, |ui| ui.add(Label::new(words).selectable(true)));
}

/// Fills the width. A tap anywhere closes it.
fn band(ui: &mut Ui, id: Id, text: &str, fill: Color32, ink: Color32) -> bool {
    const LINE: f32 = 20.;
    const EDGE: f32 = 9.;
    let [side, _] = sides(ui, Density::Touch);
    let room = ui.available_width() - side * 2.;
    let words = Passage::new(ui, text, FontId::proportional(13.), ink, LINE, room);
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(LINE * 6. + EDGE * 2.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let size = vec2(ui.available_width(), words.height() + EDGE * 2.);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), text));
            ui.painter().rect_filled(rect, 0, fill);
            words.paint(ui, rect.min + vec2(side, EDGE));
            response.clicked()
        })
        .inner
}

#[cfg(all(test, feature = "window"))]
mod tests {
    use super::*;
    use egui::{
        CentralPanel, Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2,
    };

    /// Draws the line and returns its fill's place and whether it closed.
    fn frame(ctx: &Context, density: Density, text: &str, events: Vec<Event>) -> (Rect, bool) {
        let mut closed = false;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(380., 600.))),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                closed = flash(ui, density, Id::new("line"), text, true);
            });
        });
        let fill = palette(&ctx.style().visuals).danger_soft;
        let place = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.fill == fill => Some(rect.rect),
            _ => None,
        });
        (place.unwrap_or(Rect::NOTHING), closed)
    }

    fn press(at: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn the_phone_closes_the_line_with_a_tap_anywhere_and_the_desktop_with_its_button() {
        for (density, anywhere) in [(Density::Touch, true), (Density::Desktop, false)] {
            let ctx = Context::default();
            crate::theme::register_fonts(&ctx);
            for _ in 0..3 {
                frame(&ctx, density, "Could not save.", Vec::new());
            }
            let (place, _) = frame(&ctx, density, "Could not save.", Vec::new());
            assert_eq!(place.top() < 1., density == Density::Touch, "{place:?}");
            let tap = |at: Pos2| {
                frame(
                    &ctx,
                    density,
                    "Could not save.",
                    vec![Event::PointerMoved(at)],
                );
                frame(&ctx, density, "Could not save.", vec![press(at, true)]);
                frame(&ctx, density, "Could not save.", vec![press(at, false)]).1
            };
            assert_eq!(tap(pos2(place.left() + 40., place.center().y)), anywhere);
            assert!(tap(pos2(place.right() - 20., place.center().y)));
        }
    }

    #[test]
    fn a_long_message_stays_small_enough_to_read_the_conversation() {
        for density in [Density::Touch, Density::Desktop] {
            let ctx = Context::default();
            crate::theme::register_fonts(&ctx);
            let text = "The computer did not answer. ".repeat(60);
            let mut place = Rect::NOTHING;
            for _ in 0..4 {
                (place, _) = frame(&ctx, density, &text, Vec::new());
            }
            let shown = place.intersect(Rect::from_min_size(Pos2::ZERO, vec2(380., 600.)));
            assert!(shown.is_positive(), "{density:?}");
            let _ = ctx.run(Default::default(), |ctx| {
                let state = |id| egui::containers::panel::PanelState::load(ctx, id);
                if let Some(panel) = state(Id::new("line")) {
                    assert!(panel.rect.height() < 140., "{:?}", panel.rect);
                }
            });
        }
    }
}
