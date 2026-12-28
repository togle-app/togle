//! The agent of a task, on the page of that task. It is the same one as in
//! Sessions, with the same terminals and the same connection.
use super::{Launcher, Page, desk::Desk, refresh::Errand};
use crate::{
    devices::{PairedSelection, PairedSessions},
    tasks::{AgentScreen, AgentTarget, Shows, Visit},
    terminal_layout::PaneId,
};
use eframe::egui::{Context, Ui};
use togle_native_host::Client;
use togle_native_terminal::view;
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
    /// The last answer that the host heard of, with its process and version.
    told: Option<((u64, u32, u64), Errand)>,
}

impl Looks {
    /// Runs before each frame.
    pub fn next_frame(&mut self) {
        self.before = self.now.take();
    }

    /// Tells the host that someone saw an answer. No frame waits for that. A
    /// list from before it can have the answer again, which tells nothing new.
    fn tell(&mut self, client: &mut Client, (session, pid, version): (u64, u32, u64)) {
        let turn = (session, pid, version);
        let told = self
            .told
            .as_ref()
            .is_some_and(|(told, errand)| *told == turn && errand.ready(client).is_none());
        if !told {
            let action = Action::AgentTurnSeen {
                session,
                pid,
                version,
            };
            self.told = Some((turn, Errand::start(client, action)));
        }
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
        if view::covered(ui.ctx()) {
            return Shows::Nothing;
        }
        match visit.agent {
            AgentTarget::Local(id) => self.local(ui, *id, visit),
            AgentTarget::Shared(PairedSelection { device, key }) => {
                paired.on_task(ui, client, &self.desk.ghostty, (device, key), visit)
            }
        }
    }
}

impl TaskAgent<'_> {
    fn local(&mut self, ui: &mut Ui, id: u64, visit: &Visit<'_>) -> Shows {
        if self.desk.visit(self.sessions, id).is_err() {
            return Shows::Nothing;
        }
        let Some(window) = self.desk.draw(ui.ctx()) else {
            return Shows::Nothing;
        };
        // Someone can read this conversation in Sessions meanwhile.
        let reads = window.turn(false);
        if visit.chosen {
            window.enter(ui.ctx(), visit.opens);
        }
        ui.push_id(id, |ui| window.page(ui));
        if window.turn(reads) {
            Shows::Read
        } else {
            Shows::Terminal
        }
    }
}

impl Launcher {
    /// Someone goes to Sessions, and not to one agent. The page is as they left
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
            self.list_again();
            ctx.request_repaint();
        }
        self.follow_ports(ctx);
    }

    /// Another session can hold the port that a command wants. Its name comes
    /// from the list here, and its terminal opens here.
    fn follow_ports(&mut self, ctx: &Context) {
        let Some(window) = self.desk.window() else {
            return;
        };
        let (sessions, agents) = (&self.sessions, &self.agents);
        window.help.others(|id| {
            let row = sessions.iter().find(|row| row.id == id)?;
            let root = |id| sessions.iter().find(|root| root.id == id);
            Some(agents.title(row.parent.and_then(root).unwrap_or(row)))
        });
        if let Some(id) = window.help.go.take() {
            self.enter_place(ctx, super::computers::Place::Local(id));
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
        self.looks.tell(&mut self.client, (id, pid, version));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;
    use togle_session::Reply;

    #[test]
    fn a_seen_answer_is_told_once_and_no_frame_waits_for_it() {
        let host = Held::start(|_| Some(Reply::Ok));
        let (mut client, _window) = host.client();
        let mut looks = Looks::default();
        // A list from before it brings the answer back.
        for _ in 0..3 {
            looks.tell(&mut client, (4, 7, 2));
        }
        Held::until(|| (host.asked().len() == 1).then_some(()));
        looks.tell(&mut client, (4, 7, 3));
        Held::until(|| (host.asked().len() == 2).then_some(()));
        host.hold(false);
        assert_eq!(host.asked(), ["AgentTurnSeen"; 2]);
    }
}
