//! The rows of a sheet and removable filters. Keep touch geometry, keyboard
//! focus, long labels and accessible names consistent across pickers.
use super::{Icon, single_line};
use crate::theme::{palette, semibold};
use egui::{Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, vec2};
use std::hash::Hash;

pub fn sheet_choice(ui: &mut Ui, key: impl Hash, title: &str, selected: bool) -> Response {
    let p = palette(ui.visuals());
    let (_, rect) = ui.allocate_space(vec2(ui.available_width().max(1.), 54.));
    let response = ui.interact(rect, ui.id().with(("choice", key)), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, response.enabled(), selected, title)
    });
    if ui.is_rect_visible(rect) {
        if response.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 8, p.accent_soft);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, 8, Stroke::new(1_f32, p.accent), StrokeKind::Inside);
        }
        let color = if selected { p.accent } else { p.ink };
        single_line(
            ui,
            rect.left_center(),
            rect.width() - if selected { 30. } else { 0. },
            title,
            semibold(15.),
            color,
        );
        if selected {
            Icon::Check.paint(
                ui,
                Rect::from_center_size(rect.right_center() - vec2(9., 0.), vec2(18., 18.)),
                color,
            );
        }
    }
    response
}

/// One row and one accessible action, with the original phone glyph, an
/// optional secondary line and the same hit area in a sheet and a list.
pub struct SheetAction<'a> {
    pub title: &'a str,
    pub icon: Icon,
    pub detail: Option<&'a str>,
    pub label: &'a str,
    pub danger: bool,
}
impl<'a> SheetAction<'a> {
    pub fn new(icon: Icon, title: &'a str) -> Self {
        Self {
            title,
            icon,
            detail: None,
            label: title,
            danger: false,
        }
    }

    pub fn show(&self, ui: &mut Ui, enabled: bool) -> Response {
        ui.add_enabled_ui(enabled, |ui| {
            let height = if self.detail.is_some() { 65. } else { 54. };
            let (_, rect) = ui.allocate_space(vec2(ui.available_width().max(1.), height));
            let response = ui.interact(rect, ui.id().with(("action", self.label)), Sense::click());
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, response.enabled(), self.label)
            });
            if !ui.is_rect_visible(rect) {
                return response;
            }
            let colors = palette(ui.visuals());
            let color = if self.danger {
                colors.danger
            } else {
                colors.ink
            };
            if response.is_pointer_button_down_on() {
                ui.painter().rect_filled(rect, 8, colors.accent_soft);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    8,
                    Stroke::new(1_f32, colors.accent),
                    StrokeKind::Inside,
                );
            }
            self.icon.paint(
                ui,
                Rect::from_center_size(rect.left_center() + vec2(13., 0.), vec2(20., 20.)),
                color,
            );
            let start = rect.left_center() + vec2(36., 0.);
            let width = rect.width() - 38.;
            let offset = if let Some(detail) = self.detail {
                single_line(
                    ui,
                    start + vec2(0., 11.),
                    width,
                    detail,
                    egui::FontId::proportional(13.),
                    colors.muted,
                );
                -10.
            } else {
                0.
            };
            single_line(
                ui,
                start + vec2(0., offset),
                width,
                self.title,
                semibold(15.),
                color,
            );
            response
        })
        .inner
    }
}

/// Supply the full row width so a long chip wraps as one item.
pub fn filter_chip(ui: &mut Ui, row_width: f32, label: &str) -> Response {
    let p = palette(ui.visuals());
    let font = semibold(13.);
    let name = ui
        .painter()
        .layout_no_wrap(label.into(), font.clone(), p.ink);
    let width = (name.size().x + 50.).min(row_width.max(1.));
    let (_, rect) = ui.allocate_space(vec2(width, 41.));
    let response = ui.interact(rect, ui.id().with(("remove-filter", label)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, response.enabled(), label));
    if ui.is_rect_visible(rect) {
        let fill = if response.is_pointer_button_down_on() {
            p.accent_soft
        } else {
            p.surface
        };
        let border = if response.has_focus() {
            p.accent
        } else {
            p.line
        };
        ui.painter().rect(
            rect,
            12,
            fill,
            Stroke::new(1_f32, border),
            StrokeKind::Inside,
        );
        Icon::Close.paint(
            ui,
            Rect::from_center_size(rect.left_center() + vec2(22., 0.), vec2(16., 16.)),
            p.ink,
        );
        single_line(
            ui,
            rect.left_center() + vec2(36., 0.),
            width - 49.,
            label,
            font,
            p.ink,
        );
    }
    response
}
