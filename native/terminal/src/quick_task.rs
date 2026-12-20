use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, AgentProfile, Provider, Reply, Session};

#[derive(Default)]
pub struct QuickTask {
    pub open: bool,
    draft: String,
    session: Option<u64>,
    profile: Option<String>,
    starting: Option<(u64, Instant)>,
    error: Option<String>,
}

impl QuickTask {
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        sessions: &[Session],
        profiles: &[AgentProfile],
        folder: &str,
    ) -> Option<u64> {
        if let Some((id, started)) = self.starting {
            if started.elapsed() < Duration::from_secs(25) {
                ctx.request_repaint_after(Duration::from_millis(250));
                if matches!(client.call(Action::CodexChat { session: id }), Ok(Reply::Chat(chat)) if chat.ready)
                {
                    self.starting = None;
                    return self.send(client, id);
                }
            } else {
                self.starting = None;
                self.session = Some(id);
                self.error = Some(
                    "The session is still starting. Your draft is here when it is ready.".into(),
                );
            }
        }
        if !self.open {
            return None;
        }
        let mut selected = None;
        let mut open = self.open;
        egui::Window::new("New task")
            .open(&mut open)
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(440.0)
            .show(ctx, |ui| {
                if self.starting.is_some() {
                    ui.spinner();
                    ui.label("Starting the selected agent…");
                    return;
                }
                let active = sessions.iter().filter(|row| {
                    row.codex_profile.is_some()
                        && row.background_job.is_none()
                        && row.parent.is_none()
                        && !row.ended
                });
                let installed = profiles
                    .iter()
                    .filter(|profile| profile.provider == Provider::Codex);
                let mut ready = false;
                egui::ComboBox::from_id_salt("quick-task-destination")
                    .selected_text(
                        self.session
                            .and_then(|id| {
                                active
                                    .clone()
                                    .find(|row| row.id == id)
                                    .and_then(|row| row.label.as_deref())
                            })
                            .or_else(|| {
                                self.profile.as_ref().and_then(|id| {
                                    installed
                                        .clone()
                                        .find(|row| &row.id == id)
                                        .map(|row| row.name.as_str())
                                })
                            })
                            .unwrap_or("Choose a session or profile"),
                    )
                    .show_ui(ui, |ui| {
                        for row in active.clone() {
                            if ui
                                .selectable_label(
                                    self.session == Some(row.id),
                                    row.label.as_deref().unwrap_or("Codex session"),
                                )
                                .clicked()
                            {
                                self.session = Some(row.id);
                                self.profile = None;
                            }
                        }
                        for profile in installed.clone() {
                            if ui
                                .selectable_label(
                                    self.profile.as_ref() == Some(&profile.id),
                                    format!("New session · {}", profile.name),
                                )
                                .clicked()
                            {
                                self.session = None;
                                self.profile = Some(profile.id.clone());
                            }
                        }
                    });
                ready |= self
                    .session
                    .is_some_and(|id| active.clone().any(|row| row.id == id));
                ready |= self
                    .profile
                    .as_ref()
                    .is_some_and(|id| installed.clone().any(|row| &row.id == id));
                if self.profile.is_some() {
                    ui.label(folder);
                }
                let edit = ui.add(
                    egui::TextEdit::multiline(&mut self.draft)
                        .hint_text("What should the agent do?")
                        .desired_width(f32::INFINITY)
                        .desired_rows(3)
                        .char_limit(4000),
                );
                let submit = ui.input(|input| {
                    edit.has_focus()
                        && input.modifiers.command
                        && input.key_pressed(egui::Key::Enter)
                });
                if ui
                    .add_enabled(
                        ready && !self.draft.trim().is_empty(),
                        egui::Button::new("Send"),
                    )
                    .clicked()
                    || (ready && !self.draft.trim().is_empty() && submit)
                {
                    if let Some(id) = self.session {
                        selected = self.send(client, id);
                    } else if let Some(profile) = &self.profile {
                        self.error = match client.call(Action::LaunchProfile {
                            provider: Provider::Codex,
                            id: profile.clone(),
                            folder: PathBuf::from(folder),
                        }) {
                            Ok(Reply::Started(session)) => {
                                self.starting = Some((session.id, Instant::now()));
                                None
                            }
                            Ok(Reply::Error(error)) => Some(error),
                            _ => Some("Could not confirm that the session started.".into()),
                        };
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
            });
        self.open = open && selected.is_none();
        selected
    }

    fn send(&mut self, client: &mut Client, session: u64) -> Option<u64> {
        match client.call(Action::CodexSend {
            session,
            text: self.draft.clone(),
            draft_version: None,
        }) {
            Ok(Reply::Queued) => {
                self.draft.clear();
                self.open = false;
                self.error = None;
                self.session = Some(session);
                self.profile = None;
                Some(session)
            }
            Ok(Reply::Error(error)) => {
                self.error = Some(error);
                self.session = Some(session);
                self.profile = None;
                None
            }
            _ => {
                self.error =
                    Some("Delivery is unconfirmed. Check the session before sending again.".into());
                self.session = Some(session);
                self.profile = None;
                None
            }
        }
    }
}
