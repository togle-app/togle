//! Shared controls for tasks and paired schedules.
use crate::{
    theme::{palette, semibold},
    ui::{Density, page},
};
use egui::Ui;
pub use page::ButtonStyle;

pub fn button(ui: &mut Ui, label: &str, style: ButtonStyle, enabled: bool) -> bool {
    page::button(ui, Density::Touch, label, style, enabled).clicked()
}

pub fn heading(ui: &mut Ui, title: &str) {
    ui.label(egui::RichText::new(title).font(semibold(20.)));
    ui.add_space(10.);
}

pub fn label(ui: &mut Ui, title: &str) -> egui::Response {
    ui.label(egui::RichText::new(title).font(semibold(14.)))
}

pub fn notice(ui: &mut Ui, text: &str) {
    ui.add_space(5.);
    ui.colored_label(palette(ui.visuals()).danger, text);
}
