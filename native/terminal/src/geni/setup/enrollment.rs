//! The private form that adds a server to this device group. Every step that
//! sends a code or gives access needs its own press. Nothing here goes
//! through chat.
use super::{
    Action, Client, Reply,
    draw::{self, Question, confirmed, note, press, waiting, warning},
    servers::{Link, Servers, ssh_names},
    transport::Target,
};
use crate::launcher::refresh::{Errand, Watch};
use eframe::egui::Ui;
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::Duration,
};
use togle_native_terminal::{
    pages::settings::{Button, Choice, Field, Line, Part, forget, show_parts},
    view::Look,
};
use togle_session::{
    DeviceInvitation, DeviceSetup, ManageDevices, SecretText,
    server_setup::{Answer, Operation, Progress, Request, Status, valid_alias},
};

/// The field for the code. It forgets the code after its use.
const CODE: &str = "Code from your email";

#[derive(Default)]
pub(crate) struct Enrollment {
    /// What someone types before a server is chosen.
    name: String,
    /// Names from this computer's SSH settings. Read once for each visit.
    known: Option<Vec<String>>,
    /// The server that this page sets up.
    alias: Option<String>,
    /// Someone wants a server other than the connected one.
    choosing: bool,
    /// The first check of the server ran by itself.
    checked: bool,
    account: Option<String>,
    code: Option<SecretText>,
    progress: Option<Status>,
    response: Option<Receiver<Answer>>,
    sharing: super::sharing::Sharing,
    created: bool,
    approved: Option<String>,
    /// The device group of this computer, and the read of it.
    group: Option<DeviceSetup>,
    watch: Watch,
    /// An invitation or an approval that the host still works on, with the
    /// server that it approves.
    sent: Option<(Errand, Option<String>)>,
    error: bool,
    /// Someone wants to go back and would lose an edit.
    leaving: bool,
}

/// What a step asks for.
#[derive(Default)]
struct Next {
    operation: Option<Operation>,
    manage: Option<ManageDevices>,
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

/// The state of a connection in a list of servers.
const fn state(link: Link) -> &'static str {
    match link {
        Link::Launcher => "Connected by the Dev launcher",
        Link::Idle => "Not connected",
        Link::Watching { progress, .. } => match progress {
            Progress::Connecting => "Connecting…",
            Progress::Installing => "Installing Togle…",
            Progress::Ready => "Connected",
            Progress::Busy => "Connected · keeps its version while an agent works",
            Progress::Failed { .. } => "Not connected",
        },
    }
}

/// A line that someone fills in.
fn field(ui: &mut Ui, field: Field<'_, ()>) {
    show_parts(ui, "field", vec![Part::Line(field.into())]);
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
    /// Forgets what belongs to one account on one server.
    fn restart(&mut self) {
        *self = Self {
            name: std::mem::take(&mut self.name),
            known: self.known.take(),
            alias: self.alias.take(),
            choosing: self.choosing,
            group: self.group.take(),
            watch: std::mem::take(&mut self.watch),
            ..Self::default()
        };
    }
    /// Sets up this server, or asks for one.
    fn choose_server(&mut self, alias: Option<String>) {
        self.restart();
        self.choosing = alias.is_none();
        self.alias = alias;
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
        let ask = Question {
            title: if self.edited() {
                "Discard the code you typed?"
            } else {
                "Discard your changes to the VPS permissions?"
            },
            about: "",
            yes: "Discard",
            takes: true,
            no: "Keep editing",
        };
        let answer = ask.show(ui);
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
    pub(super) fn show(&mut self, ui: &mut Ui, client: &mut Client, servers: &mut Servers) -> bool {
        let left = self.ask_to_leave(ui);
        let title = if self.sharing.active() {
            "VPS permissions"
        } else {
            "Connect a VPS"
        };
        draw::heading(ui, title);
        if self.pending() {
            if let Some(alias) = &self.alias {
                draw::strong(ui, format!("SSH destination · {alias}"));
            }
            waiting(ui, "Waiting for the VPS…");
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            return left;
        }
        self.managed(client);
        let read = self
            .watch
            .read(client, Duration::from_millis(700), || Action::DeviceSetup);
        if let Some(reply) = read {
            self.group = match reply {
                Ok(Reply::DeviceSetup(group)) => Some(group),
                _ => None,
            };
        }
        ui.ctx().request_repaint_after(Duration::from_millis(800));
        let Some(status) = self.group.clone() else {
            if self.watch.first() {
                waiting(ui, "Reading your devices…");
                return left;
            }
            warning(ui, "Reconnect this managing computer before continuing.");
            return left;
        };
        let Some(email) = manager_account(&status) else {
            self.restart();
            draw::body(
                ui,
                "Togle adds a server to the device group that this computer manages. Open Devices & access in Settings, sign in and connect your group first.",
            );
            note(
                ui,
                "You can use the server without a group. Open a terminal here and connect with SSH. Agents that you start there need no Togle account.",
            );
            return left;
        };
        if self.account.as_deref() != Some(email) {
            self.restart();
            self.account = Some(email.to_owned());
        }
        if self.alias.is_none() && !self.choosing {
            // The one server of this desktop needs no choice.
            if let [only] = &servers.names()[..] {
                self.alias = Some(only.clone());
            }
        }
        match self.alias.clone().and_then(|name| servers.target(&name)) {
            Some(target) => self.steps(ui, client, servers, (&target, &status, email)),
            None => self.choose(ui, servers),
        }
        left
    }

    /// The private form: a name and one button.
    fn choose(&mut self, ui: &mut Ui, servers: &mut Servers) {
        draw::body(
            ui,
            "Togle signs in to your server over SSH, installs its background host and keeps it connected while this window is open.",
        );
        let connected = servers.names();
        if !connected.is_empty() {
            draw::section(ui, "Servers of this computer");
            let rows = connected.iter().map(|name| {
                let state = state(servers.link(name));
                Choice::new(name.as_str(), name.clone()).note(state)
            });
            if let Some(name) = draw::choices(ui, "servers", rows.collect()) {
                self.choose_server(Some(name));
            }
            draw::section(ui, "Another server");
        }
        let name = Field::new("SSH name", &mut self.name);
        field(ui, name.hint("my-vps").limit(128));
        let name = self.name.trim().to_owned();
        let valid = valid_alias(&name);
        if !name.is_empty() && !valid {
            draw::problem(ui, "Enter one SSH name, for example my-vps.");
        }
        note(
            ui,
            "Use a Linux server that this computer already reaches with an SSH key. Keep passwords, keys and invitations out of Geni.",
        );
        let known = self.known.get_or_insert_with(ssh_names);
        let offered: Vec<_> = known
            .iter()
            .filter(|known| !connected.contains(known) && **known != name)
            .collect();
        if !offered.is_empty() {
            note(ui, "From the SSH settings of this computer");
            let names = offered.into_iter();
            let names = names.map(|name| Button::new(Look::Outline, name.as_str(), name.clone()));
            if let Some(picked) = draw::buttons(ui, "ssh-names", names.collect()) {
                self.name = picked;
            }
        }
        let label = if valid {
            format!("Connect {name}")
        } else {
            "Connect".to_owned()
        };
        if press(ui, Look::Primary, &label, valid) {
            servers.connect(&name, ui.ctx());
            self.choose_server(Some(name));
        }
    }

    /// Shows how far the connection is. Returns whether the server can
    /// answer the next step.
    fn connection(&mut self, ui: &mut Ui, servers: &mut Servers, alias: &str) -> bool {
        let (progress, retries) = match servers.link(alias) {
            Link::Launcher => return true,
            Link::Watching { progress, .. } if progress.usable() => {
                servers.remember(alias);
                if progress == Progress::Busy {
                    note(
                        ui,
                        "An agent works on this server, so it keeps its current version until the work ends. You can go on.",
                    );
                }
                return true;
            }
            Link::Watching { progress, retries } => (progress, retries),
            Link::Idle => {
                if press(ui, Look::Primary, &format!("Connect {alias}"), true) {
                    servers.connect(alias, ui.ctx());
                }
                return false;
            }
        };
        if let Progress::Failed { reason } = progress {
            warning(ui, reason.describe(alias));
            if retries {
                note(ui, "Togle tries again every few seconds.");
            }
        } else {
            let (title, about) = if progress == Progress::Installing {
                (
                    format!("Installing Togle on {alias}…"),
                    "The first time, the server builds its host. That can take several minutes. You can leave this page. Togle goes on while the window is open.",
                )
            } else {
                (
                    format!("Connecting to {alias}…"),
                    "Togle signs in with the SSH key of this computer.",
                )
            };
            draw::progress(ui, &title, about);
        }
        let failed = matches!(progress, Progress::Failed { .. });
        // What a press does: another try, or no more of them.
        let mut ways: Vec<Button<bool>> = Vec::new();
        if failed {
            ways.push(Button::new(Look::Primary, "Try again", true));
        }
        let stop = if failed {
            "Use another server"
        } else {
            "Stop connecting"
        };
        ways.push(Button::new(Look::Text, stop, false));
        let way = draw::buttons(ui, "connection", ways);
        if way == Some(true) {
            servers.connect(alias, ui.ctx());
        }
        if way == Some(false) {
            servers.disconnect(alias);
            self.name = alias.to_owned();
            self.choose_server(None);
        }
        false
    }

    fn steps(
        &mut self,
        ui: &mut Ui,
        client: &mut Client,
        servers: &mut Servers,
        (target, status, email): (&Target, &DeviceSetup, &str),
    ) {
        let alias = target.alias.as_str();
        draw::strong(ui, format!("SSH destination · {alias}"));
        if !self.connection(ui, servers, alias) {
            return;
        }
        if !self.sharing.active() {
            note(
                ui,
                "Only the VPS receives the sign-in code and the invitation. Keep them out of chat.",
            );
        }
        let name = worker_name(alias);
        let mut account = vec![Line::Small(format!("Togle account · {email}"))];
        if self.approved.is_none() && self.progress != Some(Status::AlreadyPaired) {
            account.push(Line::Small(format!("New server name · {name}")));
        }
        draw::card(ui, account);
        if self.error {
            let gone =
                "Device setup changed. Open Devices & access in Settings to check the invitation.";
            warning(ui, gone);
        }
        let mut next = if status.busy || self.sent.is_some() {
            waiting(ui, "Waiting for the managing computer…");
            Next::default()
        } else if self.sharing.active() {
            Next {
                operation: self.sharing.show(ui, status),
                manage: None,
            }
        } else {
            self.enroll(ui, status, (alias, &name))
        };
        if let Some(request) = next.manage.take() {
            self.manage(client, request);
        }
        let idle = !status.busy
            && self.sent.is_none()
            && !self.edited()
            && !self.sharing.active()
            && self.approved.is_none()
            && next.operation.is_none();
        // The person already asked for the first check with Connect.
        if idle && !self.checked && servers.link(alias) != Link::Launcher {
            next.operation = Some(Operation::Inspect);
        } else if idle && self.check(ui) {
            self.code = None;
            next.operation = Some(Operation::Inspect);
        }
        if idle && next.operation.is_none() && press(ui, Look::Text, "Set up another server", true)
        {
            self.choose_server(None);
            return;
        }
        if let Some(operation) = next.operation {
            self.checked = true;
            self.error = false;
            let request = Request {
                email: email.to_owned(),
                operation,
            };
            self.response = Some(target.start(request, ui.ctx().clone()));
        }
    }

    fn check(&self, ui: &mut Ui) -> bool {
        let (label, look) = if self.progress.is_some() {
            ("Check VPS again", Look::Outline)
        } else {
            ("Check VPS sign-in", Look::Primary)
        };
        press(ui, look, label, true)
    }

    fn manage(&mut self, client: &mut Client, request: ManageDevices) {
        let approving = match &request {
            ManageDevices::Approve { device } => Some(device.clone()),
            _ => None,
        };
        self.error = false;
        let sent = Errand::start(client, Action::ManageDevices { request });
        self.sent = Some((sent, approving));
        self.managed(client);
    }

    /// What became of the invitation or the approval.
    fn managed(&mut self, client: &Client) {
        let sent = self.sent.as_ref();
        let Some(reply) = sent.and_then(|(sent, _)| sent.take(client)) else {
            return;
        };
        let approving = self.sent.take().and_then(|(_, approving)| approving);
        let Ok(Reply::DeviceSetup(group)) = reply else {
            self.error = true;
            return;
        };
        self.group = Some(group);
        self.watch.known();
        self.created = approving.is_none();
        self.approved = approving;
    }

    /// The step after the last answer of the server.
    fn enroll(&mut self, ui: &mut Ui, status: &DeviceSetup, (alias, name): (&str, &str)) -> Next {
        let mut next = Next::default();
        if let Some(id) = &self.approved {
            // The invitation carried the exact name and role. The list may
            // since have added a number to a name that two devices share.
            if status.hosts.iter().any(|h| h.server && &h.device == id) {
                confirmed(ui, "VPS added to this group");
                note(
                    ui,
                    "Background work needs a signed-in CLI profile on the server. Each service check has its own review.",
                );
                next.operation = self.sharing.choose(ui, status, Some(id));
            } else {
                waiting(ui, "Waiting for the approved VPS to join…");
                note(
                    ui,
                    "Check Devices & access in Settings if it stays offline.",
                );
            }
            return next;
        }
        let invite = status.manager.as_ref().and_then(|m| m.invite.as_ref());
        match self.progress {
            None => {}
            Some(Status::SignedOut) => {
                draw::body(
                    ui,
                    "This server needs to sign in to the same Togle account.",
                );
                if press(ui, Look::Primary, "Email me a sign-in code", true) {
                    next.operation = Some(Operation::SendCode);
                }
            }
            Some(Status::CodeSent) => {
                let code = self.code.get_or_insert_with(|| SecretText(String::new()));
                field(ui, Field::new(CODE, &mut code.0).secret().limit(64));
                let ready = !code.0.trim().is_empty();
                if press(ui, Look::Primary, "Sign in on the VPS", ready) {
                    next.operation = self.code.take().map(|code| Operation::Verify { code });
                    forget(ui.ctx(), CODE);
                }
            }
            Some(Status::SignedIn) => self.invite(ui, invite, (alias, name), &mut next),
            Some(Status::WaitingForApproval) => {
                next.manage = review(ui, invite, name);
            }
            Some(Status::AlreadyPaired) => {
                note(
                    ui,
                    "This server already belongs to a group. Togle leaves it there.",
                );
                next.operation = self.sharing.choose(ui, status, None);
            }
            Some(status) => {
                let text = match status {
                    Status::AccountMismatch => {
                        "The server uses another account. Check the sign-in on that server."
                    }
                    Status::Busy => "Another setup is in progress. Check again when it finishes.",
                    Status::SignInFailed => {
                        "Couldn’t verify the sign-in. Check the email or request another code."
                    }
                    _ => {
                        "Couldn’t read the state of the VPS. Check its SSH connection, then check the server again."
                    }
                };
                warning(ui, text);
            }
        }
        next
    }

    fn invite(
        &mut self,
        ui: &mut Ui,
        invite: Option<&DeviceInvitation>,
        (alias, name): (&str, &str),
        next: &mut Next,
    ) {
        confirmed(ui, "Signed in on the VPS");
        match invite {
            None => {
                if press(ui, Look::Primary, "Create a VPS invitation", true) {
                    next.manage = Some(ManageDevices::Invite);
                }
            }
            Some(DeviceInvitation::Share { code, .. }) if self.created => {
                note(
                    ui,
                    "The invitation lets this server ask to join. You check and approve it here.",
                );
                let send = format!("Send invitation to {alias}");
                if press(ui, Look::Primary, &send, true) {
                    next.operation = Some(Operation::Join {
                        name: name.to_owned(),
                        invitation: code.clone(),
                    });
                    self.created = false;
                }
            }
            _ => note(
                ui,
                "Finish or cancel the current invitation first. Open Devices & access in Settings.",
            ),
        }
    }
}

/// The server's request to join, for approval on this computer.
fn review(ui: &mut Ui, invite: Option<&DeviceInvitation>, name: &str) -> Option<ManageDevices> {
    let Some(device) = invite.and_then(|item| approval(item, name)) else {
        if matches!(
            invite,
            Some(DeviceInvitation::Share { .. } | DeviceInvitation::Enrolling { .. })
        ) {
            waiting(ui, "Waiting for the matching server to request approval…");
        } else {
            note(
                ui,
                "No matching VPS request. Open Devices & access in Settings to check the invitation.",
            );
        }
        return None;
    };
    draw::card(
        ui,
        [
            Line::Strong(format!("Server requesting to join · {name}")),
            Line::Small(format!("Device ID · {device}")),
            Line::Text("Approval adds the server to your group. Sharing data and running agents have their own controls.".to_owned()),
        ],
    );
    press(ui, Look::Primary, "Approve this VPS", true).then_some(ManageDevices::Approve { device })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{launcher::refresh::Window, made_up_host::MadeUpHost};
    use std::sync::{Arc, Condvar, Mutex};
    use togle_session::{DeviceManager, server_setup::Problem};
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
            name: "my-vps".into(),
            alias: Some("my-vps".into()),
            account: Some("one@example.test".into()),
            code: Some(SecretText("123456".into())),
            progress: Some(Status::CodeSent),
            created: true,
            checked: true,
            ..Default::default()
        };
        assert!(flow.edited());
        flow.restart();
        assert!(!flow.edited() && !flow.created && !flow.checked && !flow.choosing);
        assert!(flow.progress.is_none() && flow.account.is_none());
        assert_eq!(flow.alias.as_deref(), Some("my-vps"));
        flow.clear();
        assert!(flow.alias.is_none() && flow.name.is_empty());
    }
    /// The relay can take long for an approval. The form goes on meanwhile and
    /// says nothing that isn't known yet.
    #[test]
    fn an_approval_counts_once_the_host_took_it() {
        let held = Arc::new((Mutex::new((true, false)), Condvar::new()));
        let kept = Arc::clone(&held);
        let host = MadeUpHost::start(move |_, action| {
            let request = matches!(action, Action::ManageDevices { .. });
            assert!(request, "unexpected {action:?}");
            let (state, changed) = &*kept;
            let state = state.lock().unwrap();
            let state = changed.wait_while(state, |(held, _)| *held).unwrap();
            Some(match state.1 {
                true => Reply::Error("The relay said no.".into()),
                false => Reply::DeviceSetup(DeviceSetup::default()),
            })
        });
        let (ctx, mut window) = (eframe::egui::Context::default(), Window::default());
        let mut client = Client::connect(&host.endpoint).unwrap();
        for refuses in [false, true] {
            *held.0.lock().unwrap() = (true, refuses);
            window.prepare(&ctx, &client);
            let mut flow = Enrollment::default();
            let device = "vps".to_owned();
            flow.manage(&mut client, ManageDevices::Approve { device });
            assert!(flow.sent.is_some() && flow.approved.is_none() && !flow.error);
            held.0.lock().unwrap().0 = false;
            held.1.notify_all();
            while flow.sent.is_some() {
                std::thread::sleep(Duration::from_millis(3));
                flow.managed(&client);
            }
            assert_eq!(flow.approved.is_some(), !refuses);
            assert_eq!(flow.error, refuses);
        }
    }
    #[test]
    fn a_list_of_servers_tells_a_failed_connection_from_a_working_one() {
        let watching = |progress| Link::Watching {
            progress,
            retries: true,
        };
        let reason = Problem::Unreachable;
        assert_eq!(state(watching(Progress::Ready)), "Connected");
        assert_eq!(
            state(watching(Progress::Failed { reason })),
            state(Link::Idle)
        );
        assert_ne!(
            state(watching(Progress::Installing)),
            state(watching(Progress::Connecting))
        );
    }
}
