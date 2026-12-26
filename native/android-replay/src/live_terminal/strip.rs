//! All terminals of a session, in the strip above the screen.
use super::{super::agents::program, LiveTerminal, shells};
use eframe::egui::Ui;
use togle_native_terminal::{
    pages::terminal::{Strip, StripPress, Tab, strip},
    theme::palette,
    ui::AgentMark,
    view,
};

impl LiveTerminal {
    pub(super) fn tabs(&mut self, ui: &mut Ui) {
        let reveals = std::mem::take(&mut self.reveal_tab);
        let controls = self.native_controls();
        let allows = |close: Option<&str>| {
            let offer = self.offer.as_ref().filter(|_| controls);
            offer.is_some_and(|offer| offer.allows(&offer.token, close))
        };
        let tab = |index: usize, key: &str, name: String, mark| Tab {
            key: key.to_owned(),
            name,
            mark,
            selected: self.selected == index,
            reveals: reveals && self.selected == index,
            closes: index > 0 && allows(Some(key)),
        };
        let mark = AgentMark::reported(&self.task.agent);
        let agent = tab(0, "agent", program(&self.task).to_owned(), mark);
        // Someone who only reads has the terminal of the agent alone.
        let beside = self.panes.iter().filter(|_| controls).enumerate();
        let beside =
            beside.map(|(index, pane)| tab(index + 1, &pane.id, shells::name(index, pane), None));
        let page = Strip {
            tabs: std::iter::once(agent).chain(beside).collect(),
            adds: allows(None),
            works: self.error.is_none() && self.marking.is_none(),
            finds: !self.screen.is_empty() && self.marking.is_none(),
        };
        let seen = view::show_flow(ui, strip(palette(ui.visuals()), page));
        let id = |index: usize| {
            let pane = index.checked_sub(1).and_then(|index| self.panes.get(index));
            pane.map(|pane| pane.id.clone())
        };
        // While the computer opens or closes a shell, the tabs only look as
        // if they worked. They would flicker otherwise.
        match seen.actions.first() {
            Some(StripPress::Choose(index)) if !self.editing && *index != self.selected => {
                self.requested_pane = Some(id(*index));
                ui.ctx().request_repaint();
            }
            Some(StripPress::Close(index)) => {
                if let Some(pane) = id(*index) {
                    self.change_pane(ui, Some(pane));
                }
            }
            Some(StripPress::Add) => self.change_pane(ui, None),
            Some(StripPress::Find) => {
                self.stop_typing(ui);
                self.screen.look_for_words();
                ui.ctx().request_repaint();
            }
            _ => {}
        }
    }
}
