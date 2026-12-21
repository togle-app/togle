use eframe::egui;
use std::time::{Duration, Instant};
use togle_native_host::Client;
use togle_native_terminal::agent_setup::AgentSetup;
use togle_session::{
    Action, DeviceAgentRequest, DeviceAgentResult, DeviceAgentSetup, DeviceInvitation, DeviceSetup,
    ManageDevices, PairedHost, Reply, SecretText, SharedMessage, SharedSession, WorkspaceView,
};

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
    messages: Vec<SharedMessage>,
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
        self.device = None;
        self.reset_view();
    }

    fn reset_view(&mut self) {
        self.sessions.clear();
        self.messages.clear();
        self.selected = None;
        self.ticket = None;
        self.notice = None;
        self.can_setup = false;
        self.new_session = false;
        self.setup = None;
        self.setup_form = AgentSetup::default();
        self.started = None;
    }

    fn read(&mut self, client: &mut Client) {
        let Some(device) = self.device.clone() else {
            return;
        };
        let task = self.selected.as_ref().map(|(key, _)| key.clone());
        self.notice = None;
        self.issue(
            client,
            Action::StartDeviceRead {
                device,
                task,
                include_setup: true,
            },
        );
    }

    fn setup_request(&mut self, client: &mut Client, request: DeviceAgentRequest) {
        if let Some(device) = self.device.clone() {
            self.issue(client, Action::StartDeviceAgentRequest { device, request });
        }
    }

    fn issue(&mut self, client: &mut Client, action: Action) {
        self.notice = None;
        match client.call(action) {
            Ok(Reply::DeviceReadTicket(ticket)) => self.ticket = Some(ticket),
            Ok(Reply::Error(error)) => self.notice = Some(error),
            _ => self.notice = Some("Could not reach the paired host".into()),
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, client: &mut Client) -> bool {
        let interval = Duration::from_secs(5);
        if self.checked.is_none_or(|at| at.elapsed() >= interval) {
            self.checked = Some(Instant::now());
            self.hosts = match client.call(Action::DeviceSetup) {
                Ok(Reply::DeviceSetup(status)) if status.paired => status.hosts,
                _ => Vec::new(),
            };
            if self
                .device
                .as_ref()
                .is_some_and(|id| !self.hosts.iter().any(|host| host.device == *id))
            {
                self.show_local();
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
            self.device = device;
            self.reset_view();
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
                        self.selected = Some((row.key.clone(), row.title.clone()));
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
                    self.messages = messages;
                    self.ticket = None;
                }
                Ok(Reply::Error(error)) => {
                    if error == togle_session::UPDATE_REQUIRED {
                        self.reset_view();
                    }
                    self.notice = Some(error);
                    self.ticket = None;
                }
                _ => {
                    self.notice = Some("The device connection was interrupted".into());
                    self.ticket = None;
                }
            }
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
                    self.selected = None;
                    self.messages.clear();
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
                                    self.ticket.is_none() && row.can_read,
                                    egui::Button::selectable(active, &row.title),
                                )
                                .on_hover_text(&row.folder)
                                .clicked()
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
                    self.selected = Some(selection);
                    self.messages.clear();
                    self.read(client);
                }
            });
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
            if let Some((_, title)) = &self.selected {
                ui.heading(title);
                if ui
                    .add_enabled(self.ticket.is_none(), egui::Button::new("Refresh Chat"))
                    .clicked()
                {
                    self.read(client);
                }
            }
            if let Some(notice) = &self.notice {
                ui.colored_label(ui.visuals().error_fg_color, notice);
            } else if self.ticket.is_some() {
                ui.spinner();
            } else if self.selected.is_some() && self.messages.is_empty() {
                ui.label("No messages shared yet.");
            } else if !self.new_session && self.sessions.is_empty() {
                ui.label("No shared sessions.");
            } else if !self.new_session && self.selected.is_none() {
                ui.label("Choose a shared conversation.");
            }
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for message in &self.messages {
                        if message.user {
                            ui.strong("You");
                        }
                        ui.label(&message.text);
                        ui.add_space(8.0);
                    }
                });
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
