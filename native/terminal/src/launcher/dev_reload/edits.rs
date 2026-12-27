//! A reload notice can reveal an editor. It must never send, save, reset
//! or approve work on the user's behalf. Keep draft contents out of the text.
use super::super::{Launcher, Page, SettingsSection};
use super::selected_project;
use crate::{
    notes::{self, Tone},
    tasks::PendingEdit,
};
use eframe::egui;
use std::path::Path;
use togle_native_terminal::view::Look;

pub(in crate::launcher) enum Blocker {
    Chat,
    Agents,
    Tasks(PendingEdit),
    Geni(&'static str),
    Connection(&'static str),
    Quick,
    Paired,
    Meetings,
    Inbox,
    AgentCommand,
    Devices,
    Assistant,
    Program,
    Folder,
    Voice,
    Wait(&'static str),
}

impl Blocker {
    fn reason(&self) -> &'static str {
        match self {
            Self::Chat => "Finish the draft in the open Chat",
            Self::Agents => "Save or cancel the edit in Sessions",
            Self::Tasks(PendingEdit::New) => "Finish or clear the new task in Tasks",
            Self::Tasks(PendingEdit::Schedule) => "Save or cancel the edit in Scheduled",
            Self::Tasks(PendingEdit::Chat(_)) => "Finish the reply in the linked task",
            Self::Tasks(PendingEdit::Assignment(_)) => "Review the task assignment",
            Self::Tasks(_) => "Finish the edit in Tasks",
            Self::Geni(reason) | Self::Connection(reason) | Self::Wait(reason) => reason,
            Self::Quick => "Finish the quick task",
            Self::Paired => "Finish the input on the paired device",
            Self::Meetings => "Finish the edit or request in Calendar",
            Self::Inbox => "Finish the edit in Inbox",
            Self::AgentCommand => "Save or cancel the agent in Settings",
            Self::Devices => "Finish device setup in Settings",
            Self::Assistant => "Save or cancel the edit under Ask Geni in Settings",
            Self::Program => "Finish or clear the program under Tasks & terminal in Settings",
            Self::Folder => "Select an existing project folder under Tasks & terminal in Settings",
            Self::Voice => "Save or cancel the edit under Voice & meetings in Settings",
        }
    }

    pub(super) fn show(self, launcher: &mut Launcher, ctx: &egui::Context) {
        let words = format!("Dev update ready · {} to reload", self.reason());
        let shows = !matches!(self, Self::Wait(_)) && !launcher.client.update_required();
        let show = [(Look::Text, "Show edit", ())];
        let show = show.into_iter().filter(|_| shows);
        let reveal = notes::below(ctx, "dev-update", Tone::Quiet, &words, show).is_some();
        if reveal {
            launcher.reveal_blocker(self, ctx);
            ctx.request_repaint();
        }
    }
}

impl Launcher {
    pub(in crate::launcher) fn unfinished_area(&self) -> Option<Blocker> {
        if self.paired.has_unfinished_input() {
            return Some(Blocker::Paired);
        }
        if self.desk.draft().is_some() {
            return Some(Blocker::Chat);
        }
        if self.agents.editing() {
            return Some(Blocker::Agents);
        }
        if let Some(edit) = self.tasks.pending_edit() {
            return Some(Blocker::Tasks(edit));
        }
        if self.settings.assistant.edited() {
            return Some(Blocker::Assistant);
        }
        if self.geni.key_edited() {
            return Some(Blocker::Connection(
                "Save or clear the API key under Account & plan in Settings",
            ));
        }
        if let Some(reason) = self.geni.reload_reason() {
            return Some(Blocker::Geni(reason));
        }
        if self.quick_task.has_unfinished_input() {
            return Some(Blocker::Quick);
        }
        if self.inbox.writes() {
            return Some(Blocker::Inbox);
        }
        None
    }

    /// What someone changed that is not saved yet, in the words of the quit
    /// question. A slow computer can need longer for it than the program waits
    /// when it ends.
    pub(in crate::launcher) fn saving(&self) -> Vec<&'static str> {
        let areas = [
            (self.tasks.saving(), "your tasks"),
            (self.agents.changing(), "the session list"),
            (self.inbox.saving(), "your messages"),
        ];
        let areas = areas.into_iter().filter(|(waits, _)| *waits);
        areas.map(|(_, name)| name).collect()
    }

    pub(in crate::launcher) fn reload_blocker(&self, ctx: &egui::Context) -> Option<Blocker> {
        if self.preparation.is_recording() {
            return Some(Blocker::Wait("Finish recording"));
        }
        if crate::file_dialog::is_open(ctx) {
            return Some(Blocker::Wait("Close the file dialog"));
        }
        if self.voice.as_ref().is_some_and(crate::voice::Voice::busy) {
            return Some(Blocker::Wait("Finish dictation"));
        }
        if self
            .voice
            .as_ref()
            .is_some_and(crate::voice::Voice::unfinished)
        {
            return Some(Blocker::Voice);
        }
        if !self.asked.idle() || self.agents.dialogs.waits() {
            return Some(Blocker::Wait("Wait for the host"));
        }
        if self.leading.changes_elsewhere() {
            return Some(Blocker::Wait("Wait for the other computer"));
        }
        if let Some(edit) = self.unfinished_area() {
            return Some(edit);
        }
        if self.preparation.has_unfinished_input() || self.meetings.has_unfinished_input() {
            return Some(Blocker::Meetings);
        }
        if self.inbox.has_unfinished_input() {
            return Some(Blocker::Inbox);
        }
        if !self.saving().is_empty() {
            return Some(Blocker::Wait("Let Togle save your last changes"));
        }
        if self.agent_settings.has_unfinished_input() {
            return Some(Blocker::AgentCommand);
        }
        if self.devices.has_unfinished_input() {
            return Some(Blocker::Devices);
        }
        if self.geni.settings_edited() {
            return Some(Blocker::Connection(
                "Finish the edit under Account & plan in Settings",
            ));
        }
        if !self.program.is_empty() || !self.arguments.is_empty() {
            return Some(Blocker::Program);
        }
        if !self.paired.in_use()
            && self.desk.active.is_none()
            && selected_project(Path::new(&self.folder)).is_none()
        {
            return Some(Blocker::Folder);
        }
        if self.desk.typing() {
            return Some(Blocker::Wait("Finish typing in Terminal"));
        }
        if togle_native_terminal::ui::editing_text(ctx) && !self.geni.idle_after_send(ctx) {
            return Some(Blocker::Wait("Click outside the editor"));
        }
        None
    }

    fn reveal_blocker(&mut self, edit: Blocker, ctx: &egui::Context) {
        use Blocker::*;
        self.geni.reveal_destination(ctx);
        match edit {
            Wait(_) => {}
            Geni(_) => self.geni.reveal_edit(),
            Quick => self.quick_task.reopen(),
            Tasks(edit) => {
                self.page = Page::Tasks;
                self.tasks.reveal_edit(edit);
            }
            Meetings => self.page = Page::Meetings,
            Inbox => self.page = Page::Inbox,
            Devices | Assistant | Connection(_) | Program | Folder | AgentCommand | Voice => {
                let section = match edit {
                    Devices => SettingsSection::Devices,
                    Assistant => SettingsSection::Geni,
                    AgentCommand => SettingsSection::Agents,
                    Program | Folder => SettingsSection::Terminals,
                    Voice => SettingsSection::Voice,
                    _ => SettingsSection::Connection,
                };
                self.open_settings(ctx, section);
                match edit {
                    Program => self.reveal_program(),
                    Assistant => self.settings.assistant.reveal_edit(),
                    _ => {}
                }
            }
            Agents | Paired | Chat => {
                self.page = Page::Agents;
                match edit {
                    Paired => {
                        self.paired.reveal_edit(&mut self.client);
                        if self.paired.in_use() {
                            self.suspend_local();
                        }
                    }
                    Chat => {
                        if let Some(id) = self.desk.draft()
                            && let Ok(window) = self.open(id)
                            && let Some(workspace) = &mut window.workspace
                        {
                            workspace.show_chat = true;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}
