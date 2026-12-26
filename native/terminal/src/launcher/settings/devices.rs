//! The computers and phones of the group, what they may do here, and pairing.
use super::{Launcher, show};
use crate::{
    devices::DeviceWish,
    launcher::agents::{Spot, plan::Which},
    plans::Feature,
};
use eframe::egui::Context;
use togle_native_terminal::pages::{settings::Page, tree::Filter};

impl Launcher {
    pub(super) fn show_device_settings(&mut self, ctx: &Context) -> bool {
        self.devices.refresh(ctx, &mut self.client);
        self.follow_access();
        if self.devices.refused() {
            self.offer(Some(Feature::RemoteAccess));
        }
        let computers = self.computers();
        let agents = &self.agents;
        let pinned = |device: Option<&str>| agents.pinned_folders(device);
        let page: Page<'_, _> = self.devices.page(&computers, &pinned);
        let (pressed, close) = show(ctx, &mut self.settings.place, page);
        for press in pressed {
            match self.devices.take(press, ctx, &mut self.client) {
                Some(DeviceWish::Remote) => self.offer(Some(Feature::RemoteAccess)),
                Some(DeviceWish::Server) => {
                    self.leave_settings();
                    self.geni.ask("/setup-vps".into());
                }
                Some(DeviceWish::Sessions(device)) => self.show_sessions_of(ctx, device),
                Some(DeviceWish::Folders(device)) => {
                    let spot = Spot {
                        device,
                        ..Spot::default()
                    };
                    self.open_folders(ctx, spot);
                }
                None => {}
            }
        }
        close
    }

    /// The list with only the sessions of this computer, or of a paired one.
    fn show_sessions_of(&mut self, ctx: &Context, device: Option<String>) {
        self.agents.which = device.map_or(Which::Here, Which::Paired);
        self.session_search.clear();
        self.filter = Filter::All;
        self.leave_settings();
        if !self.lists_sessions() {
            self.browse_sessions(ctx);
        }
        ctx.request_repaint();
    }
}
