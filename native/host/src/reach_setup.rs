mod access;
mod broker;
mod manager;
mod reads;
mod reports;
mod terminal;
pub(crate) mod vault;
pub(crate) use access::Permission;
pub(crate) use broker::Broker;
pub(crate) use reports::{Control, Peer, Shared, in_scope, project_report, redacted, response};
pub(crate) use terminal::{TerminalAccess, Terminals};

use anyhow::{Context, Result, anyhow, ensure};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_reach::{
    Account, DeviceKind, GroupDraft, Identity, Invitation, JoinExchange, JoinProgress,
    JoinedDevice, RelayEndpoint,
};
use togle_session::{
    DeviceSetup, ManageDevices, PairedHost, PairedPhone, SecretText, WorkspaceView,
};
use vault::{Record, Vault};

struct Connection {
    account_origin: String,
    public_key: String,
    relay: String,
}

impl Connection {
    fn configured() -> Option<Self> {
        Some(Self {
            account_origin: std::env::var("TOGLE_NATIVE_ACCOUNT_URL").ok()?,
            public_key: std::env::var("TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY").ok()?,
            relay: std::env::var("TOGLE_NATIVE_RELAY_URL").ok()?,
        })
    }

    fn scope(&self) -> String {
        format!(
            "native-dev|{}|{}",
            self.account_origin.trim_end_matches('/'),
            self.relay
        )
    }
}

pub enum Operation {
    SendCode(String),
    Verify {
        email: String,
        code: SecretText,
    },
    Join {
        invitation: SecretText,
        name: String,
        replace: bool,
    },
    Create(String),
    Recover {
        name: String,
        key: SecretText,
    },
}

pub struct Setup {
    root: PathBuf,
    worker: Option<Receiver<Result<String>>>,
    notice: Option<String>,
    pub access: access::Access,
    pub reads: reads::Reads,
    pub manager: Arc<Mutex<manager::Manager>>,
}

impl Setup {
    pub fn new(root: PathBuf) -> Self {
        Self {
            access: access::Access::new(&root),
            reads: reads::Reads::default(),
            root,
            worker: None,
            notice: None,
            manager: Arc::default(),
        }
    }

    pub fn busy(&mut self) -> bool {
        if let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok(reply) => {
                    self.notice = Some(reply.unwrap_or_else(|error| error.to_string()));
                    self.worker = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.notice = Some("Device setup stopped before it finished".into());
                    self.worker = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        self.worker.is_some() || self.manager.lock().unwrap().applying()
    }

    pub fn status(&mut self) -> Result<DeviceSetup> {
        let busy = self.busy();
        let Some(connection) = Connection::configured() else {
            return Ok(DeviceSetup::default());
        };
        let account = Account::new(&connection.account_origin, &connection.public_key)?;
        let vault = Vault::new(&self.root)?;
        let email = vault
            .read(Record::Account)?
            .map(|data| account.restore(&data))
            .transpose()?
            .map(|session| session.email().to_owned());
        let mut notice = self.notice.clone();
        let mut phones = Vec::new();
        let mut hosts = Vec::new();
        let mut paired = false;
        let mut manages = false;
        let folder = broker::shared_folder();
        let saved_membership = vault.read(Record::Membership)?;
        if let Some(data) = &saved_membership {
            let at = now()?;
            match JoinedDevice::restore(data, &connection.scope(), at) {
                Ok((identity, members)) => {
                    paired = true;
                    let this_device = identity.public_keys().device;
                    manages = this_device == members.roster.owner().device;
                    let headless = std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some();
                    for member in members.roster.devices(at).filter(|pass| {
                        pass.keys.device != this_device
                            && (pass.role == DeviceKind::Computer
                                || !headless && pass.role == DeviceKind::Server)
                    }) {
                        hosts.push(PairedHost {
                            device: member.keys.device.clone(),
                            name: member.name.clone(),
                            server: member.role == DeviceKind::Server,
                            can_start_here: match &folder {
                                Some(folder) => self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::AgentSetup,
                                )?,
                                None => false,
                            },
                        });
                    }
                    if let Some(folder) = &folder {
                        for member in members
                            .roster
                            .devices(at)
                            .filter(|pass| pass.role == DeviceKind::Phone)
                        {
                            phones.push(PairedPhone {
                                device: member.keys.device.clone(),
                                name: member.name.clone(),
                                chat: self.access.allowed(&members.roster, member)?,
                                terminal: self.access.terminal(&members.roster, member)?,
                                yolo: self.access.yolo(&members.roster, member)?,
                                project_tasks: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Tasks,
                                )?,
                                inbox: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Inbox,
                                )?,
                                calendar: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Calendar,
                                )?,
                                can_start_here: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::AgentSetup,
                                )?,
                            });
                        }
                    }
                }
                Err(_) => {
                    notice =
                        Some("This pairing needs to be renewed by the managing computer.".into());
                }
            }
        }
        let manager = self.manager.lock().unwrap();
        if manages && let Some(result) = &manager.notice {
            notice = Some(result.clone());
        }
        Ok(DeviceSetup {
            available: true,
            busy,
            email,
            paired,
            membership_saved: saved_membership.is_some(),
            notice,
            phones,
            hosts,
            shared_project: folder.is_some(),
            manager: manages.then(|| manager.status.clone()),
        })
    }

    pub fn manage(&self, request: ManageDevices) -> Result<()> {
        self.manager.lock().unwrap().queue(request)
    }

    pub fn inviting(&self) -> bool {
        self.manager.lock().unwrap().status.invite.is_some()
    }

    pub fn recovery_key(&self) -> Result<SecretText> {
        ensure!(
            self.manager.lock().unwrap().status.online,
            "Open Devices on the connected managing computer"
        );
        let connection = Connection::configured().context("Device connections are unavailable")?;
        let vault = Vault::new(&self.root)?;
        let saved = vault
            .read(Record::Membership)?
            .context("This device has no group")?;
        let (identity, group) = JoinedDevice::restore(&saved, &connection.scope(), now()?)?;
        ensure!(
            identity.public_keys() == *group.roster.owner(),
            "Open Devices on the managing computer"
        );
        let value = vault
            .read(Record::GroupDraft)?
            .context("This computer does not hold the recovery key")?;
        let draft =
            GroupDraft::restore(&value, &connection.scope(), group.relay_pass.account_id())?;
        Ok(SecretText(draft.recover_key(&identity)?.to_string()))
    }

    pub fn set_control(
        &mut self,
        device: &str,
        enabled: bool,
        permission: Permission,
    ) -> Result<()> {
        ensure!(
            broker::shared_folder().is_some(),
            "This host has no shared folder"
        );
        let (joined, at) = self.membership()?;
        self.access
            .set(&joined.roster, device, enabled, permission, at)
    }

    pub fn set_project(&mut self, device: &str, view: WorkspaceView, enabled: bool) -> Result<()> {
        let folder = broker::shared_folder().context("This host has no shared folder")?;
        let (joined, at) = self.membership()?;
        self.access
            .set_project(&joined.roster, device, folder, view, enabled, at)
    }

    fn membership(&self) -> Result<(JoinedDevice, u64)> {
        let connection = Connection::configured().context("Device connections are unavailable")?;
        let data = Vault::new(&self.root)?
            .read(Record::Membership)?
            .context("Pair this computer first")?;
        let at = now()?;
        let (_, joined) = JoinedDevice::restore(&data, &connection.scope(), at)?;
        Ok((joined, at))
    }

    pub fn calendar_access(
        &mut self,
        device: &str,
        membership: u64,
        folder: &std::path::Path,
    ) -> Result<bool> {
        let (joined, at) = self.membership()?;
        let Some(pass) = joined
            .roster
            .trusted(device, at)
            .filter(|pass| pass.membership() == membership)
        else {
            return Ok(false);
        };
        self.access
            .project(&joined.roster, pass, folder, WorkspaceView::Calendar)
    }

    pub fn run(&mut self, operation: Operation) -> Result<()> {
        ensure!(!self.busy(), "Finish the current device setup first");
        let connection = Connection::configured()
            .context("The account and relay are unavailable in this Dev host")?;
        let root = self.root.clone();
        let (tx, rx) = sync_channel(1);
        std::thread::Builder::new()
            .name("togle-device-setup".into())
            .spawn(move || {
                let result = execute(&root, connection, operation);
                let _ = tx.send(result);
            })?;
        self.worker = Some(rx);
        self.notice = None;
        Ok(())
    }
}

fn execute(root: &std::path::Path, connection: Connection, operation: Operation) -> Result<String> {
    let account = Account::new(&connection.account_origin, &connection.public_key)?;
    let vault = Vault::new(root)?;
    match operation {
        Operation::SendCode(email) => {
            account.send_code(email.trim())?;
            Ok("Check your email for the Togle sign-in code".into())
        }
        Operation::Verify { email, code } => {
            ensure!(
                !current_group(&vault, &connection)?,
                "This device already belongs to a group"
            );
            let session = account.verify(email.trim(), code.0.trim(), now()?)?;
            vault.save(Record::Account, &session.store_payload()?)?;
            Ok("Signed in to your Togle account".into())
        }
        Operation::Join {
            invitation,
            name,
            replace,
        } => join(&vault, &account, connection, invitation, &name, replace),
        Operation::Create(name) => start_group(&vault, &account, connection, &name, None),
        Operation::Recover { name, key } => {
            start_group(&vault, &account, connection, &name, Some(key))
        }
    }
}

fn start_group(
    vault: &Vault,
    account: &Account,
    connection: Connection,
    name: &str,
    recovery: Option<SecretText>,
) -> Result<String> {
    ensure!(
        std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
        "Create the group from Togle on your computer"
    );
    ensure!(
        vault.read(Record::Membership)?.is_none(),
        "This device already has pairing records"
    );
    let data = vault
        .read(Record::Account)?
        .context("Sign in to your Togle account first")?;
    let mut session = account.restore(&data)?;
    let at = now()?;
    if session.access(at).is_none() {
        session = account
            .refresh(&session, at)?
            .context("Sign in to the Togle account again")?;
        vault.save(Record::Account, &session.store_payload()?)?;
    }
    let scope = connection.scope();
    let draft = match vault.read(Record::GroupDraft)? {
        Some(value) => GroupDraft::restore(&value, &scope, session.user())?,
        None => {
            let draft = GroupDraft::new(&scope, session.user(), name)?;
            vault.save(Record::GroupDraft, &draft.store_payload()?)?;
            draft
        }
    };
    let relay = RelayEndpoint::parse(&connection.relay)?;
    let access = session.access(at).context("The Togle sign-in expired")?;
    let (identity, group) = match &recovery {
        Some(key) => draft.recover(&relay, access, &key.0, at)?,
        None => draft.create(&relay, access, at)?,
    };
    vault.save(
        Record::Membership,
        &group.store_payload(&identity, &scope, at)?,
    )?;
    Ok(if recovery.is_some() {
        "Device group recovered. Invite your devices again."
    } else {
        "Device group created"
    }
    .into())
}

fn join(
    vault: &Vault,
    account: &Account,
    connection: Connection,
    code: SecretText,
    name: &str,
    replace: bool,
) -> Result<String> {
    let previous = vault.read(Record::Membership)?;
    ensure!(
        replace == previous.is_some(),
        if previous.is_some() {
            "Use a replacement invitation for this device's saved group"
        } else {
            "This device does not have an existing device group"
        }
    );
    let data = vault
        .read(Record::Account)?
        .context("Sign in to your Togle account first")?;
    let mut session = account.restore(&data)?;
    let at = now()?;
    if session.access(at).is_none() {
        session = account
            .refresh(&session, at)?
            .context("Sign in to your Togle account again")?;
        vault.save(Record::Account, &session.store_payload()?)?;
    }
    let access = session.access(at).context("The Togle sign-in expired")?;
    let identity = Identity::generate()?;
    let invite = Invitation::parse(&code.0)?;
    let endpoint = RelayEndpoint::parse(&connection.relay)?;
    let kind = if std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some() {
        DeviceKind::Server
    } else {
        DeviceKind::Computer
    };
    let mut room = endpoint.enter_invitation(&identity, &invite, kind, access)?;
    let mut exchange = JoinExchange::new(invite, room.session(), &identity, kind, name, None)?;
    let joined: Box<JoinedDevice> = loop {
        let progress = exchange.receive(&room.receive()?, &identity, now()?)?;
        match progress {
            JoinProgress::Reply(reply) => room.say(&reply)?,
            JoinProgress::Joined(joined) => break joined,
        }
    };
    ensure!(
        joined.relay_pass.account_id() == session.user(),
        "The invitation belongs to another Togle account"
    );
    if let Some(previous) = previous {
        joined.verify_saved_replacement(&previous, &connection.scope(), &endpoint, now()?)?;
    }
    if kind == DeviceKind::Server {
        vault.clear(Record::ServerRegistration)?;
    }
    vault.save(
        Record::Membership,
        &joined.store_payload(&identity, &connection.scope(), now()?)?,
    )?;
    room.say(&joined.acknowledgement).map_err(|_| {
        anyhow!("Pairing was saved. The invitation closed before the receipt was confirmed.")
    })?;
    Ok("Device paired".into())
}

fn current_group(vault: &Vault, connection: &Connection) -> Result<bool> {
    let at = now()?;
    Ok(vault
        .read(Record::Membership)?
        .is_some_and(|data| JoinedDevice::restore(&data, &connection.scope(), at).is_ok()))
}

pub(crate) fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
