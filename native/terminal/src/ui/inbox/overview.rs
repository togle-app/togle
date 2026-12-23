//! What a background agent found, above its own conversation.
use super::agent_name;
use crate::{
    theme::{palette, semibold},
    ui::{Density, Icon, lines::paragraph},
};
use egui::{
    FontId, Rect, RichText, Sense, Stroke, TextStyle, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use togle_session::Service;

pub struct InboxOverview<'a> {
    pub service: Option<Service>,
    /// Titles of the updates that still need the person.
    pub updates: &'a [&'a str],
    /// The agent has finished at least one check.
    pub reviewed: bool,
    /// A check is running, so its empty state would be premature.
    pub checking: bool,
    pub problem: Option<&'a str>,
}

impl InboxOverview<'_> {
    /// Returns the position of the update that the person opened. `actions`
    /// adds the controls that this device can use.
    pub fn show(
        &self,
        ui: &mut Ui,
        density: Density,
        actions: impl FnOnce(&mut Ui),
    ) -> Option<usize> {
        let colors = palette(ui.visuals());
        let touch = density == Density::Touch;
        let size = if touch { 15. } else { 14. };
        let line = |ui: &mut Ui, text: &str, color| {
            let font = egui::FontId::proportional(size);
            paragraph(ui, text, font, color, size * 1.55);
        };
        ui.label(
            RichText::new(agent_name(self.service))
                .font(semibold(12.))
                .color(colors.muted),
        );
        ui.add_space(6.);
        let mut open = None;
        match self.updates.len() {
            0 if self.checking || self.problem.is_some() => {}
            0 if self.reviewed => {
                let text = "No open updates. Ask a question or check for new activity.";
                line(ui, text, colors.ink);
            }
            0 => {
                let text = "Run the first check to see what needs your attention.";
                line(ui, text, colors.ink);
            }
            1 => {
                line(ui, "1 update to review.", colors.ink);
            }
            count => {
                line(ui, &format!("{count} updates to review."), colors.ink);
            }
        }
        if !self.updates.is_empty() {
            ui.add_space(10.);
        }
        for (index, title) in self.updates.iter().enumerate() {
            if ui
                .push_id(index, |ui| topic(ui, title, touch, index > 0))
                .inner
            {
                open = Some(index);
            }
        }
        if let Some(problem) = self.problem.filter(|_| !self.checking) {
            line(ui, problem, colors.danger);
        }
        ui.style_mut()
            .text_styles
            .insert(TextStyle::Button, semibold(if touch { 13. } else { 12. }));
        ui.add_space(12.);
        actions(ui);
        ui.add_space(if touch { 10. } else { 20. });
        open
    }
}

fn topic(ui: &mut Ui, title: &str, touch: bool, rule: bool) -> bool {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let size = if touch { 15. } else { 14. };
    let text = ui.painter().layout(
        title.into(),
        FontId::proportional(size),
        colors.accent,
        (width - 28.).max(1.),
    );
    let height = (text.size().y + 20.).max(if touch { 48. } else { 40. });
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), title));
    if rule {
        let edge = Stroke::new(1_f32, colors.line);
        ui.painter().hline(rect.x_range(), rect.top(), edge);
    }
    let at = pos2(rect.left(), rect.center().y - text.size().y / 2.);
    if response.hovered() || response.has_focus() {
        for row in &text.rows {
            let row = row.rect().translate(at.to_vec2());
            let edge = Stroke::new(1_f32, colors.accent);
            ui.painter().hline(row.x_range(), row.bottom() - 1., edge);
        }
    }
    ui.painter().galley(at, text, colors.accent);
    let mark = Rect::from_center_size(rect.right_center() - vec2(9., 0.), vec2(14., 14.));
    Icon::External.paint(ui, mark, colors.accent);
    response.clicked()
}
