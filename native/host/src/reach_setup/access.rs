use super::vault::{Record, Vault};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use togle_native_reach::{DeviceKind, Pass, Roster};
use togle_session::WorkspaceView;

const MAX_REPLY_AGE: u64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    owner: String,
    membership: u64,
    #[serde(default)]
    terminal: bool,
    #[serde(default)]
    yolo: bool,
}

#[derive(Clone, Deserialize, Serialize)]
struct ProjectGrant {
    owner: String,
    membership: u64,
    folder: PathBuf,
    #[serde(default = "initial_project_views")]
    views: BTreeSet<WorkspaceView>,
}

fn initial_project_views() -> BTreeSet<WorkspaceView> {
    BTreeSet::from([WorkspaceView::Tasks])
}

#[derive(Clone, Copy)]
pub enum Permission {
    Chat,
    Terminal,
    Yolo,
}

pub struct Access {
    root: std::path::PathBuf,
    grants: Option<BTreeMap<String, Grant>>,
    replies: Option<BTreeMap<String, u64>>,
    project: Option<BTreeMap<String, ProjectGrant>>,
}

impl Access {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            grants: None,
            replies: None,
            project: None,
        }
    }

    fn grants(&mut self) -> Result<&BTreeMap<String, Grant>> {
        if self.grants.is_none() {
            let vault = Vault::new(&self.root)?;
            self.grants = Some(read(&vault, Record::ChatGrants)?);
        }
        Ok(self.grants.as_ref().expect("grants loaded"))
    }

    pub fn allowed(&mut self, roster: &Roster, pass: &Pass) -> Result<bool> {
        Ok(self.current(roster, pass)?.is_some())
    }

    pub fn terminal(&mut self, roster: &Roster, pass: &Pass) -> Result<bool> {
        Ok(self
            .current(roster, pass)?
            .is_some_and(|grant| grant.terminal))
    }

    pub fn yolo(&mut self, roster: &Roster, pass: &Pass) -> Result<bool> {
        Ok(pass.role == DeviceKind::Phone
            && self
                .current(roster, pass)?
                .is_some_and(|grant| grant.terminal && grant.yolo))
    }

    fn project_grants(&mut self) -> Result<&BTreeMap<String, ProjectGrant>> {
        if self.project.is_none() {
            self.project = Some(read(&Vault::new(&self.root)?, Record::ProjectTaskGrants)?);
        }
        Ok(self.project.as_ref().expect("project grants loaded"))
    }

    pub fn project(
        &mut self,
        roster: &Roster,
        pass: &Pass,
        folder: &Path,
        view: WorkspaceView,
    ) -> Result<bool> {
        Ok(self
            .project_grants()?
            .get(&pass.keys.device)
            .is_some_and(|grant| {
                eligible_project_view(pass.role, view)
                    && grant.owner == roster.owner().device
                    && grant.membership == pass.membership()
                    && grant.folder == folder
                    && grant.views.contains(&view)
            }))
    }

    pub fn set_project(
        &mut self,
        roster: &Roster,
        id: &str,
        folder: PathBuf,
        view: WorkspaceView,
        enabled: bool,
        at: u64,
    ) -> Result<()> {
        let mut next: BTreeMap<_, _> = self
            .project_grants()?
            .iter()
            .filter(|(device, grant)| {
                roster.trusted(device, at).is_some_and(|pass| {
                    matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer)
                        && pass.membership() == grant.membership
                        && grant.owner == roster.owner().device
                })
            })
            .map(|(device, grant)| (device.clone(), grant.clone()))
            .collect();
        if enabled {
            let pass = roster
                .trusted(id, at)
                .filter(|pass| eligible_project_view(pass.role, view))
                .context("This device cannot share that part of the project")?;
            let grant = next.entry(id.into()).or_insert_with(|| ProjectGrant {
                owner: roster.owner().device.clone(),
                membership: pass.membership(),
                folder: folder.clone(),
                views: BTreeSet::new(),
            });
            if grant.folder != folder {
                grant.folder = folder;
                grant.views.clear();
            }
            grant.views.insert(view);
        } else if let Some(grant) = next.get_mut(id) {
            grant.views.remove(&view);
            if grant.views.is_empty() {
                next.remove(id);
            }
        }
        Vault::new(&self.root)?.save(Record::ProjectTaskGrants, &serde_json::to_string(&next)?)?;
        self.project = Some(next);
        Ok(())
    }

    fn current(&mut self, roster: &Roster, pass: &Pass) -> Result<Option<&Grant>> {
        Ok(self.grants()?.get(&pass.keys.device).filter(|grant| {
            matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer)
                && grant.owner == roster.owner().device
                && grant.membership == pass.membership()
        }))
    }

    pub fn set(
        &mut self,
        roster: &Roster,
        peer: &str,
        enabled: bool,
        permission: Permission,
        at: u64,
    ) -> Result<()> {
        let mut next: BTreeMap<String, Grant> = self
            .grants()?
            .iter()
            .filter_map(|(device, old)| {
                let pass = roster.trusted(device, at)?;
                (old.owner == roster.owner().device && old.membership == pass.membership())
                    .then(|| (device.clone(), old.clone()))
            })
            .collect();
        let member = roster.trusted(peer, at);
        let phone = member.is_some_and(|pass| pass.role == DeviceKind::Phone);
        match permission {
            Permission::Terminal => {
                let grant = next
                    .get_mut(peer)
                    .filter(|_| {
                        member.is_some_and(|pass| {
                            matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer)
                        })
                    })
                    .context("Allow Chat for this device first")?;
                grant.terminal = enabled;
                if !enabled {
                    grant.yolo = false;
                }
            }
            Permission::Yolo => {
                let grant = next
                    .get_mut(peer)
                    .filter(|grant| phone && grant.terminal)
                    .context("Allow Terminal for this phone first")?;
                grant.yolo = enabled;
            }
            Permission::Chat if enabled => {
                let pass = member
                    .filter(|pass| matches!(pass.role, DeviceKind::Phone | DeviceKind::Computer))
                    .context("This phone or computer is no longer paired")?;
                next.entry(peer.to_owned())
                    .or_insert_with(|| binding(roster, pass));
            }
            Permission::Chat => {
                next.remove(peer);
            }
        }
        Vault::new(&self.root)?.save(Record::ChatGrants, &serde_json::to_string(&next)?)?;
        self.grants = Some(next);
        Ok(())
    }

    pub fn reserve_reply(&mut self, pass: &Pass, id: &str, created: u64, at: u64) -> Result<bool> {
        ensure!(
            id.len() == 24
                && id
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "Invalid message ID"
        );
        ensure!(
            at.saturating_sub(created) <= MAX_REPLY_AGE && created <= at.saturating_add(10_000),
            "This message expired"
        );
        let vault = Vault::new(&self.root)?;
        if self.replies.is_none() {
            self.replies = Some(read(&vault, Record::ReplyReceipts)?);
        }
        let replies = self.replies.as_mut().expect("receipts loaded");
        let key = format!("{}:{id}", pass.keys.device);
        if replies.contains_key(&key) {
            return Ok(false);
        }
        replies.retain(|_, expires| *expires >= at);
        ensure!(
            replies.len() < 2000,
            "This device has too many recent messages"
        );
        // Persist the reservation before dispatch. A lost response or restart
        // leaves an uncertain receipt and can never enqueue the text again.
        replies.insert(key.clone(), created.saturating_add(MAX_REPLY_AGE));
        let saved = serde_json::to_string(replies)
            .map_err(anyhow::Error::from)
            .and_then(|data| vault.save(Record::ReplyReceipts, &data));
        if let Err(error) = saved {
            replies.remove(&key);
            return Err(error);
        }
        Ok(true)
    }
}

fn eligible_project_view(role: DeviceKind, view: WorkspaceView) -> bool {
    role == DeviceKind::Phone || (role == DeviceKind::Computer && view == WorkspaceView::AgentSetup)
}

fn binding(roster: &Roster, pass: &Pass) -> Grant {
    Grant {
        owner: roster.owner().device.clone(),
        membership: pass.membership(),
        terminal: false,
        yolo: false,
    }
}

fn read<T: serde::de::DeserializeOwned + Default>(vault: &Vault, record: Record) -> Result<T> {
    vault.read(record)?.map_or_else(
        || Ok(T::default()),
        |data| serde_json::from_str(&data).context("Could not verify saved device access"),
    )
}
