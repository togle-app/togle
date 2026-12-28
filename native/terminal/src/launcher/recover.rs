//! "Open terminal" on a failed check: the window opens a new session in the
//! profile and folder of that check, and offers the way back to where someone
//! was waiting.

use super::{Launcher, Page, notes, notes::Tone};
use crate::services::{GONE, ServiceDestination, ServicePanel};
use eframe::egui;
use togle_native_terminal::view::Look;

/// Where someone was when a failed check opened a terminal.
pub(super) struct WayBack {
    page: Page,
    /// Ask Geni was open over it.
    panel: bool,
    /// "Personal · Email"
    check: String,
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
                let known = self.setup.known_profiles();
                let there = matches!(&place, ServiceDestination::Setup { profile, .. }
                    if known.iter().any(|one| one.schedule_key() == *profile));
                there.then_some(place).ok_or(GONE)
            });
            ctx.request_repaint();
            match end {
                Err(words) => {
                    panel.refuse(failure.job, words);
                    self.check_note = Some(words);
                }
                Ok(place) => {
                    let check = panel.recovery_of(failure.job);
                    let check = check.map_or_else(|| "a check".to_owned(), |one| one.name());
                    self.leave_for_terminal(ctx, check, place);
                }
            }
        }
    }

    fn leave_for_terminal(
        &mut self,
        ctx: &egui::Context,
        check: String,
        place: ServiceDestination,
    ) {
        self.way_back = Some(WayBack {
            page: self.page,
            panel: self.geni.open,
            check,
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
        self.follow_service(ctx, Some(place));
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
        let words = format!("This terminal is for {}.", way.check);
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
