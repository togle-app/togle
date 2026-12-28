//! The Togle account of this computer, pairing, and what the devices of the
//! group may do here. The settings show it on two of their pages.
use super::invitation;
use crate::launcher::refresh::{Pending, Query};
use eframe::egui::Context;
use sent::Sent;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::settings::{
        Block, Button, End, Field, Line, Mark, Row, forget,
        rights::{Peer, Right},
    },
    ui::Symbol,
    view::{Look, face_of},
};
use togle_session::{
    Action, DeviceInvitation, DeviceManager, DeviceSetup, ManageDevices, ProjectSharing, Reply,
    SecretText, device_name_problem,
};

mod page;
mod sent;

const EMAIL: &str = "Email";
const CODE: &str = "Code from email";
const NAME: &str = "Name for this computer";
const DEVICE_NAME: &str = "Device name";
const NICKNAME: &str = "Device name (optional)";
const FIND_DEVICE: &str = "Find a device";
const INVITATION: &str = "Invitation";
const RECOVERY: &str = "Saved recovery key";
const USE_THIS_ONE: &str = "Sign in to use this one too.";
const START_HERE: &str = "To use this one too, choose Add device or join a group below.";
const ONE_PHONE: &str = "You already have a paired phone. Remove it before pairing another.";

/// What a press asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    SendCode,
    SignIn,
    SignOut,
    Join,
    /// Joins the group of the computer that took over the old one.
    Replace,
    Recover,
    /// Opens the form that adds a device.
    Add,
    /// The device to add is a phone, or a computer.
    Kind(bool),
    /// Select a signed-in device without starting an invitation.
    AccountDevice(String),
    /// Opens the form that renames a device. `None` is this computer.
    Rename(Option<String>),
    /// Does what the open form says.
    Submit,
    CloseForm,
    CopyInvitation,
    CancelInvitation,
    /// The device that asks to join is not the expected one.
    Reject,
    Approve(String),
    Remove(String),
    CopyRecoveryKey,
    /// Empties the unfinished fields.
    Clear,
    Allow(String, Right, bool),
    /// Shows a question or an answer, or puts it away.
    Ask(Option<Ask>),
    /// Shows this computer, a paired one or a phone.
    Choose(Option<String>),
    /// Shows what this device may do on this computer.
    Guest(String),
    PickFolder {
        device: Option<String>,
        all_projects: bool,
    },
    ApplySharing,
    Go(Wish),
}

/// What only the window can do.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    /// Tells what the access through Togle needs.
    Remote,
    /// Shows the sessions of this computer, or of a paired one.
    Sessions(Option<String>),
    /// Reviews what a server shares.
    Server,
    /// Manages the pinned folders of this computer, or of a paired one.
    Folders(Option<String>),
}

/// A box below the line that asked for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Sharing(Option<String>, ProjectSharing),
    SignOut,
    Clear,
    Recovery,
    Remove(String),
    /// What a device could do with this right.
    Right(String, Right),
    /// The name of the removed device, and whether it was a phone.
    Removed(String, bool),
    Cancelled,
    /// The name of the new device, and whether it is a phone.
    Paired(String, bool),
}

/// The form that adds or renames a device, in place of the page.
#[derive(Clone)]
struct Form {
    /// The device that gets a new name. `None` adds one, and `Some(None)` is
    /// this computer.
    rename: Option<Option<String>>,
    phone: bool,
    name: String,
    selected_name: Option<String>,
}

impl Form {
    fn add() -> Self {
        Self {
            rename: None,
            selected_name: None,
            phone: false,
            name: String::new(),
        }
    }
}

/// The device that someone adds.
struct Adding {
    phone: bool,
    /// A name from the account is for comparison only.
    expected: Option<String>,
    /// Leave the joining device's own name alone unless a nickname was chosen.
    name: Option<String>,
    /// The invitation waits until this computer has its group.
    invite: bool,
    /// The invitation was there.
    invited: bool,
    /// The device that answered and joined, which gets the name now.
    joined: Option<String>,
}

impl Adding {
    fn mismatch(&self, name: &str, role: &str) -> Option<&str> {
        let wanted = if self.phone { "phone" } else { "computer" };
        self.expected
            .as_deref()
            .filter(|expected| *expected != name || !role.eq_ignore_ascii_case(wanted))
    }
}

/// A device that was approved and joins now.
struct Joins {
    device: String,
    name: String,
    phone: bool,
}

#[derive(Default)]
pub struct Devices {
    folder: crate::file_dialog::Choosing<(Option<String>, bool)>,
    status: Option<DeviceSetup>,
    checked: Option<Instant>,
    read: Pending,
    sent: Option<Sent>,
    /// What someone pressed while the host works on something.
    waiting: VecDeque<Press>,
    email: String,
    code: String,
    invitation: String,
    qr: invitation::InvitationQr,
    name: String,
    code_sent: bool,
    name_edited: bool,
    error: Option<String>,
    recovery: String,
    recovery_copied: bool,
    ask: Option<Ask>,
    /// The device that shows. Nothing is this computer.
    chosen: Option<String>,
    search: String,
    /// The device whose rights show.
    guest: Option<String>,
    joins: Option<Joins>,
    form: Option<Form>,
    /// Another page asked for the form that adds a device.
    adds_first: bool,
    adding: Option<Adding>,
    /// The host can give devices other names.
    renames: bool,
    /// The relay connects no devices for this account.
    paused: bool,
    /// The account includes no device that could be added.
    closed: bool,
    /// Another computer manages the group of this one now.
    moved: bool,
    /// When a first group could not be made.
    failed: Option<Instant>,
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
            || self
                .form
                .as_ref()
                .is_some_and(|form| form.rename.is_none() && !form.name.is_empty())
    }

    // Clearing an unfinished form is deliberately separate from changing
    // membership or cancelling an invitation on the managing computer.
    fn clear_fields(&mut self) {
        if self.pending_operation() {
            return;
        }
        self.email.clear();
        self.name = self
            .status
            .as_ref()
            .map(computer_name)
            .unwrap_or_default()
            .into();
        self.form = None;
        self.name_edited = false;
        self.code_sent = false;
        for field in [&mut self.code, &mut self.invitation, &mut self.recovery] {
            drop(SecretText(std::mem::take(field)));
        }
    }

    // A pending device request can outlive the Settings page. The cache
    // must not veto a later Dev reload once the host has completed it.
    fn pending_operation(&self) -> bool {
        self.busy()
    }

    pub(crate) fn refresh_pending(&mut self, ctx: &Context, client: &mut Client) {
        self.settle(ctx, client);
        if self.pending_operation() {
            self.refresh_status(ctx, client);
        }
    }

    fn refresh_status(&mut self, ctx: &Context, client: &mut Client) {
        let (last, every) = (&mut self.checked, Duration::from_secs(1));
        let picking = self.form.as_ref().is_some_and(|form| form.rename.is_none())
            && self
                .status
                .as_ref()
                .is_some_and(|s| s.account_directory.is_some());
        let query = if picking {
            Query::PairingDevices
        } else {
            Query::Devices
        };
        let read = self.read.renew(ctx, client, last, every, query);
        match read {
            None => {}
            Some(Ok(Reply::DeviceSetup(state))) => self.receive(state),
            Some(Ok(Reply::Error(error))) => self.error = Some(error),
            Some(_) => self.error = Some("Could not check device setup".into()),
        }
    }

    /// Reads the state while one of the two pages shows.
    pub fn refresh(&mut self, ctx: &Context, client: &mut Client) {
        ctx.request_repaint_after(Duration::from_secs(1));
        if let Some(((device, all_projects), folder)) = self.folder.take_path()
            && self.sharing_target(device.as_deref()).is_some()
        {
            self.ask = Some(Ask::Sharing(
                device,
                ProjectSharing {
                    folder: Some(folder),
                    all_projects,
                },
            ));
        }
        self.renames = client.supports_device_names();
        self.settle(ctx, client);
        self.refresh_status(ctx, client);
        if self.sent.is_none() {
            let actions = self.follow();
            self.send(client, None, None, actions.into());
            self.settle(ctx, client);
        }
    }

    /// The email of the account that this computer uses, once the host told
    /// whether there is one.
    pub fn account(&self) -> Option<Option<&str>> {
        let status = self.status.as_ref().filter(|status| status.available)?;
        Some(status.email.as_deref())
    }

    /// Shows this device, or this computer.
    pub fn choose(&mut self, device: Option<String>) {
        self.chosen = device;
        self.search.clear();
        self.ask = None;
        self.form = None;
        self.adds_first = false;
    }

    /// Opens the form that adds a device, if this computer can add one.
    pub fn start_adding(&mut self) {
        self.choose(None);
        self.adds_first = true;
    }

    /// Keeps whether the relay turned the account away, and whether a device
    /// may join.
    pub fn allow(&mut self, paused: bool, adds: bool) {
        (self.paused, self.closed) = (paused, !adds);
    }

    /// Keeps whether the relay said that another computer took over the group.
    /// This one joins it like any other device then.
    pub fn follow_group(&mut self, moved: bool) {
        self.moved = moved;
    }

    /// Whether another device needs something of the account first.
    pub fn needs_access(&self) -> bool {
        self.blocked() || self.closed
    }

    /// Whether Togle connects no devices now, because this computer is signed
    /// out or the account has no remote access.
    pub fn blocked(&self) -> bool {
        self.signed_out() || self.paused
    }

    /// Whether the relay refused the account when it wanted its first group.
    pub fn refused(&mut self) -> bool {
        let soon = Duration::from_secs(10);
        self.failed = self.failed.take().filter(|at| at.elapsed() < soon);
        self.paused && self.failed.take().is_some()
    }

    /// Whether the button that adds a device does something. Without remote
    /// access it tells what that needs.
    fn offers_adding(&self) -> bool {
        let Some(status) = &self.status else {
            return false;
        };
        let managing = match &status.manager {
            Some(manager) => (manager.online || self.blocked()) && manager.invite.is_none(),
            None => !(status.paired || status.membership_saved),
        };
        managing && !self.busy()
    }

    fn can_add(&self) -> bool {
        self.offers_adding() && !self.needs_access()
    }

    /// The part of this computer in its group, once it is known.
    pub fn part(&self) -> Option<&'static str> {
        let status = self.status.as_ref().filter(|status| status.available)?;
        Some(page::part(status))
    }

    fn signed_out(&self) -> bool {
        let status = self.status.as_ref().filter(|status| status.available);
        status.is_some_and(|status| status.email.is_none())
    }

    /// The phone that waits for a yes on this computer.
    pub fn pending_phone(&self) -> Option<(&str, &str)> {
        let manager = self.status.as_ref()?.manager.as_ref()?;
        match manager.invite.as_ref()? {
            DeviceInvitation::Review {
                device, name, role, ..
            } if role.eq_ignore_ascii_case("phone") => Some((device, name)),
            _ => None,
        }
    }

    /// Whether this computer and its host can rename a device now. `None` is
    /// this computer.
    fn can_rename(&self, device: Option<&str>) -> bool {
        let Some(status) = &self.status else {
            return false;
        };
        let member = status.paired || status.membership_saved;
        // The managing computer signs a name without the relay.
        let managing = status.email.is_some() && status.manager.is_some();
        self.renames && (managing || !member && device.is_none())
    }

    /// Names already in the group, apart from the device being renamed.
    fn other_names<'a>(
        status: &'a DeviceSetup,
        renamed: Option<Option<&'a str>>,
    ) -> impl Iterator<Item = &'a str> {
        let own = (renamed != Some(None)).then(|| computer_name(status));
        let peers = Peer::all(status)
            .filter(move |peer| renamed != Some(Some(peer.id())))
            .map(|peer| peer.name());
        own.into_iter().chain(peers)
    }

    /// Why the open form can't be saved.
    fn form_problem(&self) -> Option<&'static str> {
        let (form, status) = (self.form.as_ref()?, self.status.as_ref()?);
        if form.rename.is_none() && form.phone && !status.phones.is_empty() {
            return Some(ONE_PHONE);
        }
        if form.rename.is_none() && form.name.trim().is_empty() {
            return None;
        }
        let renamed = form.rename.as_ref().map(Option::as_deref);
        device_name_problem(&form.name, Self::other_names(status, renamed))
    }

    /// What still has to happen for the device that someone adds.
    fn follow(&mut self) -> Vec<Action> {
        let (Some(status), Some(adding)) = (&self.status, &mut self.adding) else {
            return Vec::new();
        };
        if let Some(device) = adding.joined.take() {
            let name = adding.name.take();
            self.adding = None;
            let Some(name) = name else {
                return Vec::new();
            };
            let mut peers = Peer::all(status);
            let other = peers.any(|peer| peer.id() == device && peer.name() != name);
            if !(self.renames && other) {
                return Vec::new();
            }
            let device = Some(device);
            return vec![Action::ManageDevices {
                request: ManageDevices::Rename { device, name },
            }];
        }
        if adding.invite && !status.busy {
            if !(status.paired || status.membership_saved) {
                // The group could not be made. The notice says why.
                self.adding = None;
                self.failed = Some(Instant::now());
            } else if status
                .manager
                .as_ref()
                .is_some_and(|manager| manager.online && manager.invite.is_none())
            {
                adding.invite = false;
                return vec![Action::ManageDevices {
                    request: ManageDevices::Invite,
                }];
            }
        }
        Vec::new()
    }

    /// Does what someone pressed. Returns what the window has to do.
    pub fn take(&mut self, press: Press, ctx: &Context, client: &mut Client) -> Option<Wish> {
        let wish = match &press {
            Press::Go(wish) => Some(wish.clone()),
            _ => None,
        };
        if !self.waits(&press) {
            self.press(press, ctx, client);
            self.settle(ctx, client);
        }
        ctx.request_repaint();
        wish
    }

    fn press(&mut self, press: Press, ctx: &Context, client: &mut Client) {
        let actions = self.plan(press.clone(), ctx);
        if !actions.is_empty() {
            let says = self.ask.take();
            self.send(client, Some(press), says, actions.into());
        }
    }

    /// A file dialog may return after a selection or membership changed.
    /// A missing target can never fall back to sharing with the entire group.
    fn sharing_target(&self, device: Option<&str>) -> Option<&ProjectSharing> {
        let status = self.status.as_ref().filter(|s| s.paired && !s.headless)?;
        match device {
            None if self.chosen.is_none() => status.project_sharing.as_ref(),
            Some(id) => {
                let choices = status.device_sharing.as_ref()?;
                let selected = self
                    .chosen
                    .as_deref()
                    .or_else(|| {
                        self.guest
                            .as_deref()
                            .filter(|guest| choices.contains_key(*guest))
                    })
                    .or_else(|| {
                        Peer::all(status)
                            .find(|p| choices.contains_key(p.id()))
                            .map(|p| p.id())
                    });
                if selected != Some(id) {
                    return None;
                }
                choices.get(id)
            }
            None => None,
        }
    }

    /// What the host has to do after a press.
    pub(crate) fn plan(&mut self, press: Press, ctx: &Context) -> Vec<Action> {
        self.error = None;
        let asked = self.ask.take();
        let action = match press {
            Press::Go(_) => return Vec::new(),
            Press::PickFolder {
                device,
                all_projects,
            } => {
                let Some(current) = self.sharing_target(device.as_deref()) else {
                    return Vec::new();
                };
                if all_projects
                    && !current.all_projects
                    && let Some(folder) = current.folder.clone()
                {
                    self.ask = Some(Ask::Sharing(
                        device,
                        ProjectSharing {
                            folder: Some(folder),
                            all_projects: true,
                        },
                    ));
                    return Vec::new();
                }
                let title = if all_projects {
                    "Choose a starting folder for new sessions"
                } else {
                    "Choose a folder to share"
                };
                let mut dialog = crate::file_dialog::FileDialog::folder().title(title);
                if let Some(folder) = &current.folder {
                    dialog = dialog.starts_in(folder);
                }
                self.folder.open(ctx, dialog, (device, all_projects));
                return Vec::new();
            }
            Press::ApplySharing => {
                let Some(Ask::Sharing(device, sharing)) = asked else {
                    return Vec::new();
                };
                if self.sharing_target(device.as_deref()).is_none() {
                    return Vec::new();
                }
                match device {
                    Some(device) => Action::SetDeviceSharing { device, sharing },
                    None => Action::SetProjectSharing { sharing },
                }
            }
            Press::Ask(ask) => {
                self.recovery_copied = false;
                self.ask = ask;
                return Vec::new();
            }
            Press::Choose(device) => {
                self.choose(device);
                forget(ctx, FIND_DEVICE);
                return Vec::new();
            }
            Press::Guest(device) => {
                self.choose(None);
                self.guest = Some(device);
                return Vec::new();
            }
            Press::Clear => {
                self.clear_fields();
                self.forget_secrets(ctx);
                return Vec::new();
            }
            Press::Add => {
                self.form = Some(Form::add());
                forget(ctx, NICKNAME);
                return Vec::new();
            }
            Press::Kind(phone) => {
                if let Some(form) = &mut self.form
                    && form.phone != phone
                {
                    form.selected_name = None;
                    form.phone = phone;
                    form.name.clear();
                    forget(ctx, NICKNAME);
                }
                return Vec::new();
            }
            Press::AccountDevice(name) => {
                if let Some(form) = &mut self.form
                    && form.rename.is_none()
                {
                    form.selected_name = Some(name.clone());
                    form.name = name;
                    forget(ctx, NICKNAME);
                }
                return Vec::new();
            }
            Press::Rename(device) => {
                let name = match &device {
                    None => self.status.as_ref().and_then(|status| status.name.clone()),
                    Some(device) => self.name_of(device),
                };
                self.form = Some(Form {
                    rename: Some(device),
                    selected_name: None,
                    phone: false,
                    name: name.unwrap_or_default(),
                });
                forget(ctx, DEVICE_NAME);
                return Vec::new();
            }
            Press::CloseForm => {
                self.form = None;
                return Vec::new();
            }
            Press::Submit => {
                let blocked = self.form_problem().is_some();
                let Some((form, status)) = self.form.clone().zip(self.status.as_ref()) else {
                    return Vec::new();
                };
                if blocked {
                    return Vec::new();
                }
                let name = form.name.trim().to_owned();
                match form.rename {
                    Some(device) => Action::ManageDevices {
                        request: ManageDevices::Rename { device, name },
                    },
                    None => {
                        let member = status.paired || status.membership_saved;
                        let expected = form.selected_name.filter(|found| found == &name);
                        self.adding = Some(Adding {
                            phone: form.phone,
                            name: (self.renames && !name.is_empty() && expected.is_none())
                                .then_some(name),
                            expected,
                            invite: !member,
                            invited: false,
                            joined: None,
                        });
                        if member {
                            Action::ManageDevices {
                                request: ManageDevices::Invite,
                            }
                        } else {
                            Action::CreateDeviceGroup {
                                name: computer_name(status).into(),
                            }
                        }
                    }
                }
            }
            Press::CopyInvitation => {
                let status = self.status.as_ref();
                let manager = status.and_then(|status| status.manager.as_ref());
                if let Some(DeviceManager {
                    invite: Some(DeviceInvitation::Share { code, .. }),
                    ..
                }) = manager
                {
                    ctx.copy_text(code.0.clone());
                }
                return Vec::new();
            }
            Press::Allow(device, right, on) => {
                let Some(status) = &self.status else {
                    return Vec::new();
                };
                let peer = Peer::all(status).find(|peer| peer.id() == device);
                return peer.map_or_else(Vec::new, |peer| peer.change(right, on));
            }
            Press::CopyRecoveryKey => {
                self.ask = Some(Ask::Recovery);
                Action::DeviceRecoveryKey
            }
            Press::SendCode => {
                self.code_sent = true;
                Action::SendDeviceCode {
                    email: self.email.trim().into(),
                }
            }
            Press::SignIn => Action::VerifyDeviceCode {
                email: self.email.trim().into(),
                code: SecretText(std::mem::take(&mut self.code)),
            },
            Press::SignOut => Action::SignOutDevices,
            press @ (Press::Join | Press::Replace) => {
                let Some(status) = &self.status else {
                    return Vec::new();
                };
                if self.invitation.trim().is_empty() || self.busy() {
                    return Vec::new();
                }
                let name = match self.name.trim() {
                    "" => computer_name(status),
                    custom => custom,
                };
                Action::JoinDeviceGroup {
                    invitation: SecretText(std::mem::take(&mut self.invitation)),
                    name: name.to_owned(),
                    replace: press == Press::Replace,
                }
            }
            Press::Recover => Action::RecoverDeviceGroup {
                name: self.name.clone(),
                recovery: SecretText(std::mem::take(&mut self.recovery)),
            },
            press @ (Press::CancelInvitation | Press::Reject) => {
                self.ask = (press == Press::Reject).then_some(Ask::Cancelled);
                self.adding = None;
                Action::ManageDevices {
                    request: ManageDevices::Cancel,
                }
            }
            Press::Approve(device) => {
                if let Some(adding) = &self.adding
                    && adding.expected.is_some()
                    && !self.review().is_some_and(|(id, name, role)| {
                        id == device && adding.mismatch(name, role).is_none()
                    })
                {
                    self.error = Some("The device answering the invitation is different. Check its name and start pairing again.".into());
                    return Vec::new();
                }
                self.joins = self.review().map(|(device, name, role)| Joins {
                    device: device.to_owned(),
                    name: name.to_owned(),
                    phone: role.eq_ignore_ascii_case("phone"),
                });
                Action::ManageDevices {
                    request: ManageDevices::Approve { device },
                }
            }
            Press::Remove(device) => {
                // Only the button below the question removes something.
                let name = self.name_of(&device);
                let Some(name) = name.filter(|_| asked == Some(Ask::Remove(device.clone()))) else {
                    return Vec::new();
                };
                let status = self.status.as_ref();
                let phone = status
                    .is_some_and(|status| status.phones.iter().any(|phone| phone.device == device));
                self.ask = Some(Ask::Removed(name, phone));
                self.chosen = None;
                Action::ManageDevices {
                    request: ManageDevices::Remove { device },
                }
            }
        };
        self.forget_secrets(ctx);
        vec![action]
    }

    /// The fields that held a secret keep nothing of it.
    fn forget_secrets(&self, ctx: &Context) {
        let fields = [
            (CODE, &self.code),
            (INVITATION, &self.invitation),
            (RECOVERY, &self.recovery),
        ];
        for (title, _) in fields.into_iter().filter(|(_, text)| text.is_empty()) {
            forget(ctx, title);
        }
    }

    fn name_of(&self, device: &str) -> Option<String> {
        let mut peers = Peer::all(self.status.as_ref()?);
        let peer = peers.find(|peer| peer.id() == device)?;
        Some(peer.name().to_owned())
    }

    /// The device that asks to join: its key, its name and its role.
    fn review(&self) -> Option<(&str, &str, &str)> {
        let manager = self.status.as_ref()?.manager.as_ref()?;
        match manager.invite.as_ref()? {
            DeviceInvitation::Review {
                device, name, role, ..
            } => Some((device, name, role)),
            _ => None,
        }
    }

    /// The last press changed nothing, so nothing says that a device is gone.
    fn failed_with(&mut self, error: String) {
        self.error = Some(error);
        if matches!(self.ask, Some(Ask::Removed(..))) {
            self.ask = None;
        }
    }

    pub(crate) fn receive(&mut self, state: DeviceSetup) {
        // Follow the host's name until someone edits the joining computer's field.
        let previous = self.status.as_ref().map(computer_name).unwrap_or_default();
        if self.name == previous {
            self.name = computer_name(&state).into();
        }
        let invite = state.manager.as_ref().map(|manager| &manager.invite);
        if !matches!(invite, Some(Some(DeviceInvitation::Share { .. }))) {
            self.qr = invitation::InvitationQr::default();
        }
        let mut joined = None;
        // The approved device is there, or its invitation ran out.
        if matches!(invite, Some(None))
            && !state.busy
            && let Some(joins) = self.joins.take()
            && Peer::all(&state).any(|peer| peer.id() == joins.device)
        {
            // The page shows a new computer. After a phone it stays on this
            // one, where someone says what the phone may do.
            joined = (!joins.phone).then(|| joins.device.clone());
            let mut name = joins.name;
            if let Some(adding) = &mut self.adding
                && adding.phone == joins.phone
                && self.renames
                && let Some(nickname) = &adding.name
            {
                name.clone_from(nickname);
                adding.joined = Some(joins.device);
            } else {
                self.adding = None;
            }
            self.ask = Some(Ask::Paired(name, joins.phone));
        }
        // An invitation that went away without a device ends the wish.
        if let Some(adding) = &mut self.adding {
            match invite {
                Some(Some(_)) => adding.invited = true,
                Some(None) if adding.invited && adding.joined.is_none() && !state.busy => {
                    self.adding = None;
                }
                _ => {}
            }
        }
        // The page turns to a device that answers an invitation.
        let before = self.status.as_ref().and_then(joiner_of);
        let joiner = joiner_of(&state);
        if let Some(joiner) = joiner
            && before != Some(joiner)
        {
            self.chosen = Some(joiner.to_owned());
        }
        let known = |id: &String| {
            joiner == Some(id.as_str()) || Peer::all(&state).any(|peer| peer.id() == id)
        };
        // Once the request is answered the page is back at this computer.
        let answered = before.filter(|_| joiner.is_none());
        self.chosen = self
            .chosen
            .take()
            .filter(|chosen| Some(chosen.as_str()) != answered)
            .filter(known);
        self.chosen = joined.or(self.chosen.take());
        self.guest = self.guest.take().filter(known);
        let gone = match &self.ask {
            Some(Ask::Remove(device) | Ask::Right(device, _)) => !known(device),
            _ => false,
        };
        if gone {
            self.ask = None;
        }
        self.status = Some(state);
    }

    /// The person who is signed in, or the way to sign in. `leaves` says
    /// that the host can sign out, and `pro` that the account has Pro.
    pub fn person<'a, K: Clone + 'a>(
        &'a mut self,
        leaves: bool,
        pro: bool,
        wrap: impl Fn(Press) -> K + Copy,
    ) -> Block<'a, K> {
        let problem = self.error.clone().map(Line::Problem);
        let busy = self.busy();
        let block = Block::default();
        let Some(status) = &self.status else {
            return match problem {
                Some(problem) => block.line(problem),
                None => block.line(Line::Small("Reading the account…".into())),
            };
        };
        let account = Row::new("Togle account").mark(Mark::Symbol(Symbol::Person));
        if !status.available {
            let words = "This build of Togle can’t sign in or connect devices.";
            return block.line(account.note(words));
        }
        if let Some(email) = &status.email {
            let face = Mark::Face(initials(email), face_of(email));
            let row = Row::new(email.clone()).mark(face).note("Togle account");
            let row = if !leaves || busy {
                row
            } else if self.ask == Some(Ask::SignOut) {
                row.end(End::Group(vec![
                    End::Button(Button::new(Look::Plain, "Cancel", wrap(Press::Ask(None)))),
                    End::Button(Button::new(
                        Look::Soft,
                        "Sign out of device group",
                        wrap(Press::SignOut),
                    )),
                ]))
            } else {
                let ask = wrap(Press::Ask(Some(Ask::SignOut)));
                row.button(Button::new(Look::Text, "Sign out", ask))
            };
            let block = block.line(row).lines(problem);
            return if leaves {
                // Without a plan or a group nothing here needs the account.
                let words = if status.membership_saved || pro {
                    "Signing out stops remote access. Local work stays here."
                } else {
                    "Your sessions, schedules and history work without signing in."
                };
                block.line(Line::Small(words.into()))
            } else {
                block
            };
        }
        let note = if status.membership_saved {
            "Signed out. Remote access is paused until you sign in."
        } else {
            "Your sessions, schedules and history work without signing in."
        };
        let mut block = block.line(account.note(note)).lines(problem);
        if busy {
            return block.line(Line::Small("Working on device setup…".into()));
        }
        block = block.lines(kept_elsewhere(status).map(Line::Small));
        if let Some(notice) = &status.notice {
            block = block.line(Line::Small(notice.clone()));
        }
        let ready = !self.email.trim().is_empty();
        let send = Button::new(Look::Soft, "Send sign-in code", wrap(Press::SendCode));
        let email = Field::new(EMAIL, &mut self.email).hint("you@company.com");
        let email = email.enter((ready && !self.code_sent).then(|| wrap(Press::SendCode)));
        let mut lines = vec![Line::Field(email)];
        let mut buttons = vec![send.when(ready)];
        if self.code_sent {
            let filled = ready && !self.code.trim().is_empty();
            let code = Field::new(CODE, &mut self.code).secret().start();
            lines.push(Line::Field(code.enter(filled.then(|| wrap(Press::SignIn)))));
            let sign_in = Button::new(Look::Primary, "Sign in", wrap(Press::SignIn));
            buttons.insert(0, sign_in.when(filled));
        }
        lines.push(Line::Buttons(buttons));
        block.line(Line::Review(lines))
    }
}

/// Offer an editable name even when the system could not report one.
fn computer_name(status: &DeviceSetup) -> &str {
    let fallback = if cfg!(windows) {
        "Windows PC"
    } else if cfg!(target_os = "macos") {
        "My Mac"
    } else {
        "My computer"
    };
    status
        .name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(fallback)
}

/// What this computer has from another Togle service, and how to use this one.
fn kept_elsewhere(status: &DeviceSetup) -> Option<String> {
    let words = status.elsewhere?.words("computer");
    let next = if status.email.is_some() {
        START_HERE
    } else {
        USE_THIS_ONE
    };
    Some(format!("{words} {next}"))
}

/// The device that answers an invitation and waits for a yes.
fn joiner_of(status: &DeviceSetup) -> Option<&str> {
    match status.manager.as_ref()?.invite.as_ref()? {
        DeviceInvitation::Review { device, .. } => Some(device),
        _ => None,
    }
}

/// "AM" for "alex.morgan@northstar.example".
fn initials(email: &str) -> String {
    let name = email.split('@').next().unwrap_or_default();
    let parts = name.split(['.', '-', '_', '+']);
    let letters = parts.filter_map(|part| part.chars().next());
    letters.take(2).flat_map(char::to_uppercase).collect()
}

#[cfg(test)]
mod tests;
