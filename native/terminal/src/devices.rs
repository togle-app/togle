use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::agent_setup::AgentSetup;
use togle_session::{
    Action, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup, DeviceInvitation, DeviceSetup,
    ManageDevices, PairedChat, PairedChatAction, PairedChatMessage, PairedDraftEdit,
    PairedDraftRequest, PairedHost, Reply, SecretText, SharedSession, WorkspaceView,
};

mod chat;
mod terminal;

use chat::{ChatControls, LocalChat};

const CHAT_REFRESH: Duration = Duration::from_secs(5);
const CHAT_ACCESS_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Devices {
    status: Option<DeviceSetup>,
    checked: Option<Instant>,
    email: String,
    code: String,
    invitation: String,
    name: String,
    code_sent: bool,
    error: Option<String>,
    removing: Option<String>,
    recovery: String,
    recovery_copied: bool,
}

#[derive(Default)]
pub struct PairedSessions {
    hosts: Vec<PairedHost>,
    checked: Option<Instant>,
    device: Option<String>,
    sessions: Vec<SharedSession>,
    selected: Option<(String, String)>,
    chat: ChatControls,
    terminals: terminal::Terminals,
    show_terminal: bool,
    reset_terminal: bool,
    drafts: BTreeMap<(String, String), LocalChat>,
    chat_requested: Option<Instant>,
    chat_confirmed: Option<Instant>,
    ticket: Option<u64>,
    notice: Option<String>,
    can_setup: bool,
    new_session: bool,
    setup: Option<DeviceAgentSetup>,
    setup_form: AgentSetup,
    started: Option<String>,
}

impl PairedSessions {
    pub fn show_local(&mut self) {
        self.reset_view();
        self.device = None;
    }

    fn reset_view(&mut self) {
        self.sessions.clear();
        self.reset_chat();
        self.selected = None;
        self.ticket = None;
        self.notice = None;
        self.can_setup = false;
        self.new_session = false;
        self.setup = None;
        self.setup_form = AgentSetup::default();
        self.started = None;
    }

    fn clear_chat(&mut self) {
        self.chat.view = PairedChat::default();
        self.chat_confirmed = None;
    }

    fn reset_chat(&mut self) {
        if let Some(local) = self.chat.leave()
            && let (Some(device), Some((task, _))) = (&self.device, &self.selected)
        {
            self.drafts.insert((device.clone(), task.clone()), local);
        }
        self.chat_confirmed = None;
        self.chat_requested = None;
        self.notice = None;
        self.reset_terminal = true;
        self.show_terminal = false;
    }

    fn select(&mut self, selection: (String, String)) {
        self.reset_chat();
        if let Some(device) = &self.device {
            self.chat.local = self
                .drafts
                .remove(&(device.clone(), selection.0.clone()))
                .unwrap_or_default();
        }
        self.selected = Some(selection);
    }

    fn confirm_chat(&mut self, view: PairedChat, now: Instant) {
        if let Some(requested) = self.chat_requested
            && self.selected.is_some()
            && now.duration_since(requested) < CHAT_ACCESS_TIMEOUT
        {
            self.chat.confirm(view);
            self.chat_confirmed = Some(requested);
            self.ticket = None;
            self.notice = None;
        } else {
            self.read_error("The paired conversation needs to reconnect".into());
        }
    }

    fn chat_access_remaining(&mut self, now: Instant) -> Option<Duration> {
        let confirmed = self.chat_confirmed?;
        let remaining = CHAT_ACCESS_TIMEOUT.saturating_sub(now.duration_since(confirmed));
        if remaining.is_zero() {
            self.clear_chat();
            return None;
        }
        Some(remaining)
    }

    fn refresh_chat(&mut self, ctx: &egui::Context, client: &mut Client) {
        if self.selected.is_none() {
            return;
        }
        if let Some(remaining) = self.chat_access_remaining(Instant::now()) {
            ctx.request_repaint_after(remaining);
        }
        if self.ticket.is_some() {
            return;
        }
        let remaining = self.chat_requested.map_or(Duration::ZERO, |requested| {
            CHAT_REFRESH.saturating_sub(requested.elapsed())
        });
        if remaining.is_zero() {
            self.read(client);
            ctx.request_repaint_after(Duration::from_millis(350));
        } else {
            ctx.request_repaint_after(remaining);
        }
    }

    fn read(&mut self, client: &mut Client) {
        let Some(device) = self.device.clone() else {
            return;
        };
        let task = self.selected.as_ref().map(|(key, _)| key.clone());
        if task.is_some() {
            self.chat_requested = Some(Instant::now());
        }
        self.issue(
            client,
            Action::StartDeviceRead {
                device,
                task,
                include_setup: true,
                rich_chat: true,
            },
        );
    }

    fn chat_action(&mut self, client: &mut Client, request: PairedChatAction) {
        let (Some(device), Some((task, _))) = (&self.device, &self.selected) else {
            return;
        };
        let is_reply = matches!(request, PairedChatAction::Send { .. });
        if is_reply {
            if self.chat.waiting_for_receipt()
                || self.chat.draft_unsaved()
                || self.chat.local.changed_scope
                || self.chat.check_send
            {
                return;
            }
            if let Some(action) = self.draft_request(PairedDraftEdit::Send) {
                match client.call(action) {
                    Ok(Reply::PairedChatDraftTicket {
                        draft,
                        ticket,
                        notice,
                    }) => {
                        self.ticket = ticket;
                        self.chat.durable_send_started(draft, ticket.is_some());
                        self.chat.notice = notice;
                    }
                    result => {
                        self.chat.check_send = true;
                        self.chat.notice = Some(match result {
                            Ok(Reply::Error(error)) => error,
                            _ => "The host did not confirm this send. Refresh Chat to check its receipt.".into(),
                        });
                        self.read(client);
                    }
                }
                return;
            }
        }
        match client.call(Action::StartDeviceChatAction {
            device: device.clone(),
            task: task.clone(),
            request,
        }) {
            Ok(Reply::DeviceChatTicket { ticket, message_id }) => {
                self.ticket = Some(ticket);
                self.chat.submitted(is_reply, message_id);
            }
            Ok(Reply::Error(error)) => self.chat.notice = Some(error),
            _ => {
                self.chat.submitted(is_reply, None);
                self.chat_action_finished(
                    client,
                    Some(
                        "The host did not confirm this action. Refresh Chat before trying again."
                            .into(),
                    ),
                );
            }
        }
    }

    fn draft_request(&self, edit: PairedDraftEdit) -> Option<Action> {
        let saved = self.chat.local.saved.as_ref()?;
        Some(Action::EditPairedChatDraft {
            request: PairedDraftRequest {
                device: self.device.clone()?,
                task: self.selected.as_ref()?.0.clone(),
                runner: saved.runner.clone(),
                conversation: saved.conversation.clone(),
                scope: saved.scope.clone(),
                version: saved.version,
                edit,
            },
        })
    }

    fn edit_draft(&mut self, client: &mut Client, edit: PairedDraftEdit) {
        let save = matches!(edit, PairedDraftEdit::Save { .. });
        let Some(action) = self.draft_request(edit) else {
            return;
        };
        match client.call(action) {
            Ok(Reply::PairedChatDraft(draft)) => {
                self.chat.use_snapshot(draft, save);
                self.chat.notice = None;
            }
            result => {
                self.chat.notice = Some(match result {
                    Ok(Reply::Error(error)) => error,
                    _ => "Could not confirm the saved draft. Refresh Chat to check the current draft.".into(),
                });
                self.chat_requested = None;
            }
        }
    }

    fn chat_action_finished(&mut self, client: &mut Client, error: Option<String>) {
        self.ticket = None;
        self.chat.finished(error);
        self.read(client);
    }

    fn setup_request(&mut self, client: &mut Client, request: DeviceAgentRequest) {
        if let Some(device) = self.device.clone() {
            self.notice = None;
            self.issue(client, Action::StartDeviceAgentRequest { device, request });
        }
    }

    fn issue(&mut self, client: &mut Client, action: Action) {
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => {
                self.ticket = Some(ticket);
            }
            Ok(Reply::Error(error)) => self.read_error(error),
            _ => self.read_error("Could not reach the paired host".into()),
        }
    }

    fn read_error(&mut self, error: String) {
        if error == togle_session::UPDATE_REQUIRED {
            self.reset_view();
        } else {
            self.clear_chat();
        }
        self.notice = Some(error);
        self.ticket = None;
    }

    pub fn show(&mut self, ctx: &egui::Context, client: &mut Client, ghostty: &Path) -> bool {
        if std::mem::take(&mut self.reset_terminal) {
            self.terminals.close(client);
        }
        let interval = Duration::from_secs(5);
        if self.checked.is_none_or(|at| at.elapsed() >= interval) {
            self.checked = Some(Instant::now());
            if let Ok(Reply::DeviceSetup(status)) = client.call(Action::DeviceSetup)
                && status.available
            {
                self.hosts = status.hosts;
                if self
                    .device
                    .as_ref()
                    .is_some_and(|id| !self.hosts.iter().any(|host| host.device == *id))
                {
                    self.show_local();
                }
            } else {
                self.clear_chat();
            }
        }
        ctx.request_repaint_after(interval);
        if self.hosts.is_empty() {
            return false;
        }
        let active_name = self
            .hosts
            .iter()
            .find(|host| Some(&host.device) == self.device.as_ref())
            .map_or("This computer", |host| &host.name);
        let mut device = self.device.clone();
        egui::TopBottomPanel::top("workspace-device").show(ctx, |ui| {
            egui::ComboBox::from_id_salt("workspace-device-picker")
                .selected_text(active_name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut device, None, "This computer");
                    for host in &self.hosts {
                        ui.selectable_value(&mut device, Some(host.device.clone()), &host.name);
                    }
                });
        });
        if self.device != device {
            self.reset_view();
            self.device = device;
            self.read(client);
        }
        if self.device.is_none() {
            return false;
        }
        if let Some(ticket) = self.ticket {
            match client.call(Action::DeviceRead { ticket }) {
                Ok(Reply::DeviceReadPending) => {
                    ctx.request_repaint_after(Duration::from_millis(350));
                }
                Ok(Reply::DeviceSessions(sessions)) => {
                    self.sessions = sessions;
                    self.ticket = None;
                }
                Ok(Reply::PairedSessions {
                    sessions,
                    can_setup,
                }) => {
                    self.sessions = sessions;
                    self.can_setup = can_setup;
                    self.ticket = None;
                    if let Some(id) = self.started.take()
                        && let Some(row) = self
                            .sessions
                            .iter()
                            .find(|row| row.key == id && row.can_read)
                    {
                        self.select((row.key.clone(), row.title.clone()));
                        self.read(client);
                    }
                }
                Ok(Reply::DeviceAgentResult(result)) => {
                    self.ticket = None;
                    match result {
                        DeviceAgentResult::Setup(setup) => {
                            self.setup = Some(setup);
                            self.setup_form.inventory_received();
                        }
                        DeviceAgentResult::Started(id) => {
                            self.started = Some(id);
                            self.new_session = false;
                            self.read(client);
                        }
                        DeviceAgentResult::SignIn(sign_in) => {
                            self.setup_form.update_sign_in(sign_in)
                        }
                        DeviceAgentResult::Unavailable => {
                            self.setup = None;
                            self.setup_form = AgentSetup::default();
                            self.can_setup = false;
                            self.new_session = false;
                            self.notice =
                                Some("Agent setup access was withdrawn on this host.".into());
                        }
                        DeviceAgentResult::Error(error) => {
                            self.setup_form.clear_sign_in();
                            self.notice = Some(error);
                        }
                    }
                }
                Ok(Reply::SharedChat(messages)) => {
                    let messages = messages
                        .into_iter()
                        .map(|message| PairedChatMessage {
                            user: message.user,
                            text: message.text,
                            cursor: None,
                        })
                        .collect();
                    self.confirm_chat(
                        PairedChat {
                            messages,
                            ..PairedChat::default()
                        },
                        Instant::now(),
                    );
                }
                Ok(Reply::PairedChat(view)) => self.confirm_chat(view, Instant::now()),
                Ok(Reply::Ok) if self.chat.sending => self.chat_action_finished(client, None),
                Ok(Reply::Error(error)) if self.chat.sending => {
                    self.chat_action_finished(client, Some(error))
                }
                _ if self.chat.sending => self.chat_action_finished(
                    client,
                    Some(
                        "The host did not confirm this action. Refresh Chat before trying again."
                            .into(),
                    ),
                ),
                Ok(Reply::Error(error)) => self.read_error(error),
                _ => self.read_error("The device connection was interrupted".into()),
            }
        }
        if self.selected.as_ref().is_some_and(|(task, _)| {
            self.sessions
                .iter()
                .any(|row| row.key == *task && row.can_read)
        }) {
            self.refresh_chat(ctx, client);
        }
        egui::SidePanel::left("paired-sessions")
            .default_width(180.0)
            .show(ctx, |ui| {
                if self.can_setup
                    && ui
                        .add_enabled(self.ticket.is_none(), egui::Button::new("New session"))
                        .clicked()
                {
                    self.new_session = true;
                    self.reset_chat();
                    self.selected = None;
                    self.setup_request(client, DeviceAgentRequest::Inventory);
                }
                if ui
                    .add_enabled(self.ticket.is_none(), egui::Button::new("Refresh sessions"))
                    .clicked()
                {
                    self.reset_view();
                    self.read(client);
                }
                let mut selection = None;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for row in &self.sessions {
                        ui.push_id(&row.key, |ui| {
                            let active = self
                                .selected
                                .as_ref()
                                .is_some_and(|(key, _)| key == &row.key);
                            if ui
                                .add_enabled(
                                    self.ticket.is_none() && (row.can_read || row.terminal),
                                    egui::Button::selectable(active, &row.title),
                                )
                                .on_hover_text(&row.folder)
                                .clicked()
                                && !active
                            {
                                selection = Some((row.key.clone(), row.title.clone()));
                            }
                            if !row.state.is_empty() {
                                ui.small(&row.state);
                            }
                        });
                    }
                });
                if let Some(selection) = selection {
                    self.new_session = false;
                    self.select(selection);
                    if self.sessions.iter().any(|row| {
                        self.selected
                            .as_ref()
                            .is_some_and(|(key, _)| row.key == *key)
                            && row.can_read
                    }) {
                        self.read(client);
                    } else {
                        self.show_terminal = true;
                    }
                }
            });
        if std::mem::take(&mut self.reset_terminal) {
            self.terminals.close(client);
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.new_session
                && let Some(setup) = &self.setup
            {
                let request = ui
                    .add_enabled_ui(self.ticket.is_none(), |ui| self.setup_form.show(ui, setup))
                    .inner;
                if let Some(request) = request {
                    self.setup_request(client, request);
                }
            }
            if let Some((task, title)) = &self.selected {
                ui.heading(title);
                let row = self.sessions.iter().find(|row| row.key == *task);
                let can_read = row.is_some_and(|row| row.can_read);
                let can_open_terminal = row.is_some_and(|row| row.terminal);
                if can_read && can_open_terminal {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.show_terminal, false, "Chat");
                        ui.selectable_value(&mut self.show_terminal, true, "Terminal");
                    });
                }
                if can_open_terminal && let Some(device) = &self.device {
                    self.terminals
                        .update(ctx, client, ghostty, device, task, self.show_terminal);
                }
                if self.show_terminal {
                    self.terminals.show(ui);
                    return;
                }
                if ui
                    .add_enabled(self.ticket.is_none(), egui::Button::new("Refresh Chat"))
                    .clicked()
                {
                    self.read(client);
                }
            }
            if let Some(notice) = &self.notice {
                ui.colored_label(ui.visuals().error_fg_color, notice);
            } else if self.ticket.is_some() && self.chat_confirmed.is_none() {
                ui.spinner();
            } else if self.selected.is_some()
                && self.chat.view.messages.is_empty()
                && self.chat.view.pending.is_empty()
            {
                ui.label("No messages shared yet.");
            } else if !self.new_session && self.sessions.is_empty() {
                ui.label("No shared sessions.");
            } else if !self.new_session && self.selected.is_none() {
                ui.label("Choose a shared conversation.");
            }
            if let Some(notice) = &self.chat.notice {
                ui.colored_label(ui.visuals().error_fg_color, notice);
            }
            if let Some(error) = &self.chat.view.draft_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            if let Some((key, _)) = &self.selected {
                let before = self.chat.local.draft.clone();
                let unsaved = self.chat.draft_unsaved();
                self.chat.draft_recovery(ui);
                let request = ui
                    .push_id((&self.device, key), |ui| {
                        self.chat
                            .show(ui, self.ticket.is_some(), self.chat_confirmed.is_some())
                    })
                    .inner;
                let retry = std::mem::take(&mut self.chat.retry_draft);
                if retry
                    || (!unsaved
                        && before != self.chat.local.draft
                        && !self.chat.local.changed_scope)
                {
                    self.edit_draft(
                        client,
                        PairedDraftEdit::Save {
                            text: self.chat.local.draft.clone(),
                        },
                    );
                }
                if let Some(id) = self.chat.clear_reply.take() {
                    self.edit_draft(client, PairedDraftEdit::Clear { id });
                }
                if let Some(request) = request {
                    self.chat_action(client, request);
                    ctx.request_repaint();
                }
            }
        });
        true
    }
}

impl Devices {
    pub fn show(&mut self, ctx: &egui::Context, client: &mut Client) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.checked.is_none_or(|at| at.elapsed() >= interval) {
            self.checked = Some(Instant::now());
            self.call(client, Action::DeviceSetup);
        }
        let mut action = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Paired devices");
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
                return;
            }
            if !status.paired && !status.membership_saved {
                ui.add(
                    egui::TextEdit::singleline(&mut self.name).hint_text("Name for this computer"),
                );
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
                ui.collapsing("Recover a device group", |ui| {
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
            } else {
                ui.collapsing("Pair with a replacement computer", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.name).hint_text("Name for this computer").char_limit(60));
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
                if let Some(manager) = &status.manager {
                    let request = match &manager.invite {
                        Some(DeviceInvitation::Share { code, .. }) => {
                            ui.label("Paste the invitation on the device you want to pair.");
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
                        ui.collapsing("Remove a paired device", |ui| {
                            for (id, name) in status
                                .phones
                                .iter()
                                .map(|device| (&device.device, &device.name))
                                .chain(
                                    status
                                        .hosts
                                        .iter()
                                        .map(|device| (&device.device, &device.name)),
                                )
                            {
                                ui.push_id(id, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(name);
                                        if remove_device_button(ui, &mut self.removing, id) {
                                            action = Some(Action::ManageDevices {
                                                request: ManageDevices::Remove {
                                                    device: id.clone(),
                                                },
                                            });
                                        }
                                    })
                                });
                            }
                        });
                    }
                }
                for phone in &status.phones {
                    ui.collapsing(&phone.name, |ui| {
                        let mut enabled = phone.chat;
                        if ui
                            .checkbox(&mut enabled, "Allow Chat and approvals")
                            .changed()
                        {
                            action = Some(Action::SetDeviceChat {
                                device: phone.device.clone(),
                                enabled,
                            });
                        }
                        let mut terminal = phone.terminal;
                        if ui
                            .add_enabled(
                                phone.chat,
                                egui::Checkbox::new(&mut terminal, "Allow Terminal"),
                            )
                            .changed()
                        {
                            action = Some(Action::SetDeviceTerminal {
                                device: phone.device.clone(),
                                enabled: terminal,
                            });
                        }
                        for (view, label, mut enabled) in [
                            (
                                WorkspaceView::Tasks,
                                "Share project Tasks",
                                phone.project_tasks,
                            ),
                            (WorkspaceView::Inbox, "Share project Inbox", phone.inbox),
                            (
                                WorkspaceView::Calendar,
                                "Share project calendar",
                                phone.calendar,
                            ),
                            (
                                WorkspaceView::AgentSetup,
                                "Allow agent setup in the shared project",
                                phone.can_start_here,
                            ),
                        ] {
                            if ui.checkbox(&mut enabled, label).changed() {
                                action = Some(Action::SetDeviceWorkspace {
                                    device: phone.device.clone(),
                                    view,
                                    enabled,
                                });
                            }
                        }
                        if phone.terminal {
                            let mut yolo = phone.yolo;
                            if ui.checkbox(&mut yolo, "Allow session YOLO").changed() {
                                action = Some(Action::SetDeviceYolo {
                                    device: phone.device.clone(),
                                    enabled: yolo,
                                });
                            }
                        }
                    });
                }
                if status.shared_project {
                    for host in status.hosts.iter().filter(|host| !host.server) {
                        ui.collapsing(&host.name, |ui| {
                            if let Some(mut enabled) = host.chat_access
                                && ui.checkbox(&mut enabled, "Allow Chat and approvals").changed()
                            {
                                action = Some(Action::SetDeviceChat { device: host.device.clone(), enabled });
                            }
                            let mut enabled = host.can_start_here;
                            if ui
                                .checkbox(&mut enabled, "Allow agent setup in the shared project")
                                .changed()
                            {
                                action = Some(Action::SetDeviceWorkspace {
                                    device: host.device.clone(),
                                    view: WorkspaceView::AgentSetup,
                                    enabled,
                                });
                            }
                            if let Some(mut enabled) = host.terminal_access
                                && ui.add_enabled(host.chat_access == Some(true), egui::Checkbox::new(&mut enabled, "Allow Terminal")).changed()
                            {
                                action = Some(Action::SetDeviceTerminal { device: host.device.clone(), enabled });
                            }
                        });
                    }
                }
            }
        });
        if let Some(action) = action {
            if matches!(action, Action::DeviceRecoveryKey) {
                self.error = match client.call(action) {
                    Ok(Reply::DeviceRecoveryKey(key)) => {
                        ctx.copy_text(key.0.clone());
                        self.recovery_copied = true;
                        None
                    }
                    Ok(Reply::Error(error)) => Some(error),
                    _ => Some("Could not copy the recovery key".into()),
                };
            } else {
                self.call(client, action);
            }
            ctx.request_repaint();
        }
    }

    fn call(&mut self, client: &mut Client, action: Action) {
        let refresh = matches!(action, Action::DeviceSetup);
        match client.call(action) {
            Ok(Reply::DeviceSetup(state)) => {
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

fn remove_device_button(ui: &mut egui::Ui, removing: &mut Option<String>, device: &str) -> bool {
    if removing.as_deref() != Some(device) {
        if ui.button("Remove…").clicked() {
            *removing = Some(device.into());
        }
        return false;
    }
    if ui.button("Confirm removal").clicked() {
        *removing = None;
        return true;
    }
    if ui.button("Cancel").clicked() {
        *removing = None;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_drafts_follow_the_device_and_conversation_without_cached_reports() {
        let mut paired = PairedSessions {
            device: Some("first".into()),
            ..Default::default()
        };
        paired.select(("1".into(), "First conversation".into()));
        paired.chat.local.draft = "draft on first device".into();
        paired.chat.view.can_send = true;
        paired.chat.view.pending = vec![togle_session::PairedChatRequest {
            id: "approval".into(),
            prompt: togle_session::PairedChatPrompt::Command {
                command: "git status".into(),
                folder: "/fixture".into(),
                approval: SecretText("x".repeat(43)),
            },
        }];
        paired.select(("2".into(), "Second conversation".into()));
        assert!(paired.chat.local.draft.is_empty());
        assert!(paired.chat.view.pending.is_empty());
        paired.chat.local.draft = "another conversation".into();
        paired.show_local();
        paired.device = Some("second".into());
        paired.select(("1".into(), "Conversation on the other device".into()));
        assert!(paired.chat.local.draft.is_empty());
        paired.show_local();
        paired.device = Some("first".into());
        paired.select(("1".into(), "First conversation".into()));
        assert_eq!(paired.chat.local.draft, "draft on first device");
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat.view.pending.is_empty());
        paired.read_error("Connection temporarily unavailable".into());
        assert_eq!(paired.chat.local.draft, "draft on first device");
        paired.select(("2".into(), "Second conversation".into()));
        assert_eq!(paired.chat.local.draft, "another conversation");
    }

    #[test]
    fn paired_chat_removes_cached_messages_when_access_expires_or_is_withdrawn() {
        let requested = Instant::now();
        let mut paired = PairedSessions {
            selected: Some(("thread".into(), "Fixture Chat".into())),
            chat_requested: Some(requested),
            ..Default::default()
        };
        let snapshot = || PairedChat {
            messages: vec![PairedChatMessage {
                user: true,
                text: "Shared draft".into(),
                cursor: None,
            }],
            can_send: true,
            pending: vec![togle_session::PairedChatRequest {
                id: "request".into(),
                prompt: togle_session::PairedChatPrompt::Question {
                    question: "Continue?".into(),
                    choices: vec!["Yes".into()],
                },
            }],
            ..PairedChat::default()
        };
        let answered = requested + Duration::from_secs(2);
        paired.confirm_chat(snapshot(), answered);
        assert_eq!(paired.chat.view.messages.len(), 1);
        assert!(paired.chat.view.can_send);
        assert_eq!(paired.chat.view.pending.len(), 1);
        assert_eq!(
            paired.chat_access_remaining(answered),
            Some(Duration::from_secs(13))
        );

        let expired = requested + CHAT_ACCESS_TIMEOUT;
        assert_eq!(paired.chat_access_remaining(expired), None);
        assert!(paired.chat.view.messages.is_empty());
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat.view.pending.is_empty());
        paired.confirm_chat(snapshot(), expired);
        assert!(paired.chat.view.messages.is_empty());

        paired.chat_requested = Some(expired);
        paired.confirm_chat(snapshot(), expired);
        assert_eq!(paired.chat.view.messages.len(), 1);
        paired.read_error("The host did not share that conversation".into());
        assert!(paired.chat.view.messages.is_empty());
        assert!(!paired.chat.view.can_send);
        assert!(paired.chat_confirmed.is_none());
        assert!(paired.notice.is_some());
    }
}
