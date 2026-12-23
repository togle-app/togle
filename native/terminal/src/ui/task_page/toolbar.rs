//! The bar over the page of a task.
use super::{TaskPage, intro::who, rule, scrolled, soft};
use crate::{
    theme::{palette, semibold},
    ui::{Density, Icon, ReviewAction, completion_icon, glyph::Glyph, lines::Passage, single_line},
};
use egui::{
    Align, FontId, Key, Layout, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

/// The place of a task in its list, from one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskPager {
    pub position: usize,
    pub count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarEvent {
    Back,
    Previous,
    Next,
    OpenAgent,
    Toggle,
}

pub struct TaskToolbar<'a> {
    pub title: &'a str,
    /// The page took the place of the list, so a button leads back.
    pub alone: bool,
    /// The computer and the account that work on it.
    pub account: Option<(&'a str, &'a str)>,
    pub opens_agent: bool,
    pub done: bool,
    /// Someone can mark it as done or reopen it now.
    pub can_mark: bool,
    pub pager: Option<TaskPager>,
}

impl TaskToolbar<'_> {
    pub fn show(self, ui: &mut Ui) -> Option<ToolbarEvent> {
        let colors = palette(ui.visuals());
        let width = ui.available_width();
        let page = TaskPage::of(width);
        let height = page.pick([56., 50., 50.]);
        let (bar, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        ui.painter()
            .hline(bar.x_range(), bar.bottom() - 0.5, rule(colors));
        let (left, right, gap) = page.pick([(24., 20., 10.), (13., 13., 6.), (10., 10., 4.)]);
        let mut place = bar;
        place.min.x += left;
        place.max.x -= right;
        let builder = UiBuilder::new()
            .max_rect(place)
            .layout(Layout::right_to_left(Align::Center));
        let mut end = ui.new_child(builder);
        end.spacing_mut().item_spacing.x = gap;
        let mut event = self.end(&mut end, page);
        place.max.x = end.min_rect().left() - gap;
        // The name shows here while it is out of sight on the page.
        let away = ui.data(|data| data.get_temp::<bool>(scrolled())) == Some(true);
        if self.alone {
            let title = if away { self.title } else { "Tasks" };
            if back(ui, place, title).clicked() {
                event = Some(ToolbarEvent::Back);
            }
        } else if away {
            let ink = colors.ink;
            single_line(
                ui,
                place.left_center(),
                place.width(),
                self.title,
                semibold(13.),
                ink,
            );
        } else if let Some((device, account)) = self.account.filter(|_| page == TaskPage::Wide) {
            let id = ui.id().with("toolbar-account");
            who(ui, place, 12.5, device, account, id);
        }
        event
    }

    /// From the right: done, the agent and the other tasks.
    fn end(&self, ui: &mut Ui, page: TaskPage) -> Option<ToolbarEvent> {
        let mut event = None;
        let keys = (Modifiers::CTRL | Modifiers::ALT, Key::Enter);
        let pressed = self.can_mark && ui.input_mut(|input| input.consume_key(keys.0, keys.1));
        if completion_icon(ui, Density::Desktop, self.done, self.can_mark).clicked() || pressed {
            event = Some(ToolbarEvent::Toggle);
        }
        if self.opens_agent
            && ReviewAction::OpenAgent
                .button(ui, Density::Desktop, true)
                .clicked()
        {
            event = Some(ToolbarEvent::OpenAgent);
        }
        let Some(pager) = self.pager.filter(|pager| pager.count > 1 && !self.alone) else {
            return event;
        };
        let colors = palette(ui.visuals());
        let (edge, _) = ui.allocate_exact_size(vec2(1., 16.), Sense::hover());
        ui.painter()
            .vline(edge.center().x, edge.y_range(), rule(colors));
        ui.spacing_mut().item_spacing.x = 1.;
        ui.add_space(6.);
        if turn(ui, Glyph::After, "Next task", pager.position < pager.count).clicked() {
            event = Some(ToolbarEvent::Next);
        }
        if turn(ui, Glyph::Before, "Previous task", pager.position > 1).clicked() {
            event = Some(ToolbarEvent::Previous);
        }
        if page != TaskPage::Narrow {
            ui.add_space(6.);
            let text = format!("{} of {}", pager.position, pager.count);
            let font = FontId::proportional(13.);
            let words = Passage::new(ui, text, font, colors.muted, 18.2, f32::INFINITY);
            let size = vec2(words.width(), words.height());
            let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
            words.show(ui, rect.min, response.id.with("words"));
        }
        event
    }
}

/// The arrow to the task above or below.
fn turn(ui: &mut Ui, arrow: Glyph, label: &str, enabled: bool) -> Response {
    let (id, rect) = ui.allocate_space(vec2(29., 32.));
    let builder = UiBuilder::new().max_rect(rect).id_salt(id);
    let mut ui = ui.new_child(builder);
    if !enabled {
        ui.disable();
    }
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    surface(&ui, rect, &response);
    let mut ink = palette(ui.visuals()).ink;
    if !enabled {
        ink = ink.gamma_multiply(0.84);
    }
    let mark = Rect::from_center_size(rect.center(), Vec2::splat(18.));
    arrow.paint(ui.painter(), mark, ink);
    response.on_hover_text(label)
}

/// Leads to the list. Its words give way first.
fn back(ui: &mut Ui, place: Rect, title: &str) -> Response {
    let font = semibold(13.);
    let ink = palette(ui.visuals()).ink;
    let words = Passage::clamped(ui, title, font, ink, 18.2, (place.width() - 30.).max(1.), 1);
    let size = vec2(words.width() + 30., 38.);
    let corner = pos2(place.left() - 4., place.center().y - size.y / 2.);
    let rect = Rect::from_min_size(corner, size);
    let response = ui.interact(rect, ui.id().with("back-to-tasks"), Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), "Back to Tasks"));
    surface(ui, rect, &response);
    let icon = Rect::from_center_size(rect.left_center() + vec2(12.5, 0.), Vec2::splat(17.));
    Icon::Left.paint(ui, icon, ink);
    let top = rect.center().y - words.height() / 2.;
    words.paint(ui, pos2(rect.left() + 26., top));
    response
}

fn surface(ui: &Ui, rect: Rect, response: &Response) {
    let colors = palette(ui.visuals());
    if response.hovered() {
        ui.painter().rect_filled(rect, 8, soft(colors));
    }
    if response.has_focus() {
        let ring = Stroke::new(1_f32, colors.accent);
        ui.painter().rect_stroke(rect, 8, ring, StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_shortcut_respects_the_review_state() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let modifiers = Modifiers::CTRL | Modifiers::ALT;
        for can_mark in [false, true] {
            let mut event = None;
            let input = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Key {
                    key: Key::Enter,
                    physical_key: Some(Key::Enter),
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let bar = TaskToolbar {
                        title: "Fix the export",
                        alone: false,
                        account: None,
                        opens_agent: false,
                        done: false,
                        can_mark,
                        pager: None,
                    };
                    event = bar.show(ui);
                });
            });
            assert_eq!(event, can_mark.then_some(ToolbarEvent::Toggle));
        }
    }
}
