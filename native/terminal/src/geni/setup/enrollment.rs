//! An opt-in local setup screen for the server selected by dev:all.
//! Explicit clicks are the only way to send credentials or approve a worker.
use super::{Action, Client, Reply, transport::Target};
use eframe::egui::{self, RichText, Ui};
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};
use togle_native_terminal::{
    theme,
    ui::{
        Density,
        page::{ButtonStyle, Confirm, button},
    },
};
use togle_session::{
    DeviceInvitation, DeviceSetup, ManageDevices, SecretText,
    server_setup::{Answer, Operation, Request, Status},
};

#[derive(Default)]
pub(crate) struct Enrollment {
    account: Option<String>,
    code: Option<SecretText>,
    progress: Option<Status>,
    response: Option<Receiver<Answer>>,
    sharing: super::sharing::Sharing,
    destination: Option<String>,
    created: bool,
    approved: Option<String>,
    error: bool,
    /// Someone wants to go back and would lose an edit.
    leaving: bool,
}

fn manager_account(status: &DeviceSetup) -> Option<&str> {
    if !status.available || status.headless || !status.paired || !status.manager.as_ref()?.online {
        return None;
    }
    status.email.as_deref().filter(|v| !v.trim().is_empty())
}
fn worker_name(alias: &str) -> String {
    let name = alias.split_once('@').map_or(alias, |(_, host)| host);
    format!("Dev VPS · {}", name.chars().take(48).collect::<String>())
}
fn approval(invite: &DeviceInvitation, expected: &str) -> Option<String> {
    match invite {
        DeviceInvitation::Review {
            role, device, name, ..
        } if name == expected && role == "Server" && !device.is_empty() => Some(device.clone()),
        _ => None,
    }
}

impl Enrollment {
    pub(crate) fn pending(&self) -> bool {
        self.response.is_some()
    }
    pub(crate) fn edited(&self) -> bool {
        self.code.as_ref().is_some_and(|s| !s.0.is_empty())
    }
    pub(crate) fn editing_sharing(&self) -> bool {
        self.sharing.edited()
    }
    pub(crate) fn clear(&mut self) {
        *self = Self::default()
    }
    /// Asks first when going back would lose an edit.
    pub(super) fn may_leave(&mut self) -> bool {
        self.leaving = self.edited() || self.editing_sharing();
        !self.leaving
    }
    /// Returns whether someone gave up the edit.
    fn ask_to_leave(&mut self, ui: &mut Ui) -> bool {
        if !self.leaving {
            return false;
        }
        let ask = Confirm {
            title: "",
            text: if self.edited() {
                "Discard the code you typed?"
            } else {
                "Discard your changes to the VPS permissions?"
            },
            yes: "Discard",
            no: "Keep editing",
        };
        let answer = ask.show(ui, Density::Desktop, true);
        self.leaving = answer.is_none();
        answer == Some(true)
    }
    pub(crate) fn poll(&mut self) {
        let Some(rx) = &self.response else { return };
        let result = match rx.try_recv() {
            Ok(status) => status,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Answer::Status(Status::Unavailable),
        };
        match result {
            answer if self.sharing.active() => self.sharing.reply(answer),
            Answer::Status(status) => self.progress = Some(status),
            _ => self.progress = Some(Status::Unavailable),
        }
        self.response = None;
    }

    /// Returns whether someone gave up an edit to go back.
    pub(super) fn show(&mut self, ui: &mut Ui, client: &mut Client, target: Target) -> bool {
        let left = self.ask_to_leave(ui);
        self.contents(ui, client, target);
        left
    }

    fn contents(&mut self, ui: &mut Ui, client: &mut Client, target: Target) {
        if self
            .destination
            .as_ref()
            .is_some_and(|alias| alias != &target.alias)
        {
            self.clear();
        }
        ui.label(
            RichText::new(if self.sharing.active() {
                "VPS permissions"
            } else {
                "Connect a Dev VPS"
            })
            .font(theme::display(20.)),
        );
        ui.add_space(8.);
        ui.label(
            RichText::new(format!("SSH destination · {}", target.alias)).font(theme::semibold(14.)),
        );
        if !self.sharing.active() {
            ui.weak("This computer uses the running Dev connection. Only the VPS receives the sign-in code and invitation. Keep them out of chat.");
        }
        ui.add_space(10.);
        if self.pending() {
            ui.spinner();
            ui.label("Waiting for the VPS…");
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return;
        }
        let Ok(Reply::DeviceSetup(status)) = client.call(Action::DeviceSetup) else {
            ui.weak("Reconnect this managing computer before continuing.");
            return;
        };
        let Some(email) = manager_account(&status) else {
            self.clear();
            ui.weak(
                "On the managing computer, open Devices in Settings to sign in and connect your group.",
            );
            return;
        };
        if self.account.as_deref() != Some(email) {
            self.clear();
            self.account = Some(email.to_owned());
        }
        self.destination = Some(target.alias.clone());
        let name = worker_name(&target.alias);
        ui.label(format!("Togle account · {email}"));
        if self.approved.is_none() && self.progress != Some(Status::AlreadyPaired) {
            ui.label(format!("New server name · {name}"));
        }
        if self.error {
            ui.weak("Device setup changed. Open Devices in Settings to check the invitation.");
        }
        ui.add_space(8.);
        let mut operation = None;
        let mut manage = None;
        let invite = status.manager.as_ref().and_then(|m| m.invite.as_ref());
        if status.busy {
            ui.spinner();
            ui.weak("Waiting for the managing computer…");
        } else if self.sharing.active() {
            operation = self.sharing.show(ui, &status);
        } else if let Some(id) = &self.approved {
            if status
                .hosts
                .iter()
                // The exact raw name and role were checked on the invitation.
                // The roster may now add a number to a duplicate display name.
                .any(|h| h.server && &h.device == id)
            {
                ui.colored_label(theme::palette(ui.visuals()).ok, "VPS added to this group");
                ui.weak("Use a signed-in CLI profile on the server for background work. All service checks require a separate review.");
                operation = self.sharing.choose(ui, &status, Some(id));
            } else {
                ui.weak("Waiting for the approved VPS to join. Check Devices in Settings if it stays offline.");
            }
        } else {
            match self.progress {
                None => {}
                Some(Status::SignedOut) => {
                    ui.weak("This server needs to sign in to the same Togle account.");
                    if button(
                        ui,
                        Density::Desktop,
                        "Email me a sign-in code",
                        ButtonStyle::Primary,
                        true,
                    )
                    .clicked()
                    {
                        operation = Some(Operation::SendCode)
                    }
                }
                Some(Status::CodeSent) => {
                    ui.strong("Code from your email");
                    let input = self.code.get_or_insert_with(|| SecretText(String::new()));
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut input.0)
                            .password(true)
                            .char_limit(64)
                            .id_salt("vps-private-code"),
                    );
                    ui.add_space(6.);
                    if button(
                        ui,
                        Density::Desktop,
                        "Sign in on the VPS",
                        ButtonStyle::Primary,
                        !input.0.trim().is_empty(),
                    )
                    .clicked()
                    {
                        operation = self.code.take().map(|code| Operation::Verify { code });
                        ui.memory_mut(|m| m.surrender_focus(edit.id));
                        ui.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(edit.id));
                    }
                }
                Some(Status::SignedIn) => {
                    ui.strong("Signed in on the VPS");
                    match invite {
                        None => {
                            if button(
                                ui,
                                Density::Desktop,
                                "Create a VPS invitation",
                                ButtonStyle::Primary,
                                true,
                            )
                            .clicked()
                            {
                                manage = Some(ManageDevices::Invite)
                            }
                        }
                        Some(DeviceInvitation::Share { code, .. }) if self.created => {
                            ui.weak("Sending the invitation lets this server ask to join. Verify it here before approval.");
                            if button(
                                ui,
                                Density::Desktop,
                                &format!("Send invitation to {}", target.alias),
                                ButtonStyle::Primary,
                                true,
                            )
                            .clicked()
                            {
                                operation = Some(Operation::Join {
                                    name: name.clone(),
                                    invitation: code.clone(),
                                });
                                self.created = false;
                            }
                        }
                        _ => {
                            ui.weak("Open Devices in Settings to finish or cancel the current invitation first.");
                        }
                    }
                }
                Some(Status::WaitingForApproval) => {
                    if let Some(id) = invite.and_then(|item| approval(item, &name)) {
                        ui.strong(format!("Server requesting to join · {name}"));
                        ui.label(format!("Device ID · {id}"));
                        ui.weak("Adding this device grants group membership. Sharing data and running agents have separate controls.");
                        if button(
                            ui,
                            Density::Desktop,
                            "Approve this VPS",
                            ButtonStyle::Primary,
                            true,
                        )
                        .clicked()
                        {
                            manage = Some(ManageDevices::Approve { device: id })
                        }
                    } else if matches!(
                        invite,
                        Some(DeviceInvitation::Share { .. } | DeviceInvitation::Enrolling { .. })
                    ) {
                        ui.weak("Waiting for the matching server to request approval…");
                    } else {
                        ui.weak("No matching VPS request. Open Devices in Settings to check the invitation.");
                    }
                }
                Some(Status::AlreadyPaired) => {
                    ui.weak(
                        "This server has a saved membership. This setup will never replace it.",
                    );
                    operation = self.sharing.choose(ui, &status, None);
                }
                Some(status) => {
                    ui.weak(match status {
                        Status::AccountMismatch=>"The server uses another account. Check the sign-in on that server.",
                        Status::Busy=>"Another setup is in progress. Check again when it finishes.",
                        Status::SignInFailed=>"Sign-in could not be verified. Check the email or request another code.",
                        _=>"Couldn’t confirm the VPS state. Check the Dev watcher and SSH connection, then check the server again.",
                    });
                }
            }
        }
        if let Some(request) = manage {
            let approving = match &request {
                ManageDevices::Approve { device } => Some(device.clone()),
                _ => None,
            };
            self.error = !matches!(
                client.call(Action::ManageDevices { request }),
                Ok(Reply::DeviceSetup(_))
            );
            if !self.error {
                self.created = approving.is_none();
                self.approved = approving;
            }
        }
        ui.add_space(10.);
        if !status.busy
            && !self.edited()
            && !self.sharing.active()
            && self.approved.is_none()
            && button(
                ui,
                Density::Desktop,
                if self.progress.is_some() {
                    "Check VPS again"
                } else {
                    "Check VPS sign-in"
                },
                if self.progress.is_some() {
                    ButtonStyle::Secondary
                } else {
                    ButtonStyle::Primary
                },
                true,
            )
            .clicked()
        {
            self.code = None;
            operation = Some(Operation::Inspect);
        }
        if let Some(operation) = operation {
            self.error = false;
            self.response = Some(target.start(
                Request {
                    email: email.to_owned(),
                    operation,
                },
                ui.ctx().clone(),
            ));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(800));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::DeviceManager;
    #[test]
    fn only_a_connected_manager_with_the_selected_server_can_review() {
        let mut status = DeviceSetup {
            available: true,
            paired: true,
            email: Some("me@example.test".into()),
            ..Default::default()
        };
        assert!(manager_account(&status).is_none());
        status.manager = Some(DeviceManager {
            online: true,
            invite: None,
        });
        assert!(manager_account(&status).is_some());
        status.headless = true;
        assert!(manager_account(&status).is_none());
        let name = worker_name("dev@cloud");
        assert_eq!(name, "Dev VPS · cloud");
        for (role, alias, allow) in [
            ("Phone", "cloud", false),
            ("Computer", "cloud", false),
            ("Server", "other", false),
            ("Server", "cloud", true),
        ] {
            let invite = DeviceInvitation::Review {
                role: role.into(),
                name: worker_name(alias),
                device: "id".into(),
                expires_at: 10,
            };
            assert_eq!(approval(&invite, &name).is_some(), allow);
        }
    }
    #[test]
    fn changing_the_desktop_or_the_connection_clears_private_setup_state() {
        let mut flow = Enrollment {
            account: Some("one@example.test".into()),
            code: Some(SecretText("123456".into())),
            progress: Some(Status::CodeSent),
            created: true,
            ..Default::default()
        };
        assert!(flow.edited());
        flow.clear();
        assert!(
            !flow.edited() && !flow.created && flow.progress.is_none() && flow.account.is_none()
        );
    }
}
