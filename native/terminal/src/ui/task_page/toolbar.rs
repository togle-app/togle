//! The bar over the page of a task.
use super::{BarLead, PageBar, TaskPage, bar::surface, rule};
use crate::{
    theme::palette,
    ui::{
        Density, ReviewAction, TaskStatus, ToolbarIcon, completion_icon, glyph::Glyph,
        lines::Passage,
    },
};
use egui::{
    FontId, Key, Modifiers, Rect, Response, Sense, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType,
    vec2,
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
    /// Turns to the conversation, or back to the terminal.
    Read(bool),
    Toggle,
}

pub struct TaskToolbar<'a> {
    pub title: &'a str,
    /// The page took the place of the list, so a button leads back.
    pub alone: bool,
    /// The computer and the account that work on it.
    pub account: Option<(&'a str, &'a str)>,
    /// How the task stands while the agent's terminal fills the page. The bar
    /// then has the name of the task too.
    pub terminal: Option<TaskStatus>,
    pub opens_agent: bool,
    /// Whether the page has the conversation of an agent that has a terminal
    /// too. None when there is nothing to choose.
    pub reads: Option<bool>,
    pub done: bool,
    /// Someone can mark it as done or reopen it now.
    pub can_mark: bool,
    pub pager: Option<TaskPager>,
}

impl TaskToolbar<'_> {
    pub fn show(self, ui: &mut Ui) -> Option<ToolbarEvent> {
        self.show_with(ui, |_| ())
    }

    /// `more` draws what else someone can do, beside the pager.
    pub fn show_with(self, ui: &mut Ui, more: impl FnOnce(&mut Ui)) -> Option<ToolbarEvent> {
        let names = match self.account {
            Some((device, account)) => format!("{device}  ·  {account}"),
            None => String::new(),
        };
        let account = self.account;
        let bar = PageBar {
            title: self.title,
            alone: self.alone,
            lead: match self.terminal {
                Some(status) => Some(BarLead::Task(status, &names)),
                None => account.map(|(device, account)| BarLead::Account(device, account)),
            },
        };
        let (back, event) = bar.show(ui, |ui, page| self.end(ui, page, more));
        if back {
            Some(ToolbarEvent::Back)
        } else {
            event
        }
    }

    /// From the right: done, the agent and the other tasks.
    fn end(&self, ui: &mut Ui, page: TaskPage, more: impl FnOnce(&mut Ui)) -> Option<ToolbarEvent> {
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
        if let Some(reads) = self.reads {
            let label = if reads {
                "Back to terminal"
            } else {
                "Read the conversation"
            };
            let turn = ToolbarIcon::Chat.show(ui, Density::Desktop, reads, label);
            if turn.clicked() {
                event = Some(ToolbarEvent::Read(!reads));
            }
        }
        more(ui);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "terminal-accessibility")]
    #[test]
    fn every_button_keeps_its_place_while_the_agent_works_and_waits() {
        use crate::ui::stage::Stage;
        let names = [
            "Mark as done",
            "Open agent",
            "Linked sessions",
            "Next task",
            "Previous task",
        ];
        for width in [360., 620., 980.] {
            let stage = Stage::new(width);
            let places = |status| {
                let shown = stage.show(|ui| {
                    let bar = TaskToolbar {
                        title: "Fix the export",
                        alone: false,
                        account: Some(("This computer", "Claude Code · Work")),
                        terminal: status,
                        opens_agent: true,
                        reads: Some(status.is_none()),
                        done: false,
                        can_mark: true,
                        pager: Some(TaskPager {
                            position: 2,
                            count: 4,
                        }),
                    };
                    bar.show_with(ui, |ui| {
                        let more = crate::ui::ToolbarIcon::More;
                        more.show(ui, Density::Desktop, false, "Linked sessions");
                    });
                    ui.min_rect().height()
                });
                (names.map(|name| shown.at(name)), shown.answer)
            };
            let first = places(Some(TaskStatus::Working));
            assert_eq!(first, places(Some(TaskStatus::NeedsInput)));
            assert_eq!(first, places(Some(TaskStatus::Ready)));
            // The conversation has the same bar as the terminal.
            assert_eq!(first, places(None));
        }
    }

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
                        terminal: None,
                        opens_agent: false,
                        reads: None,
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
