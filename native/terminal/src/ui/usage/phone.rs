//! The panel on the phone's Agents page, as `DeviceUsage` in
//! `mobile/src/Agents.tsx`.
use super::{Density, UsagePanel, UsageSource, heading};
use crate::{
    theme::{palette, semibold},
    ui::{
        Icon,
        lines::Passage,
        phone_page::{panel, rule},
        roster::RosterDevice,
    },
};
use egui::{Rect, Ui, Vec2, pos2, vec2};

/// The room at both sides of the panel.
pub(super) const SIDE: f32 = 13.;

impl UsagePanel {
    /// The whole panel. Returns the device whose reading someone wants again.
    pub fn phone<'a>(
        &mut self,
        ui: &mut Ui,
        devices: &'a [RosterDevice<'a>],
        now: u64,
    ) -> Option<&'a str> {
        panel(ui, 12, |ui| {
            let icon = Some(Icon::Usage);
            if heading(ui, Density::Touch, icon, "Agent usage", self.open).clicked() {
                self.open = !self.open;
            }
            if !self.open {
                return None;
            }
            let sources: Vec<_> = devices.iter().map(source).collect();
            self.totals(ui, Density::Touch, &sources);
            let mut retry = None;
            for (device, source) in devices.iter().zip(&sources) {
                device_line(ui, device);
                if self.device(ui, Density::Touch, source, now) {
                    retry = Some(device.id);
                }
            }
            retry
        })
    }
}

fn source<'a>(device: &RosterDevice<'a>) -> UsageSource<'a> {
    UsageSource {
        device: device.id,
        name: device.name,
        reading: device.usage,
    }
}

/// The name of a device over its accounts.
fn device_line(ui: &mut Ui, device: &RosterDevice<'_>) {
    let colors = palette(ui.visuals());
    let width = ui.available_width();
    let (id, line) = ui.allocate_space(vec2(width, 1. + 11. + 17. + 6.));
    rule(ui, line);
    let middle = line.top() + 12. + 8.5;
    let place = pos2(line.left() + SIDE + 7., middle);
    let place = Rect::from_center_size(place, Vec2::splat(14.));
    Icon::host(device.server).paint(ui, place, colors.muted);
    let start = place.right() + 6.;
    let room = line.right() - SIDE - start;
    let name = Passage::clamped(ui, device.name, semibold(12.), colors.muted, 17., room, 1);
    name.show(ui, pos2(start, middle - 8.5), id.with("name"));
}
