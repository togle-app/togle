//! Someone chose an agent of a paired device. Its terminal takes the
//! keyboard. When the agent stopped there, the device opens it first.
use super::{PairedSelection, PairedSessions};
use crate::{
    enter::Wish,
    tasks::{Shows, Visit},
    terminal_layout::{pane_header, pane_ui},
};
use eframe::egui::{Context, Ui};
use std::{path::Path, time::Instant};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    BannerButton, Density, Vacant,
    page::{SmallStyle, small_button},
    provider_for,
};
use togle_session::{CliContinuation, PairedChatAction};

const DESKTOP: Density = Density::Desktop;

#[derive(Default)]
pub(super) struct Entry {
    /// The keys go into its terminal once that is there.
    pub keys: Wish,
    /// The device opens it as soon as it offers that.
    continues: bool,
    /// Someone reads what was said, in place of the terminal.
    reads: bool,
    /// Whether this computer can open it there. None until the device says.
    opens: Option<bool>,
}

/// What stands where the terminal of an agent goes while it has none.
#[derive(Debug)]
enum Stand {
    /// Ask the device to open it now.
    Continue(CliContinuation),
    Opening,
    Stopped,
    /// Only the conversation. It says how it goes on.
    Chat,
}

#[derive(Clone, Copy, PartialEq)]
enum Go {
    Continue,
    Read,
}

impl PairedSessions {
    /// Someone chose this one and types next.
    pub(crate) fn enter(&mut self, ctx: &Context, client: &mut Client, selection: PairedSelection) {
        let chosen = match &selection {
            PairedSelection::Open(device, task) => Some((device.clone(), task.clone())),
            PairedSelection::Start(_) => None,
        };
        self.choose(client, selection);
        if chosen.is_some_and(|(device, task)| self.matches_selection(&device, &task)) {
            self.take_keys(ctx, client, true);
        }
    }

    /// `continues` says that the device opens the agent if it stopped.
    fn take_keys(&mut self, ctx: &Context, client: &mut Client, continues: bool) {
        self.switch_terminal_view(client);
        // The row or the search field that led here has the keyboard.
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        self.entry = Entry {
            keys: Wish::new(),
            continues,
            ..Entry::default()
        };
        ctx.request_repaint();
    }

    /// A task brings its own agent. Agents gets back what it showed before.
    pub(super) fn visit(&mut self, client: &mut Client, selection: PairedSelection) {
        let front = |paired: &Self| {
            let device = paired.device.clone()?;
            Some(match &paired.selected {
                Some((key, _)) => PairedSelection::Open(device, key.clone()),
                None => PairedSelection::Start(device),
            })
        };
        let home = self.home.take().unwrap_or_else(|| front(self));
        self.choose(client, selection);
        self.home = Some(home);
    }

    /// Someone goes back to Agents.
    pub(crate) fn come_home(&mut self, client: &mut Client) {
        let Some(home) = self.home.take() else {
            return;
        };
        let shared = home.filter(|selection| {
            let (PairedSelection::Open(device, _) | PairedSelection::Start(device)) = selection;
            let entry = self.catalog.entries.get(device);
            entry.is_some_and(|entry| entry.current(Instant::now()).is_some())
        });
        match shared {
            Some(selection) => self.choose(client, selection),
            None => self.show_local(),
        }
    }

    /// The device has a terminal of this agent now.
    pub(crate) fn runs(&self, device: &str, key: &str) -> bool {
        let entry = self.catalog.entries.get(device);
        let report = entry.and_then(|entry| entry.current(Instant::now()));
        report.is_some_and(|report| {
            let mut rows = report.rows.iter();
            rows.any(|row| row.key == key && row.terminal)
        })
    }

    /// The same, or it can open one from here.
    pub(crate) fn can_run(&self, device: &str, key: &str) -> bool {
        self.runs(device, key)
            || self.matches_selection(device, key)
                && (self.chat.opens() || self.chat.offer().is_some())
    }

    /// The agent on the page of its task: its terminal, or what stands there
    /// until it has one.
    pub(crate) fn on_task(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        ghostty: &Path,
        (device, key): (&str, &str),
        visit: &Visit<'_>,
    ) -> Shows {
        let here = self.matches_selection(device, key);
        // The conversation says what someone has to finish first.
        if !here && self.setup_in_progress() {
            return Shows::Nothing;
        }
        if !here || visit.chosen {
            let selection = PairedSelection::Open(device.into(), key.into());
            self.visit(client, selection);
            if !self.matches_selection(device, key) {
                return Shows::Nothing;
            }
        }
        if visit.chosen {
            self.take_keys(ui.ctx(), client, visit.opens);
            self.terminals.focus_master();
        }
        self.draw();
        self.switch_terminal_view(client);
        self.finish_departure(ui.ctx(), client, ghostty);
        self.settle(ui.ctx(), client);
        // Someone can read this conversation in Agents meanwhile.
        let reads = std::mem::take(&mut self.entry.reads);
        let shown = ui.push_id((device, key), |ui| self.agent_terminal(ui, client, ghostty));
        if std::mem::replace(&mut self.entry.reads, reads) {
            Shows::Read
        } else if shown.inner {
            Shows::Terminal
        } else {
            Shows::Nothing
        }
    }

    /// The same from its task, which is about the agent and not about the
    /// terminals beside it.
    pub(crate) fn open_task_agent(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        selection: PairedSelection,
    ) {
        self.enter(ctx, client, selection);
        if self.show_terminal {
            self.terminals.focus_master();
        }
    }

    /// Shows the conversation in place of the terminal.
    pub(super) fn read_chat(&mut self) {
        self.show_terminal = false;
        self.entry = Entry {
            reads: true,
            ..Entry::default()
        };
    }

    fn back_to_terminal(&mut self, ctx: &Context) {
        self.entry.reads = false;
        self.entry.keys.want();
        ctx.request_repaint();
    }

    /// The chosen agent in the rest of `ui`. Returns false when nothing of it
    /// can show.
    pub(super) fn agent(&mut self, ui: &mut Ui, client: &mut Client, ghostty: &Path) -> bool {
        if self.agent_terminal(ui, client, ghostty) {
            return true;
        }
        let chosen = self.selected.as_ref();
        let mut rows = self.sessions.iter();
        let row = rows.find(|row| chosen.is_some_and(|(key, _)| row.key == *key));
        let Some(row) = row.filter(|row| row.can_read) else {
            return false;
        };
        let label = "Back to terminal";
        if row.terminal && small_button(ui, DESKTOP, label, SmallStyle::Plain, true).clicked() {
            self.back_to_terminal(ui.ctx());
        }
        // Its agent opens now, or someone wants to see its screen.
        if self.chat_body(ui, client, None) || self.chat.opens() {
            self.back_to_terminal(ui.ctx());
        }
        true
    }

    /// Its terminal, or what stands there until it has one. False when only
    /// the conversation can show.
    fn agent_terminal(&mut self, ui: &mut Ui, client: &mut Client, ghostty: &Path) -> bool {
        let Some((task, _)) = self.selected.clone() else {
            return false;
        };
        let row = self.sessions.iter().find(|row| row.key == task);
        let can_read = row.is_some_and(|row| row.can_read);
        let terminal = row.is_some_and(|row| row.terminal);
        let name = row.map(|row| row.agent.clone()).unwrap_or_default();
        if self.show_terminal && !terminal {
            self.terminals.close(client);
            if !can_read {
                self.notice = Some("Terminal is no longer available on this device.".into());
            }
        }
        self.show_terminal = terminal && !(can_read && self.entry.reads);
        if terminal && let Some(device) = &self.device {
            let shows = self.show_terminal;
            self.terminals.agent = provider_for(&name);
            self.terminals
                .update(ui.ctx(), client, ghostty, device, &task, shows);
            if let Some(status) = self.terminals.take_status()
                && self.report_status(status)
            {
                ui.ctx().request_repaint();
            }
        }
        if self.show_terminal {
            let keys = &mut self.entry.keys;
            self.terminals.show(ui, provider_for(&name), keys);
            self.terminals.send_keys(client);
            return true;
        }
        can_read && !self.entry.reads && self.stand_in(ui, client, &name)
    }

    fn stand(&mut self) -> Stand {
        let fresh = self.chat_confirmed.is_some() && self.notice.is_none();
        if self.chat.sending || self.chat.opens() {
            return Stand::Opening;
        }
        let offer = self.chat.offer().filter(|_| fresh).cloned();
        if fresh || self.notice.is_some() {
            self.entry.opens = Some(offer.is_some());
        }
        let continues = self.entry.opens.is_some() && std::mem::take(&mut self.entry.continues);
        match (self.entry.opens, offer) {
            (Some(true), Some(offer)) if continues => Stand::Continue(offer),
            (Some(true), _) => Stand::Stopped,
            (Some(false), _) => Stand::Chat,
            (None, _) => Stand::Opening,
        }
    }

    /// Returns false when the conversation has to say how it goes on.
    fn stand_in(&mut self, ui: &mut Ui, client: &mut Client, agent: &str) -> bool {
        let mut stand = self.stand();
        if let Stand::Continue(offer) = stand {
            self.chat_action(client, PairedChatAction::Continue { offer });
            stand = Stand::Opening;
            ui.ctx().request_repaint();
        }
        let agent = provider_for(agent).map_or(agent, |provider| provider.label());
        let device = self.device.as_deref().unwrap_or_default();
        let device = self.catalog.name(device).unwrap_or("the paired device");
        let text = match stand {
            Stand::Chat => return false,
            Stand::Stopped if self.chat.view.background => {
                format!("{agent} runs in the background on {device}.")
            }
            Stand::Stopped => format!("{agent} is not running on {device}."),
            _ => format!("Opening {agent} on {device}…"),
        };
        let busy = !matches!(stand, Stand::Stopped);
        let button = |label, style, action| BannerButton {
            label,
            style,
            enabled: true,
            action,
        };
        let buttons = if busy {
            Vec::new()
        } else {
            vec![
                button("Continue", SmallStyle::Main, Go::Continue),
                button("Read the conversation", SmallStyle::Plain, Go::Read),
            ]
        };
        let bounds = ui.available_rect_before_wrap();
        let mut pane = pane_ui(ui, "paired-vacant", bounds, Some(true));
        pane_header(&mut pane, agent, None, None, None);
        let vacant = Vacant {
            text: &text,
            problem: self.chat.notice.as_deref().filter(|_| !busy),
            busy,
            buttons,
        };
        match vacant.show(&mut pane, DESKTOP) {
            Some(Go::Continue) => {
                self.entry.continues = true;
                self.entry.keys.want();
                ui.ctx().request_repaint();
            }
            Some(Go::Read) => self.read_chat(),
            None => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use togle_session::{PairedChat, SecretText};

    fn chosen() -> PairedSessions {
        let mut paired = PairedSessions {
            selected: Some(("7".into(), "Fix the menu".into())),
            ..Default::default()
        };
        paired.entry.keys.want();
        paired.entry.continues = true;
        paired
    }

    fn report(paired: &mut PairedSessions, offered: bool) {
        let conversation = "c".repeat(64);
        let offer = CliContinuation {
            conversation: conversation.clone(),
            token: SecretText("A".repeat(43)),
        };
        paired.chat_requested = Some(Instant::now());
        paired.confirm_chat(
            PairedChat {
                conversation: Some(conversation),
                continuation: offered.then_some(offer),
                ..PairedChat::default()
            },
            Instant::now(),
        );
    }

    #[test]
    fn a_stopped_agent_opens_once_for_the_one_who_chose_it() {
        let mut paired = chosen();
        assert!(matches!(paired.stand(), Stand::Opening), "not read yet");
        report(&mut paired, true);
        let Stand::Continue(offer) = paired.stand() else {
            panic!("the device offers it")
        };
        let action = PairedChatAction::Continue { offer };
        paired.chat.started(&action, None);
        assert!(matches!(paired.stand(), Stand::Opening));
        // It did not open there. Someone decides whether to try again.
        paired.chat.finished(Some("The folder is gone.".into()));
        assert!(matches!(paired.stand(), Stand::Stopped));
        report(&mut paired, true);
        assert!(matches!(paired.stand(), Stand::Stopped));
        paired.entry.continues = true;
        assert!(matches!(paired.stand(), Stand::Continue(_)));
    }

    #[test]
    fn an_agent_that_came_back_by_itself_waits_for_someone() {
        let mut paired = chosen();
        paired.entry = Entry::default();
        report(&mut paired, true);
        assert!(matches!(paired.stand(), Stand::Stopped));
    }

    #[test]
    fn the_conversation_stays_when_the_device_offers_nothing() {
        let mut paired = chosen();
        report(&mut paired, false);
        assert!(matches!(paired.stand(), Stand::Chat));
        // A report that is late changes nothing on the page.
        paired.clear_chat();
        assert!(matches!(paired.stand(), Stand::Chat));
        paired.notice = Some("Could not reach the paired host".into());
        assert!(matches!(paired.stand(), Stand::Chat));
        paired.notice = None;
        report(&mut paired, true);
        assert!(matches!(paired.stand(), Stand::Stopped));
    }
}
