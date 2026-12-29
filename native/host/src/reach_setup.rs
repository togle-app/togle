mod access;
mod broker;
mod directory;
mod drafts;
mod files;
pub(crate) mod folders;
mod links;
mod manager;
mod pace;
mod paired_geni;
mod plan;
mod reads;
mod reports;
pub(crate) mod sharing;
mod sign_out;
pub(crate) mod standing;
mod terminal;
pub(crate) mod vault;
pub(crate) use access::{Permission, TaskAccess};
pub(crate) use broker::{Answers, Broker, News, Room, Service, shares, shares_everything};
pub(crate) use links::Links;
pub(crate) use paired_geni::{Assistant, PairedGeni};
#[cfg(feature = "geni-api")]
pub(crate) use reads::goals::{Computer as GoalComputer, GoalRead};
pub use reports::event_key as shared_calendar_event_key;
#[cfg(feature = "voice")]
pub(crate) use reports::mark_live;
#[cfg(feature = "geni-api")]
pub(crate) use reports::shared_schedules;
#[cfg(any(feature = "geni-api", test))]
pub(crate) use reports::shared_tasks;
pub(crate) use reports::{
    Caller, Control, GroupDecision, Peer, Shared, ViewGrant, authorize as authorize_group,
    change_task, in_scope, project_report, project_request_id, read_id, redacted, response,
    scope_sessions, shared_schedule,
};
pub(crate) use sharing::SharedFolder;
#[cfg(test)]
pub(crate) use terminal::while_writing;
pub(crate) use terminal::{
    PaneEdit, ShellQuestion, TerminalAccess, Terminals, Unsent, View, Written, pane_key,
};

use anyhow::{Context, Result, anyhow, ensure};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_native_reach::{
    Account, AccountRefused, AccountSession, DeviceKind, GroupDraft, Identity, Invitation,
    JoinExchange, JoinProgress, JoinedDevice, NoAnswer, RelayEndpoint, Waker,
};
use togle_session::account_plan::{PlanRequest, PlanState};
use togle_session::{
    DeviceSetup, Elsewhere, ManageDevices, PairedHost, PairedPhone, SecretText, WorkspaceView,
};
use vault::{Record, Vault};

/// A device whose membership no longer opens. Nothing renews it from afar.
const PAIR_AGAIN: &str = "This device needs to pair again. On the managing computer, remove it if it’s still listed, choose Add device, then use the new invitation here.";

struct Connection {
    account_origin: String,
    public_key: String,
    relay: String,
}

impl Connection {
    fn configured() -> Option<Self> {
        #[cfg(debug_assertions)]
        let packaged = option_env!("TOGLE_NATIVE_PACKAGED_DEV_SERVICES");
        #[cfg(not(debug_assertions))]
        let packaged = None;
        Self::from_settings(
            [
                "TOGLE_NATIVE_ACCOUNT_URL",
                "TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY",
                "TOGLE_NATIVE_RELAY_URL",
            ]
            .map(std::env::var_os),
            packaged,
        )
    }

    // A partial runtime override must never mix two accounts or relays.
    fn from_settings(
        runtime: [Option<std::ffi::OsString>; 3],
        packaged: Option<&str>,
    ) -> Option<Self> {
        let [account_origin, public_key, relay] = match runtime {
            [None, None, None] => serde_json::from_str::<[String; 3]>(packaged?).ok()?,
            [Some(url), Some(key), Some(relay)] => [
                url.into_string().ok()?,
                key.into_string().ok()?,
                relay.into_string().ok()?,
            ],
            _ => return None,
        };
        if [&account_origin, &public_key, &relay]
            .iter()
            .any(|value| value.trim().is_empty())
        {
            return None;
        }
        Some(Self {
            account_origin,
            public_key,
            relay,
        })
    }

    fn scope(&self) -> String {
        format!(
            "native-dev|{}|{}",
            self.account_origin.trim_end_matches('/'),
            self.relay
        )
    }

    fn service(&self) -> togle_native_reach::Service {
        togle_native_reach::Service::new(&self.scope(), &self.account_origin)
    }
}

#[test]
fn portable_dev_services_are_all_or_nothing() {
    let bundled =
        Some(r#"["http://127.0.0.1:55431","sb_publishable_fixture","ws://127.0.0.1:18787/v1"]"#);
    let empty = || [None, None, None];
    assert!(Connection::from_settings(empty(), None).is_none());
    assert!(Connection::from_settings(empty(), Some("[]")).is_none());
    let known = Connection::from_settings(empty(), bundled).unwrap();
    assert_eq!(known.public_key, "sb_publishable_fixture");
    let mut runtime = [Some("http://127.0.0.1:1234".into()), None, None];
    assert!(Connection::from_settings(runtime.clone(), bundled).is_none());
    runtime[1] = Some("sb_publishable_override".into());
    runtime[2] = Some("ws://127.0.0.1:5678/v1".into());
    let connection = Connection::from_settings(runtime, bundled).unwrap();
    assert_eq!(connection.public_key, "sb_publishable_override");
    assert_eq!(
        connection.scope(),
        "native-dev|http://127.0.0.1:1234|ws://127.0.0.1:5678/v1"
    );
}

pub enum Operation {
    SendCode(String),
    Verify {
        email: String,
        code: SecretText,
    },
    SignOut,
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

/// How long a refusal counts when no later attempt reaches the relay.
const REFUSED: Duration = Duration::from_secs(60);

/// Ends the wait of the device connection. There is something to send.
#[derive(Clone, Default)]
pub(crate) struct Signal(Arc<Called>);

#[derive(Default)]
struct Called {
    /// Do not switch projects in the middle of serving a remote request.
    serving: Mutex<()>,
    connection: Mutex<Option<Waker>>,
    screens: AtomicBool,
    left: AtomicBool,
    /// The relay turned the account away the last time, and when.
    refused: Mutex<Option<(AccountRefused, Instant)>>,
    /// The devices of the group that the relay reaches. Nothing without a
    /// connection.
    present: Mutex<Option<BTreeSet<String>>>,
}

impl Signal {
    pub fn raise(&self) {
        if let Some(waker) = &*self.0.connection.lock().unwrap() {
            waker.wake();
        }
    }

    /// A terminal that a paired device follows is not the same any more.
    pub fn changed(&self) {
        self.0.screens.store(true, Ordering::Release);
        self.raise();
    }

    fn take_changed(&self) -> bool {
        self.0.screens.swap(false, Ordering::AcqRel)
    }

    fn attach(&self, connection: Option<Waker>) {
        if connection.is_none() {
            *self.0.present.lock().unwrap() = None;
        }
        *self.0.connection.lock().unwrap() = connection;
    }

    fn connected(&self) -> bool {
        self.0.connection.lock().unwrap().is_some()
    }

    fn refuse(&self, refused: Option<AccountRefused>) {
        *self.0.refused.lock().unwrap() = refused.map(|why| (why, Instant::now()));
    }

    /// An attempt ended without a word of the relay about the account. What it
    /// said before counts a while longer, since the first group asks only once
    /// and the person still reads why that failed.
    fn unheard(&self) {
        let mut refused = self.0.refused.lock().unwrap();
        refused.take_if(|(_, at)| at.elapsed() >= REFUSED);
    }

    /// Drops this refusal, unless a newer one came.
    fn forgive(&self, why: Option<AccountRefused>) {
        let mut refused = self.0.refused.lock().unwrap();
        refused.take_if(|(last, _)| Some(*last) == why);
    }

    fn refused(&self) -> Option<AccountRefused> {
        self.0.refused.lock().unwrap().map(|(why, _)| why)
    }

    /// The person left the account. The connection ends.
    fn leave(&self) {
        self.refuse(None);
        self.0.left.store(true, Ordering::Release);
        self.raise();
    }

    fn take_left(&self) -> bool {
        self.0.left.swap(false, Ordering::AcqRel)
    }

    fn meet(&self, devices: BTreeSet<String>) {
        *self.0.present.lock().unwrap() = Some(devices);
    }

    /// Whether a device is online, as long as this computer is.
    fn present(&self, device: &str) -> Option<bool> {
        let present = self.0.present.lock().unwrap();
        present.as_ref().map(|devices| devices.contains(device))
    }
}

pub struct Setup {
    signal: Signal,
    root: PathBuf,
    worker: Option<Receiver<Result<String>>>,
    notice: Option<String>,
    pub access: access::Access,
    pub links: Arc<Links>,
    pub manager: Arc<Mutex<manager::Manager>>,
    plans: plan::Plans,
    directory: directory::Directory,
}

pub(crate) fn schedule_creation_available() -> bool {
    cfg!(feature = "geni-api")
}

/// A server can answer an authorized phone. It remains unable to initiate
/// reads on other hosts, create a group or act as a managing computer.
fn service_host(role: DeviceKind) -> bool {
    role == if std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some() {
        DeviceKind::Server
    } else {
        DeviceKind::Computer
    }
}

impl Setup {
    pub fn new(root: PathBuf) -> Self {
        let signal = Signal::default();
        Self {
            access: access::Access::new(&root),
            links: Arc::new(Links::new(&root, signal.clone())),
            signal,
            root,
            worker: None,
            notice: None,
            manager: Arc::default(),
            plans: plan::Plans::default(),
            directory: directory::Directory::default(),
        }
    }

    pub fn reads(&self) -> MutexGuard<'_, reads::Reads> {
        self.links.reads()
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn mail_origin(&self) -> Result<String> {
        let (identity, group, now) = self.membership()?;
        let device = identity.public_keys().device;
        let local = group
            .roster
            .trusted(&device, now)
            .context("No active local pairing")?;
        crate::geni::account::digest((
            "agent-mail",
            group.relay_pass.account_id(),
            &group.roster.owner().device,
            &device,
            local.membership(),
        ))
    }

    fn membership(&self) -> Result<(Identity, JoinedDevice, u64)> {
        self.links.membership()
    }

    /// The terminals of this host that paired devices show.
    pub(crate) fn terminals(&self) -> Terminals {
        Terminals::new(&self.signal)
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
        if self.worker.is_none() {
            self.access.replacing(false);
        }
        self.worker.is_some() || self.manager.lock().unwrap().applying()
    }

    /// The plan of the account and its place on the waitlist.
    pub fn plan(&self, request: PlanRequest) -> Result<PlanState> {
        match Connection::configured() {
            Some(connection) => self.plan_at(connection, request),
            None => Ok(PlanState::default()),
        }
    }

    fn plan_at(&self, connection: Connection, request: PlanRequest) -> Result<PlanState> {
        let account = Account::new(&connection.account_origin, &connection.public_key)?;
        let vault = Vault::of(&self.root, &connection.service())?;
        let Some(session) = saved_session(&vault, &account)? else {
            self.plans.forget();
            return Ok(PlanState::default());
        };
        let (user, signal) = (session.user(), &self.signal);
        self.plans
            .answer(&self.root, connection, user, request, signal)
    }

    pub fn status(&mut self) -> Result<DeviceSetup> {
        self.setup_for_picker(false)
    }

    pub(crate) fn setup_for_picker(&mut self, picking: bool) -> Result<DeviceSetup> {
        let Some(connection) = Connection::configured() else {
            self.directory = Default::default();
            return Ok(DeviceSetup {
                name: crate::computer::name(),
                ..Default::default()
            });
        };
        let mut status = self.status_at(&connection)?;
        if !status.headless
            && let (Some(email), Some(name)) = (&status.email, &status.name)
        {
            status.account_devices = self
                .directory
                .update(&self.root, connection, email, name, picking);
            status.account_directory = Some(self.directory.state);
        } else {
            self.directory = Default::default();
        }
        Ok(status)
    }

    fn status_at(&mut self, connection: &Connection) -> Result<DeviceSetup> {
        let busy = self.busy();
        let account = Account::new(&connection.account_origin, &connection.public_key)?;
        let vault = Vault::of(&self.root, &connection.service())?;
        let email = saved_session(&vault, &account)?.map(|session| session.email().to_owned());
        // Use the same default in the directory, the form and the invitation reply.
        let mut name = crate::computer::name().map(|name| {
            name.chars()
                .take(togle_session::DEVICE_NAME)
                .collect::<String>()
                .trim()
                .to_owned()
        });
        let mut notice = self.notice.clone();
        if email.is_none() && notice.is_none() && vault.read(Record::Account)?.is_some() {
            notice = Some(NoAnswer::SignIn.to_string());
        }
        let mut phones = Vec::new();
        let mut hosts = Vec::new();
        let mut paired = false;
        let mut manages = false;
        let mut server_recipients = Vec::new();
        let folder = broker::shared_folder();
        let mut device_sharing = std::collections::BTreeMap::new();
        let saved_membership = vault.read(Record::Membership)?;
        let elsewhere = match &saved_membership {
            Some(_) => None,
            None if vault.elsewhere(Record::Membership)? => Some(Elsewhere::Pairing),
            None if email.is_none() && vault.elsewhere(Record::Account)? => Some(Elsewhere::SignIn),
            None => None,
        };
        if let Some(data) = &saved_membership {
            let at = now()?;
            match JoinedDevice::restore(data, &connection.scope(), at) {
                Ok((identity, members)) => {
                    paired = true;
                    let this_device = identity.public_keys().device;
                    let names = members.roster.display_names(at);
                    if let Some(pass) = members.roster.trusted(&this_device, at) {
                        name = Some(names.display(&this_device, &pass.name).to_owned());
                    }
                    manages = this_device == members.roster.owner().device;
                    let headless = std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some();
                    if manages && !headless {
                        server_recipients = members
                            .roster
                            .devices(at)
                            .filter_map(|pass| {
                                let mut r = access::recipient(&members.roster, pass)?;
                                r.name = names.display(&r.device, &r.name).to_owned();
                                Some(r)
                            })
                            .collect();
                        server_recipients.sort_by_key(|recipient| recipient.phone);
                    }
                    let local_computer = members
                        .roster
                        .trusted(&this_device, at)
                        .filter(|pass| cfg!(feature = "geni-api") && service_host(pass.role));
                    let project_reader = members
                        .roster
                        .trusted(&this_device, at)
                        .filter(|pass| !headless && pass.role == DeviceKind::Computer);
                    for member in members.roster.devices(at).filter(|pass| {
                        pass.keys.device != this_device
                            && (pass.role == DeviceKind::Computer
                                || !headless && pass.role == DeviceKind::Server)
                    }) {
                        let scope = SharedFolder::for_peer(&members.roster, member);
                        if member.role == DeviceKind::Computer {
                            device_sharing.insert(
                                member.keys.device.clone(),
                                scope.as_ref().map(SharedFolder::choice).unwrap_or_default(),
                            );
                        }
                        let folder = scope.as_deref();
                        hosts.push(PairedHost {
                            device: member.keys.device.clone(),
                            name: names.display(&member.keys.device, &member.name).to_owned(),
                            server: member.role == DeviceKind::Server,
                            chat_access: match (member.role, folder.is_some()) {
                                (DeviceKind::Computer, true) => {
                                    Some(self.access.allowed(&members.roster, member)?)
                                }
                                _ => None,
                            },
                            terminal_access: match (member.role, folder.is_some()) {
                                (DeviceKind::Computer, true) => {
                                    Some(self.access.terminal(&members.roster, member)?)
                                }
                                _ => None,
                            },
                            services: match (member.role, &folder) {
                                (DeviceKind::Computer, Some(folder)) => {
                                    let mut shared = |view| {
                                        self.access.project(&members.roster, member, folder, view)
                                    };
                                    Some(togle_session::group_reports::Grants {
                                        inbox: shared(WorkspaceView::Inbox)?,
                                        discussion: shared(WorkspaceView::InboxChat)?,
                                        calendar: shared(WorkspaceView::Calendar)?,
                                        schedule_control: Some(shared(
                                            WorkspaceView::ScheduleControl,
                                        )?),
                                        schedule_creation: if schedule_creation_available()
                                            && local_computer.is_some()
                                        {
                                            Some(shared(WorkspaceView::ScheduleCreation)?)
                                        } else {
                                            None
                                        },
                                        inbox_agents: local_computer
                                            .map(|_| shared(WorkspaceView::InboxAgents))
                                            .transpose()?,
                                        github_agents: local_computer
                                            .map(|_| shared(WorkspaceView::GithubAgents))
                                            .transpose()?,
                                        calendar_agents: local_computer
                                            .map(|_| shared(WorkspaceView::CalendarAgents))
                                            .transpose()?,
                                    })
                                }
                                _ => None,
                            },
                            project_tasks: match (member.role, &folder) {
                                (DeviceKind::Computer, Some(folder)) => Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Tasks,
                                )?),
                                _ => None,
                            },
                            task_changes: match &folder {
                                Some(folder) => self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::TaskChanges,
                                )?,
                                None => false,
                            },
                            agent_usage: match (member.role, &folder) {
                                (DeviceKind::Computer, Some(folder)) => Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::AgentUsage,
                                )?),
                                _ => None,
                            },
                            project_task_scope: project_reader
                                .map(|local| {
                                    drafts::PeerBinding {
                                        account: members.relay_pass.account_id().into(),
                                        owner: members.roster.owner().device.clone(),
                                        local: this_device.clone(),
                                        local_membership: local.membership(),
                                        remote: member.keys.device.clone(),
                                        remote_membership: member.membership(),
                                    }
                                    .project_tasks_scope()
                                })
                                .transpose()?,
                            task_creation: match (member.role, &folder) {
                                (DeviceKind::Computer, Some(folder)) => Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::TaskCreation,
                                )?),
                                _ => None,
                            },
                            group_changes: match (member.role, &folder) {
                                (DeviceKind::Computer, Some(folder)) => Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::GroupChanges,
                                )?),
                                _ => None,
                            },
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
                    for member in members
                        .roster
                        .devices(at)
                        .filter(|pass| pass.role == DeviceKind::Phone)
                    {
                        let scope = SharedFolder::for_peer(&members.roster, member);
                        device_sharing.insert(
                            member.keys.device.clone(),
                            scope.as_ref().map(SharedFolder::choice).unwrap_or_default(),
                        );
                        let rights = if let Some(folder) = scope.as_deref() {
                            self.access
                                .phone(&members.roster, local_computer, member, folder)?
                        } else {
                            PairedPhone {
                                device: member.keys.device.clone(),
                                ..Default::default()
                            }
                        };
                        phones.push(PairedPhone {
                            name: names.display(&member.keys.device, &member.name).to_owned(),
                            online: self.signal.present(&member.keys.device),
                            ..rights
                        });
                    }
                }
                Err(_) => {
                    // It ran out or was taken back. Only a new invitation of
                    // the managing computer brings this device back.
                    notice = Some(PAIR_AGAIN.into());
                }
            }
        }
        let manager = self.manager.lock().unwrap();
        if manages && let Some(result) = &manager.notice {
            notice = Some(result.clone());
        }
        Ok(DeviceSetup {
            available: true,
            name,
            headless: std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some(),
            busy,
            email,
            paired,
            membership_saved: saved_membership.is_some(),
            notice,
            phones,
            hosts,
            shared_project: folder.is_some() || device_sharing.values().any(|s| s.folder.is_some()),
            device_sharing: std::env::var_os("TOGLE_NATIVE_HEADLESS")
                .is_none()
                .then_some(device_sharing),
            account_devices: Vec::new(),
            account_directory: None,
            project_sharing: std::env::var_os("TOGLE_NATIVE_HEADLESS")
                .is_none()
                .then(|| togle_session::ProjectSharing {
                    folder: folder.clone(),
                    all_projects: folder.is_some() && shares_everything(),
                }),
            all_projects: folder.is_some() && shares_everything(),
            manager: manages.then(|| manager.status.clone()),
            server_recipients,
            elsewhere,
        })
    }

    pub fn manage(&self, request: ManageDevices) -> Result<()> {
        // A computer in no group keeps its new name itself.
        if let ManageDevices::Rename { device: None, name } = &request
            && (Connection::configured().is_none()
                || vault::open(&self.root)?.read(Record::Membership)?.is_none())
        {
            if let Some(problem) = togle_session::device_name_problem(name, []) {
                anyhow::bail!(problem);
            }
            return crate::computer::rename(name.trim());
        }
        let mut manager = self.manager.lock().unwrap();
        // Taking a device back or naming it needs no relay, which may refuse
        // the account. A new connection waits for this lock and reads the
        // group again.
        if !manager.status.online
            && let ManageDevices::Remove { .. } | ManageDevices::Rename { .. } = &request
        {
            ensure!(
                self.signal.refused() != Some(AccountRefused::GroupChanged),
                "Another computer manages this group now. Make this change there."
            );
            let connection = Connection::configured().context("Pair this computer first")?;
            let vault = Vault::of(&self.root, &connection.service())?;
            let scope = connection.scope();
            match &request {
                ManageDevices::Rename { device, name } => {
                    manager::rename_offline(&vault, &scope, device.as_deref(), name, now()?)?;
                }
                ManageDevices::Remove { device } => {
                    manager::remove_offline(&vault, &scope, device, now()?)?;
                    manager.notice = Some("Device removed".into());
                }
                _ => {}
            }
            return Ok(());
        }
        manager.queue(request)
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
        let vault = Vault::of(&self.root, &connection.service())?;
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
        let (_, joined, at) = self.membership()?;
        ensure!(
            SharedFolder::for_device(&joined.roster, device, at).is_some(),
            "This host has no shared folder"
        );
        self.access
            .set(&joined.roster, device, enabled, permission, at)
    }

    pub fn set_project(&mut self, device: &str, view: WorkspaceView, enabled: bool) -> Result<()> {
        ensure!(
            !enabled || view != WorkspaceView::ScheduleCreation || schedule_creation_available(),
            "This host cannot offer schedule creation."
        );
        let (identity, joined, at) = self.membership()?;
        let folder = SharedFolder::for_device(&joined.roster, device, at)
            .context("This host has no shared folder")?
            .folder;
        if enabled
            && matches!(
                view,
                WorkspaceView::InboxAgents
                    | WorkspaceView::GithubAgents
                    | WorkspaceView::CalendarAgents
            )
        {
            ensure!(
                cfg!(feature = "geni-api")
                    && joined
                        .roster
                        .trusted(&identity.public_keys().device, at)
                        .is_some_and(|host| service_host(host.role)),
                "Service setup is unavailable on this host"
            );
        }
        self.access
            .set_project(&joined.roster, device, folder, view, enabled, at)
    }

    #[cfg(feature = "geni-api")]
    pub fn current_worker_grant(
        &mut self,
        folder: &Path,
        device: &str,
        service: togle_session::Service,
    ) -> Result<Option<String>> {
        if !sharing::may_share(device, folder) {
            return Ok(None);
        }
        let (identity, joined, at) = self.membership()?;
        let Some(pass) = joined.roster.trusted(device, at) else {
            return Ok(None);
        };
        if SharedFolder::for_peer(&joined.roster, pass).as_deref() != Some(folder) {
            return Ok(None);
        }
        if !joined
            .roster
            .trusted(&identity.public_keys().device, at)
            .is_some_and(|host| service_host(host.role))
        {
            return Ok(None);
        }
        self.access
            .worker_epoch(&joined.roster, pass, folder, service)
    }

    #[cfg(feature = "geni-api")]
    pub fn current_schedule_grant(
        &mut self,
        folder: &Path,
        device: &str,
    ) -> Result<Option<String>> {
        if !schedule_creation_available() {
            return Ok(None);
        }
        if !sharing::may_share(device, folder) {
            return Ok(None);
        }
        let (identity, joined, at) = self.membership()?;
        let Some(phone) = joined.roster.trusted(device, at) else {
            return Ok(None);
        };
        if SharedFolder::for_peer(&joined.roster, phone).as_deref() != Some(folder) {
            return Ok(None);
        }
        if !joined
            .roster
            .trusted(&identity.public_keys().device, at)
            .is_some_and(|host| service_host(host.role))
        {
            return Ok(None);
        }
        self.access.creation_grant(&joined.roster, phone, folder)
    }

    pub fn current_checks(&mut self, folder: &Path, device: &str) -> Result<Option<String>> {
        if !cfg!(feature = "geni-api") {
            return Ok(None);
        }
        if !sharing::may_share(device, folder) {
            return Ok(None);
        }
        let (identity, joined, at) = self.membership()?;
        let Some(phone) = joined.roster.trusted(device, at) else {
            return Ok(None);
        };
        if SharedFolder::for_peer(&joined.roster, phone).as_deref() != Some(folder) {
            return Ok(None);
        }
        let Some(host) = joined
            .roster
            .trusted(&identity.public_keys().device, at)
            .filter(|host| service_host(host.role))
        else {
            return Ok(None);
        };
        self.access
            .checks_epoch(&joined.roster, host, phone, folder)
    }

    pub fn set_checks(&mut self, device: &str, enabled: bool) -> Result<()> {
        if !enabled {
            return self.access.revoke_checks(device);
        }
        ensure!(
            cfg!(feature = "geni-api"),
            "This host cannot share automatic tasks."
        );
        let (identity, joined, at) = self.membership()?;
        let folder = SharedFolder::for_device(&joined.roster, device, at)
            .context("Share a project first.")?
            .folder;
        let host = joined
            .roster
            .trusted(&identity.public_keys().device, at)
            .filter(|host| service_host(host.role))
            .context("Pair this computer or VPS first.")?;
        let phone = joined
            .roster
            .trusted(device, at)
            .context("Pair this phone first.")?;
        self.access
            .allow_checks(&joined.roster, host, phone, &folder)
    }

    pub fn set_geni_history(&mut self, device: &str, enabled: bool) -> Result<()> {
        ensure!(
            cfg!(feature = "geni-api"),
            "This host cannot share Ask Geni."
        );
        let (identity, joined, at) = self.membership()?;
        let folder = SharedFolder::for_device(&joined.roster, device, at)
            .context("This host has no shared folder")?
            .folder;
        let host = joined
            .roster
            .trusted(&identity.public_keys().device, at)
            .filter(|host| service_host(host.role))
            .context("Pair this computer or VPS first.")?;
        let phone = joined
            .roster
            .trusted(device, at)
            .context("Pair this phone first")?;
        self.access
            .set_history(&joined.roster, host, phone, &folder, enabled)
    }

    pub fn set_geni(&mut self, device: &str, enabled: bool) -> Result<()> {
        ensure!(
            cfg!(feature = "geni-api"),
            "This host cannot share Ask Geni."
        );
        let (identity, joined, at) = self.membership()?;
        let folder = SharedFolder::for_device(&joined.roster, device, at)
            .context("This host has no shared folder")?
            .folder;
        let host = joined
            .roster
            .trusted(&identity.public_keys().device, at)
            .filter(|host| service_host(host.role))
            .context("Pair this computer or VPS first.")?;
        self.access
            .set_geni(&joined.roster, host, device, &folder, enabled, at)
    }

    pub fn geni_epoch(&mut self, folder: &Path, peer: &Peer<'_>) -> Result<Option<String>> {
        if !cfg!(feature = "geni-api") || peer.pass.role != DeviceKind::Phone {
            return Ok(None);
        }
        let (identity, joined, _) = self.membership()?;
        if joined.roster.owner() != peer.book.owner() {
            return Ok(None);
        }
        let local = identity.public_keys().device;
        let Some(host) = peer
            .book
            .trusted(&local, peer.now)
            .filter(|host| service_host(host.role))
        else {
            return Ok(None);
        };
        self.access.geni_epoch(peer.book, host, peer.pass, folder)
    }

    /// What this phone may do here, for its own page about the devices. It is
    /// only shown there. Every request asks for its right again.
    pub fn phone_rights(&mut self, folder: &Path, peer: &Peer<'_>) -> Result<PairedPhone> {
        ensure!(peer.pass.role == DeviceKind::Phone, "This is not a phone");
        let (identity, joined, _) = self.membership()?;
        ensure!(
            joined.roster.owner() == peer.book.owner(),
            "This phone belongs to another group"
        );
        let host = peer
            .book
            .trusted(&identity.public_keys().device, peer.now)
            .filter(|host| cfg!(feature = "geni-api") && service_host(host.role));
        let names = peer.book.display_names(peer.now);
        let device = &peer.pass.keys.device;
        Ok(PairedPhone {
            name: names.display(device, &peer.pass.name).to_owned(),
            ..self.access.phone(peer.book, host, peer.pass, folder)?
        })
    }

    /// A paired phone as it is right now. Its question goes on while the
    /// phone itself is not connected, so every step asks again.
    #[cfg(feature = "geni-api")]
    pub(crate) fn with_phone<T>(
        &mut self,
        device: &str,
        run: impl FnOnce(&mut Self, &Peer<'_>) -> Result<T>,
    ) -> Result<T> {
        let (_, joined, now) = self.membership()?;
        let pass = joined
            .roster
            .trusted(device, now)
            .filter(|pass| pass.role == DeviceKind::Phone)
            .context("The phone is no longer paired.")?;
        let peer = Peer {
            book: &joined.roster,
            pass,
            now,
            connection: "",
        };
        run(self, &peer)
    }

    /// Whether a paired device may write to agents here at this moment. An
    /// error says that nobody can tell now.
    #[cfg(feature = "geni-api")]
    pub(crate) fn writes(&mut self, device: &str, joined: Option<u64>) -> Result<bool> {
        self.standing()?.writes(&mut self.access, device, joined)
    }

    pub fn run(&mut self, operation: Operation) -> Result<()> {
        ensure!(!self.busy(), "Finish the current device setup first");
        let connection = Connection::configured()
            .context("This build of Togle can’t sign in or connect devices")?;
        let root = self.root.clone();
        let signal = self.signal.clone();
        let replacing = matches!(&operation, Operation::Join { replace: true, .. });
        let (tx, rx) = sync_channel(1);
        std::thread::Builder::new()
            .name("togle-device-setup".into())
            .spawn(move || {
                let result = execute(&root, connection, operation, &signal);
                let _ = tx.send(result);
            })?;
        self.access.replacing(replacing);
        self.worker = Some(rx);
        self.notice = None;
        Ok(())
    }
}

fn execute(
    root: &std::path::Path,
    connection: Connection,
    operation: Operation,
    signal: &Signal,
) -> Result<String> {
    let account = Account::new(&connection.account_origin, &connection.public_key)?;
    let vault = Vault::of(root, &connection.service())?;
    match operation {
        Operation::SendCode(email) => {
            account.send_code(email.trim())?;
            Ok(togle_session::server_setup::SENT_NOTICE.into())
        }
        Operation::Verify { email, code } => {
            let group = current_group(&vault, &connection)?;
            ensure!(
                group.is_none() || saved_session(&vault, &account)?.is_none(),
                "This device already belongs to a group"
            );
            let session = account.verify(email.trim(), code.0.trim(), now()?)?;
            // The devices of the group know this computer by its account.
            if group.is_some_and(|owner| owner != session.user()) {
                let _ = account.sign_out(&session);
                anyhow::bail!("Sign in with the account that paired this computer");
            }
            let _one = SIGN_IN.lock().unwrap_or_else(|error| error.into_inner());
            vault.save(Record::Account, &session.store_payload()?)?;
            RENEWALS.fetch_add(1, Ordering::AcqRel);
            signal.refuse(None);
            Ok("Signed in to your Togle account".into())
        }
        Operation::SignOut => sign_out::run(&vault, &account, signal),
        Operation::Join {
            invitation,
            name,
            replace,
        } => join(&vault, &account, connection, invitation, &name, replace),
        Operation::Create(name) => start_group(&vault, &account, connection, &name, None, signal),
        Operation::Recover { name, key } => {
            start_group(&vault, &account, connection, &name, Some(key), signal)
        }
    }
}

/// One change of the saved sign-in at a time. The account service takes each
/// refresh token once, and a renewed sign-in must not undo a sign-out.
static SIGN_IN: Mutex<()> = Mutex::new(());

/// How often this host renewed the sign-in. What the account includes is asked
/// again after each.
static RENEWALS: AtomicU64 = AtomicU64::new(0);

fn renewals() -> u64 {
    RENEWALS.load(Ordering::Acquire)
}

/// Who is signed in. A sign-in that this account service can't use counts as
/// none, so the person can sign in again.
fn saved_session(vault: &Vault, account: &Account) -> Result<Option<AccountSession>> {
    let saved = vault.read(Record::Account)?;
    Ok(saved.and_then(|data| account.restore(&data).ok()))
}

/// The saved sign-in, renewed when it ran out.
fn signed_in(vault: &Vault, account: &Account, at: u64) -> Result<AccountSession> {
    let _one = SIGN_IN.lock().unwrap_or_else(|error| error.into_inner());
    let data = vault
        .read(Record::Account)?
        .context("Sign in to your Togle account first")?;
    let session = account.restore(&data)?;
    if session.access(at).is_some() {
        return Ok(session);
    }
    let renewed = account.refresh(&session, at)?.ok_or(NoAnswer::SignIn)?;
    vault.save(Record::Account, &renewed.store_payload()?)?;
    RENEWALS.fetch_add(1, Ordering::AcqRel);
    Ok(renewed)
}

fn start_group(
    vault: &Vault,
    account: &Account,
    connection: Connection,
    name: &str,
    recovery: Option<SecretText>,
    signal: &Signal,
) -> Result<String> {
    ensure!(
        std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
        "Create the group from Togle on your computer"
    );
    ensure!(
        vault.read(Record::Membership)?.is_none(),
        "This device already has pairing records"
    );
    let at = now()?;
    let session = signed_in(vault, account, at)?;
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
    let opened = match &recovery {
        Some(key) => draft.recover(&relay, access, &key.0, at),
        None => draft.create(&relay, access, at),
    };
    if let Err(error) = &opened {
        signal.refuse(error.downcast_ref::<AccountRefused>().copied());
    }
    let (identity, group) = opened?;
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
    let at = now()?;
    let session = signed_in(vault, account, at)?;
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
    let payload = joined.store_payload(&identity, &connection.scope(), now()?)?;
    if replace {
        // Only after verification and before publishing the new identity.
        // Reconnects and failed invitations never reach this boundary.
        access::Access::retire_chat(vault)?;
    }
    vault.save(Record::Membership, &payload)?;
    room.say(&joined.acknowledgement).map_err(|_| {
        anyhow!("Pairing was saved. The invitation closed before the receipt was confirmed.")
    })?;
    Ok("Device paired".into())
}

/// The account that the group of this device belongs to.
fn current_group(vault: &Vault, connection: &Connection) -> Result<Option<String>> {
    let at = now()?;
    let saved = vault.read(Record::Membership)?;
    let group = saved.and_then(|data| JoinedDevice::restore(&data, &connection.scope(), at).ok());
    Ok(group.map(|(_, joined)| joined.relay_pass.account_id().to_owned()))
}

pub(crate) fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
