use crate::{Candidate, DeviceKeys, DeviceKind, Identity};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const WEEK: u64 = 7 * 86_400_000;
const CLOCK_AHEAD: u64 = 60_000;
const REMOVAL_KEEP: u64 = 30 * 86_400_000;
const MAX_MEMBERS: usize = 128;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    v: u8,
    #[serde(flatten)]
    pub keys: DeviceKeys,
    pub name: String,
    pub role: DeviceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence: Option<PresenceKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_at: Option<u64>,
    pub issued_at: u64,
    pub expires_at: u64,
    issuer: String,
    signature: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PresenceKey {
    Ed25519 { key: String },
    RsaPkcs1Sha256 { key: String },
}

impl Pass {
    pub(crate) fn verify(&self, owner: &DeviceKeys, now: u64) -> Result<()> {
        self.keys.verify_id()?;
        ensure!(
            self.v == 1
                && self.issuer == owner.device
                && !self.name.trim().is_empty()
                && self.name.chars().count() <= 80
                && self.issued_at <= now.saturating_add(CLOCK_AHEAD)
                && self.expires_at > now
                && (1..=WEEK).contains(&self.expires_at.saturating_sub(self.issued_at))
                && self.joined_at.is_none_or(|time| time <= self.issued_at)
                && self
                    .paired_by
                    .as_ref()
                    .is_none_or(|id| public_id(id) && *id != self.keys.device),
            "Device membership is invalid or expired"
        );
        owner.verify_text(&unsigned_text("togle-reach-pass", self)?, &self.signature)
    }

    pub fn membership(&self) -> u64 {
        self.joined_at.unwrap_or(0)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Removal {
    pub device: String,
    by: String,
    pub at: u64,
    signature: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct BookData {
    v: u8,
    pub owner: Option<String>,
    pub members: Vec<Pass>,
    pub removed: Vec<Removal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery: Option<RecoveryAnchor>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "recoveredFrom"
    )]
    recovered_from: Option<RecoveryProof>,
}

#[derive(Clone, Serialize, Deserialize)]
struct RecoveryAnchor {
    owner: String,
    account: String,
    key: String,
    signature: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecoveryProof {
    pub origin: String,
    pub account: String,
    pub owner: DeviceKeys,
    pub recovery: String,
    pub previous_owner: String,
    pub at: u64,
    pub recovery_proof: String,
}

impl RecoveryProof {
    pub fn message(&self) -> Result<String> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Fields<'a> {
            origin: &'a str,
            account: &'a str,
            owner: &'a DeviceKeys,
            recovery: &'a str,
            previous_owner: &'a str,
            at: u64,
        }
        let body = serde_json::to_string(&Fields {
            origin: &self.origin,
            account: &self.account,
            owner: &self.owner,
            recovery: &self.recovery,
            previous_owner: &self.previous_owner,
            at: self.at,
        })?;
        Ok(format!("togle-courier-group-recovery-v1\n{body}"))
    }
}

#[derive(Clone)]
pub struct Roster {
    owner: DeviceKeys,
    revision: u64,
    members: BTreeMap<String, Pass>,
    removed: BTreeMap<String, Removal>,
    recovery: Option<RecoveryAnchor>,
    recovered_from: Option<RecoveryProof>,
}

impl Roster {
    pub(crate) fn renew(&self, manager: &Identity, trusted_at: u64, now: u64) -> Result<Self> {
        ensure!(
            manager.public_keys() == self.owner
                && self.trusted(&self.owner.device, trusted_at).is_some(),
            "Only the verified managing computer can renew memberships"
        );
        let mut book = self.snapshot();
        book.members
            .retain(|pass| self.trusted(&pass.keys.device, trusted_at).is_some());
        for pass in &mut book.members {
            ensure!(
                pass.issued_at <= now,
                "The saved membership is ahead of this computer’s clock"
            );
            pass.issued_at = now;
            pass.expires_at = now
                .checked_add(WEEK)
                .context("The membership time is invalid")?;
            pass.signature = manager.sign_text(&unsigned_text("togle-reach-pass", pass)?);
        }
        Self::open(self.owner.clone(), book, now)
    }
    pub(crate) fn start(
        manager: &Identity,
        name: &str,
        account: &str,
        recovery: &str,
        now: u64,
    ) -> Result<Self> {
        let owner = manager.public_keys();
        let pass = Self::issue(
            manager,
            owner.clone(),
            name.into(),
            DeviceKind::Computer,
            None,
            now,
            now,
        )?;
        let mut anchor = RecoveryAnchor {
            owner: owner.device.clone(),
            account: account.into(),
            key: recovery.into(),
            signature: String::new(),
        };
        anchor.signature =
            manager.sign_text(&unsigned_text("togle-reach-recovery-key-v1", &anchor)?);
        anchor.verify(&owner)?;
        Self::open(
            owner.clone(),
            BookData {
                v: 1,
                owner: Some(owner.device),
                members: vec![pass],
                removed: Vec::new(),
                recovery: Some(anchor),
                recovered_from: None,
            },
            now,
        )
    }

    pub fn add_approved(
        &mut self,
        manager: &Identity,
        candidate: Candidate,
        now: u64,
    ) -> Result<Pass> {
        ensure!(
            self.trusted(&candidate.keys.device, now)
                .is_none_or(|pass| pass.paired_by.is_none()),
            "Remove this device before you pair it again"
        );
        self.admit(manager, candidate, None, now)
    }

    /// Adds a device that another member invited. It leaves the group together
    /// with that member. A device that is in the group already stays as it is,
    /// because every member knows its keys and could name it anew with them.
    pub(crate) fn add_invited(
        &mut self,
        manager: &Identity,
        mut candidate: Candidate,
        inviter: &str,
        now: u64,
    ) -> Result<Pass> {
        ensure!(
            !self.was_removed(&candidate.keys.device),
            "Approve this previously removed device on your managing computer."
        );
        ensure!(
            self.trusted(inviter, now)
                .is_some_and(|pass| pass.role != DeviceKind::Server),
            "Invite devices from one of your devices."
        );
        ensure!(
            self.trusted(&candidate.keys.device, now).is_none(),
            "This device is in your group already. Change it on your managing computer."
        );
        let name = candidate.name.trim().to_owned();
        let same = |pass: &Pass| pass.name.trim().to_lowercase() == name.to_lowercase();
        ensure!(
            !self.devices(now).any(same),
            "Another device is called \u{201c}{name}\u{201d}. Give the new device its own name, \
             then invite it again."
        );
        candidate.name = name;
        self.admit(manager, candidate, Some(inviter.to_owned()), now)
    }

    /// Gives a member another name. Its membership, and with it everything
    /// that was granted to it, stays the same.
    pub fn rename(&mut self, manager: &Identity, device: &str, name: &str, now: u64) -> Result<()> {
        ensure!(
            manager.public_keys() == self.owner && self.trusted(&self.owner.device, now).is_some(),
            "Rename devices on the managing computer"
        );
        let others = self.devices(now).filter(|pass| pass.keys.device != device);
        let others = others.map(|pass| pass.name.as_str());
        if let Some(problem) = togle_session::device_name_problem(name, others) {
            anyhow::bail!(problem);
        }
        let mut pass = self
            .trusted(device, now)
            .context("This device is no longer paired")?
            .clone();
        pass.name = name.trim().into();
        // Members take a pass only when it is newer than the one they have.
        pass.issued_at = now.max(pass.issued_at.saturating_add(1));
        pass.expires_at = pass
            .issued_at
            .checked_add(WEEK)
            .context("The membership time is invalid")?;
        pass.signature = manager.sign_text(&unsigned_text("togle-reach-pass", &pass)?);
        let mut book = self.snapshot();
        book.members.retain(|old| old.keys.device != device);
        book.members.push(pass.clone());
        self.merge(book, now)?;
        ensure!(
            self.trusted(device, now)
                .is_some_and(|saved| saved.name == pass.name),
            "The new name could not be saved"
        );
        Ok(())
    }

    fn admit(
        &mut self,
        manager: &Identity,
        candidate: Candidate,
        parent: Option<String>,
        now: u64,
    ) -> Result<Pass> {
        ensure!(
            manager.public_keys() == self.owner && self.trusted(&self.owner.device, now).is_some(),
            "Pair devices on the managing computer"
        );
        ensure!(
            candidate.keys != self.owner,
            "This is the managing computer"
        );
        let id = &candidate.keys.device;
        let joined = if let Some(pass) = self.trusted(id, now) {
            ensure!(
                pass.keys == candidate.keys && pass.role == candidate.kind,
                "Remove this device before you pair it again"
            );
            pass.membership()
        } else {
            ensure!(
                self.members
                    .get(id)
                    .is_none_or(|member| now > member.issued_at)
                    && self.removed.get(id).is_none_or(|removed| now > removed.at),
                "The previous membership is still being removed"
            );
            now
        };
        let mut pass = Self::issue(
            manager,
            candidate.keys,
            candidate.name,
            candidate.kind,
            candidate.presence,
            joined,
            now,
        )?;
        if joined == 0 || parent.is_some() {
            pass.joined_at = pass.joined_at.filter(|joined| *joined > 0);
            pass.paired_by = parent;
            pass.signature = manager.sign_text(&unsigned_text("togle-reach-pass", &pass)?);
        }
        let mut book = self.snapshot();
        book.members
            .retain(|old| old.keys.device != pass.keys.device);
        book.members.push(pass.clone());
        self.merge(book, now)?;
        ensure!(
            self.trusted(&pass.keys.device, now)
                .is_some_and(|saved| saved.issued_at == now),
            "The approved membership could not be saved"
        );
        Ok(pass)
    }

    fn issue(
        manager: &Identity,
        keys: DeviceKeys,
        name: String,
        role: DeviceKind,
        presence: Option<PresenceKey>,
        joined: u64,
        now: u64,
    ) -> Result<Pass> {
        let mut pass = Pass {
            v: 1,
            keys,
            name,
            role,
            presence,
            starts: (role == DeviceKind::Phone).then_some(false),
            paired_by: None,
            joined_at: Some(joined),
            issued_at: now,
            expires_at: now
                .checked_add(WEEK)
                .context("The membership time is invalid")?,
            issuer: manager.public_keys().device,
            signature: String::new(),
        };
        pass.signature = manager.sign_text(&unsigned_text("togle-reach-pass", &pass)?);
        pass.verify(&manager.public_keys(), now)?;
        Ok(pass)
    }

    /// The caller supplies the managing computer pinned in the owner's local
    /// store or confirmed by the invitation exchange. A roster cannot move it.
    pub fn open(owner: DeviceKeys, mut data: BookData, now: u64) -> Result<Self> {
        owner.verify_id()?;
        let mut roster = Self {
            owner,
            revision: 0,
            members: BTreeMap::new(),
            removed: BTreeMap::new(),
            recovery: None,
            recovered_from: None,
        };
        let recovered_from = data.recovered_from.take();
        roster.merge(data, now)?;
        if let Some(proof) = recovered_from {
            roster.record_recovery(proof)?;
        }
        let manager = roster
            .trusted(&roster.owner.device, now)
            .context("The managing computer's pass has expired")?;
        ensure!(
            manager.role == DeviceKind::Computer
                && manager.keys == roster.owner
                && manager.paired_by.is_none(),
            "The managing computer does not match the device book"
        );
        Ok(roster)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn owner(&self) -> &DeviceKeys {
        &self.owner
    }

    pub fn was_removed(&self, device: &str) -> bool {
        self.removed.contains_key(device)
    }

    /// The device that added this one with its own access. The caller has a
    /// trusted pass, which includes everyone on the way to it.
    pub fn added_by(&self, pass: &Pass) -> Option<&Pass> {
        self.members.get(pass.paired_by.as_ref()?)
    }

    /// Count the full group, including this machine. A phone and a
    /// desktop can then display the same label for the same member.
    pub fn display_names(&self, now: u64) -> togle_session::DisplayNames {
        togle_session::DisplayNames::devices(self.devices(now).map(|p| (&p.keys.device, &p.name)))
    }

    pub fn devices(&self, now: u64) -> impl Iterator<Item = &Pass> {
        self.members
            .values()
            .filter(move |pass| self.trusted(&pass.keys.device, now).is_some())
    }

    pub(crate) fn snapshot(&self) -> BookData {
        BookData {
            v: 1,
            owner: Some(self.owner.device.clone()),
            members: self.members.values().cloned().collect(),
            removed: self.removed.values().cloned().collect(),
            recovery: self.recovery.clone(),
            recovered_from: self.recovered_from.clone(),
        }
    }

    pub(crate) fn record_recovery(&mut self, proof: RecoveryProof) -> Result<()> {
        let anchor = self
            .recovery
            .as_ref()
            .context("The replacement recovery key is unavailable")?;
        ensure!(
            proof.owner == self.owner
                && proof.account == anchor.account
                && proof.recovery == anchor.key
                && proof.previous_owner != self.owner.device
                && public_id(&proof.previous_owner),
            "The replacement recovery record does not match this group"
        );
        self.recovered_from = Some(proof);
        Ok(())
    }

    pub fn trusted(&self, device: &str, now: u64) -> Option<&Pass> {
        self.members
            .get(&self.owner.device)?
            .verify(&self.owner, now)
            .ok()?;
        let original = self.members.get(device)?;
        let mut current = original;
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(&current.keys.device)
                || current.verify(&self.owner, now).is_err()
                || self.removed.contains_key(&current.keys.device)
            {
                return None;
            }
            let Some(parent) = &current.paired_by else {
                return Some(original);
            };
            let issuer = self.members.get(parent)?;
            if issuer.membership() > current.joined_at.unwrap_or(current.issued_at) {
                return None;
            }
            current = issuer;
        }
    }

    pub fn merge(&mut self, data: BookData, now: u64) -> Result<()> {
        ensure!(
            data.v == 1
                && data
                    .owner
                    .as_ref()
                    .is_none_or(|id| *id == self.owner.device)
                && data.members.len() <= MAX_MEMBERS
                && data.removed.len() <= MAX_MEMBERS,
            "Invalid device book or a different managing computer"
        );
        let mut changed = false;
        if self.recovery.is_none()
            && let Some(anchor) = data.recovery
            && anchor.verify(&self.owner).is_ok()
        {
            self.recovery = Some(anchor);
            changed = true;
        }
        for item in data.removed {
            if !public_id(&item.device)
                || item.device == self.owner.device
                || item.by != self.owner.device
                || item.at > now.saturating_add(CLOCK_AHEAD)
                || now.saturating_sub(item.at) > REMOVAL_KEEP
                || self
                    .removed
                    .get(&item.device)
                    .is_some_and(|old| old.at >= item.at)
                || self
                    .members
                    .get(&item.device)
                    .is_some_and(|old| old.issued_at > item.at)
            {
                continue;
            }
            if self
                .owner
                .verify_text(
                    &unsigned_text("togle-reach-removal", &item)?,
                    &item.signature,
                )
                .is_ok()
            {
                self.members.remove(&item.device);
                self.removed.insert(item.device.clone(), item);
                changed = true;
            }
        }
        for pass in data.members {
            let id = &pass.keys.device;
            if self
                .removed
                .get(id)
                .is_some_and(|old| old.at >= pass.issued_at)
                || self
                    .members
                    .get(id)
                    .is_some_and(|old| old.issued_at >= pass.issued_at || old.keys != pass.keys)
                || pass.verify(&self.owner, now).is_err()
                || (*id == self.owner.device
                    && (pass.role != DeviceKind::Computer || pass.paired_by.is_some()))
                || (self.members.len() >= MAX_MEMBERS && !self.members.contains_key(id))
            {
                continue;
            }
            self.removed.remove(id);
            self.members.insert(id.clone(), pass);
            changed = true;
        }
        // Others refuse a book with more. The passes of the oldest ones are
        // the first that ended by themselves.
        while self.removed.len() > MAX_MEMBERS {
            let oldest = self.removed.values().min_by_key(|one| one.at);
            let Some(oldest) = oldest.map(|one| one.device.clone()) else {
                break;
            };
            self.removed.remove(&oldest);
        }
        if changed {
            self.revision = self
                .revision
                .checked_add(1)
                .context("Device roster revision overflow")?;
        }
        Ok(())
    }

    /// Verify a replacement named by the current group's pinned recovery key.
    /// The caller presents the replacement to the user before committing it.
    pub fn replacement(
        &self,
        mut proposed: BookData,
        account: &str,
        origin: &str,
        now: u64,
    ) -> Result<Self> {
        let old = self
            .recovery
            .as_ref()
            .context("The old group has no pinned recovery key")?;
        let proof = proposed
            .recovered_from
            .take()
            .context("The managing computer did not include a recovery proof")?;
        let fresh = proposed
            .recovery
            .as_ref()
            .context("The replacement has no recovery key")?;
        fresh.verify(&proof.owner)?;
        ensure!(
            old.account == account
                && proof.account == account
                && fresh.account == account
                && proof.origin == origin
                && proof.previous_owner == self.owner.device
                && proof.owner.device != self.owner.device
                && proof.recovery != old.key
                && proof.recovery == fresh.key
                && proof.at > 0
                && proof.at <= now.saturating_add(CLOCK_AHEAD),
            "The recovery proof does not match this account or group"
        );
        crate::identity::verify_signature(&old.key, &proof.message()?, &proof.recovery_proof)?;
        let mut replacement = Self::open(proof.owner.clone(), proposed, now)?;
        replacement.record_recovery(proof)?;
        replacement.revision = self
            .revision
            .checked_add(1)
            .context("Device roster revision overflow")?;
        Ok(replacement)
    }

    pub fn remove(&mut self, manager: &Identity, device: &str, now: u64) -> Result<Removal> {
        ensure!(
            manager.public_keys() == self.owner
                && device != self.owner.device
                && self
                    .members
                    .get(device)
                    .is_some_and(|pass| pass.issued_at <= now),
            "Remove this device from the managing computer"
        );
        let mut removal = Removal {
            device: device.into(),
            by: self.owner.device.clone(),
            at: now,
            signature: String::new(),
        };
        removal.signature = manager.sign_text(&unsigned_text("togle-reach-removal", &removal)?);
        self.merge(
            BookData {
                v: 1,
                owner: Some(self.owner.device.clone()),
                members: Vec::new(),
                removed: vec![removal.clone()],
                recovery: None,
                recovered_from: None,
            },
            now,
        )?;
        Ok(removal)
    }
}

impl RecoveryAnchor {
    fn verify(&self, owner: &DeviceKeys) -> Result<()> {
        ensure!(
            self.owner == owner.device
                && (1..=64).contains(&self.account.len())
                && self
                    .account
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                && self.key.len() == 43
                && self
                    .key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)),
            "Invalid device recovery anchor"
        );
        owner.verify_text(
            &unsigned_text("togle-reach-recovery-key-v1", self)?,
            &self.signature,
        )
    }
}

fn unsigned_text(domain: &str, signed: &impl Serialize) -> Result<String> {
    let mut body = serde_json::to_value(signed)?;
    body.as_object_mut()
        .context("Invalid signed device data")?
        .remove("signature");
    body.sort_all_objects();
    Ok(format!("{domain}\n{}", serde_json::to_string(&body)?))
}

fn public_id(id: &str) -> bool {
    id.len() == 22
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn signed_pass(
        owner: &Identity,
        keys: DeviceKeys,
        role: DeviceKind,
        parent: Option<String>,
        at: u64,
    ) -> Result<Pass> {
        let mut pass = Pass {
            v: 1,
            keys,
            name: "Fixture".into(),
            role,
            presence: None,
            starts: None,
            paired_by: parent,
            joined_at: Some(at),
            issued_at: at,
            expires_at: at + WEEK,
            issuer: owner.public_keys().device,
            signature: String::new(),
        };
        pass.signature = owner.sign_text(&unsigned_text("togle-reach-pass", &pass)?);
        Ok(pass)
    }

    pub(crate) fn fixture(owner: &Identity, peer: &Identity) -> Result<Roster> {
        fixture_at(owner, peer, 100)
    }

    pub(crate) fn fixture_at(owner: &Identity, peer: &Identity, at: u64) -> Result<Roster> {
        let keys = owner.public_keys();
        let data = BookData {
            v: 1,
            owner: Some(keys.device.clone()),
            members: vec![
                signed_pass(owner, keys.clone(), DeviceKind::Computer, None, at)?,
                signed_pass(owner, peer.public_keys(), DeviceKind::Phone, None, at)?,
            ],
            removed: Vec::new(),
            recovery: None,
            recovered_from: None,
        };
        Roster::open(keys, data, at)
    }

    #[test]
    fn a_group_takes_any_number_of_removals() -> Result<()> {
        let owner = Identity::fixture(7);
        let mut roster = fixture(&owner, &Identity::fixture(9))?;
        let mut last = String::new();
        for (index, number) in (20..=u8::MAX).enumerate().take(MAX_MEMBERS + 5) {
            let at = 1_000 + 10 * index as u64;
            let keys = Identity::fixture(number).public_keys();
            last.clone_from(&keys.device);
            let pass = signed_pass(&owner, keys, DeviceKind::Phone, None, at)?;
            let mut book = roster.snapshot();
            (book.members, book.removed) = (vec![pass], Vec::new());
            roster.merge(book, at)?;
            roster.remove(&owner, &last, at + 1)?;
        }
        let book = roster.snapshot();
        assert_eq!(book.removed.len(), MAX_MEMBERS);
        assert!(roster.was_removed(&last));
        // Another computer of the group still takes it.
        Roster::open(owner.public_keys(), book, 10_000)?;
        Ok(())
    }

    #[test]
    fn a_new_name_keeps_the_membership() -> Result<()> {
        let owner = Identity::fixture(7);
        let phone = Identity::fixture(9);
        let mut roster = fixture(&owner, &phone)?;
        let id = phone.public_keys().device;
        let before = roster.trusted(&id, 100).context("Fixture")?.clone();
        let old = roster.snapshot();
        roster.rename(&owner, &id, " Personal phone ", 100)?;
        let after = roster.trusted(&id, 101).context("Still paired")?;
        assert_eq!(after.name, "Personal phone");
        assert_eq!(after.membership(), before.membership());
        assert!(after.issued_at > before.issued_at);
        // An older book can't bring the old name back.
        roster.merge(old, 102)?;
        assert_eq!(
            roster.trusted(&id, 102).context("Still paired")?.name,
            "Personal phone"
        );
        let refused = |roster: &mut Roster, manager: &Identity, name: &str| {
            roster.rename(manager, &id, name, 103).is_err()
        };
        assert!(refused(&mut roster, &owner, "  "));
        assert!(refused(&mut roster, &owner, &"x".repeat(37)));
        assert!(refused(&mut roster, &owner, "fixture"));
        assert!(refused(&mut roster, &phone, "Phone"));
        Ok(())
    }

    #[test]
    fn removing_a_parent_revokes_inherited_membership_until_a_new_pairing() -> Result<()> {
        let owner = Identity::fixture(7);
        let laptop = Identity::fixture(8);
        let phone = Identity::fixture(9);
        let manager = owner.public_keys();
        let parent = signed_pass(
            &owner,
            laptop.public_keys(),
            DeviceKind::Computer,
            None,
            100,
        )?;
        let child = signed_pass(
            &owner,
            phone.public_keys(),
            DeviceKind::Phone,
            Some(parent.keys.device.clone()),
            101,
        )?;
        let data = BookData {
            v: 1,
            owner: Some(manager.device.clone()),
            removed: Vec::new(),
            members: vec![
                signed_pass(&owner, manager.clone(), DeviceKind::Computer, None, 99)?,
                parent.clone(),
                child.clone(),
            ],
            recovery: None,
            recovered_from: None,
        };
        let mut roster = Roster::open(manager, data.clone(), 102)?;
        let revision = roster.revision();
        assert!(roster.trusted(&child.keys.device, 102).is_some());
        roster.remove(&owner, &parent.keys.device, 103)?;
        assert!(roster.revision() > revision);
        roster.merge(data, 104)?;
        assert!(roster.trusted(&parent.keys.device, 104).is_none());
        assert!(roster.trusted(&child.keys.device, 104).is_none());
        let rejoined = signed_pass(&owner, parent.keys.clone(), DeviceKind::Computer, None, 105)?;
        roster.merge(
            BookData {
                v: 1,
                owner: Some(owner.public_keys().device),
                members: vec![rejoined],
                removed: Vec::new(),
                recovery: None,
                recovered_from: None,
            },
            105,
        )?;
        assert!(roster.trusted(&parent.keys.device, 105).is_some());
        assert!(roster.trusted(&child.keys.device, 105).is_none());
        Ok(())
    }
}
