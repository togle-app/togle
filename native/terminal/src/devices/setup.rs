//! Account sign-in, pairing and the managing computer's device settings.
use super::{invitation, settings_roster};
use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_session::{Action, DeviceInvitation, DeviceSetup, ManageDevices, Reply, SecretText};

#[derive(Default)]
pub struct Devices {
    status: Option<DeviceSetup>,
    checked: Option<Instant>,
    email: String,
    code: String,
    invitation: String,
    qr: invitation::InvitationQr,
    name: String,
    code_sent: bool,
    name_edited: bool,
    confirm_clear: bool,
    error: Option<String>,
    roster: settings_roster::Roster,
    recovery: String,
    recovery_copied: bool,
}

impl Devices {
    pub fn has_unfinished_input(&self) -> bool {
        self.pending_operation() || self.has_local_fields()
    }

    fn has_local_fields(&self) -> bool {
        let signed_in = self
            .status
            .as_ref()
            .is_some_and(|state| state.email.is_some());
        (!signed_in && !self.email.is_empty())
            || !self.code.is_empty()
            || (self.name_edited && !self.name.is_empty())
            || !self.invitation.is_empty()
            || !self.recovery.is_empty()
    }

    // Clearing an unfinished form is deliberately separate from changing
    // membership or cancelling an invitation on the managing computer.
    fn clear_fields(&mut self) {
        if self.pending_operation() {
            return;
        }
        self.email.clear();
        self.name.clear();
        self.name_edited = false;
        self.code_sent = false;
        self.confirm_clear = false;
        for field in [&mut self.code, &mut self.invitation, &mut self.recovery] {
            drop(SecretText(std::mem::take(field)));
        }
    }

    fn show_clear(&mut self, ui: &mut egui::Ui) {
        if self.pending_operation() || !self.has_local_fields() {
            self.confirm_clear = false;
        } else if self.confirm_clear {
            ui.label("Clear the unfinished fields on this computer? Your account and paired devices stay connected.");
            ui.horizontal_wrapped(|ui| {
                if ui.button("Keep editing").clicked() {
                    self.confirm_clear = false;
                }
                if ui.button("Clear fields").clicked() {
                    self.clear_fields();
                }
            });
        } else if ui.button("Clear setup form").clicked() {
            self.confirm_clear = true;
        }
    }

    // A pending device request can outlive the Settings page. The cache
    // must not veto a later Dev reload once the host has completed it.
    fn pending_operation(&self) -> bool {
        self.status.as_ref().is_some_and(|state| state.busy)
    }

    pub(crate) fn refresh_pending(&mut self, client: &mut Client) {
        if self.pending_operation() {
            self.refresh_status(client);
        }
    }

    fn refresh_status(&mut self, client: &mut Client) {
        if self
            .checked
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
        {
            self.checked = Some(Instant::now());
            self.call(client, Action::DeviceSetup);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, client: &mut Client, reveal: bool) {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        self.refresh_status(client);
        let mut action = None;
        ui.scope(|ui| {
            ui.heading("Devices");
            let clear_first = self.status.as_ref().is_none_or(|state| !state.available || state.email.is_none() && (!self.recovery.is_empty() || !self.invitation.is_empty() || self.name_edited));
            if clear_first { self.show_clear(ui); }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let Some(status) = &self.status else {
                return;
            };
            if !status.available {
                ui.label("The account service and relay are unavailable in this Dev host.");
                return;
            }
            if let Some(notice) = &status.notice {
                ui.label(notice);
            }
            if status.busy {
                ui.spinner();
                ui.label("Working on device setup…");
                return;
            }
            if let Some(email) = &status.email {
                ui.label(email);
            } else {
                ui.add(
                    egui::TextEdit::singleline(&mut self.email).hint_text("Togle account email"),
                );
                if ui
                    .add_enabled(
                        !self.email.trim().is_empty(),
                        egui::Button::new("Send sign-in code"),
                    )
                    .clicked()
                {
                    self.code_sent = true;
                    action = Some(Action::SendDeviceCode {
                        email: self.email.trim().into(),
                    });
                }
                if self.code_sent {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.code)
                            .hint_text("Code from email")
                            .password(true),
                    );
                    if ui
                        .add_enabled(!self.code.trim().is_empty(), egui::Button::new("Sign in"))
                        .clicked()
                    {
                        action = Some(Action::VerifyDeviceCode {
                            email: self.email.trim().into(),
                            code: SecretText(std::mem::take(&mut self.code)),
                        });
                    }
                }
                if !clear_first { self.show_clear(ui); }
                return;
            }
            if !status.paired && !status.membership_saved {
                self.name_edited |= ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("Name for this computer").char_limit(60)).changed();
                if ui
                    .add_enabled(
                        !self.name.trim().is_empty(),
                        egui::Button::new("Create device group"),
                    )
                    .clicked()
                {
                    action = Some(Action::CreateDeviceGroup {
                        name: self.name.clone(),
                    });
                }
                ui.add(
                    egui::TextEdit::singleline(&mut self.invitation)
                        .hint_text("Invitation from your managing computer")
                        .password(true),
                );
                if ui
                    .add_enabled(
                        !self.name.trim().is_empty() && !self.invitation.trim().is_empty(),
                        egui::Button::new("Join device group"),
                    )
                    .clicked()
                {
                    action = Some(Action::JoinDeviceGroup {
                        invitation: SecretText(std::mem::take(&mut self.invitation)),
                        name: self.name.clone(),
                        replace: false,
                    });
                }
                egui::CollapsingHeader::new("Recover a device group").open((reveal && !self.recovery.is_empty()).then_some(true)).show(ui, |ui| {
                    ui.label("This replaces the managing computer. Pair your other devices again from here.");
                    ui.add(egui::TextEdit::singleline(&mut self.recovery)
                        .hint_text("Saved recovery key").password(true).char_limit(128));
                    if ui.add_enabled(!self.name.trim().is_empty() && !self.recovery.trim().is_empty(),
                        egui::Button::new("Replace managing computer")).clicked()
                    {
                        action = Some(Action::RecoverDeviceGroup {
                            name: self.name.clone(),
                            recovery: SecretText(std::mem::take(&mut self.recovery)),
                        });
                    }
                });
                self.show_clear(ui);
            } else {
                egui::CollapsingHeader::new("Pair with a replacement computer").open((reveal && (!self.invitation.is_empty() || self.name_edited)).then_some(true)).show(ui, |ui| {
                    self.name_edited |= ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("Name for this computer").char_limit(60)).changed();
                    ui.add(egui::TextEdit::singleline(&mut self.invitation)
                        .hint_text("Invitation from the replacement computer").password(true).char_limit(1200));
                    if ui.add_enabled(!self.name.trim().is_empty() && !self.invitation.trim().is_empty(),
                        egui::Button::new("Pair with replacement")).clicked()
                    {
                        action = Some(Action::JoinDeviceGroup {
                            invitation: SecretText(std::mem::take(&mut self.invitation)),
                            name: self.name.clone(),
                            replace: true,
                        });
                    }
                });
                self.show_clear(ui);
                let Some(status) = &self.status else { return };
                if let Some(manager) = &status.manager {
                    let request = match &manager.invite {
                        Some(DeviceInvitation::Share { code, .. }) => {
                            self.qr.show(ui, &code.0);
                            if ui.button("Copy invitation").clicked() {
                                ui.ctx().copy_text(code.0.clone());
                            }
                            ui.button("Cancel invitation")
                                .clicked()
                                .then_some(ManageDevices::Cancel)
                        }
                        Some(DeviceInvitation::Review {
                            device, name, role, ..
                        }) => {
                            ui.strong(name);
                            ui.weak(role);
                            let mut request = None;
                            ui.horizontal(|ui| {
                                if ui.button("Add device").clicked() {
                                    request = Some(ManageDevices::Approve {
                                        device: device.clone(),
                                    });
                                }
                                if ui.button("Decline").clicked() {
                                    request = Some(ManageDevices::Cancel);
                                }
                            });
                            request
                        }
                        Some(DeviceInvitation::Enrolling { name, .. }) => {
                            ui.label(format!("Waiting for {name} to finish pairing…"));
                            ui.button("Close invitation")
                                .clicked()
                                .then_some(ManageDevices::Cancel)
                        }
                        None => ui
                            .add_enabled(manager.online, egui::Button::new("Invite a device"))
                            .on_disabled_hover_text("Connecting the managing computer")
                            .clicked()
                            .then_some(ManageDevices::Invite),
                    };
                    if let Some(request) = request {
                        action = Some(Action::ManageDevices { request });
                    }
                    if manager.online && manager.invite.is_none() {
                        if ui.button("Copy recovery key").clicked() {
                            action = Some(Action::DeviceRecoveryKey);
                        }
                        if self.recovery_copied {
                            ui.label("Recovery key copied. Save it somewhere private.");
                        }
                    }
                }
                if let Some(request) = self.roster.show(ui, status) {
                    action = Some(request);
                }
            }
        });
        if let Some(action) = action {
            if matches!(action, Action::DeviceRecoveryKey) {
                self.error = match client.call(action) {
                    Ok(Reply::DeviceRecoveryKey(key)) => {
                        ui.ctx().copy_text(key.0.clone());
                        self.recovery_copied = true;
                        None
                    }
                    Ok(Reply::Error(error)) => Some(error),
                    _ => Some("Could not copy the recovery key".into()),
                };
            } else {
                self.call(client, action);
            }
            ui.ctx().request_repaint();
        }
    }

    fn call(&mut self, client: &mut Client, action: Action) {
        let refresh = matches!(action, Action::DeviceSetup);
        let submitted_name = matches!(
            action,
            Action::CreateDeviceGroup { .. }
                | Action::JoinDeviceGroup { .. }
                | Action::RecoverDeviceGroup { .. }
        );
        match client.call(action) {
            Ok(Reply::DeviceSetup(state)) => {
                if !matches!(
                    state
                        .manager
                        .as_ref()
                        .and_then(|manager| manager.invite.as_ref()),
                    Some(DeviceInvitation::Share { .. })
                ) {
                    self.qr = invitation::InvitationQr::default();
                }
                if submitted_name {
                    self.name_edited = false;
                }
                self.status = Some(state);
                if !refresh {
                    self.error = None;
                }
            }
            Ok(Reply::Error(error)) => self.error = Some(error),
            _ => self.error = Some("Could not check device setup".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing_a_background_device_request_unblocks_reload_without_clearing_drafts() {
        let mut devices = Devices::default();
        assert!(!devices.pending_operation());
        devices.status = Some(DeviceSetup {
            busy: true,
            ..Default::default()
        });
        assert!(devices.pending_operation() && devices.has_unfinished_input());
        devices.status = Some(DeviceSetup {
            paired: true,
            ..Default::default()
        });
        assert!(!devices.pending_operation() && !devices.has_unfinished_input());
        devices.invitation = "unfinished".into();
        assert!(!devices.pending_operation() && devices.has_unfinished_input());
    }

    #[test]
    fn an_empty_code_prompt_is_not_an_edit_but_replacement_names_are() {
        let mut devices = Devices {
            code_sent: true,
            ..Default::default()
        };
        assert!(!devices.has_unfinished_input());
        devices.code = "pending".into();
        assert!(devices.has_unfinished_input());
        devices.clear_fields();
        devices.status = Some(DeviceSetup {
            paired: true,
            ..Default::default()
        });
        devices.name = "Old computer".into();
        assert!(!devices.has_unfinished_input());
        devices.name_edited = true;
        assert!(devices.has_unfinished_input());
        devices.name.clear();
        assert!(!devices.has_unfinished_input());
    }

    #[test]
    fn clearing_only_resets_local_fields_and_waits_for_setup_to_finish() {
        let mut devices = Devices {
            code_sent: true,
            confirm_clear: true,
            code: "pending".into(),
            email: "form".into(),
            recovery: "entered".into(),
            invitation: "entered".into(),
            status: Some(DeviceSetup {
                busy: true,
                paired: true,
                membership_saved: true,
                email: Some("signed-in".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        devices.clear_fields();
        assert!(devices.has_local_fields());
        devices.status.as_mut().unwrap().busy = false;
        devices.clear_fields();
        assert!(
            devices.code.is_empty()
                && devices.email.is_empty()
                && devices.invitation.is_empty()
                && devices.recovery.is_empty()
        );
        assert!(!devices.code_sent && !devices.confirm_clear && !devices.has_unfinished_input());
        let status = devices.status.unwrap();
        assert!(status.paired && status.membership_saved);
        assert_eq!(status.email.as_deref(), Some("signed-in"));
    }
}
