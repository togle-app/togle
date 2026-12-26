//! The panel while it shows the live meeting. Its header belongs to Geni, and
//! the page of the Calendar draws the room below it.
use super::{Client, Destination, Geni, Surroundings, focus_in};
use eframe::egui::{LayerId, Rect, Ui};
use togle_native_terminal::{
    pages::geni::{self as page, Body, Head, Room},
    view::{self, block},
};

/// The room for the live meeting.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Space {
    pub layer: LayerId,
    pub rect: Rect,
    /// The one of the whole panel.
    pub room: Room,
}

/// What the panel keeps of this mode.
#[derive(Default)]
pub(in crate::geni) struct Live {
    shows: bool,
    space: Option<Space>,
}

impl Geni {
    /// Opens the panel with the live meeting.
    pub(crate) fn open_live(&mut self) {
        self.open = true;
        self.sight.live.shows = true;
    }

    /// The room for the live meeting, while the panel shows it in this frame.
    pub(crate) fn take_live(&mut self) -> Option<Space> {
        self.sight.live.space.take()
    }

    pub(in crate::geni) fn shows_live(&self) -> bool {
        self.sight.live.shows
    }

    /// Goes to the live meeting, or back to the conversation.
    pub(in crate::geni) fn turn_live(&mut self, live: bool) {
        self.take_focus |= self.sight.live.shows && !live;
        self.sight.live.shows = live;
    }

    pub(super) fn modes(&self, around: &Surroundings<'_>) -> Head {
        Head::Modes {
            live: self.shows_live(),
            call: around.around.records,
            without: None,
        }
    }

    pub(super) fn live(
        &mut self,
        ui: &mut Ui,
        room: Room,
        client: &mut Client,
        around: &Surroundings<'_>,
    ) -> Option<Destination> {
        if self.escaped(ui) {
            self.close();
            ui.ctx().request_repaint();
            return None;
        }
        let rect = ui.max_rect();
        let page = page::Geni {
            name: self.assistant.name().to_owned(),
            manage: false,
            mark: self.mark(),
            head: self.modes(around),
            body: Body::Own(block().id("live-meeting").grow()),
        };
        let seen = view::show(ui, rect, page::geni(view::colors(ui), page, room));
        // The first frame of a new layer only measures it.
        if !ui.is_sizing_pass() {
            self.sight.live.space = seen.place("live-meeting").map(|rect| Space {
                layer: ui.layer_id(),
                rect,
                room,
            });
        }
        self.sight.focused = focus_in(ui, rect);
        let mut opened = None;
        for action in seen.actions {
            ui.ctx().request_repaint();
            opened = self.press(ui, action, client, around, &[]).or(opened);
        }
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_from_a_page_leaves_the_live_meeting() {
        let mut geni = Geni::default();
        geni.open_live();
        assert!(geni.open && geni.shows_live());
        geni.ask("What needs my attention?".into());
        assert!(!geni.shows_live());
        geni.open_live();
        // The box of the conversation gets the keyboard back.
        geni.take_focus = false;
        geni.turn_live(false);
        assert!(!geni.shows_live() && geni.take_focus);
        geni.take_focus = false;
        geni.turn_live(false);
        assert!(!geni.take_focus, "it showed the conversation already");
    }
}
