//! The shells of a paired computer beside its agent. That computer reads their
//! output and checks their ports, and nothing of this one is asked for either.
use super::{LATER, Pane, TerminalClient, Terminals};
use crate::{
    shell_help::{Around, Shell, Wish, helped},
    terminal_layout::PaneId,
    terminal_pane::Screen,
};
use eframe::egui::{Context, Ui};
use std::sync::mpsc::{SyncSender, sync_channel};
use togle_native_terminal::{
    Frame,
    port_help::{Answer, Prompt},
};
use togle_session::{
    Action, PairedTerminalRequest, Reply,
    shell::{Help, Helped, UNCLEAR},
};

/// A question about a shell until its computer answers.
pub(super) struct Asking {
    help: Help,
    ticket: Option<u64>,
    tell: SyncSender<Result<Helped, String>>,
}

/// The first terminal has the number 0 in its window, and a shell beside it
/// the one of its place.
fn number(id: PaneId) -> u64 {
    match id {
        PaneId::Primary => 0,
        PaneId::Shell(number) => number,
    }
}

impl Terminals {
    /// The names of the terminals in this window, for their notes.
    pub(super) fn around(&self) -> Around {
        let panes = self.panes.values().map(|pane| {
            let id = pane.view_id();
            (number(id), id, pane.title.clone())
        });
        let ids = self.panes.iter();
        let ids = ids.map(|(id, pane)| (id.clone(), number(pane.view_id())));
        Around::paired(
            &self.computer,
            &self.program,
            ids.collect(),
            panes.collect(),
        )
    }

    fn pane(&mut self, wanted: u64) -> Option<&mut Pane> {
        let mut panes = self.panes.values_mut();
        panes.find(|pane| number(pane.view_id()) == wanted)
    }

    /// Does what someone pressed beside a shell.
    pub(super) fn follow_wish(&mut self, ctx: &Context, wish: Wish) {
        ctx.request_repaint();
        let id = match wish {
            Wish::Ask(number) => {
                self.asked = Some(number);
                return;
            }
            Wish::Go(id) => {
                self.layout.zoom = None;
                id
            }
            Wish::Type(id) => id,
        };
        if let Some(pane) = self.pane(number(id)) {
            pane.focus = true;
            self.layout.current = id;
        }
    }

    /// The shell with this number, and what the window calls it.
    pub(in crate::devices) fn shell(&mut self, number: u64) -> Option<(&mut impl Shell, String)> {
        let name = self.around().name(number)?.1.to_owned();
        Some((self.pane(number)?, name))
    }

    pub(in crate::devices) fn tell(&mut self, (number, title, text): (u64, String, String)) {
        if let Some(pane) = self.pane(number) {
            pane.screen.note(&title, text);
        }
    }

    /// The agent of these terminals ended while a shell goes on.
    pub(in crate::devices) fn agent_ended(&self) -> bool {
        self.panes.get(&None).is_some_and(|pane| pane.read_only)
    }
}

impl Pane {
    /// Hands the questions over and passes on what came back.
    pub(super) fn answer(&mut self, ctx: &Context, client: &mut impl TerminalClient) {
        let Some(handle) = self.handle else {
            self.asks.clear();
            return;
        };
        for mut asking in std::mem::take(&mut self.asks) {
            let action = match asking.ticket {
                Some(ticket) => Action::DeviceRead { ticket },
                None => Action::PairedTerminal {
                    handle,
                    request: PairedTerminalRequest::Shell { ask: asking.help },
                },
            };
            let said = match client.call(action) {
                Ok(Reply::DeviceReadTicket(ticket)) => {
                    asking.ticket = Some(ticket);
                    self.asks.push(asking);
                    continue;
                }
                Ok(Reply::DeviceReadPending) => {
                    self.asks.push(asking);
                    continue;
                }
                Ok(Reply::Error(error)) => Err(error),
                Ok(reply) => helped(reply, asking.help).ok_or_else(|| UNCLEAR.to_owned()),
                Err(error) => Err(error.to_string()),
            };
            let _ = asking.tell.send(said);
            ctx.request_repaint();
        }
        if !self.asks.is_empty() {
            ctx.request_repaint_after(LATER);
        }
    }
}

impl Shell for Pane {
    fn number(&self) -> Option<u64> {
        self.handle.map(|_| number(self.view_id()))
    }

    fn able(&self) -> bool {
        self.helps
    }

    fn runs(&self) -> bool {
        self.takes_keys()
    }

    fn screen(&self) -> &Screen {
        &self.screen
    }
}

impl Prompt for Pane {
    fn newest(&self) -> Option<(u64, &Frame)> {
        let live = self.takes_keys() && !self.earlier;
        let newest = live && self.history == 0 && self.position() == 0;
        let frame = self.screen.frame.as_ref().filter(|_| newest)?;
        Some((self.drawn, frame))
    }

    fn cursor_end(&self, ui: &Ui) -> Option<f32> {
        self.newest()?;
        self.screen.cursor_end(ui)
    }

    fn typing(&self) -> bool {
        self.screen.busy()
            || !self.input.is_empty()
            || self.live.sending
            || self.writing
            || self.files.is_some()
            || self.upload.is_some()
    }

    /// Only a window on that computer holds the keys, so there is nothing to
    /// give away.
    fn lend(&mut self) -> bool {
        !self.typing()
    }

    fn ask(&mut self, ctx: &Context, help: Help) -> Answer {
        let (tell, answer) = sync_channel(1);
        self.asks.push(Asking {
            help,
            ticket: None,
            tell,
        });
        ctx.request_repaint();
        answer
    }
}

#[cfg(test)]
mod tests;
