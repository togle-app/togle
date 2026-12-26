//! The card of one shell of a window, and which terminal holds its port.
use super::{Around, Shell, Wish};
use crate::PaneId;
use eframe::egui::{Rect, Ui};
use togle_native_terminal::port_help;
use togle_session::shell::{Conflict, Holder};

#[derive(Default)]
pub(super) struct Port {
    card: port_help::Port,
    /// The terminal of another session that holds the port, and its name.
    pub other: Option<(u64, String)>,
}

impl Port {
    pub fn holder(&self) -> Option<u64> {
        match self.card.found()?.holder {
            Holder::Session(session) => Some(session),
            _ => None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: PaneId,
        shell: &mut impl Shell,
        room: Rect,
        around: &Around,
    ) -> Option<Wish> {
        let here = shell.number()?;
        let typed = self.card.turn(ui.ctx(), shell);
        let typed = typed.then_some(Wish::Type(id));
        let Some(found) = self.card.found() else {
            return typed;
        };
        let (holder, go) = self.held(here, found, around);
        let name = go.as_ref().map(|(_, name)| name.as_str());
        let computer = &around.computer;
        if self.card.show(ui, shell, room, computer, &holder, name) {
            return go.map(|(id, _)| Wish::Go(id));
        }
        typed
    }

    /// Who listens there in one sentence, and the terminal to look at.
    pub(super) fn held(
        &self,
        here: u64,
        found: &Conflict,
        around: &Around,
    ) -> (String, Option<(PaneId, String)>) {
        let number = match &found.holder {
            Holder::Session(session) => Some(*session),
            Holder::Pane(id) => around.number(id.as_deref()),
            Holder::Elsewhere | Holder::Program(_) | Holder::Unknown => None,
        };
        let own = number == Some(here);
        let place = number.filter(|_| !own).and_then(|number| {
            if let Some((id, name)) = around.name(number) {
                return Some((name.to_owned(), id, name.to_owned()));
            }
            let (_, name) = self.other.as_ref().filter(|(other, _)| *other == number)?;
            let id = PaneId::Shell(number);
            Some((format!("a terminal of “{name}”"), id, format!("“{name}”")))
        });
        let name = place.as_ref().map(|(name, ..)| name.as_str());
        let words = port_help::held(&found.holder, own, name);
        (words, place.map(|(_, id, name)| (id, name)))
    }
}
