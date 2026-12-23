//! The agent of a task, on the page of that task. It is the same one as in
//! Agents, with the same terminals and the same connection.
use super::{Launcher, Page, desk::Desk};
use crate::{
    Place,
    devices::{PairedSelection, PairedSessions},
    tasks::{AgentScreen, AgentTarget, Shows, Visit},
    terminal_layout::PaneId,
};
use eframe::egui::{Context, Ui};
use togle_native_host::Client;
use togle_session::{Action, Session};

pub(super) struct TaskAgent<'a> {
    pub desk: &'a mut Desk,
    pub sessions: &'a [Session],
}

/// The agent that someone looks at, in this frame and in the last one.
#[derive(Default)]
pub(super) struct Looks {
    now: Option<(u64, u32)>,
    before: Option<(u64, u32)>,
}

impl Looks {
    /// Runs before each frame.
    pub fn next_frame(&mut self) {
        self.before = self.now.take();
    }
}

impl AgentScreen for TaskAgent<'_> {
    fn show(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        paired: &mut PairedSessions,
        visit: &Visit<'_>,
    ) -> Shows {
        match visit.agent {
            AgentTarget::Local(id) => self.local(ui, *id, visit),
            AgentTarget::Shared(PairedSelection::Open(device, key)) => {
                paired.on_task(ui, client, &self.desk.ghostty, (device, key), visit)
            }
            _ => Shows::Nothing,
        }
    }
}

impl TaskAgent<'_> {
    fn local(&mut self, ui: &mut Ui, id: u64, visit: &Visit<'_>) -> Shows {
        if self.desk.visit(self.sessions, id).is_err() {
            return Shows::Nothing;
        }
        let Some(window) = self.desk.draw() else {
            return Shows::Nothing;
        };
        // Someone can read this conversation in Agents meanwhile.
        let reads = window.turn(false);
        if visit.chosen {
            window.enter(ui.ctx(), visit.opens);
        }
        ui.push_id(id, |ui| window.page(ui, Place::Task));
        if window.turn(reads) {
            Shows::Read
        } else {
            Shows::Terminal
        }
    }
}

impl Launcher {
    /// Someone goes to Agents, and not to one agent. The page is as they left
    /// it, also when a task brought its own agent since.
    pub(super) fn show_agents(&mut self) {
        self.page = Page::Agents;
        self.desk.come_home(&self.sessions);
        self.paired.come_home(&mut self.client);
        self.turned_page();
    }

    /// The terminal on the page that shows now takes the keys.
    pub(super) fn turned_page(&mut self) {
        self.desk.wake();
        self.paired.wake();
    }

    /// The list and the buttons follow at once when this frame saw an exit, or
    /// attached a process that opened. `before` is the one from its start.
    pub(super) fn follow_process(&mut self, ctx: &Context, before: Option<(u32, bool)>) {
        let now = self
            .desk
            .window()
            .and_then(|window| window.master_process());
        if before != now {
            self.refreshed = None;
            ctx.request_repaint();
        }
    }

    /// The process of the agent that this frame shows. A maximized extra
    /// shell hides it.
    pub(super) fn in_sight(&self) -> Option<(u64, u32)> {
        let window = self.desk.on_screen()?;
        let workspace = window.workspace.as_ref()?;
        let shell = matches!(window.maximized, Some(PaneId::Shell(_)));
        (workspace.show_chat || !shell).then_some((workspace.master.id, workspace.master.pid))
    }

    /// The one who looks at this agent has seen its last answer.
    pub(super) fn mark_seen(&mut self, ctx: &Context, agent: Option<(u64, u32)>) {
        let looks = ctx.input(|input| input.focused)
            && !self.quick_task.is_open()
            && !self.geni.open
            && !self.agents.editing();
        self.looks.now = agent.filter(|_| looks);
        if self.see() {
            ctx.request_repaint();
        }
    }

    /// Also right after the list came, so an answer that someone watches is
    /// never new in it. Returns whether there was one.
    pub(super) fn see(&mut self) -> bool {
        let Some((id, pid)) = self.looks.now.or(self.looks.before) else {
            return false;
        };
        let mut rows = self.sessions.iter_mut();
        let row = rows.find(|row| row.id == id && row.pid == pid);
        let Some(version) = row.and_then(|row| row.new_turn.take()) else {
            return false;
        };
        let _ = self.client.call(Action::AgentTurnSeen {
            session: id,
            pid,
            version,
        });
        true
    }
}
