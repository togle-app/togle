//! The panel shows Inbox or Calendar as a whole, or the agent of one account.
use super::{Client, Destination, Geni, Surroundings, focus_in};
use crate::geni::facts::Opened;
use eframe::egui::{Rect, Ui};
use togle_native_terminal::areas::Want;
use togle_native_terminal::pages::{accounts::Area, geni::Room};

impl Geni {
    /// Opens the panel on everything in the area.
    pub(crate) fn open_area(&mut self, area: Area) {
        self.leave_for_area();
        self.areas.manage(area);
    }

    /// Someone asked for the area, so nothing else of the panel stays over it.
    fn leave_for_area(&mut self) {
        self.open = true;
        self.end_launch();
        #[cfg(windows)]
        self.earlier.close();
        self.ask_main();
    }

    /// Opens the panel on the agents of the area's accounts.
    pub(crate) fn open_picker(&mut self, area: Area) {
        let closed = !self.open;
        self.leave_for_area();
        self.areas.pick(area, closed);
    }

    /// The same from the list of Geni sessions, which stays under the agents.
    pub(crate) fn open_picker_from_list(&mut self, area: Area) {
        self.leave_for_area();
        self.areas.pick_from_list(area);
    }

    /// Draws the area or the agent, and does what belongs to the panel. The
    /// window does the rest of what was asked for.
    pub(super) fn show_areas(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        room: Room,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        if self.escaped(ui) {
            if !self.areas.back() {
                self.close();
            }
            ui.ctx().request_repaint();
            return None;
        }
        let name = self.assistant.name().to_owned();
        let open = around.around.open.as_ref();
        let open = open.filter(|open| open.about().is_some());
        let beside = open.map(Opened::is_event);
        let mark = self.mark();
        self.areas.show(ui, rect, room.narrow, &name, mark, beside);
        self.sight.focused = focus_in(ui, rect);
        let wants = std::mem::take(&mut self.areas.wants);
        let mut go = None;
        for want in wants {
            match want {
                Want::Close => self.close(),
                Want::Sessions => go = Some(Destination::Sessions),
                Want::Settings if self.assistant.available() => go = Some(Destination::Assistant),
                Want::Settings => go = Some(Destination::AiConnection),
                Want::Beside => {
                    let about = around.around.open.as_ref().and_then(Opened::about);
                    self.turn_to(about);
                }
                other => self.areas.wants.push(other),
            }
        }
        let _ = client;
        go
    }
}
