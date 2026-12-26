//! The header of a session over its terminal, the sheet with its details and
//! the notes below the header.
use super::{
    super::session_bar::{BarAction, SessionBar},
    Around, Below, LiveTerminal, SessionAction, ViewAction, shells,
};
use eframe::egui::{self, Ui};
use togle_native_terminal::{
    pages::session::Press,
    terminal_look,
    theme::palette,
    ui::{BarTone, Density, Symbol, bar_button, bar_button_width, paragraph, thread::SessionFacts},
    view::{self, Look},
};

const TOUCH: Density = Density::Touch;
/// The least height of a note, and the room between its words and its button.
const NOTE: f32 = 32.;
const GAP: f32 = 7.;

impl Below {
    fn name(self) -> &'static str {
        match self {
            Self::Agents => "list",
            Self::Page(page) => page.title(),
            Self::Conversation => "conversation",
        }
    }
}

/// `.terminal-alert`: words between the header and the terminals, and a button
/// that does something about them. Returns whether someone pressed it.
pub(super) fn note(ui: &mut Ui, text: &str, does: Option<&str>) -> bool {
    let p = palette(ui.visuals());
    let words = |ui: &mut Ui| {
        let font = egui::FontId::proportional(13.);
        paragraph(ui, text, font, p.warn, 20.);
    };
    let margin = egui::Margin::symmetric(17, 5);
    let note = egui::Frame::NONE.fill(p.warn_bg).inner_margin(margin);
    let note = note.show(ui, |ui| {
        let row = egui::vec2(ui.available_width(), NOTE);
        let middle = egui::Layout::left_to_right(egui::Align::Center);
        let row = ui.allocate_ui_with_layout(row, middle, |ui| {
            let room = does.map_or(0., |does| bar_button_width(ui, does) + GAP);
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width() - room);
                words(ui);
            });
            let does = does?;
            ui.add_space((ui.available_width() - room + GAP).max(0.));
            Some(bar_button(ui, does, BarTone::Link, true).clicked())
        });
        row.inner.unwrap_or_default()
    });
    note.inner
}

impl LiveTerminal {
    pub(super) fn header(&mut self, ui: &mut Ui, around: &Around<'_>) -> Option<ViewAction> {
        let mut action = None;
        let details = !self.keys.pending() && !self.yolo_control.is_open();
        let task = self.task.clone();
        let chat = around.below != Below::Conversation && task.can_read;
        let bar = SessionBar {
            host: around.host,
            task: Some(&task),
            linked: around.task == Some(SessionAction::Open),
            geni: around.geni.as_ref(),
            focus: around.focus,
        };
        // The header of a Geni session has a Chat of its own.
        let leads = around.geni.as_ref().is_some_and(|one| one.linked.is_some());
        match bar.show(ui, around.below.name(), details) {
            Some(BarAction::Details) => self.details = true,
            Some(BarAction::Press(Press::Task)) if !around.ready => {}
            Some(BarAction::Press(Press::Task)) => {
                action = Some(ViewAction::Task(SessionAction::Open));
            }
            Some(BarAction::Press(Press::Back)) if !leads => {
                action = Some(ViewAction::Back);
            }
            Some(BarAction::Press(press)) => action = Some(ViewAction::Leave(press)),
            None => {}
        }
        if self.details {
            self.stop_typing(ui);
            let facts = SessionFacts {
                updated: (task.updated_at > 0).then_some(task.updated_at),
                ..SessionFacts::default()
            };
            if bar.sheet(ui, &facts, |ui| {
                let p = view::colors(ui);
                if let Some(index) = self.selected.checked_sub(1)
                    && let Some(pane) = self.panes.get(index)
                {
                    let name = view::strong(p, shells::name(index, pane));
                    view::show_flow::<()>(ui, name.id("shell"));
                }
                let ready = !self.editing;
                let task = around.task.map(|task| {
                    let button = task.button(p, around.ready && ready);
                    button.map(ViewAction::Task)
                });
                let chat = chat.then(|| {
                    let words = if leads { "Agent chat" } else { "Chat" };
                    view::btn_with(p, Look::Outline, Symbol::GeniSpark, words)
                        .disabled(!ready)
                        .reach(44.)
                        .on(ViewAction::Chat)
                });
                if task.is_some() || chat.is_some() {
                    let buttons = view::row().wrap().gap(8.).maybe(task).maybe(chat);
                    let seen = view::show_flow(ui, buttons.id("buttons"));
                    action = seen.actions.into_iter().next().or(action.take());
                }
                let title = view::h3(p, "Terminal colors and text");
                view::show_flow::<()>(ui, title.id("look"));
                self.restyled |= terminal_look::controls(ui, TOUCH);
                let help = "Hold a word to select it. Drag to extend the selection. In apps that accept mouse clicks, tap with the keyboard open to click.";
                view::show_flow::<()>(ui, view::small(p, help).id("help"));
                action.is_some()
            }) {
                self.details = false;
            }
        }
        action
    }
}
