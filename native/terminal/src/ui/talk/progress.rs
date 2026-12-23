//! The last line of a conversation while the agent works.
use crate::{theme::palette, ui::activity::clock};
use egui::{Label, RichText, Sense, Ui, vec2};
use std::f32::consts::FRAC_PI_2;

/// What a running turn says at the end of its conversation. After an answer
/// only the agent's own words show.
pub(super) fn text(working: bool, progress: Option<&str>, answered: bool) -> Option<&str> {
    let progress = progress.filter(|v| !v.trim().is_empty());
    (working && (progress.is_some() || !answered)).then(|| progress.unwrap_or("Working"))
}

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
