//! The page of one agent, with its terminal.
use super::{Launcher, SettingsSection, agents::Destination, asked::Origin, computers::Place};
use crate::{
    notes::{self, Tone},
    session_header::{self, Around, Intent},
    tasks::TaskTarget,
};
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_terminal::{
    pages::{
        session::{Press, nothing},
        team::Room,
    },
    view,
};

impl crate::Window {
    /// Refresh cached windows on selection as well as while they are visible.
    pub(super) fn follow_archive(&mut self, groups: &togle_session::AgentGroups) {
        if let Some(workspace) = &mut self.workspace
            && let Some(chat) = &mut workspace.codex
        {
            let row = &workspace.master;
            chat.archived_start = groups.archived.contains(&row.id)
                && (row.queued_start
                    || row
                        .cli
                        .as_ref()
                        .is_some_and(|p| p.provider == togle_session::Provider::Codex));
        }
    }
}

impl Launcher {
    pub(super) fn show_agent(&mut self, ctx: &egui::Context) {
        self.read_agent(ctx);
        let around = self.beside_session(ctx);
        if let (_, Some(press)) = self.agent_header(ctx, around) {
            self.press_beside(ctx, press);
        }
        self.command_line(ctx);
        self.agent_terminal(ctx);
    }

    /// Reads the sessions, and brings the one back that was open last.
    pub(super) fn read_agent(&mut self, ctx: &egui::Context) {
        let interval = Duration::from_secs(1);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval)
            && let Err(error) = self.poll_sessions(ctx)
        {
            self.error = Some(error.to_string());
            self.refreshed = Some(Instant::now());
        }
        ctx.request_repaint_after(interval);
        if let Some(error) = &self.error {
            notes::below(ctx, "native-error", Tone::Bad, error, notes::NONE);
        } else if let Some(says) = self.asked.says(Origin::Page) {
            notes::below(ctx, "asked-host", Tone::Quiet, says, notes::NONE);
        } else if self.session_read.stale() && !togle_native_host::copies_data() {
            let words = "Reconnecting. Showing the last session list.";
            notes::below(ctx, "stale-sessions", Tone::Quiet, words, notes::NONE);
        }
        // The agent that was open when the app closed comes back as it was.
        if !self.paired.in_use()
            && self.desk.active.is_none()
            && !self.sessions.is_empty()
            && let Some(id) = self.last.take()
            && self
                .sessions
                .iter()
                .any(|row| row.id == id && row.agent_item())
        {
            self.error = self.enter(ctx, id).err().map(|error| error.to_string());
        }
    }

    /// The header over the session in front, with the way back below it.
    /// False when nothing is in front yet, so nothing was drawn. What belongs
    /// to a Geni session goes to its page.
    pub(super) fn agent_header(
        &mut self,
        ctx: &egui::Context,
        around: Around<'_>,
    ) -> (bool, Option<Press>) {
        let (place, intent) = if self.paired.in_use() {
            let Some((place, heading)) = self.paired.heading(self.tasks.paired_tasks()) else {
                return (false, None);
            };
            let terminal = self.paired.shows_terminal();
            let intent = session_header::panel(ctx, |ui| heading.show_plain(ui, around, terminal));
            (place, intent)
        } else {
            let computer = self.here();
            let Some((_, window)) = &mut self.desk.active else {
                return (false, None);
            };
            window.follow_archive(&self.agents.groups);
            let Some(workspace) = &mut window.workspace else {
                return (false, None);
            };
            let id = workspace.master.id;
            if let Some(session) = self.sessions.iter().find(|session| session.id == id) {
                workspace.heading = self.agents.heading(session);
                workspace.heading.tasks = self.tasks.linked_to(id);
            } else if let Some(heading) = self.account_agents.heading(id) {
                workspace.heading = heading;
            }
            workspace.heading.computer = computer;
            workspace.heading.unread = self.partners.unread(id);
            (Place::Local(id), window.header(ctx, around))
        };
        let press = intent.and_then(|intent| self.follow_header(ctx, place, intent));
        (true, press)
    }

    fn follow_header(
        &mut self,
        ctx: &egui::Context,
        place: Place,
        intent: Intent,
    ) -> Option<Press> {
        ctx.request_repaint();
        match (intent, place) {
            (Intent::Task(id), Place::Local(_)) => self.go_to_task(ctx, TaskTarget::Local(id)),
            (Intent::Task(id), Place::Paired { device, .. }) => {
                self.go_to_task(ctx, TaskTarget::Shared(device, id));
            }
            (Intent::Archive(archived), Place::Local(id)) => {
                self.agents.set_archived(&mut self.client, id, archived);
                self.list_again();
            }
            (Intent::Press(Press::Messages), Place::Local(id)) => self.open_partners(ctx, id),
            (Intent::Press(Press::LinkTask), place) => {
                self.go_there(ctx, Destination::Link(place));
            }
            (Intent::Press(Press::TaskLink), place) => {
                self.go_there(ctx, Destination::Unlink(place));
            }
            (Intent::Press(Press::Make), place) => self.go_there(ctx, Destination::Geni(place)),
            (Intent::Press(press), _) => return Some(press),
            // The window follows the others itself.
            _ => {}
        }
        None
    }

    /// The terminals of the session in front, or how to get one.
    pub(super) fn agent_terminal(&mut self, ctx: &egui::Context) {
        if crate::terminal_layout::wants_shortcuts(ctx) {
            self.show_section(SettingsSection::Keys);
        }
        let paired = self.paired.show(
            ctx,
            &mut self.client,
            &self.desk.ghostty,
            self.tasks.paired_tasks(),
        );
        if matches!(paired, crate::devices::PairedPage::Shared) {
            return;
        }
        self.desk.stay();
        self.desk.draw(ctx);
        self.mark_seen(ctx, self.in_sight());
        if let Some((_, window)) = &mut self.desk.active {
            let before = window.master_process();
            window.terminals(ctx);
            self.follow_process(ctx, before);
        } else {
            let page = egui::CentralPanel::default().frame(egui::Frame::NONE);
            let seen = page.show(ctx, |ui| {
                let p = view::colors(ui);
                let place = ui.max_rect();
                let room = Room::new(ctx, place.width());
                view::show(ui, place, nothing(p, room, |press| press))
            });
            for press in seen.inner.actions {
                self.press_beside(ctx, press);
            }
        }
    }
}
