//! What a paired device may do at one moment. Its work goes on without it, so
//! every step of that work asks again. The group also changes behind this
//! host: another computer removes a device, or a pass expires.
use super::{
    Connection, Peer, Setup,
    access::Access,
    broker::{shared_folder, shares},
    now,
    vault::{self, Record, Vault},
};
#[cfg(test)]
pub(crate) mod fixture;

use anyhow::{Context, Result, ensure};
use std::path::Path;
use togle_native_reach::{JoinedDevice, Pass, Roster};
use togle_session::{FromDevice, QueuedMessage, WorkspaceView};

/// The group of this computer as it is saved. An error instead of it says that
/// nobody can tell now.
pub(crate) struct Standing {
    /// `None` while this computer is in no group.
    joined: Option<JoinedDevice>,
    /// This computer also keeps the group of another Togle service.
    elsewhere: bool,
    at: u64,
}

impl Standing {
    fn read(root: &Path) -> Result<Self> {
        let at = now()?;
        let vault = vault::open(root)?;
        let elsewhere = vault.elsewhere(Record::Membership)?;
        let Some(data) = vault.read(Record::Membership)? else {
            return Ok(Self {
                joined: None,
                elsewhere,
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
        Ok(Self {
            joined,
            elsewhere,
            at,
        })
    }

    /// The group and the pass that this device asked with, if both still count.
    fn pass(&self, from: &FromDevice) -> Option<(&Roster, &Pass)> {
        let book = &self.joined.as_ref()?.roster;
        let pass = book.trusted(&from.device, self.at)?;
        (pass.membership() == from.membership).then_some((book, pass))
    }

    pub fn has(&self, device: &str) -> bool {
        let joined = self.joined.as_ref();
        joined.is_some_and(|joined| joined.roster.trusted(device, self.at).is_some())
    }

    /// Whether this group can tell anything about the device. One that it never
    /// had can belong to the group of another Togle service. That group comes
    /// back with its service, so nothing of its devices ends until then.
    pub fn knows(&self, device: &str) -> bool {
        let joined = self.joined.as_ref();
        !self.elsewhere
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
        let (Some((book, pass)), Some(folder)) = (self.pass(from), shared_folder()) else {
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
        ensure!(
            self.knows(&from.device),
            "This device belongs to a group of another Togle service"
        );
        let shared = shared_folder().filter(|shared| shares(shared, folder));
        let (Some((book, pass)), Some(shared)) = (self.pass(from), shared) else {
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
            let mut refused = Vec::new();
            for row in rows {
                if !may_send(&standing, &mut access, row)? {
                    refused.push(row.id);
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
