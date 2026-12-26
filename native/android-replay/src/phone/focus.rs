//! The focus mode of a terminal. The strip at the bottom of the phone and
//! everything in the header but the name stay away until someone leaves it.
use super::Phone;
use eframe::egui::Context;

pub(super) struct Focus {
    host: String,
    session: String,
    /// The Geni session showed its chat before, and shows it again afterwards.
    chat: bool,
}

impl Focus {
    /// A Geni session that shows its chat now. Its terminal opens for this.
    pub(super) fn after_chat(host: String, session: u64) -> Self {
        Self {
            host,
            session: session.to_string(),
            chat: true,
        }
    }
}

impl Phone {
    /// Whether the terminal on the screen has it for itself.
    pub(super) fn focused(&self) -> bool {
        let terminal = self.terminal.as_ref().filter(|_| self.terminal_visible);
        let focus = self.focus.as_ref();
        terminal
            .zip(focus)
            .is_some_and(|(terminal, focus)| terminal.is(&focus.host, &focus.session))
    }

    /// Runs before anything is drawn. The focus mode ends with its terminal,
    /// and waits for one that still has to open.
    pub(super) fn follow_focus(&mut self) {
        if !self.focused() && !self.agents.chose() {
            self.focus = None;
        }
    }

    pub(super) fn toggle_focus(&mut self, ctx: &Context) {
        if self.focused() {
            if self.focus.take().is_some_and(|focus| focus.chat) {
                self.leave_terminal();
            }
        } else if let Some(terminal) = &self.terminal {
            let (host, task) = terminal.session();
            self.focus = Some(Focus {
                host,
                session: task.key,
                chat: false,
            });
        }
        ctx.request_repaint();
    }
}
