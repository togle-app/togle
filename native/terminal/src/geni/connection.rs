//! The host owns the saved AI connection. A settings edit stays in this
//! window until the user saves or reverts, even across a reconnect.
use super::Geni;
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::{theme, ui::assistant::Goals};
use togle_session::{Action, AgentProfile, GeniConnection, Provider, Reply, SecretText};

const DEFAULT_MODEL: &str = "gpt-5-mini";

pub(super) struct Form {
    model: String,
    key: SecretText,
    profile: Option<String>,
    subscription: bool,
    status: Option<String>,
}

impl Form {
    fn saved(connection: Option<&GeniConnection>) -> Self {
        let profile = connection.and_then(|saved| saved.profile.clone());
        Self {
            subscription: profile.is_some(),
            profile,
            model: connection
                .and_then(|saved| saved.model.as_deref())
                .unwrap_or(DEFAULT_MODEL)
                .into(),
            key: SecretText(String::new()),
            status: None,
        }
    }
}

impl Default for Form {
    fn default() -> Self {
        Self::saved(None)
    }
}

impl Geni {
    fn revert_form(&mut self) {
        self.form = Form::saved(self.connection.as_ref());
    }

    fn show_revert(&mut self, ui: &mut egui::Ui) {
        if (self.key_edited() || self.settings_edited())
            && ui.button("Revert unsaved changes").clicked()
        {
            self.revert_form();
        }
    }

    pub fn settings_edited(&self) -> bool {
        self.connection.as_ref().is_some_and(|saved| {
            self.form.model != saved.model.as_deref().unwrap_or(DEFAULT_MODEL)
                || self.form.profile != saved.profile
        })
    }

    /// Switching providers only changes the view. Selecting another profile,
    /// typing a model or entering a key is an edit and still blocks a reload.
    pub(crate) fn subscription_tab(&self) -> Option<bool> {
        self.restored_subscription_tab.or_else(|| {
            let saved = self.connection.as_ref()?;
            (saved.profile.is_some() != self.form.subscription).then_some(self.form.subscription)
        })
    }

    pub(crate) fn restore_subscription_tab(&mut self, subscription: Option<bool>) {
        if let Some(selected) = subscription {
            if self.connection.is_some() {
                self.form.subscription = selected;
            } else {
                self.restored_subscription_tab = Some(selected);
            }
        }
    }

    pub fn key_edited(&self) -> bool {
        !self.form.key.0.is_empty()
    }

    pub(crate) fn reveal_connection_edit(&mut self) {
        if self.key_edited()
            || self.connection.as_ref().is_some_and(|saved| {
                self.form.model != saved.model.as_deref().unwrap_or(DEFAULT_MODEL)
            })
        {
            self.form.subscription = false;
        } else if self.settings_edited() {
            self.form.subscription = true;
        }
    }

    pub(super) fn connect_info(&mut self, client: &mut Client) {
        if self.checked_connection {
            self.refresh_model(client);
            return;
        }
        self.checked_connection = true;
        match client.call(Action::GeniConnection) {
            Ok(Reply::GeniConnection(connection)) => {
                self.connection_error = None;
                self.refresh_connection(connection);
            }
            Ok(Reply::Error(error)) => self.connection_error = Some(error),
            _ => self.connection_error = Some("Could not read the AI connection.".into()),
        }
        // The library is local. A locked or missing model credential store
        // must not make it impossible to open or edit a saved instruction.
        if client.supports_geni_goals() || !self.goals.dirty() {
            self.goals.configure(client.supports_geni_goals());
        }
        if client.supports_geni_skills() || !self.skills.dirty() {
            self.skills.configure(client.supports_geni_skills());
        }
    }

    fn refresh_connection(&mut self, connection: GeniConnection) {
        // Keep the settings draft local. The rest of Geni must immediately
        // follow the authenticated connection, including after a host update.
        if !self.key_edited() && !self.settings_edited() {
            let tab = self.subscription_tab();
            self.restored_subscription_tab = None;
            self.form = Form::saved(Some(&connection));
            if let Some(subscription) = tab {
                self.form.subscription = subscription;
            }
        } else if self.connection.as_ref().is_some_and(|saved| {
            saved.context != connection.context
                || saved.profile != connection.profile
                || saved.model != connection.model
        }) {
            self.form.status =
                Some("The saved connection changed. Review your edits before saving.".into());
        }
        self.update_connection(connection);
    }

    fn update_connection(&mut self, connection: GeniConnection) {
        if self.connection.as_ref().is_none_or(|current| {
            current.context != connection.context
                || current.profile != connection.profile
                || current.model != connection.model
        }) {
            self.draft.connection_changed();
            self.service_setup.close();
            self.enrollment.clear();
            self.skills.edited("");
            self.shortcuts = false;
            self.prompt_error = None;
            self.messages.disconnect();
            self.assistant = Default::default();
            self.models.interrupt();
            self.checks.interrupt();
            self.check_folder = None;
            let available = self.goals.available();
            self.goals = Goals::default();
            self.goals.configure(available);
            self.offered_screen = None;
        }
        self.model_checked = Some(Instant::now());
        self.messages
            .configure(connection.history && connection.connected());
        self.models.configure(connection.chat_model.is_some());
        self.assistant.refresh(connection.assistant.clone());
        self.assistant
            .memory
            .configure(connection.memory && self.assistant.available());
        self.connection = Some(connection);
    }

    pub(crate) fn sorting_connection(&self) -> Option<&str> {
        if self.connection_error.is_some() || self.settings_edited() || self.key_edited() {
            return None;
        }
        self.connection.as_ref()?.context.as_deref()
    }

    pub fn settings(&mut self, ui: &mut egui::Ui, client: &mut Client, profiles: &[AgentProfile]) {
        self.connect_info(client);
        ui.scope(|ui| {
            ui.heading("Accounts");
            self.host_update.show(ui, client);
            if self.connection_error.is_some() {
                self.connection_status(ui);
                self.show_revert(ui);
                return;
            }
            if self
                .connection
                .as_ref()
                .is_some_and(|connection| !connection.available)
            {
                ui.label("Open a Native Dev desktop host to connect a model.");
                self.show_revert(ui);
                return;
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.form.subscription, true, "Codex subscription");
                ui.selectable_value(&mut self.form.subscription, false, "OpenAI API");
            });
            let action = if self.form.subscription {
                let title = profiles
                    .iter()
                    .find(|profile| {
                        profile.provider == Provider::Codex
                            && Some(&profile.id) == self.form.profile.as_ref()
                    })
                    .map_or("Choose a Codex profile", |profile| &profile.name);
                egui::ComboBox::from_id_salt("native-geni-codex-profile")
                    .selected_text(title)
                    .show_ui(ui, |ui| {
                        for profile in profiles
                            .iter()
                            .filter(|profile| profile.provider == Provider::Codex)
                        {
                            ui.selectable_value(
                                &mut self.form.profile,
                                Some(profile.id.clone()),
                                &profile.name,
                            );
                        }
                    });
                if self.key_edited() {
                    ui.label("Clear the unsaved key in OpenAI API or revert your changes first.");
                }
                if ui
                    .add_enabled(
                        self.form.profile.is_some() && !self.key_edited(),
                        egui::Button::new("Use this profile"),
                    )
                    .clicked()
                {
                    self.form
                        .profile
                        .clone()
                        .map(|profile| Action::UseGeniProfile { profile })
                } else {
                    None
                }
            } else {
                let model = ui.label("OpenAI model");
                ui.add(
                    egui::TextEdit::singleline(&mut self.form.model)
                        .id_salt("geni-model")
                        .hint_text("Model ID"),
                )
                .labelled_by(model.id);
                let key = ui.label("OpenAI API key");
                ui.add(
                    egui::TextEdit::singleline(&mut self.form.key.0)
                        .id_salt("geni-key")
                        .password(true),
                )
                .labelled_by(key.id);
                ui.button("Save connection")
                    .clicked()
                    .then(|| Action::SaveGeniConnection {
                        model: self.form.model.clone(),
                        key: self.form.key.clone(),
                    })
            };
            if let Some(action) = action {
                self.form.status = match client.call(action) {
                    Ok(Reply::GeniConnection(connection)) => {
                        self.update_connection(connection);
                        self.revert_form();
                        self.connection_error = None;
                        Some("Saved. Ask Geni to check the connection.".into())
                    }
                    Ok(Reply::Error(error)) => Some(error),
                    _ => Some("Could not save the AI connection.".into()),
                };
            }
            self.show_revert(ui);
            if self
                .connection
                .as_ref()
                .is_some_and(|c| c.assistant.is_some())
            {
                ui.separator();
                if ui.button("Assistant settings").clicked() {
                    self.open_settings();
                    ui.ctx().request_repaint();
                }
            }
            if let Some(status) = &self.form.status {
                ui.label(status);
            }
        });
    }

    /// Returns whether to open the AI connection and whether to try again.
    pub(super) fn connection_status(&self, ui: &mut egui::Ui) -> (bool, bool) {
        ui.spacing_mut().item_spacing.y = 6.;
        let name = self.assistant.name();
        if let Some(error) = &self.connection_error {
            ui.heading(format!("Can’t reach {name}"));
            ui.label(error);
            return (false, ui.button("Try again").clicked());
        }
        if self
            .connection
            .as_ref()
            .is_some_and(|connection| !connection.available)
        {
            ui.heading(format!("{name} is unavailable"));
            ui.label("Open a Native Dev desktop host to connect a model.");
            return (false, false);
        }
        let accent = theme::palette(ui.visuals()).accent;
        let title = egui::RichText::new(name).font(theme::semibold(13.));
        ui.label(title.color(accent));
        ui.label("To get started, connect your ChatGPT account or add an API key.");
        let setup = ui.button("Set up AI");
        setup
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Set up AI"));
        (setup.clicked(), false)
    }

    fn refresh_model(&mut self, client: &mut Client) {
        if (!self.open && self.page_tab().is_none())
            || self.models.shown()
            || self.pending.is_some()
            || self
                .model_checked
                .is_some_and(|last| last.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.model_checked = Some(Instant::now());
        if let Ok(Reply::GeniConnection(latest)) = client.call(Action::GeniConnection) {
            self.refresh_connection(latest);
        }
    }

    pub(super) fn rename_assistant(
        &mut self,
        client: &mut Client,
        change: togle_session::assistant::Rename,
    ) {
        let Some(context) = self.connection.as_ref().and_then(|c| c.context.clone()) else {
            self.assistant.refresh(None);
            return;
        };
        match client.call(Action::RenameAssistant { context, change }) {
            Ok(Reply::GeniConnection(connection)) => {
                if let Some(saved) = connection.assistant.clone() {
                    self.assistant.saved(saved);
                }
                self.refresh_connection(connection);
            }
            Ok(Reply::Error(message)) => {
                self.assistant.failed(message);
                self.model_checked = None;
            }
            _ => {
                self.assistant.suspend();
                self.model_checked = None;
            }
        }
    }

    pub(super) fn memory_request(&mut self, client: &mut Client) {
        let Some(context) = self.connection.as_ref().and_then(|c| c.context.clone()) else {
            return;
        };
        let editor = &mut self.assistant.memory;
        let Some(command) = editor.take_request() else {
            return;
        };
        match client.call(Action::GeniMemory { context, command }) {
            Ok(Reply::GeniMemory(view)) => self.assistant.receive_memory(view, &mut self.skills),
            Ok(Reply::Error(message)) => {
                editor.failed(message);
                self.model_checked = None;
            }
            _ => {
                editor.failed("Check the saved preferences before trying again.".into());
                self.model_checked = None;
            }
        }
    }

    pub(super) fn model_request(&mut self, client: &mut Client) {
        let Some(command) = self.models.take_request() else {
            return;
        };
        let Some(context) = self.connection.as_ref().and_then(|c| c.context.clone()) else {
            self.models.interrupt();
            return;
        };
        match client.call(Action::GeniModels { context, command }) {
            Ok(Reply::GeniModels(view)) => {
                if let Some(connection) = self.connection.as_mut() {
                    connection.chat_model = Some(togle_session::models::ChatModel {
                        id: view.selected.clone(),
                    });
                    self.model_checked = Some(Instant::now());
                }
                self.models.receive(view);
            }
            Ok(Reply::Error(message)) => self.models.failed(message),
            _ => self
                .models
                .failed("Could not reach the chat model settings.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(profile: &str) -> GeniConnection {
        GeniConnection {
            profile: Some(profile.into()),
            context: Some(profile.into()),
            available: true,
            memory: true,
            history: true,
            model: None,
            chat_model: None,
            assistant: None,
        }
    }

    #[test]
    fn a_draft_survives_reconnect_but_requires_review_on_a_new_connection() {
        let mut geni = Geni::default();
        geni.refresh_connection(saved("first"));
        geni.draft.text = "/private my draft".into();
        geni.shortcuts = true;
        geni.host_reconnected();
        geni.refresh_connection(saved("first"));
        assert_eq!(geni.draft.text, "/private my draft");
        geni.refresh_connection(saved("second"));
        assert!(!geni.shortcuts && geni.draft.text.is_empty());
        assert!(geni.draft.needs_review());
        assert_eq!(
            geni.reload_reason(),
            Some("Review or discard the unsent draft in Ask Geni")
        );
        geni.refresh_connection(saved("second"));
        assert!(geni.draft.needs_review());
    }

    #[test]
    fn provider_navigation_survives_reload_but_never_selects_an_account() {
        let mut geni = Geni::default();
        geni.refresh_connection(saved("first"));
        geni.form.subscription = false;
        assert!(!geni.settings_edited() && !geni.key_edited());
        assert_eq!(geni.subscription_tab(), Some(false));
        let mut restored = Geni::default();
        restored.restore_subscription_tab(geni.subscription_tab());
        assert_eq!(restored.subscription_tab(), Some(false));
        restored.refresh_connection(saved("second"));
        assert!(!restored.form.subscription && !restored.settings_edited());
        assert_eq!(restored.form.profile.as_deref(), Some("second"));
        assert_eq!(restored.sorting_connection(), Some("second"));
        restored.refresh_connection(saved("third"));
        assert!(!restored.form.subscription && !restored.settings_edited());
        assert_eq!(restored.form.profile.as_deref(), Some("third"));
        restored.form.model = "unsaved-model".to_owned();
        restored.form.subscription = true;
        assert!(restored.settings_edited());
        restored.reveal_connection_edit();
        assert!(!restored.form.subscription);
        restored.revert_form();
        restored.form.profile = Some("other".into());
        restored.form.subscription = false;
        assert!(restored.settings_edited());
        restored.reveal_connection_edit();
        assert!(restored.form.subscription);
    }

    #[test]
    fn a_reconnect_updates_authority_but_leaves_the_form_until_revert() {
        let mut geni = Geni::default();
        geni.refresh_connection(saved("first"));
        assert!(!geni.settings_edited());
        geni.form.subscription = false;
        geni.form.key.0 = "unsaved".into();
        geni.form.model = "custom".into();
        geni.host_reconnected();
        geni.refresh_connection(saved("second"));
        assert_eq!(
            geni.connection.as_ref().unwrap().context.as_deref(),
            Some("second")
        );
        assert!(geni.settings_edited() && geni.key_edited() && geni.form.status.is_some());
        assert_eq!(geni.form.model, "custom");
        assert!(!geni.form.subscription);
        geni.form.subscription = true;
        geni.reveal_connection_edit();
        assert!(!geni.form.subscription);
        geni.revert_form();
        assert!(!geni.settings_edited() && !geni.key_edited());
        assert_eq!(geni.form.profile.as_deref(), Some("second"));
        assert!(geni.form.subscription && geni.form.status.is_none());
    }

    #[test]
    fn a_clean_form_follows_the_connection_and_only_a_key_is_also_an_edit() {
        let mut geni = Geni::default();
        geni.refresh_connection(saved("first"));
        geni.refresh_connection(saved("second"));
        assert_eq!(geni.form.profile.as_deref(), Some("second"));
        assert!(!geni.settings_edited());
        geni.form.key.0 = "unsaved".into();
        geni.refresh_connection(saved("second"));
        assert!(geni.key_edited());
        assert!(!geni.settings_edited());
        geni.revert_form();
        assert!(!geni.key_edited());
    }
}
