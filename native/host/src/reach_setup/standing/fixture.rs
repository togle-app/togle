//! A made-up group on a made-up disk, for tests that need the rights of a
//! paired device as the host reads them. Its services do not answer.
use super::super::{
    Connection, Peer, manager, now,
    vault::{Record, Vault},
};
use anyhow::{Context, Result};
use std::{path::Path, process::Command, thread, time::Duration};
use togle_native_reach::{Candidate, DeviceKind, GroupDraft, Identity, JoinedDevice, Service};
use togle_session::WorkspaceView;

/// Gives the test in another process this group and this shared folder.
pub(crate) fn surroundings(child: &mut Command, shared: &Path) {
    child
        .env("TOGLE_NATIVE_ACCOUNT_URL", "https://fixture.togle.app")
        .env("TOGLE_NATIVE_ACCOUNT_PUBLIC_KEY", "sb_publishable_fixture")
        .env("TOGLE_NATIVE_RELAY_URL", "ws://127.0.0.1:9/v1")
        .env("TOGLE_NATIVE_SHARED_FOLDER", shared)
        .env("TOGLE_NATIVE_SHARE_ALL", "0");
}

/// This computer, and one other device in its group.
pub(crate) struct Group {
    vault: Vault,
    scope: String,
    manager: Identity,
    other: Candidate,
}

/// The same group after every pass in it ran out.
#[cfg(feature = "geni-api")]
pub(crate) fn much_later(mut standing: super::Standing) -> super::Standing {
    standing.at += 30 * 24 * 60 * 60 * 1_000;
    standing
}

impl Group {
    /// The other device is a phone.
    pub fn new(root: &Path) -> Result<Self> {
        Self::with(root, DeviceKind::Phone, "Pocket")
    }

    /// The other device is a computer with this name.
    #[cfg(feature = "geni-api")]
    pub fn of_computers(root: &Path, other: &str) -> Result<Self> {
        Self::with(root, DeviceKind::Computer, other)
    }

    #[cfg(feature = "geni-api")]
    pub fn of_server(root: &Path) -> Result<Self> {
        Self::with(root, DeviceKind::Server, "VPS")
    }

    /// A phone in the group that another Togle service has on this computer.
    pub fn of_another_service(root: &Path) -> Result<Self> {
        let origin = "http://127.0.0.1:9";
        let scope = format!("native-dev|{origin}|ws://127.0.0.1:10/v1");
        let vault = Vault::of(root, &Service::new(&scope, origin))?;
        let group = Self::saved_in(vault, scope, DeviceKind::Phone, "Old phone")?;
        group.pair()?;
        Ok(group)
    }

    /// The host sees this group from now on, as it does after a start with the
    /// address of its service.
    #[cfg(feature = "geni-api")]
    pub fn is_in_use(&mut self, root: &Path) -> Result<()> {
        let at = now()?;
        let book = self.book(at)?;
        self.scope = Connection::configured().context("No services")?.scope();
        self.vault = Vault::new(root)?;
        let saved = book.store_payload(&self.manager, &self.scope, at)?;
        self.vault.save(Record::Membership, &saved)
    }

    fn with(root: &Path, kind: DeviceKind, name: &str) -> Result<Self> {
        let scope = Connection::configured().context("No services")?.scope();
        Self::saved_in(Vault::new(root)?, scope, kind, name)
    }

    fn saved_in(vault: Vault, scope: String, kind: DeviceKind, name: &str) -> Result<Self> {
        let at = now()?;
        let (manager, book) = GroupDraft::new(&scope, "fixture-account", "Desk")?.preview(at)?;
        let saved = book.store_payload(&manager, &scope, at)?;
        vault.save(Record::Membership, &saved)?;
        let other = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind,
            name: name.into(),
            presence: None,
        };
        Ok(Self {
            vault,
            scope,
            manager,
            other,
        })
    }

    pub fn device(&self) -> &str {
        &self.other.keys.device
    }

    fn book(&self, at: u64) -> Result<JoinedDevice> {
        let saved = self.vault.read(Record::Membership)?.context("No group")?;
        Ok(JoinedDevice::restore(&saved, &self.scope, at)?.1)
    }

    /// Pairs the device, also once more after it was removed.
    pub fn pair(&self) -> Result<()> {
        thread::sleep(Duration::from_millis(3));
        let at = now()?;
        let mut book = self.book(at)?;
        book.roster
            .add_approved(&self.manager, self.other.clone(), at)?;
        let saved = book.store_payload(&self.manager, &self.scope, at)?;
        self.vault.save(Record::Membership, &saved)
    }

    #[cfg(feature = "geni-api")]
    pub fn add_computer(&self) -> Result<String> {
        let at = now()?;
        let mut book = self.book(at)?;
        let computer = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind: DeviceKind::Computer,
            name: "Other computer".into(),
            presence: None,
        };
        let id = computer.keys.device.clone();
        book.roster.add_approved(&self.manager, computer, at)?;
        self.vault.save(
            Record::Membership,
            &book.store_payload(&self.manager, &self.scope, at)?,
        )?;
        Ok(id)
    }

    /// Takes the device out of the group without telling the host, like another
    /// computer does.
    pub fn remove(&self) -> Result<()> {
        manager::remove_offline(&self.vault, &self.scope, self.device(), now()?)
    }

    /// When the device joined.
    #[cfg(feature = "geni-api")]
    pub fn joined(&self) -> Result<u64> {
        self.connected(|peer| peer.pass.membership())
    }

    /// The device while it is connected.
    pub fn connected<T>(&self, run: impl FnOnce(&Peer<'_>) -> T) -> Result<T> {
        let at = now()?;
        let book = self.book(at)?;
        let pass = book
            .roster
            .trusted(self.device(), at)
            .context("No device")?;
        Ok(run(&Peer {
            book: &book.roster,
            pass,
            now: at,
            connection: "test",
        }))
    }

    /// The pass of the device ran out. The record still names the device, the
    /// group that the host opens does not, and nobody removed it.
    #[cfg(feature = "geni-api")]
    pub fn pass_runs_out(&self) -> Result<()> {
        let saved = self.vault.read(Record::Membership)?.context("No group")?;
        let mut saved: serde_json::Value = serde_json::from_str(&saved)?;
        let members = saved["roster"]["members"].as_array_mut();
        let mut members = members.context("No members")?.iter_mut();
        let own = members.find(|pass| pass["device"] == self.device());
        own.context("No device")?["expiresAt"] = (now()? - 1).into();
        self.vault.save(Record::Membership, &saved.to_string())
    }

    /// Nobody can read the group until it is whole again.
    pub fn breaks(&self) -> Result<String> {
        let saved = self.vault.read(Record::Membership)?.context("No group")?;
        self.vault.save(Record::Membership, "{}")?;
        Ok(saved.to_string())
    }

    pub fn mends(&self, saved: &str) -> Result<()> {
        self.vault.save(Record::Membership, saved)
    }
}

/// What the owner allows for a phone that starts work here, in this order.
pub(crate) const STARTS: [WorkspaceView; 3] = [
    WorkspaceView::Tasks,
    WorkspaceView::AgentSetup,
    WorkspaceView::TaskCreation,
];
