//! Starts a session. The dialog of it says where and with which agent.
use super::{Launcher, agents::Spot};
use eframe::egui;
use togle_native_terminal::pages::tree::start::Kind;

impl Launcher {
    /// Opens New session. `spot` says where it starts and `kind` which of
    /// Terminal, Agent and Geni it opens with. The buttons of the sidebar and
    /// of the lists call this.
    pub(super) fn new_session(&mut self, ctx: &egui::Context, spot: Spot, kind: Kind) {
        self.open_new(ctx, spot, kind);
    }

    /// New session with Geni chosen, to start an agent that leads others.
    pub(super) fn new_lead(&mut self, ctx: &egui::Context) {
        self.new_session(ctx, Spot::default(), Kind::Geni);
    }
}
