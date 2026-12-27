//! Someone chose an agent of a paired device. Its terminal takes the
//! keyboard. When the agent stopped there, the device opens it first.
use super::{PairedSelection, PairedSessions, terminal::Line};
use crate::{
    enter::{First, OPENING, Place, Says, UNSENT, Wish},
    notes::{self, Tone},
    tasks::{Shows, Visit},
    terminal_layout::{PaneId, Title, pane_header, pane_ui, place},
};
use eframe::egui::{Context, Id, Rect, Ui};
use std::{path::Path, time::Instant};
use togle_native_host::Client;
use togle_native_terminal::{
    ui::{AgentMark, BannerButton, Density, Vacant, page::SmallStyle, provider_for},
    view::Look,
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
    /// Why early words went nowhere while no terminal was here to say it.
    unsent: Option<&'static str>,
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
        let PairedSelection { device, key } = selection.clone();
        self.choose(client, selection);
        if self.selected.is_some() && self.matches_selection(&device, &key) {
            self.take_keys(ctx, client, true);
        } else {
            self.wait_for(&device, &key);
        }
    }

    /// `continues` says that the device opens the agent if it stopped.
    fn take_keys(&mut self, ctx: &Context, client: &mut Client, continues: bool) {
        self.switch_terminal_view(&mut Line::of(client));
        // The row or the search field that led here has the keyboard.
        ctx.memory_mut(|memory| {
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        self.entry = Entry {
            keys: Wish::new(ctx),
            continues,
            ..Entry::default()
        };
        ctx.request_repaint();
    }

    /// A task brings its own agent. Sessions gets back what it showed before.
    pub(super) fn visit(&mut self, client: &mut Client, selection: PairedSelection) {
        let front = |paired: &Self| {
            let device = paired.device.as_deref()?;
            let (key, _) = paired.selected.as_ref()?;
            Some(PairedSelection::of(device, key.as_str()))
        };
        let home = self.home.take().unwrap_or_else(|| front(self));
        self.choose(client, selection);
        self.home = Some(home);
    }

    /// Someone goes back to Sessions.
    pub(crate) fn come_home(&mut self, client: &mut Client) {
        let Some(home) = self.home.take() else {
            return;
        };
        let shared = home.filter(|selection| {
            let entry = self.catalog.entries.get(&selection.device);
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
        if !here || visit.chosen {
            let selection = PairedSelection::of(device, key);
            self.visit(client, selection);
            if !self.matches_selection(device, key) {
                return Shows::Nothing;
            }
        }
        if visit.chosen {
            self.take_keys(ui.ctx(), client, visit.opens);
            self.terminals.focus_master();
        }
        self.draw(ui.ctx());
        self.switch_terminal_view(&mut Line::of(client));
        self.finish_departure(ui.ctx(), &mut Line::of(client), ghostty);
        self.settle(ui.ctx(), client);
        // Someone can read this conversation in Sessions meanwhile.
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
        self.entry.keys.want(ctx);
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
        if let Some(why) = self.entry.unsent {
            // Someone goes on in the conversation.
            if ui.input(|input| input.pointer.any_pressed()) {
                self.entry.unsent = None;
            }
            let words = format!("{UNSENT} {why}");
            let _ = notes::line::<()>(ui, Tone::Warn, &words, []);
        }
        let back = [(Look::Text, "Back to terminal", ())];
        if row.terminal && notes::line(ui, Tone::Quiet, "", back).is_some() {
            self.back_to_terminal(ui.ctx());
        }
        // Its agent opens now, or someone wants to see its screen.
        if self.chat_body(ui, client) || self.chat.opens() {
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
            self.terminals.close(&mut Line::of(client));
            if !can_read {
                self.notice = Some("Terminal is no longer available on this device.".into());
            }
        }
        self.show_terminal = terminal && !(can_read && self.entry.reads);
        if terminal && let Some(device) = &self.device {
            let shows = self.show_terminal;
            self.terminals.agent = provider_for(&name);
            self.terminals.program.clone_from(&name);
            let computer = self.catalog.name(device).unwrap_or("the paired device");
            computer.clone_into(&mut self.terminals.computer);
            let line = &mut Line::of(client);
            self.terminals
                .update(ui.ctx(), line, ghostty, device, &task, shows);
            if let Some(status) = self.terminals.take_status()
                && self.report_status(status)
            {
                ui.ctx().request_repaint();
            }
        }
        let shows = self.show_terminal;
        if shows {
            self.terminals.waits = self.waits();
            if let Some(why) = self.entry.unsent.take() {
                self.terminals.hears(Says::Lost(why));
            }
            let keys = &mut self.entry.keys;
            if keys.waits(ui.ctx()) {
                let spot = self.terminals.place(ui.max_rect());
                self.terminals.hears(keys.follow(ui.ctx(), &spot));
                if keys.holds() {
                    self.terminals.go_to_end();
                }
            }
            self.terminals.show(ui, provider_for(&name), keys);
            self.terminals.send_keys(&mut Line::of(client));
            if std::mem::take(&mut self.terminals.answers) {
                self.answer_agent();
                ui.ctx().request_repaint();
            }
        }
        self.shell_output(ui.ctx(), client);
        if shows {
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
        // What someone types is for the terminal that opens here.
        let spot = opening(ui.max_rect(), &stand);
        let says = self.entry.keys.follow(ui.ctx(), &spot);
        if let Says::Lost(why) = says {
            self.entry.unsent = Some(why);
        }
        let unsent = match says {
            // Nobody can click the terminal yet.
            Says::Drops(why) => Some(format!("{UNSENT} {why} Press Enter before you type again.")),
            _ => self.entry.unsent.map(|why| format!("{UNSENT} {why}")),
        };
        let agent = provider_for(agent).map_or(agent, |provider| provider.label());
        let device = self.device.as_deref().unwrap_or_default();
        let device = self.catalog.name(device).unwrap_or("the paired device");
        let text = match stand {
            Stand::Chat => return false,
            Stand::Stopped if self.chat.view.background => {
                format!("{agent} runs in the background on {device}.")
            }
            Stand::Stopped => format!("{agent} is not running on {device}."),
            _ => match says.waiting() {
                Some(waits) => format!("Opening {agent} on {device}… {waits}"),
                None => format!("Opening {agent} on {device}…"),
            },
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
        let bounds = place(ui);
        let mut pane = pane_ui(ui, "paired-vacant", bounds);
        let title = Title {
            text: agent,
            mark: AgentMark::reported(agent),
            active: true,
        };
        pane_header(&mut pane, title, None, None);
        let vacant = Vacant {
            text: &text,
            problem: self
                .chat
                .notice
                .as_deref()
                .filter(|_| !busy)
                .or(unsent.as_deref()),
            busy,
            buttons,
        };
        match vacant.show(&mut pane, DESKTOP) {
            Some(Go::Continue) => {
                self.entry.continues = true;
                self.entry.unsent = None;
                self.entry.keys.want(ui.ctx());
                ui.ctx().request_repaint();
            }
            Some(Go::Read) => self.read_chat(),
            None => {}
        }
        true
    }
}

/// Where the first words go while nothing shows of their terminal.
fn opening(page: Rect, stand: &Stand) -> Place {
    Place {
        terminal: early_words(PaneId::Primary),
        page,
        pane: None,
        keyboard: None,
        settled: false,
        first: match stand {
            Stand::Continue(_) | Stand::Opening => First::Opens,
            Stand::Stopped | Stand::Chat => First::Never,
        },
        shows: false,
        old: false,
        row: None,
        most: OPENING,
    }
}

/// The name of this terminal for the words that wait.
pub(super) fn early_words(pane: PaneId) -> Id {
    Id::new(("early-words", pane))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::MadeUpHost;
    use eframe::egui::{CentralPanel, Event, Key, Modifiers, RawInput, Shape, pos2};
    use std::time::Instant;
    use togle_session::{PairedChat, Reply, SecretText};

    fn chosen() -> PairedSessions {
        let mut paired = PairedSessions {
            selected: Some(("7".into(), "Fix the menu".into())),
            ..Default::default()
        };
        paired.entry.keys.want(&Context::default());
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
    fn letters_wait_only_for_a_terminal_that_opens() {
        let mut paired = chosen();
        let mut first = |offered: Option<bool>| {
            if let Some(offered) = offered {
                report(&mut paired, offered);
            }
            opening(Rect::EVERYTHING, &paired.stand()).first
        };
        assert_eq!(first(None), First::Opens, "not read yet");
        assert_eq!(first(Some(true)), First::Opens);
        assert_eq!(first(Some(false)), First::Never, "only its conversation");
    }

    #[test]
    fn the_page_before_the_terminal_says_what_became_of_the_words() {
        let host = MadeUpHost::start(|_, _| Some(Reply::Ok));
        let mut client = Client::connect(&host.endpoint).unwrap();
        let ctx = Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let mut paired = chosen();
        paired.entry.keys = Wish::new(&ctx);
        let mut page = |paired: &mut PairedSessions, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_max(pos2(0., 0.), pos2(1000., 500.))),
                events,
                ..RawInput::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    assert!(paired.stand_in(ui, &mut client, "codex"));
                });
            });
            let words = output.shapes.iter().filter_map(|shape| match &shape.shape {
                Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            });
            words.collect::<Vec<_>>().join("\n")
        };
        page(&mut paired, Vec::new());
        page(&mut paired, vec![Event::Text("secret".into())]);
        let words = page(&mut paired, Vec::new());
        assert!(words.contains("6 letters wait.") && !words.contains("secret"));
        assert!(!words.contains(UNSENT));

        // It did not open there. The page says that until someone goes on.
        paired.entry.continues = false;
        report(&mut paired, true);
        for _ in 0..3 {
            let words = page(&mut paired, Vec::new());
            assert!(words.contains(UNSENT) && !words.contains("letters wait"));
        }
        assert!(paired.entry.unsent.is_some());

        // Two lines came, and this page has no terminal to click.
        let mut paired = chosen();
        paired.entry.keys = Wish::new(&ctx);
        page(&mut paired, Vec::new());
        let enter = [true, false].map(|pressed| Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        page(&mut paired, vec![Event::Text("one".into())]);
        page(&mut paired, enter.to_vec());
        page(&mut paired, vec![Event::Text("two".into())]);
        let way = "Press Enter before you type again.";
        assert!(page(&mut paired, Vec::new()).contains(way));
        page(&mut paired, enter.to_vec());
        let words = page(&mut paired, vec![Event::Text("three".into())]);
        assert!(words.contains("5 letters wait.") && !words.contains(way));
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
        paired.notice = Some("Could not reach the other computer".into());
        assert!(matches!(paired.stand(), Stand::Chat));
        paired.notice = None;
        report(&mut paired, true);
        assert!(matches!(paired.stand(), Stand::Stopped));
    }
}
