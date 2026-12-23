mod access;
mod broker;
mod drafts;
mod files;
pub(crate) mod folders;
mod manager;
mod paired_geni;
mod reads;
mod reports;
mod terminal;
pub(crate) mod vault;
pub(crate) use access::{Permission, TaskAccess};
pub(crate) use broker::{Broker, News, Service, shares, shares_everything};
pub(crate) use paired_geni::{Assistant, PairedGeni};
#[cfg(feature = "geni-api")]
pub(crate) use reads::goals::{Computer as GoalComputer, GoalRead};
pub use reports::event_key as shared_calendar_event_key;
pub(crate) use reports::{
    Caller, Control, GroupDecision, Peer, Shared, ViewGrant, authorize as authorize_group,
    change_task, in_scope, project_report, project_request_id, read_id, redacted, response,
    scope_sessions, shared_schedule, shared_tasks,
};
pub(crate) use terminal::{PaneEdit, TerminalAccess, Terminals, View, pane_key};

use anyhow::{Context, Result, anyhow, ensure};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use togle_native_reach::{
    Account, DeviceKind, GroupDraft, Identity, Invitation, JoinExchange, JoinProgress,
    JoinedDevice, RelayEndpoint, Waker,
};
use togle_session::{
    DeviceSetup, ManageDevices, PairedDraftEdit, PairedDraftReply, PairedDraftRequest, PairedHost,
    PairedPhone, PairedTerminalRequest, Reply, SecretText, WorkspaceView,
};
use vault::{Record, Vault};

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

/// Ends the wait of the device connection. There is something to send.
#[derive(Clone, Default)]
pub(crate) struct Signal(Arc<Called>);

#[derive(Default)]
struct Called {
    connection: Mutex<Option<Waker>>,
    screens: AtomicBool,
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
        *self.0.connection.lock().unwrap() = connection;
    }
}

pub struct Setup {
    signal: Signal,
    root: PathBuf,
    worker: Option<Receiver<Result<String>>>,
    notice: Option<String>,
    pub access: access::Access,
    pub reads: reads::Reads,
    pub manager: Arc<Mutex<manager::Manager>>,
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
            reads: reads::Reads::new(signal.clone()),
            signal,
            root,
            worker: None,
            notice: None,
            manager: Arc::default(),
        }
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
        self.worker.is_some() || self.manager.lock().unwrap().applying()
    }

    pub fn status(&mut self) -> Result<DeviceSetup> {
        let busy = self.busy();
        let Some(connection) = Connection::configured() else {
            return Ok(DeviceSetup {
                name: crate::computer::name(),
                ..Default::default()
            });
        };
        let account = Account::new(&connection.account_origin, &connection.public_key)?;
        let vault = Vault::new(&self.root)?;
        let email = vault
            .read(Record::Account)?
            .map(|data| account.restore(&data))
            .transpose()?
            .map(|session| session.email().to_owned());
        let mut name = crate::computer::name();
        let mut notice = self.notice.clone();
        let mut phones = Vec::new();
        let mut hosts = Vec::new();
        let mut paired = false;
        let mut manages = false;
        let mut server_recipients = Vec::new();
        let folder = broker::shared_folder();
        let saved_membership = vault.read(Record::Membership)?;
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
                    if let Some(folder) = &folder {
                        for member in members
                            .roster
                            .devices(at)
                            .filter(|pass| pass.role == DeviceKind::Phone)
                        {
                            phones.push(PairedPhone {
                                device: member.keys.device.clone(),
                                name: names.display(&member.keys.device, &member.name).to_owned(),
                                chat: self.access.allowed(&members.roster, member)?,
                                terminal: self.access.terminal(&members.roster, member)?,
                                yolo: self.access.yolo(&members.roster, member)?,
                                project_tasks: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Tasks,
                                )?,
                                task_creation: if cfg!(feature = "geni-api") {
                                    Some(self.access.project(
                                        &members.roster,
                                        member,
                                        folder,
                                        WorkspaceView::TaskCreation,
                                    )?)
                                } else {
                                    None
                                },
                                schedule_creation: if schedule_creation_available() {
                                    Some(self.access.project(
                                        &members.roster,
                                        member,
                                        folder,
                                        WorkspaceView::ScheduleCreation,
                                    )?)
                                } else {
                                    None
                                },
                                schedule_control: Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::ScheduleControl,
                                )?),
                                task_changes: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::TaskChanges,
                                )?,
                                inbox: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Inbox,
                                )?,
                                inbox_agents: local_computer
                                    .map(|_| {
                                        self.access.project(
                                            &members.roster,
                                            member,
                                            folder,
                                            WorkspaceView::InboxAgents,
                                        )
                                    })
                                    .transpose()?,
                                github_agents: local_computer
                                    .map(|_| {
                                        self.access.project(
                                            &members.roster,
                                            member,
                                            folder,
                                            WorkspaceView::GithubAgents,
                                        )
                                    })
                                    .transpose()?,
                                calendar_agents: local_computer
                                    .map(|_| {
                                        self.access.project(
                                            &members.roster,
                                            member,
                                            folder,
                                            WorkspaceView::CalendarAgents,
                                        )
                                    })
                                    .transpose()?,
                                inbox_chat: Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::InboxChat,
                                )?),
                                agent_usage: Some(self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::AgentUsage,
                                )?),
                                calendar: self.access.project(
                                    &members.roster,
                                    member,
                                    folder,
                                    WorkspaceView::Calendar,
                                )?,
                                task_checks: match local_computer {
                                    Some(host) => Some(
                                        self.access
                                            .checks_epoch(&members.roster, host, member, folder)?
                                            .is_some(),
                                    ),
                                    None => None,
                                },
                                assistant_history: match local_computer {
                                    Some(host) => match self.access.geni_epoch(
                                        &members.roster,
                                        host,
                                        member,
                                        folder,
                                    )? {
                                        Some(epoch) => Some(
                                            self.access
                                                .history_allowed(&member.keys.device, &epoch)?,
                                        ),
                                        None => None,
                                    },
                                    None => None,
                                },
                                geni: match local_computer {
                                    Some(host) => Some(
                                        self.access
                                            .geni_epoch(&members.roster, host, member, folder)?
                                            .is_some(),
                                    ),
                                    None => None,
                                },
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
            name,
            headless: std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some(),
            busy,
            email,
            paired,
            membership_saved: saved_membership.is_some(),
            notice,
            phones,
            hosts,
            shared_project: folder.is_some(),
            all_projects: folder.is_some() && shares_everything(),
            manager: manages.then(|| manager.status.clone()),
            server_recipients,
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
        let (_, joined, at) = self.membership()?;
        self.access
            .set(&joined.roster, device, enabled, permission, at)
    }

    pub fn set_project(&mut self, device: &str, view: WorkspaceView, enabled: bool) -> Result<()> {
        ensure!(
            !enabled || view != WorkspaceView::ScheduleCreation || schedule_creation_available(),
            "This host cannot offer schedule creation."
        );
        let folder = broker::shared_folder().context("This host has no shared folder")?;
        let (identity, joined, at) = self.membership()?;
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
        if broker::shared_folder().as_deref() != Some(folder) {
            return Ok(None);
        }
        let (identity, joined, at) = self.membership()?;
        let Some(pass) = joined.roster.trusted(device, at) else {
            return Ok(None);
        };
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
        if !schedule_creation_available() || broker::shared_folder().as_deref() != Some(folder) {
            return Ok(None);
        }
        let (identity, joined, at) = self.membership()?;
        let Some(phone) = joined.roster.trusted(device, at) else {
            return Ok(None);
        };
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
        if !cfg!(feature = "geni-api") || broker::shared_folder().as_deref() != Some(folder) {
            return Ok(None);
        }
        let (identity, joined, at) = self.membership()?;
        let Some(phone) = joined.roster.trusted(device, at) else {
            return Ok(None);
        };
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
            "This host cannot share To-do checks."
        );
        let folder = broker::shared_folder().context("Share a project first.")?;
        let (identity, joined, at) = self.membership()?;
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
        let folder = broker::shared_folder().context("This host has no shared folder")?;
        let (identity, joined, at) = self.membership()?;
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
        let folder = broker::shared_folder().context("This host has no shared folder")?;
        let (identity, joined, at) = self.membership()?;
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

    fn membership(&self) -> Result<(Identity, JoinedDevice, u64)> {
        let connection = Connection::configured().context("Device connections are unavailable")?;
        let data = Vault::new(&self.root)?
            .read(Record::Membership)?
            .context("Pair this computer first")?;
        let at = now()?;
        let (identity, joined) = JoinedDevice::restore(&data, &connection.scope(), at)?;
        Ok((identity, joined, at))
    }

    fn paired_peer(&self, host: &str) -> Result<drafts::PeerBinding> {
        ensure!(
            std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
            "Only a desktop can open paired conversations"
        );
        let (identity, joined, at) = self.membership()?;
        let local = identity.public_keys().device;
        let local_pass = joined
            .roster
            .trusted(&local, at)
            .filter(|pass| pass.role == DeviceKind::Computer)
            .context("This computer is no longer paired")?;
        let remote = joined
            .roster
            .trusted(host, at)
            .filter(|pass| matches!(pass.role, DeviceKind::Computer | DeviceKind::Server))
            .context("The other computer is no longer paired")?;
        Ok(drafts::PeerBinding {
            account: joined.relay_pass.account_id().into(),
            owner: joined.roster.owner().device.clone(),
            local,
            local_membership: local_pass.membership(),
            remote: host.into(),
            remote_membership: remote.membership(),
        })
    }

    pub fn start_read(
        &mut self,
        client: u64,
        device: String,
        task: Option<String>,
        include_setup: bool,
        rich_chat: bool,
    ) -> Result<Reply> {
        let binding = (rich_chat && (task.is_some() || include_setup))
            .then(|| self.paired_peer(&device))
            .transpose()?;
        Ok(Reply::DeviceReadTicket(self.reads.start(
            client,
            device,
            task,
            include_setup,
            rich_chat,
            binding,
        )?))
    }

    pub fn start_history(
        &mut self,
        client: u64,
        host: &str,
        window: togle_session::SessionWindow,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        let ticket = self.reads.history(client, binding, window)?;
        Ok(Reply::DeviceReadTicket(ticket))
    }

    pub fn start_earlier_chat(
        &mut self,
        client: u64,
        host: &str,
        task: String,
        before: String,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        let ticket = self.reads.earlier_chat(client, binding, task, before)?;
        Ok(Reply::DeviceReadTicket(ticket))
    }

    pub fn start_message(
        &mut self,
        client: u64,
        host: &str,
        message: togle_session::PairedMessage,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        ensure!(
            !message.link_task || message.conversation.is_some(),
            "Review the agent before creating a task."
        );
        self.reads.message(client, binding, message)
    }

    pub fn start_agent_usage(&mut self, client: u64, host: &str) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        Ok(Reply::DeviceReadTicket(
            self.reads.agent_usage(client, binding)?,
        ))
    }

    pub fn start_service(
        &mut self,
        client: u64,
        host: &str,
        scope: &str,
        request: togle_session::group_reports::Request,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        ensure!(
            binding.project_tasks_scope()? == scope,
            "Pairing changed. Refresh this view before continuing."
        );
        ensure!(request.valid(), "Invalid service request");
        Ok(Reply::DeviceReadTicket(
            self.reads.service(client, binding, request)?,
        ))
    }

    pub fn start_project_tasks(&mut self, client: u64, host: &str) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        Ok(Reply::DeviceReadTicket(
            self.reads.project_tasks(client, binding)?,
        ))
    }

    pub fn start_task_change(
        &mut self,
        client: u64,
        host: &str,
        scope: &str,
        change: togle_session::ProjectTaskChange,
    ) -> Result<Reply> {
        let binding = self.paired_peer(host)?;
        ensure!(
            binding.project_tasks_scope()? == scope,
            "Pairing changed. Reopen Tasks."
        );
        ensure!(change.valid(), "Invalid task change");
        Ok(Reply::DeviceReadTicket(
            self.reads.task_change(client, binding, change)?,
        ))
    }

    pub fn read_result(&mut self, client: u64, ticket: u64) -> Result<Reply> {
        let (mut reply, metadata) = self.reads.result(client, ticket)?;
        if let Reply::PairedTerminal(view) = &reply {
            self.check_terminal_binding(client, view.handle)?;
        }
        if let Some(reads::ReadContext::Workspace(binding)) = &metadata {
            ensure!(
                *binding == self.paired_peer(&binding.remote)?,
                "Pairing changed. Refresh this device to load its shared data."
            );
        }
        if let (Reply::PairedChat(view), Some(reads::ReadContext::Draft(binding, task))) =
            (&mut reply, metadata)
        {
            ensure!(
                binding == self.paired_peer(&binding.remote)?,
                "Pairing changed. Reopen this conversation."
            );
            let Some(conversation) = view.conversation.clone() else {
                return Ok(reply);
            };
            let draft = (|| {
                let runner = view
                    .runner
                    .clone()
                    .context("The paired host did not identify this agent")?;
                let scope = binding.scope(&task, &runner, &conversation)?;
                drafts::reconcile(&self.root, scope, runner, conversation, &view.receipts)
            })();
            match draft {
                Ok(draft) => view.draft = Some(draft),
                Err(error) => {
                    view.can_send = false;
                    view.draft_error = Some(error.to_string());
                }
            }
        }
        Ok(reply)
    }

    pub fn open_terminal(
        &mut self,
        client: u64,
        device: String,
        task: String,
        pane: Option<String>,
        live: bool,
    ) -> Result<Reply> {
        let binding = self.paired_peer(&device)?;
        self.reads.open_terminal(client, binding, task, pane, live)
    }

    pub fn terminal(
        &mut self,
        client: u64,
        handle: u64,
        request: PairedTerminalRequest,
    ) -> Result<Reply> {
        let known = match request {
            PairedTerminalRequest::Close => true,
            // A window asks for these many times in a second. The device
            // connection checks the pairing with every message as well.
            PairedTerminalRequest::Follow { .. } | PairedTerminalRequest::Input { .. } => {
                self.reads.checked_lately(handle)
            }
            _ => false,
        };
        if !known {
            self.check_terminal_binding(client, handle)?;
        }
        self.reads.terminal(client, handle, request)
    }

    fn check_terminal_binding(&mut self, client: u64, handle: u64) -> Result<()> {
        let binding = self.reads.terminal_binding(client, handle)?;
        if self
            .paired_peer(&binding.remote)
            .is_ok_and(|current| *binding == current)
        {
            return Ok(());
        }
        let _ = self
            .reads
            .terminal(client, handle, PairedTerminalRequest::Close);
        anyhow::bail!("Pairing changed. Reopen Terminal.")
    }

    pub fn edit_draft(&mut self, client: u64, request: PairedDraftRequest) -> Result<Reply> {
        let PairedDraftRequest {
            device,
            task,
            runner,
            conversation,
            scope,
            version,
            edit,
        } = request;
        let binding = self.paired_peer(&device)?;
        ensure!(
            scope == binding.scope(&task, &runner, &conversation)?,
            "Pairing or agent changed. Reopen this conversation."
        );
        let draft = drafts::edit(&self.root, scope, runner, conversation, version, |row| {
            match &edit {
                PairedDraftEdit::Save { text, quote } => {
                    ensure!(text.len() <= 16_000, "Drafts can be up to 16 KB");
                    row.text.clone_from(text);
                    row.quote.clone_from(quote);
                }
                PairedDraftEdit::Clear { id } => {
                    ensure!(
                        row.pending
                            .as_ref()
                            .is_some_and(|pending| pending.id == *id),
                        "The saved reply no longer matches"
                    );
                    row.pending = None;
                }
                PairedDraftEdit::Send => {
                    ensure!(
                        row.pending.is_none(),
                        "Check the earlier reply before sending another"
                    );
                    reads::validate_reply(&row.text)?;
                    row.pending = Some(PairedDraftReply {
                        id: reads::request_id()?,
                        text: std::mem::take(&mut row.text),
                        quote: row.quote.take(),
                    });
                }
            }
            Ok(())
        })?;
        if matches!(edit, PairedDraftEdit::Send) {
            let dispatch = self.reads.durable_reply(client, binding, task, &draft);
            let (ticket, notice) = match dispatch {
                Ok(ticket) => (Some(ticket), None),
                Err(error) => (None, Some(error.to_string())),
            };
            Ok(Reply::PairedChatDraftTicket {
                draft,
                ticket,
                notice,
            })
        } else {
            Ok(Reply::PairedChatDraft(draft))
        }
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
            Ok(togle_session::server_setup::SENT_NOTICE.into())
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
