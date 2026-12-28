//! "Open terminal" on a failed check. The host shows the account agent of that
//! check and starts it once, and the window offers the way back to where
//! someone was.

use super::{Launcher, Page, notes, notes::Tone};
use crate::{
    launcher::refresh::Errand,
    services::{GONE, ServiceDestination, ServicePanel},
};
use eframe::egui;
use togle_native_terminal::{pages::recover::ACCESS, view::Look};
use togle_session::{Action, Reply, account_agents};

const SILENT: &str = "Togle did not answer, so no terminal was opened. Try again.";

/// A press on "Open terminal" that is on its way, or what stands in its place.
pub(super) struct Asked {
    /// The number of the check.
    job: u64,
    /// "Personal · Email"
    check: String,
    calendar: bool,
    /// The page, and whether Ask Geni was open over it.
    from: (Page, bool),
    answer: Answer,
}

enum Answer {
    Waits(Errand),
    /// The saved conversation can't open again, with the words of the host.
    Gone(String),
}

#[derive(Clone, Copy)]
enum Press {
    Back,
    Details,
    Again,
    Dismiss,
}

impl Launcher {
    /// Opens the account agents that failed checks asked for. Nothing opens for
    /// a profile that this computer lost.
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
                let ServiceDestination::Setup { profile, .. } = place else {
                    return Err(GONE);
                };
                let mut known = self.setup.known_profiles().into_iter();
                let own = known.any(|one| one.schedule_key() == profile);
                own.then_some(()).ok_or(GONE)
            });
            ctx.request_repaint();
            match end {
                Err(words) => {
                    panel.refuse(failure.job, words);
                    self.check_note = Some(words.to_owned());
                }
                Ok(()) => {
                    let check = panel.check_name(failure.job);
                    let asked = Asked {
                        job: failure.job,
                        check: check.unwrap_or_else(|| "a check".to_owned()),
                        calendar,
                        from: (self.page, self.geni.open),
                        answer: Answer::Gone(String::new()),
                    };
                    self.ask_account_agent(ctx, asked, false);
                }
            }
        }
        self.take_account_agent(ctx);
    }

    fn ask_account_agent(&mut self, ctx: &egui::Context, asked: Asked, again: bool) {
        // Another press while one is on its way is the same one.
        let waits = |old: &Asked| old.job == asked.job && matches!(old.answer, Answer::Waits(_));
        if self.asked_account.as_ref().is_some_and(waits) {
            return;
        }
        let open = Action::OpenAccountAgent {
            job: asked.job,
            again,
        };
        self.check_note = None;
        let answer = Answer::Waits(Errand::start(&mut self.client, open));
        self.asked_account = Some(Asked { answer, ..asked });
        self.take_account_agent(ctx);
    }

    fn take_account_agent(&mut self, ctx: &egui::Context) {
        let here = (self.page, self.geni.open);
        let Some(asked) = &self.asked_account else {
            return;
        };
        // Someone who went on meanwhile stays there.
        if asked.from != here {
            self.asked_account = None;
            return;
        }
        let Answer::Waits(errand) = &asked.answer else {
            return;
        };
        let Some(end) = errand.take(&self.client) else {
            return;
        };
        let Some(asked) = self.asked_account.take() else {
            return;
        };
        ctx.request_repaint();
        match end {
            Ok(Reply::AccountAgent(account_agents::Opened::Open { row })) => {
                self.reveal_account_agent(ctx, *row, asked);
            }
            Ok(Reply::AccountAgent(account_agents::Opened::Gone { words })) => {
                let answer = Answer::Gone(words);
                self.asked_account = Some(Asked { answer, ..asked });
            }
            // What the check said and how it ended is all there is to see.
            Ok(Reply::AccountAgent(account_agents::Opened::NoConversation { words })) => {
                let panel = match asked.calendar {
                    true => &mut self.meetings,
                    false => &mut self.inbox,
                };
                panel.refuse(asked.job, words);
                panel.open_check(asked.job);
            }
            Ok(Reply::Error(words)) => self.not_opened(asked, words),
            Ok(_) | Err(_) => self.not_opened(asked, SILENT.to_owned()),
        }
    }

    fn not_opened(&mut self, asked: Asked, words: String) {
        let panel = match asked.calendar {
            true => &mut self.meetings,
            false => &mut self.inbox,
        };
        panel.refuse(asked.job, words.clone());
        self.check_note = Some(words);
    }

    fn reveal_account_agent(
        &mut self,
        ctx: &egui::Context,
        row: account_agents::Row,
        asked: Asked,
    ) {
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
        let shown = self.show_account_agent(ctx, row, asked.check, asked.calendar, asked.from);
        self.error = shown.err().map(|error| error.to_string());
    }

    /// The lines below the page about the terminal of an account agent.
    pub(super) fn show_check_notes(&mut self, ctx: &egui::Context) {
        if let Some(words) = &self.check_note {
            let close = [(Look::Text, "Close", ())];
            if notes::below(ctx, "check-refused", Tone::Quiet, words, close).is_some() {
                self.check_note = None;
                ctx.request_repaint();
            }
        }
        self.show_asked_note(ctx);
        self.show_account_note(ctx);
    }

    fn show_asked_note(&mut self, ctx: &egui::Context) {
        let Some(asked) = &self.asked_account else {
            return;
        };
        let words = match &asked.answer {
            Answer::Waits(_) => {
                let words = format!("Opening the terminal for {}.", asked.check);
                notes::below(ctx, "account-asked", Tone::Quiet, &words, notes::NONE);
                return;
            }
            Answer::Gone(words) => words,
        };
        let buttons = [
            (Look::Soft, "Start again", Press::Again),
            (Look::Text, "Dismiss", Press::Dismiss),
        ];
        let pressed = notes::below(ctx, "account-gone", Tone::Warn, words, buttons);
        let Some(pressed) = pressed else {
            return;
        };
        ctx.request_repaint();
        if let Some(asked) = self.asked_account.take()
            && matches!(pressed, Press::Again)
        {
            self.ask_account_agent(ctx, asked, true);
        }
    }

    /// Says under an account agent whose it is and what Togle itself could
    /// check. The terminal can't tell that.
    fn show_account_note(&mut self, ctx: &egui::Context) {
        let Some(front) = &self.account_agents.front else {
            return;
        };
        let hidden = self.page != Page::Agents || self.paired.in_use();
        if hidden || self.desk.shown() != Some(front.session) {
            return;
        }
        let panel = match front.calendar {
            true => &self.meetings,
            false => &self.inbox,
        };
        let row = self.account_agents.row(front.session);
        let mut words = format!(
            "This is the agent for {}. Togle starts it without tools for this account and runs the checks itself. Codex keeps each new check of this account here.",
            front.check
        );
        let mut more = |sentence: &str| {
            words.push(' ');
            words.push_str(sentence);
        };
        if let Some(last) = panel.last_check(front.job) {
            more(&last);
        }
        if row.is_some_and(|row| row.check_waits) {
            more("A scheduled check is waiting. It runs after you go back, once the agent rests.");
        }
        more(ACCESS);
        let back = match (front.panel, front.page) {
            (false, Page::Inbox) => "Back to Inbox",
            (false, Page::Meetings) => "Back to Calendar",
            _ => "Back to conversation",
        };
        let buttons = [
            (Look::Soft, back, Press::Back),
            (Look::Text, "Details", Press::Details),
        ];
        let (page, over, job, calendar) = (front.page, front.panel, front.job, front.calendar);
        let pressed = notes::below(ctx, "account-agent", Tone::Quiet, &words, buttons);
        match pressed {
            Some(Press::Back) => {
                self.leave_account_agent();
                self.page = page;
                if over {
                    self.geni.open = true;
                }
            }
            Some(Press::Details) => {
                let panel = match calendar {
                    true => &mut self.meetings,
                    false => &mut self.inbox,
                };
                panel.open_check(job);
            }
            _ => return,
        }
        ctx.request_repaint();
    }
}
