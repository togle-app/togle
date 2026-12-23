//! The bar over a session and the sheet with its details. The conversation and
//! every terminal of an agent have the same ones: a shell changes the page
//! below the bar, never the name in it.
use super::agents::{SessionHost, program};
use eframe::egui::{self, Ui};
use togle_native_reach::DeviceTask;
use togle_native_terminal::ui::{
    Density, account_badge, agent_caption, dialog,
    page::{ButtonStyle, Words, button},
    provider_for,
    thread::{AgentBar, AgentTag, BarAction, SessionFacts},
    title_without_provider,
};

pub(super) struct SessionBar<'a> {
    pub host: SessionHost<'a>,
    pub task: Option<&'a DeviceTask>,
    /// Leads to the task that this session belongs to.
    pub linked: Option<&'a str>,
}

impl SessionBar<'_> {
    /// `back` says where the arrow leads and `tools` draws the row below the
    /// name. The details open only while `details` allows it.
    pub fn show(
        &self,
        ui: &mut Ui,
        back: &str,
        details: bool,
        tools: impl FnOnce(&mut Ui),
    ) -> Option<BarAction> {
        let provider = self.task.and_then(|row| provider_for(&row.agent));
        let title = self.task.map_or("Conversation", |row| self.host.title(row));
        let nickname = self.task.and_then(|row| row.profile_label.as_deref());
        let account = account_badge(nickname, title, provider);
        let full = provider.map(|provider| agent_caption(provider, account));
        let agent = provider
            .zip(full.as_deref())
            .map(|(provider, full)| AgentTag {
                provider,
                name: account.unwrap_or(provider.label()),
                full,
            });
        let bar = AgentBar {
            back,
            title: title_without_provider(title, provider),
            host: self.host.name,
            server: self.host.server,
            folder: self.task.map_or("", |row| &row.folder),
            agent,
            task: self.linked,
        };
        bar.show(ui, details, tools)
    }

    /// Return true once a command, the close button or the backdrop was pressed.
    pub fn sheet(
        &self,
        ui: &Ui,
        facts: &SessionFacts<'_>,
        actions: impl FnOnce(&mut Ui) -> bool,
    ) -> bool {
        let density = Density::Touch;
        let id = egui::Id::new("session-details");
        let modal = dialog(ui.ctx(), id, density, |ui| {
            // These lines belong together.
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                if let Some(task) = self.task {
                    let provider = provider_for(&task.agent);
                    let title = title_without_provider(self.host.title(task), provider);
                    Words::Heading.show(ui, density, title);
                    let agent = provider
                        .map(|p| agent_caption(p, task.profile_label.as_deref()))
                        .unwrap_or_else(|| program(task).to_string());
                    let place = format!("{} · {agent}", self.host.name);
                    Words::Note.show(ui, density, place);
                    if !task.folder.is_empty() {
                        Words::Note.show(ui, density, &task.folder);
                    }
                } else {
                    Words::Heading.show(ui, density, "Conversation");
                    Words::Note.show(ui, density, self.host.name);
                }
                facts.show(ui, super::now().unwrap_or_default());
            });
            let applied = actions(ui);
            button(ui, density, "Done", ButtonStyle::Link, true).clicked() || applied
        });
        modal.inner || modal.should_close()
    }
}
