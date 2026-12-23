//! The computers and VPSs that can run the assistant, in one card.
use crate::{
    theme::{palette, semibold},
    ui::{Icon, lines::Passage},
};
use egui::{FontId, Frame, Rect, Sense, Stroke, Ui, WidgetInfo, WidgetType, vec2};

pub struct Computer<'a> {
    pub name: &'a str,
    pub server: bool,
    /// What the computer reported about this phone's access.
    pub detail: &'a str,
    pub selected: bool,
    pub enabled: bool,
}

/// Returns the row that the person chose.
pub fn computers(ui: &mut Ui, rows: &[Computer<'_>]) -> Option<usize> {
    let colors = palette(ui.visuals());
    let line = Stroke::new(1_f32, colors.line);
    let mut chosen = None;
    Frame::new()
        .fill(colors.surface)
        .stroke(line)
        .corner_radius(14)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.;
            for (index, row) in rows.iter().enumerate() {
                if index > 0 {
                    let place = ui.available_rect_before_wrap();
                    ui.painter().hline(place.x_range(), place.top(), line);
                }
                let clicked = ui
                    .push_id(index, |ui| {
                        ui.add_enabled_ui(row.enabled, |ui| row.show(ui)).inner
                    })
                    .inner;
                if clicked {
                    chosen = Some(index);
                }
            }
        });
    chosen
}

impl Computer<'_> {
    fn show(&self, ui: &mut Ui) -> bool {
        const LEFT: f32 = 31.;
        const GAP: f32 = 3.;
        let colors = palette(ui.visuals());
        let (ink, mark) = if self.selected {
            (colors.accent, colors.accent)
        } else {
            (colors.ink, colors.muted)
        };
        let width = ui.available_width();
        let room = width - LEFT - if self.selected { 30. } else { 0. };
        let name = Passage::new(ui, self.name, semibold(15.), ink, 20., room);
        let role = if self.server { "VPS" } else { "Computer" };
        let detail = format!("{role} · {}", self.detail);
        let small = FontId::proportional(12.);
        let detail = Passage::new(ui, detail, small, colors.muted, 17., room);
        let words = name.height() + GAP + detail.height();
        let size = vec2(width, (words + 18.).max(54.));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            let kind = WidgetType::Checkbox;
            WidgetInfo::selected(kind, ui.is_enabled(), self.selected, self.name)
        });
        if response.has_focus() || response.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 8, colors.accent_soft);
        }
        let square = |side, center| Rect::from_center_size(center, vec2(side, side));
        Icon::host(self.server).paint(ui, square(19., rect.left_center() + vec2(9.5, 0.)), mark);
        if self.selected {
            let at = square(18., rect.right_center() - vec2(9., 0.));
            Icon::Check.paint(ui, at, colors.accent);
        }
        let top = rect.left_center() + vec2(LEFT, -words / 2.);
        let below = top + vec2(0., name.height() + GAP);
        name.paint(ui, top);
        detail.show(ui, below, response.id.with("detail"));
        response.clicked()
    }
}
