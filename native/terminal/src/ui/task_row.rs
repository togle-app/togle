//! One task in a list: its ring, title, time and status.
use super::{Density, Icon, TaskOwner, TaskStatus, lines::Passage};
use crate::theme::{palette, semibold};
use egui::{
    FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, pos2,
    text::LayoutJob, vec2,
};

pub struct TaskRow<'a> {
    pub title: &'a str,
    pub detail: Option<&'a str>,
    pub status: TaskStatus,
    pub age: Option<&'a str>,
    pub selected: bool,
    /// Spoken with the row. The device's heading shows it.
    pub owner: Option<TaskOwner<'a>>,
    /// What someone can do with the task from the list.
    pub controls: TaskControls,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskControls {
    #[default]
    Open,
    /// A button for the task's options.
    Options,
    /// The ring also checks the task off.
    Check,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskRowAction {
    Open,
    Toggle,
    Options,
}

const LINE: f32 = 19.;
const BETWEEN: f32 = 3.;
const OPTIONS: f32 = 30.;

impl TaskRow<'_> {
    pub fn show(self, ui: &mut Ui, density: Density) -> Option<TaskRowAction> {
        let desktop = density == Density::Desktop;
        let colors = palette(ui.visuals());
        // Space beside the row, the ring's column and the size of the title.
        let (pad, column, size) = if desktop {
            (11., 28., 13.5)
        } else {
            (0., 27., 14.)
        };
        let options = self.controls != TaskControls::Open;
        let width = ui.available_width();
        let left = pad + column;
        let right = width - pad - if options { OPTIONS } else { 0. };
        let small = FontId::proportional(12.);
        let age = self
            .age
            .map(|age| Passage::new(ui, age, small, colors.muted, LINE, f32::INFINITY));
        let aside = age.as_ref().map_or(0., |age| age.width() + 8.);
        let room = right - left - aside;
        let title = Passage::clamped(ui, self.title, semibold(size), colors.ink, LINE, room, 2);
        let status = self.caption(ui, right - left);
        let words = title.height() + BETWEEN + status.height();
        let height = (words + 20.).max(60.);
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
        response.widget_info(|| {
            let label = self.spoken();
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), self.selected, label)
        });
        let mut action = response.clicked().then_some(TaskRowAction::Open);
        if !ui.is_rect_visible(rect) {
            return action;
        }
        let fill = if self.selected {
            Some(colors.accent_soft.gamma_multiply(0.68))
        } else if response.hovered() && desktop || response.is_pointer_button_down_on() {
            Some(colors.ink.gamma_multiply(0.045))
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 12, fill);
        }
        if response.has_focus() {
            focus_ring(ui, rect, 12);
        }
        let ring = pos2(
            rect.left() + pad + if desktop { 9. } else { 10. },
            rect.top() + 20.,
        );
        self.status.paint(ui, ring, 18.);
        let start = rect.min + vec2(left, 10.);
        if let Some(age) = age {
            let from = pos2(rect.left() + right - age.width(), start.y);
            age.paint_on(ui, from, &semibold(size));
        }
        let below = start + vec2(0., title.height() + BETWEEN);
        title.paint(ui, start);
        status.paint(ui, below);
        if self.controls == TaskControls::Check && self.check(ui, &response, ring) {
            action = Some(TaskRowAction::Toggle);
        }
        if options && self.options(ui, &response) {
            action = Some(TaskRowAction::Options);
        }
        action
    }

    fn caption(&self, ui: &Ui, width: f32) -> Passage {
        let font = FontId::proportional(12.5);
        let muted = palette(ui.visuals()).muted;
        let mut job = LayoutJob::default();
        let mut add = |text: &str, color| {
            let format = super::lines::format(font.clone(), color, 18.);
            job.append(text, 0., format);
        };
        add(self.status.summary(), self.status.color(ui));
        if let Some(detail) = self.detail.filter(|detail| !detail.is_empty()) {
            add("  ·  ", muted);
            add(detail, muted);
        }
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.));
        Passage::styled(ui, job, font, muted)
    }

    fn spoken(&self) -> String {
        let mut label = format!("{}, {}", self.title, self.status.summary());
        if let Some(detail) = self.detail.filter(|detail| !detail.is_empty()) {
            label.push_str(", ");
            label.push_str(detail);
        }
        if let Some(owner) = self.owner {
            label.push_str(", ");
            label.push_str(&owner.place());
        }
        label
    }

    fn check(&self, ui: &mut Ui, row: &Response, ring: Pos2) -> bool {
        let area = Rect::from_center_size(ring, vec2(34., 44.)).intersect(row.rect.expand(8.));
        let response = ui.interact(area, row.id.with("check"), Sense::click());
        response.widget_info(|| {
            let done = self.status == TaskStatus::Resolved;
            WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), done, self.title)
        });
        if response.has_focus() {
            focus_ring(ui, Rect::from_center_size(ring, vec2(26., 26.)), 13);
        }
        response.clicked()
    }

    fn options(&self, ui: &mut Ui, row: &Response) -> bool {
        let corner = pos2(row.rect.right() - OPTIONS, row.rect.top());
        let area = Rect::from_min_size(corner, vec2(OPTIONS, 44.));
        let response = ui.interact(area, row.id.with("options"), Sense::click());
        response.widget_info(|| {
            let label = format!("Options for {}", self.title);
            WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label)
        });
        let muted = palette(ui.visuals()).muted;
        let place = Rect::from_center_size(area.center(), vec2(17., 17.));
        Icon::More.paint(ui, place, muted);
        if response.has_focus() {
            focus_ring(ui, area.shrink2(vec2(1., 7.)), 8);
        }
        response.clicked()
    }
}

fn focus_ring(ui: &Ui, rect: Rect, radius: u8) {
    let line = Stroke::new(1.0_f32, palette(ui.visuals()).accent);
    ui.painter()
        .rect_stroke(rect, radius, line, StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{CentralPanel, Context, Event, Modifiers, PointerButton, RawInput};

    fn tap(controls: TaskControls, at: Pos2) -> Option<TaskRowAction> {
        let ctx = Context::default();
        crate::theme::apply(&ctx);
        let mut action = None;
        let mut draw = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390., 200.))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                let page = CentralPanel::default().frame(egui::Frame::NONE);
                let shown = page.show(ctx, |ui| {
                    TaskRow {
                        title: "Call the printer",
                        detail: None,
                        status: TaskStatus::Open,
                        age: Some("4m"),
                        selected: false,
                        owner: None,
                        controls,
                    }
                    .show(ui, Density::Touch)
                });
                action = shown.inner;
            });
        };
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(Vec::new());
        draw(vec![Event::PointerMoved(at), press(true)]);
        draw(vec![press(false)]);
        action
    }

    #[test]
    fn each_part_of_a_row_does_one_thing() {
        let [ring, title, corner] = [pos2(10., 20.), pos2(120., 20.), pos2(376., 20.)];
        use {TaskControls as Can, TaskRowAction as Did};
        assert_eq!(tap(Can::Check, ring), Some(Did::Toggle));
        assert_eq!(tap(Can::Check, title), Some(Did::Open));
        assert_eq!(tap(Can::Check, corner), Some(Did::Options));
        // A linked task ends in its session. Its ring only shows the status.
        assert_eq!(tap(Can::Options, ring), Some(Did::Open));
        assert_eq!(tap(Can::Options, corner), Some(Did::Options));
        assert_eq!(tap(Can::Open, ring), Some(Did::Open));
        assert_eq!(tap(Can::Open, corner), Some(Did::Open));
    }
}
