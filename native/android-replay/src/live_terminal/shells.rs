//! What this phone does for a shell on another computer: its last output as a
//! draft for the agent beside it, and a free port for a server that found its
//! own taken. The person sends the draft and starts the command.
use super::{LiveTerminal, Message, ViewAction};
use crate::phone::agents;
use eframe::egui::{Context, Rect, Ui, pos2, vec2};
use std::sync::mpsc::{SyncSender, sync_channel};
use togle_native_reach::DevicePane;
use togle_native_terminal::{
    Frame, lend,
    pages::shell::ask,
    port_help::{self, Answer, Port, Prompt},
    terminal_look::over_screen,
    theme::palette,
    ui::AgentMark,
    view,
};
use togle_session::shell::{Help, Helped, Holder, UNCLEAR};

/// The height of the row with the button for the agent.
pub(super) const ASK: f32 = 40.;

/// Where the worker puts what the host says to one question.
pub(super) type Tell = SyncSender<Result<Helped, String>>;

#[derive(Default)]
pub(super) struct Shells {
    /// The host answers questions about the selected terminal.
    pub helps: bool,
    /// Counts the live screens of the selected terminal.
    pub drawn: u64,
    port: Port,
    /// The last output is on its way.
    output: Option<Answer>,
}

impl Shells {
    /// Nobody looks at the terminal any more, so no answer changes a draft.
    pub fn rest(&mut self) {
        self.port = Port::default();
        self.output = None;
    }
}

/// What the tab of a shell says. The agent has the first terminal.
pub(super) fn name(index: usize, pane: &DevicePane) -> String {
    let label = pane.label.clone();
    label.unwrap_or_else(|| format!("Terminal {}", index + 2))
}

impl Prompt for LiveTerminal {
    fn newest(&self) -> Option<(u64, &Frame)> {
        let shows = self.shells.helps
            && self.writable()
            && self.marking.is_none()
            && self.requested_pane.is_none()
            && !self.screen.is_away();
        let frame = self.screen.received().filter(|_| shows)?;
        Some((self.shells.drawn, frame))
    }

    fn cursor_end(&self, _ui: &Ui) -> Option<f32> {
        self.newest()?;
        self.screen.cursor_end()
    }

    fn typing(&self) -> bool {
        !self.typed.keys.is_empty() || !self.worker.idle() || self.keys.reviewing_input()
    }

    fn lend(&mut self) -> bool {
        !self.typing()
    }

    fn ask(&mut self, _ctx: &Context, help: Help) -> Answer {
        let (tell, answer) = sync_channel(1);
        let pane = self.selected_pane();
        // Without room for the question there is no answer, and the page says
        // so.
        self.worker.ask(Message::Shell { pane, help, tell });
        answer
    }
}

impl LiveTerminal {
    /// The agent of this session can get the output of the selected shell.
    pub(super) fn asks(&self) -> bool {
        let ended = self.offer.as_ref().is_none_or(|offer| offer.master_ended);
        self.selected != 0
            && !ended
            && self.shells.helps
            && self.writable()
            && !self.keys.active
            && self.marking.is_none()
            && self.reads_drafts()
            && AgentMark::reported(&self.task.agent).is_some()
    }

    fn reads_drafts(&self) -> bool {
        self.task.can_read && self.task.can_send
    }

    /// The button stands between the screen and the line below it, at the end.
    pub(super) fn ask_agent(&mut self, ui: &mut Ui) {
        let (_, row) = ui.allocate_space(vec2(ui.available_width(), ASK));
        let agent = agents::program(&self.task);
        let mark = AgentMark::reported(&self.task.agent);
        let button = ask(palette(ui.visuals()), agent, mark)
            .min_h(ASK)
            .disabled(self.shells.output.is_some());
        let laid = view::lay(ui, button, None, None);
        let at = pos2(row.right() - laid.size().x, row.top());
        if !laid.show(ui, at).actions.is_empty() {
            let answer = Prompt::ask(self, ui.ctx(), Help::Output);
            self.shells.output = Some(answer);
        }
    }

    /// The output that someone asked for, once it is here. Why there is none
    /// stands above the terminal, and the draft stays as it was.
    pub(super) fn output(&mut self) -> Option<ViewAction> {
        // The last keys go out before this page makes room for the draft.
        if !self.typed.keys.is_empty() {
            return None;
        }
        let why = match port_help::poll(&mut self.shells.output)? {
            Ok(Helped::Output(output)) if output.is_empty() && output.command.is_none() => {
                "This terminal has printed nothing yet.".to_owned()
            }
            Ok(Helped::Output(output)) if self.reads_drafts() => {
                let index = self.selected.checked_sub(1)?;
                let name = name(index, self.panes.get(index)?);
                return Some(ViewAction::Ask { output, name });
            }
            Ok(Helped::Output(_)) => "This phone can’t write to this agent any more.".to_owned(),
            Ok(_) => UNCLEAR.to_owned(),
            Err(why) => why,
        };
        self.shared.say(why);
        None
    }

    /// The card about a taken port, over the `screen` of the shell that found
    /// it.
    pub(super) fn port_help(&mut self, ui: &mut Ui, screen: Rect, computer: &str) {
        if !self.shells.helps {
            return;
        }
        lend::part(
            self,
            |page| &mut page.shells.port,
            |page, port| {
                let typed = port.turn(ui.ctx(), page);
                page.wants_keys |= typed;
                if let Some(found) = port.found() {
                    let (holder, go) = page.held(&found.holder);
                    let mut over = over_screen(ui, "shell-help", screen);
                    let name = go.as_ref().map(|(_, name)| name.as_str());
                    if port.show(&mut over, page, screen, computer, &holder, name) {
                        page.requested_pane = go.map(|(pane, _)| pane);
                    }
                }
            },
        );
    }

    /// Who holds the port in one sentence, and the terminal to look at.
    pub(super) fn held(&self, holder: &Holder) -> (String, Option<(Option<String>, String)>) {
        let Holder::Pane(pane) = holder else {
            return (port_help::held(holder, false, None), None);
        };
        let own = *pane == self.selected_pane();
        let agent = agents::program(&self.task);
        let name = match pane {
            _ if own => None,
            None if AgentMark::reported(&self.task.agent).is_none() => Some(agent.to_owned()),
            None => Some(format!("the terminal of {agent}")),
            Some(id) => {
                let index = self.panes.iter().position(|pane| pane.id == *id);
                index.map(|index| name(index, &self.panes[index]))
            }
        };
        let words = port_help::held(holder, own, name.as_deref());
        (words, name.map(|name| (pane.clone(), name)))
    }
}
