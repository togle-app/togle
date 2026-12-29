//! What a paired device may do at one moment. Its work goes on without it, so
//! every step of that work asks again. The group also changes behind this
//! host: another computer removes a device, or a pass expires.
use super::{
    Connection, Peer, Setup, SharedFolder,
    access::Access,
    broker::shares,
    now,
    vault::{self, Record, Vault},
};
use crate::cli::Refused;
#[cfg(test)]
pub(crate) mod fixture;

use anyhow::{Context, Result, ensure};
use std::{collections::BTreeSet, path::Path};
use togle_native_reach::{JoinedDevice, Pass, Roster};
use togle_session::{FromDevice, QueuedMessage, WorkspaceView};

/// The answer about a device in the group of another Togle service. It stays the
/// same until this host starts again.
#[derive(Debug)]
pub(crate) struct Apart;

impl std::fmt::Display for Apart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This device is in the group of another Togle service")
    }
}

impl std::error::Error for Apart {}

/// The group of this computer as it is saved. An error instead of it says that
/// nobody can tell now.
pub(crate) struct Standing {
    /// `None` while this computer is in no group.
    joined: Option<JoinedDevice>,
    others: Others,
    at: u64,
}

/// The devices in the groups that other Togle services have here.
#[derive(Default)]
struct Others {
    devices: BTreeSet<String>,
    /// Nobody can read one of these groups.
    unread: bool,
}

impl Others {
    fn read(vault: &Vault) -> Result<Self> {
        let mut found = Self::default();
        for saved in vault.others(Record::Membership)? {
            match saved.and_then(|saved| JoinedDevice::named(&saved)) {
                Ok(devices) => found.devices.extend(devices),
                Err(_) => found.unread = true,
            }
        }
        Ok(found)
    }

    fn may_have(&self, device: &str) -> bool {
        self.unread || self.devices.contains(device)
    }
}

impl Standing {
    fn read(root: &Path) -> Result<Self> {
        let at = now()?;
        let vault = vault::open(root)?;
        let others = Others::read(&vault)?;
        let Some(data) = vault.read(Record::Membership)? else {
            return Ok(Self {
                joined: None,
                others,
                at,
            });
        };
        let connection = Connection::configured().context("Device connections are unavailable")?;
        let scope = connection.scope();
        let joined = if JoinedDevice::has_ended(&data, &scope)? {
            None
        } else {
            Some(JoinedDevice::restore(&data, &scope, at)?.1)
        };
        Ok(Self { joined, others, at })
    }

    /// The group and the pass that this device asked with, if both still count.
    fn pass(&self, from: &FromDevice) -> Option<(&Roster, &Pass)> {
        let book = &self.joined.as_ref()?.roster;
        let pass = book.trusted(&from.device, self.at)?;
        (pass.membership() == from.membership).then_some((book, pass))
    }

    /// A mailbox is scoped to the authenticated computer and this enrollment.
    /// This never authorizes terminal input or a private progress read.
    #[cfg(feature = "geni-api")]
    pub(crate) fn task_chat(
        &self,
        access: &mut Access,
        device: &str,
        joined: u64,
    ) -> Result<Option<String>> {
        let (book, pass) = self
            .pass(&FromDevice {
                device: device.to_owned(),
                membership: joined,
            })
            .context("Pairing changed.")?;
        ensure!(
            pass.role == togle_native_reach::DeviceKind::Computer,
            "Computer required."
        );
        Ok(access.goal_permission(book, pass)?.0)
    }
    #[cfg(feature = "geni-api")]
    pub(crate) fn agent_computer(&self, device: &str, joined: Option<u64>) -> bool {
        let Some(own) = &self.joined else {
            return false;
        };
        own.roster.trusted(device, self.at).is_some_and(|pass| {
            matches!(
                pass.role,
                togle_native_reach::DeviceKind::Computer | togle_native_reach::DeviceKind::Server
            ) && joined.is_none_or(|when| pass.membership() == when)
        })
    }

    #[cfg(feature = "geni-api")]
    pub(crate) fn agent_folder(&self, device: &str, joined: Option<u64>) -> Option<SharedFolder> {
        let from = FromDevice {
            device: device.to_owned(),
            membership: joined?,
        };
        let (book, pass) = self.pass(&from)?;
        SharedFolder::for_peer(book, pass)
    }

    pub fn has(&self, device: &str) -> bool {
        let joined = self.joined.as_ref();
        joined.is_some_and(|joined| joined.roster.trusted(device, self.at).is_some())
    }

    /// Whether this group decides about the device. One that is only in the
    /// group of another Togle service is not its business. That group comes back
    /// with its service, so nothing of its devices ends until then.
    pub fn knows(&self, device: &str) -> bool {
        let joined = self.joined.as_ref();
        !self.others.may_have(device)
            || self.has(device)
            || joined.is_some_and(|joined| joined.roster.was_removed(device))
    }

    /// Whether it left the group, also when it is back since then. `joined` is
    /// when it joined before. A pass that only ran out says nothing about that.
    #[cfg(feature = "geni-api")]
    pub fn left(&self, device: &str, joined: u64) -> bool {
        self.joined.as_ref().is_some_and(|own| {
            let pass = own.roster.trusted(device, self.at);
            pass.map_or_else(
                || own.roster.was_removed(device),
                |pass| pass.membership() != joined,
            )
        })
    }

    /// Whether what it writes may go to an agent here. With `joined` it has to
    /// be the one that joined then.
    pub fn writes(&self, access: &mut Access, device: &str, joined: Option<u64>) -> Result<bool> {
        self.joined.as_ref().map_or(Ok(false), |own| {
            access.writes(&own.roster, device, joined, self.at)
        })
    }

    /// Whether an agent here may go on without questions for it.
    #[cfg(feature = "geni-api")]
    pub fn approves(&self, access: &mut Access, from: &FromDevice) -> Result<bool> {
        self.pass(from)
            .map_or(Ok(false), |(book, pass)| access.yolo(book, pass))
    }

    /// Whether it may sign an agent in here.
    pub fn signs_in(&self, access: &mut Access, from: &FromDevice) -> Result<bool> {
        let Some((book, pass)) = self.pass(from) else {
            return Ok(false);
        };
        let Some(folder) = SharedFolder::for_peer(book, pass) else {
            return Ok(false);
        };
        access.project(book, pass, &folder, WorkspaceView::AgentSetup)
    }

    /// Its right to start work in this folder. A right that someone took back
    /// and gave again is another one.
    pub fn starts(
        &self,
        access: &mut Access,
        from: &FromDevice,
        folder: &Path,
    ) -> Result<Option<String>> {
        ensure!(self.knows(&from.device), Apart);
        let Some((book, pass)) = self.pass(from) else {
            return Ok(None);
        };
        let Some(shared) =
            SharedFolder::for_peer(book, pass).filter(|shared| shares(shared, folder))
        else {
            return Ok(None);
        };
        let access = access.task_access(book, pass, &shared, false)?;
        access.map(|access| access.mark()).transpose()
    }
}

impl Peer<'_> {
    pub fn sender(&self) -> FromDevice {
        FromDevice {
            device: self.pass.keys.device.clone(),
            membership: self.pass.membership(),
        }
    }
}

impl Setup {
    pub(crate) fn standing(&self) -> Result<Standing> {
        Standing::read(&self.root)
    }

    /// Whether all work here is the owner's, because no device ever had a right
    /// to start any. Both records stay after they were written once, and the
    /// group of every Togle service counts.
    pub(crate) fn no_device_started(&self) -> Result<bool> {
        let vault = Vault::new(&self.root)?;
        Ok(!vault.anywhere(Record::Membership)? || !vault.anywhere(Record::ProjectTaskGrants)?)
    }

    /// Names the waiting messages of devices without access. An agent asks
    /// this right before it takes them, also while the host is busy.
    pub(crate) fn senders(&self) -> crate::cli::Senders {
        let root = self.root.clone();
        Box::new(move |rows| {
            let standing = Standing::read(&root)?;
            let mut access = Access::new(&root);
            let mut refused = Refused::default();
            for row in rows {
                if row.asked_by().any(|(device, _)| !standing.knows(device)) {
                    refused.apart.push(row.id);
                } else if !may_send(&standing, &mut access, row)? {
                    refused.ended.push(row.id);
                }
            }
            Ok(refused)
        })
    }

    /// Whether this device may still finish the sign-in that it started. A
    /// thread asks this right before the account is saved.
    pub(crate) fn signs_in(&self, from: FromDevice) -> impl Fn() -> bool + Send + 'static {
        let root = self.root.clone();
        move || {
            let standing = Standing::read(&root);
            standing
                .and_then(|standing| standing.signs_in(&mut Access::new(&root), &from))
                .unwrap_or(false)
        }
    }
}

fn may_send(standing: &Standing, access: &mut Access, row: &QueuedMessage) -> Result<bool> {
    for (device, membership) in row.asked_by() {
        if !standing.writes(access, device, Some(membership))? {
            return Ok(false);
        }
    }
    Ok(true)
}
