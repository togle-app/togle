//! A reload notice can reveal an editor. It must never send, save, reset
//! or approve work on the user's behalf. Keep draft contents out of the text.
use super::super::{Launcher, Page, SettingsSection};
use super::selected_project;
use crate::tasks::PendingEdit;
use eframe::egui;
use std::path::Path;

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
    AgentProfile,
    AgentCommand,
    Devices,
    Program,
    Folder,
    Voice,
    Wait(&'static str),
}

impl Blocker {
    fn reason(&self) -> &'static str {
        match self {
            Self::Chat => "Finish the draft in the open Chat",
            Self::Agents => "Save or cancel the edit in Agents",
            Self::Tasks(PendingEdit::New) => "Finish or clear the new task in Tasks",
            Self::Tasks(PendingEdit::Schedule) => "Save or cancel the edit in Scheduled",
            Self::Tasks(PendingEdit::Chat(_)) => "Finish the reply in the linked task",
            Self::Tasks(PendingEdit::Assignment(_)) => "Review the task assignment",
            Self::Tasks(_) => "Finish the edit in Tasks",
            Self::Geni(reason) | Self::Connection(reason) | Self::Wait(reason) => reason,
            Self::Quick => "Finish the quick task",
            Self::Paired => "Finish the input on the paired device",
            Self::Meetings => "Finish the edit or request in Meetings",
            Self::Inbox => "Finish the edit in Inbox",
            Self::AgentProfile => "Save or cancel the agent profile",
            Self::AgentCommand => "Save or cancel the agent in Settings",
            Self::Devices => "Finish device setup in Settings",
            Self::Program => "Finish or clear Other program under Local terminals in Settings",
            Self::Folder => "Select an existing project folder in New session",
            Self::Voice => "Save or cancel the edit under Voice in Settings",
        }
    }

    pub(super) fn show(self, launcher: &mut Launcher, ctx: &egui::Context) {
        let background = togle_native_terminal::theme::palette(&ctx.style().visuals).raised;
        let reveal = egui::TopBottomPanel::bottom("dev-update")
            .frame(
                egui::Frame::NONE
                    .fill(background)
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Dev update ready · {} to reload", self.reason()));
                    !matches!(self, Self::Wait(_))
                        && !launcher.client.update_required()
                        && ui.button("Show edit").clicked()
                })
                .inner
            })
            .inner;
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
        if self
            .active
            .as_ref()
            .and_then(|(_, window)| window.workspace.as_ref())
            .and_then(|workspace| workspace.codex.as_ref())
            .is_some_and(crate::chat::ChatPanel::has_unfinished_input)
        {
            return Some(Blocker::Chat);
        }
        if self.agents.editing() {
            return Some(Blocker::Agents);
        }
        if let Some(edit) = self.tasks.pending_edit() {
            return Some(Blocker::Tasks(edit));
        }
        if self.geni.key_edited() {
            return Some(Blocker::Connection(
                "Save or clear the API key under Accounts in Settings",
            ));
        }
        if let Some(reason) = self.geni.reload_reason() {
            return Some(Blocker::Geni(reason));
        }
        if self.quick_task.has_unfinished_input() {
            return Some(Blocker::Quick);
        }
        None
    }

    pub(in crate::launcher) fn reload_blocker(&self, ctx: &egui::Context) -> Option<Blocker> {
        if self.preparation.is_recording() {
            return Some(Blocker::Wait("Finish recording"));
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
        if let Some(edit) = self.unfinished_area() {
            return Some(edit);
        }
        if self.preparation.has_unfinished_input() || self.meetings.has_unfinished_input() {
            return Some(Blocker::Meetings);
        }
        if self.inbox.has_unfinished_input() {
            return Some(Blocker::Inbox);
        }
        if self.edit.is_some() {
            return Some(Blocker::AgentProfile);
        }
        if self.agent_settings.has_unfinished_input() {
            return Some(Blocker::AgentCommand);
        }
        if self.devices.has_unfinished_input() {
            return Some(Blocker::Devices);
        }
        if self.geni.settings_edited() {
            return Some(Blocker::Connection(
                "Finish the edit under Accounts in Settings",
            ));
        }
        if !self.program.is_empty() || !self.arguments.is_empty() {
            return Some(Blocker::Program);
        }
        if self.local
            && !self.paired.in_use()
            && self.active.is_none()
            && selected_project(Path::new(&self.folder)).is_none()
        {
            return Some(Blocker::Folder);
        }
        if self.active.as_ref().is_some_and(|(_, window)| {
            std::iter::once(&window.primary)
                .chain(&window.shells)
                .any(|pane| pane.typing())
        }) {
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
            Devices | Connection(_) | Program | AgentCommand | Voice => {
                self.page = Page::AiConnection;
                self.settings_jump = Some(match edit {
                    Devices => SettingsSection::Devices,
                    AgentCommand => SettingsSection::Agents,
                    Program => {
                        self.custom_program = true;
                        SettingsSection::Terminals
                    }
                    Voice => SettingsSection::Voice,
                    _ => {
                        self.geni.list_accounts();
                        SettingsSection::Connection
                    }
                });
            }
            Agents | AgentProfile | Folder | Paired | Chat => {
                self.page = Page::Agents;
                self.usage.active = false;
                match edit {
                    AgentProfile | Folder => {
                        self.paired.show_local();
                        self.active = None;
                        self.local = true;
                    }
                    Paired => {
                        self.paired.reveal_edit(&mut self.client);
                        if self.paired.in_use() {
                            self.suspend_local();
                        }
                    }
                    Chat => {
                        self.paired.show_local();
                        if let Some((_, window)) = &mut self.active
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
