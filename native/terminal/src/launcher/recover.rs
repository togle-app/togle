//! "Open terminal" on a failed check: the window opens a new session in the
//! profile and folder of that check, and offers the way back to where someone
//! was waiting.

use super::{Launcher, Page, asked::Origin, computers::Place, notes, notes::Tone};
use crate::services::{GONE, ServiceDestination, ServicePanel};
use eframe::egui;
use togle_native_terminal::view::Look;
use togle_session::{Action, Provider};

/// Where someone was when a failed check opened a terminal.
pub(super) struct WayBack {
    page: Page,
    /// Ask Geni was open over it.
    panel: bool,
    /// "Personal · Email"
    check: String,
    /// Codex shows its tools to someone who types "/mcp".
    codex: bool,
    /// The request for the terminal, to know its answer.
    asks: String,
    terminal: Terminal,
}

/// The session that the check asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Terminal {
    /// The host has not answered.
    Asked,
    /// The session and the process that the start made.
    Opened(u64, u32),
    /// The start failed, or nobody knows what became of it.
    Missing,
}

#[derive(Clone, Copy)]
enum Press {
    Back,
    Dismiss,
}

impl Launcher {
    /// Opens the terminals that failed checks asked for. Nothing opens for a
    /// failure that is over, or for a profile that this computer lost.
    pub(super) fn serve_terminals(&mut self, ctx: &egui::Context) {
        for calendar in [false, true] {
            let panel = match calendar {
                true => &mut self.meetings,
                false => &mut self.inbox,
            };
            let Some((failure, end)) = panel.take_terminal() else {
                continue;
            };
            let end = end.and_then(|place| {
                let ServiceDestination::Setup { profile, folder } = place else {
                    return Err(GONE);
                };
                let mut known = self.setup.known_profiles().into_iter();
                let own = known.find(|one| one.schedule_key() == profile);
                let own = own.ok_or(GONE)?;
                let start = Action::LaunchProfile {
                    provider: own.provider,
                    id: own.id.clone(),
                    folder,
                };
                Ok((own.provider == Provider::Codex, start))
            });
            ctx.request_repaint();
            match end {
                Err(words) => {
                    panel.refuse(failure.job, words);
                    self.check_note = Some(words);
                }
                Ok((codex, start)) => {
                    let check = panel.recovery_of(failure.job);
                    let check = check.map_or_else(|| "a check".to_owned(), |one| one.name());
                    self.leave_for_terminal(ctx, check, codex, start);
                }
            }
        }
    }

    fn leave_for_terminal(
        &mut self,
        ctx: &egui::Context,
        check: String,
        codex: bool,
        start: Action,
    ) {
        self.way_back = Some(WayBack {
            page: self.page,
            panel: self.geni.open,
            check,
            codex,
            asks: format!("{start:?}"),
            terminal: Terminal::Asked,
        });
        self.check_note = None;
        // Ask Geni shows the same conversation and draft on the way back.
        self.geni.areas.hold();
        // These dialogs would lie over the terminal.
        ServicePanel::close_status(&mut self.inbox);
        ServicePanel::close_status(&mut self.meetings);
        self.geni.reveal_destination(ctx);
        if self.over().is_some() {
            self.leave_over();
            self.give_back();
        }
        self.show_agents();
        self.error = None;
        self.request(ctx, Origin::Page, start);
    }

    /// The host answered a start. The way back takes the session of the one
    /// that it asked for, and of no other.
    pub(super) fn terminal_answered(
        &mut self,
        from: Origin,
        asked: &str,
        opened: Option<(u64, u32)>,
    ) {
        let waits = |way: &&mut WayBack| way.terminal == Terminal::Asked && way.asks == asked;
        if from == Origin::Page
            && let Some(way) = self.way_back.as_mut().filter(waits)
        {
            way.terminal = match opened {
                Some((id, pid)) => Terminal::Opened(id, pid),
                None => Terminal::Missing,
            };
        }
    }

    /// The terminal in front is that of this process. A session of another
    /// computer can be in front, and a restart gives a session a new process.
    fn shows_process(&self, session: u64, process: u32) -> bool {
        let mut rows = self.sessions.iter();
        self.in_front() == Some(Place::Local(session))
            && rows.any(|row| (row.id, row.pid) == (session, process))
    }

    /// The lines below the page about a terminal that opened or did not.
    pub(super) fn show_check_notes(&mut self, ctx: &egui::Context) {
        if let Some(words) = self.check_note {
            let close = [(Look::Text, "Close", ())];
            if notes::below(ctx, "check-refused", Tone::Quiet, words, close).is_some() {
                self.check_note = None;
                ctx.request_repaint();
            }
        }
        let Some(way) = &self.way_back else {
            return;
        };
        // Someone went back without the button.
        if way.page == self.page && (way.page != Page::Agents || self.geni.open) {
            self.way_back = None;
            return;
        }
        if self.page != Page::Agents {
            return;
        }
        let back = match (way.panel, way.page) {
            (false, Page::Inbox) => "Back to Inbox",
            (false, Page::Meetings) => "Back to Calendar",
            _ => "Back to conversation",
        };
        let tools = match way.codex {
            true => " Type /mcp to see available tools.",
            false => "",
        };
        // The account is named under its own terminal only.
        let words = match way.terminal {
            Terminal::Asked => "The terminal for this check has not opened yet.".to_owned(),
            Terminal::Missing => {
                "Togle could not confirm a new terminal for this check.".to_owned()
            }
            Terminal::Opened(session, process) if self.shows_process(session, process) => {
                format!("This terminal is for {}.{tools}", way.check)
            }
            Terminal::Opened(..) => return,
        };
        let buttons = [
            (Look::Soft, back, Press::Back),
            (Look::Text, "Dismiss", Press::Dismiss),
        ];
        let pressed = notes::below(ctx, "way-back", Tone::Quiet, &words, buttons);
        let Some(pressed) = pressed else {
            return;
        };
        ctx.request_repaint();
        let way = self.way_back.take();
        let (Press::Back, Some(way)) = (pressed, way) else {
            return;
        };
        self.page = way.page;
        if way.panel {
            self.geni.open = true;
        }
    }
}
