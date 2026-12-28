use super::vault::{self, Record, Vault};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::Path;
use togle_native_reach::{DeviceKind, JoinedDevice, Roster};
use togle_session::{PairedChatDraft, PairedChatReceipt, PairedDraftReply, PairedReplyState};

const FULL: &str = "Drafts for paired devices have no space left on this computer. Send or clear a draft in another conversation, then try again.";
/// How far apart the clocks of two devices can be.
const CLOCKS: u64 = 5 * 60 * 1000;

#[derive(Clone, Eq, PartialEq, Serialize)]
pub(super) struct PeerBinding {
    pub account: String,
    pub owner: String,
    pub local: String,
    pub local_membership: u64,
    pub remote: String,
    pub remote_membership: u64,
}

impl PeerBinding {
    pub(super) fn project_tasks_scope(&self) -> Result<String> {
        let scope = serde_json::to_vec(&("paired-project-tasks", self))?;
        Ok(format!("{:x}", Sha256::digest(scope)))
    }

    pub fn matches(&self, roster: &Roster, local: &str, account: &str, at: u64) -> bool {
        self.matches_route(roster, local, account, at, false)
    }

    /// Server-to-desktop traffic is limited to typed agent mail. All other
    /// requests continue to require a desktop as the initiating device.
    pub(super) fn matches_route(
        &self,
        roster: &Roster,
        local: &str,
        account: &str,
        at: u64,
        mail: bool,
    ) -> bool {
        self.account == account
            && self.owner == roster.owner().device
            && self.local == local
            && roster.trusted(local, at).is_some_and(|pass| {
                pass.membership() == self.local_membership
                    && (pass.role == DeviceKind::Computer
                        || (mail
                            && pass.role == DeviceKind::Server
                            && roster
                                .trusted(&self.remote, at)
                                .is_some_and(|p| p.role == DeviceKind::Computer)))
            })
            && roster.trusted(&self.remote, at).is_some_and(|pass| {
                matches!(pass.role, DeviceKind::Computer | DeviceKind::Server)
                    && pass.membership() == self.remote_membership
            })
    }

    pub fn scope(&self, task: &str, runner: &str, conversation: &str) -> Result<String> {
        ensure!(
            (1..=200).contains(&task.len()) && !task.chars().any(char::is_control),
            "Invalid session ID"
        );
        ensure!(
            (1..=80).contains(&runner.len())
                && runner
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)),
            "Invalid paired agent"
        );
        ensure!(
            conversation.len() == 64 && conversation.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "Invalid paired conversation identity"
        );
        Ok(format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(self, task, runner, conversation))?)
        ))
    }
}

/// One conversation with a paired device.
pub(super) struct Talk {
    pub binding: PeerBinding,
    pub task: String,
    pub runner: String,
    pub conversation: String,
}

impl Talk {
    pub fn scope(&self) -> Result<String> {
        self.binding
            .scope(&self.task, &self.runner, &self.conversation)
    }

    fn place(&self, written: u64) -> Place {
        Place {
            account: self.binding.account.clone(),
            owner: self.binding.owner.clone(),
            device: self.binding.remote.clone(),
            task: self.task.clone(),
            runner: self.runner.clone(),
            conversation: self.conversation.clone(),
            written,
        }
    }

    fn snapshot(self, scope: String, entry: Entry) -> PairedChatDraft {
        PairedChatDraft {
            scope,
            runner: self.runner,
            conversation: self.conversation,
            version: entry.version,
            text: entry.text,
            quote: entry.quote,
            pending: entry.pending,
        }
    }
}

/// Where a draft belongs. A computer names its conversations with a secret of
/// its own, which it keeps when it is paired again and gets new device keys.
/// So a device that names the same conversation is the same computer.
#[derive(Clone, Deserialize, Serialize)]
struct Place {
    account: String,
    /// The computer that manages the group of both.
    owner: String,
    device: String,
    task: String,
    runner: String,
    conversation: String,
    /// When it was changed last, in milliseconds.
    written: u64,
}

impl Place {
    fn is_of(&self, talk: &Talk) -> bool {
        self.account == talk.binding.account
            && self.task == talk.task
            && self.runner == talk.runner
            && self.conversation == talk.conversation
    }
}

/// The devices that belong to this computer's group now.
pub(super) struct Group {
    pub joined: JoinedDevice,
    /// This computer.
    pub own: String,
    pub at: u64,
}

impl Group {
    fn has(&self, device: &str) -> bool {
        self.joined.roster.trusted(device, self.at).is_some()
    }

    /// Whether no device can ask for this draft any more, because the owner
    /// removed the one that it was for. One whose pass ran out can come back.
    /// A computer that joined after the draft was written can be the removed
    /// one with new keys, until someone opens the conversation there.
    fn has_lost(&self, place: &Place) -> bool {
        let roster = &self.joined.roster;
        let later = |joined: u64| joined.saturating_add(CLOCKS) > place.written;
        self.joined.relay_pass.account_id() == place.account
            && roster.owner().device == place.owner
            && roster.was_removed(&place.device)
            && !roster.devices(self.at).any(|pass| {
                pass.role.can_host() && pass.keys.device != self.own && later(pass.membership())
            })
    }
}

#[derive(Deserialize, Serialize)]
struct Store {
    format: u16,
    revision: u64,
    entries: BTreeMap<String, Entry>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Entry {
    version: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<togle_session::Quote>,
    pub pending: Option<PairedDraftReply>,
    /// Drafts of older versions have none until someone opens them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<Place>,
}

impl Store {
    fn new() -> Self {
        Self {
            format: 1,
            revision: 0,
            entries: BTreeMap::new(),
        }
    }

    fn write(&mut self, scope: &str, mut next: Entry) -> Result<Entry> {
        self.revision = self
            .revision
            .checked_add(1)
            .context("Paired draft revision exhausted")?;
        if next.text.is_empty() && next.quote.is_none() && next.pending.is_none() {
            self.entries.remove(scope);
            next.version = 0;
        } else {
            next.version = self.revision;
            self.entries.insert(scope.into(), next.clone());
        }
        Ok(next)
    }

    /// The draft of this conversation from before one of both computers was
    /// paired again. While its first device is still in the group, nobody else
    /// gets it.
    fn before(&self, talk: &Talk, group: impl FnOnce() -> Result<Group>) -> Result<Option<String>> {
        let known = |entry: &Entry| entry.place.as_ref().is_some_and(|place| place.is_of(talk));
        let old = self.entries.iter().filter(|(_, entry)| known(entry));
        let Some((scope, entry)) = old.max_by_key(|(_, entry)| entry.version) else {
            return Ok(None);
        };
        let device = entry.place.as_ref().map(|place| place.device.as_str());
        let same = device == Some(talk.binding.remote.as_str());
        let moves = same || !group()?.has(device.unwrap_or_default());
        Ok(moves.then(|| scope.clone()))
    }

    /// The text to save. Without enough space, the drafts that belong to no
    /// device any more go first, from the oldest on.
    fn text(
        &mut self,
        group: impl FnOnce() -> Result<Group>,
    ) -> Result<zeroize::Zeroizing<String>> {
        let write = |store: &Self| -> Result<_> {
            Ok(zeroize::Zeroizing::new(serde_json::to_string(store)?))
        };
        let text: zeroize::Zeroizing<String> = write(self)?;
        if text.len() <= Vault::LIMIT {
            return Ok(text);
        }
        let group = group().context(FULL)?;
        let lost = |entry: &Entry| entry.place.as_ref().is_some_and(|at| group.has_lost(at));
        let lost = self.entries.iter().filter(|(_, entry)| lost(entry));
        let mut lost: Vec<_> = lost
            .map(|(id, entry)| (entry.version, id.clone()))
            .collect();
        lost.sort_unstable();
        for (_, id) in lost {
            self.entries.remove(&id);
            let text: zeroize::Zeroizing<String> = write(self)?;
            if text.len() <= Vault::LIMIT {
                return Ok(text);
            }
        }
        anyhow::bail!(FULL)
    }
}

pub(super) fn edit(
    root: &Path,
    talk: Talk,
    version: u64,
    group: impl FnOnce() -> Result<Group>,
    change: impl FnOnce(&mut Entry) -> Result<()>,
) -> Result<PairedChatDraft> {
    let scope = talk.scope()?;
    let entry = with_store(root, |store| {
        let mut entry = store.entries.get(&scope).cloned().unwrap_or_default();
        ensure!(
            entry.version == version,
            "This draft changed in another window. Check it and save again."
        );
        change(&mut entry)?;
        entry.place = Some(talk.place(super::now()?));
        let entry = store.write(&scope, entry)?;
        Ok((entry, Some(store.text(group)?)))
    })?;
    Ok(talk.snapshot(scope, entry))
}

pub(super) fn reconcile(
    root: &Path,
    talk: Talk,
    receipts: &[PairedChatReceipt],
    group: impl FnOnce() -> Result<Group>,
) -> Result<PairedChatDraft> {
    let scope = talk.scope()?;
    let entry = with_store(root, |store| {
        let mut changed = false;
        if !store.entries.contains_key(&scope)
            && let Some(old) = store.before(&talk, group)?
            && let Some(mut entry) = store.entries.remove(&old)
        {
            let written = entry.place.as_ref().map(|place| place.written);
            entry.place = Some(talk.place(written.unwrap_or_default()));
            store.entries.insert(scope.clone(), entry);
            changed = true;
        }
        let mut entry = store.entries.get(&scope).cloned().unwrap_or_default();
        let confirmed = entry.pending.as_ref().is_some_and(|pending| {
            receipts.iter().any(|receipt| {
                receipt.id == pending.id
                    && matches!(
                        receipt.state,
                        PairedReplyState::Queued | PairedReplyState::Delivered
                    )
            })
        });
        if confirmed {
            entry.pending = None;
            entry = store.write(&scope, entry)?;
            changed = true;
        }
        if entry.version != 0 && entry.place.is_none() {
            entry.place = Some(talk.place(super::now()?));
            store.entries.insert(scope.clone(), entry.clone());
            changed = true;
        }
        // A full store must not hide the draft that someone wants to clear.
        let keep = || anyhow::bail!(FULL);
        let text = changed.then(|| store.text(keep).ok()).flatten();
        Ok((entry, text))
    })?;
    Ok(talk.snapshot(scope, entry))
}

/// Changes the store, which is saved if there is a new text for it.
fn with_store<T>(
    root: &Path,
    change: impl FnOnce(&mut Store) -> Result<(T, Option<zeroize::Zeroizing<String>>)>,
) -> Result<T> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("reach-paired-chat-drafts.lock"))?;
    lock.lock()?;
    let vault = vault::open(root)?;
    let mut store = match vault.read(Record::PairedChatDrafts)? {
        Some(value) => serde_json::from_str::<Store>(&value)
            .context("Could not read the saved paired drafts")?,
        None => Store::new(),
    };
    ensure!(
        store.format == 1,
        "This version cannot open the saved paired drafts"
    );
    let (result, text) = change(&mut store)?;
    if let Some(text) = text {
        vault.save(Record::PairedChatDrafts, &text)?;
        #[cfg(target_os = "linux")]
        std::fs::File::open(root)?.sync_all()?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
