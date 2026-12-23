//! The last line of a conversation while the agent works.
use crate::{theme::palette, ui::activity::clock};
use egui::{Label, RichText, Sense, Ui, vec2};
use std::f32::consts::FRAC_PI_2;

pub(super) use togle_session::agent_work::progress as text;

pub(super) fn line(ui: &mut Ui, text: &str) {
    let colors = palette(ui.visuals());
    ui.add_space(3.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        let (rect, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
        let time = clock(ui, rect);
        for i in 0..3 {
            let phase = time.map(|t| (t - 0.16 * f64::from(i)).rem_euclid(1.35) as f32 / 1.35);
            let pulse = phase.map_or(0., |x| {
                ((1. - (x - 0.3).abs() / 0.3).max(0.) * FRAC_PI_2)
                    .sin()
                    .powi(2)
            });
            let opacity = if time.is_some() {
                0.4 + 0.6 * pulse
            } else {
                1.
            };
            ui.painter().circle_filled(
                rect.left_center() + vec2(2. + i as f32 * 7., -2. * pulse),
                2.,
                colors.accent.gamma_multiply(opacity),
            );
        }
        // Set the width inside the text column. Changing the horizontal
        // row's bounds resets the cursor on a narrow touch viewport.
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width().min(560.));
            ui.add(Label::new(RichText::new(text).size(13.).color(colors.muted)).wrap());
        });
    });
    ui.add_space(5.);
}

#[cfg(test)]
mod tests {
    use super::super::Talk;
    use egui::{CentralPanel, Context, Id, Pos2, RawInput, Rect, Shape, vec2};

    #[test]
    fn a_task_draws_one_live_line_and_clears_it_when_the_turn_ends() {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        for width in [320., 840.] {
            let draw = |working, line, answered| {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 280.))),
                    ..Default::default()
                };
                let output = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let mut talk = Talk::new(ui, Id::new("task"), true, true, 1);
                        talk.progress(ui, working, line, answered);
                    });
                });
                output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        Shape::Text(text) => Some(text.galley.text().to_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(draw(true, Some("Reading files"), false), ["Reading files"]);
            assert_eq!(
                draw(true, Some("I found a duplicate."), false),
                ["I found a duplicate."]
            );
            assert!(draw(false, Some("Reading files"), true).is_empty());
            assert!(draw(true, None, true).is_empty());
        }
    }
}
