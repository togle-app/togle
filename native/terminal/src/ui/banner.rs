//! A line about an open session, with what can be done about it. It stands
//! over the conversation and over the terminal.
use super::{
    Density,
    lines::Passage,
    page::{Face, SmallStyle, with_buttons},
};
use crate::theme::palette;
use egui::{FontId, Frame, Margin, Stroke, Ui, vec2};

pub struct BannerButton<'a, T> {
    pub label: &'a str,
    pub style: SmallStyle,
    pub enabled: bool,
    pub action: T,
}

/// Returns the action of the button that was pressed.
pub fn banner<T>(ui: &mut Ui, text: &str, buttons: Vec<BannerButton<'_, T>>) -> Option<T> {
    let colors = palette(ui.visuals());
    let frame = Frame::new()
        .fill(colors.bg)
        .stroke(Stroke::new(1_f32, colors.line))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(10, 8));
    let shown = frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        let faces = buttons
            .into_iter()
            .map(|button| {
                let face = Face::small(ui, Density::Desktop, button.label, button.style);
                (face, button.action, button.enabled)
            })
            .collect();
        let font = FontId::proportional(12.);
        let words =
            |ui: &Ui, width| Passage::new(ui, text, font.clone(), colors.muted, 16.8, width);
        with_buttons(ui, 200., vec2(10., 10.), words, faces)
    });
    shown.inner
}
