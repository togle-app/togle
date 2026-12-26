use crate::{DeviceKind, Identity, JoinedDevice, MemberPass, RelayEndpoint, Roster};
use anyhow::{Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

#[derive(Serialize, Deserialize)]
pub struct GroupDraft {
    scope: String,
    account: String,
    name: String,
    signing: [u8; 32],
    agreement: [u8; 32],
    recovery: [u8; 32],
}

impl Drop for GroupDraft {
    fn drop(&mut self) {
        self.signing.zeroize();
        self.agreement.zeroize();
        self.recovery.zeroize();
    }
}

impl GroupDraft {
    pub fn new(scope: &str, account: &str, name: &str) -> Result<Self> {
        let name = name.trim();
        ensure!(
            !name.is_empty()
                && name.encode_utf16().count() <= 60
                && !name.chars().any(char::is_control),
            "Choose a device name up to 60 characters"
        );
        let identity = Identity::generate()?;
        let mut recovery = Zeroizing::new([0; 32]);
        getrandom::fill(recovery.as_mut())
            .map_err(|_| anyhow!("Could not create a device recovery key"))?;
        Ok(Self {
            scope: scope.into(),
            account: account.into(),
            name: name.into(),
            signing: *identity.signing_secret(),
            agreement: *identity.agreement_secret(),
            recovery: *recovery,
        })
    }

    pub fn restore(payload: &str, scope: &str, account: &str) -> Result<Self> {
        let draft: Self = serde_json::from_str(payload)
            .map_err(|_| anyhow!("Could not open the saved device group"))?;
        ensure!(
            draft.scope == scope && draft.account == account,
            "The saved device group belongs to another account"
        );
        Ok(draft)
    }

    pub fn store_payload(&self) -> Result<Zeroizing<String>> {
        Ok(Zeroizing::new(serde_json::to_string(self)?))
    }

    pub fn recover_key(&self, manager: &Identity) -> Result<Zeroizing<String>> {
        let owner = self.identity().public_keys();
        ensure!(
            owner == manager.public_keys(),
            "Use the computer that manages your devices"
        );
        let code = Zeroizing::new(URL_SAFE_NO_PAD.encode(self.recovery));
        Ok(Zeroizing::new(format!(
            "togle-recovery:v1:{}:{}",
            owner.device, *code
        )))
    }

    pub fn create(
        &self,
        relay: &RelayEndpoint,
        access: &str,
        now: u64,
    ) -> Result<(Identity, JoinedDevice)> {
        let (manager, group, recovery) = self.membership(now)?;
        relay.create_group(&manager, &self.account, access, &recovery, now)?;
        Ok((manager, group))
    }

    /// The same group before any relay knows it.
    pub fn preview(&self, now: u64) -> Result<(Identity, JoinedDevice)> {
        let (manager, group, _) = self.membership(now)?;
        Ok((manager, group))
    }

    pub fn recover(
        &self,
        relay: &RelayEndpoint,
        access: &str,
        old: &str,
        now: u64,
    ) -> Result<(Identity, JoinedDevice)> {
        let (previous_owner, seed) = old
            .trim()
            .strip_prefix("togle-recovery:v1:")
            .and_then(|rest| rest.split_once(':'))
            .ok_or_else(|| anyhow!("Paste the complete Togle recovery key"))?;
        ensure!(
            previous_owner.len() == 22
                && previous_owner
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                && seed.len() == 43,
            "Paste the complete Togle recovery key"
        );
        let mut raw = Zeroizing::new([0; 32]);
        let count = URL_SAFE_NO_PAD
            .decode_slice(seed, raw.as_mut())
            .map_err(|_| anyhow!("Paste the complete Togle recovery key"))?;
        ensure!(count == raw.len(), "Paste the complete Togle recovery key");
        let previous = SigningKey::from_bytes(&raw);
        let (manager, mut group, recovery) = self.membership(now)?;
        let owner = manager.public_keys();
        ensure!(
            owner.device != previous_owner,
            "Recover from a different computer"
        );
        let proof = relay.recover_group(
            &manager,
            access,
            crate::roster::RecoveryProof {
                origin: String::new(),
                account: self.account.clone(),
                owner,
                recovery,
                previous_owner: previous_owner.into(),
                at: now,
                recovery_proof: String::new(),
            },
            &previous,
        )?;
        group.roster.record_recovery(proof)?;
        Ok((manager, group))
    }

    fn identity(&self) -> Identity {
        Identity::from_secret(&self.signing, &self.agreement)
    }

    fn membership(&self, now: u64) -> Result<(Identity, JoinedDevice, String)> {
        let manager = self.identity();
        let owner = manager.public_keys();
        let recovery = URL_SAFE_NO_PAD.encode(
            SigningKey::from_bytes(&self.recovery)
                .verifying_key()
                .to_bytes(),
        );
        let roster = Roster::start(&manager, &self.name, &self.account, &recovery, now)?;
        let pass = roster
            .trusted(&owner.device, now)
            .ok_or_else(|| anyhow!("The managing membership could not be created"))?;
        let credential = MemberPass::issue(&manager, &self.account, pass)?;
        let relay_pass = MemberPass::verify(
            owner,
            self.account.clone(),
            credential,
            &manager,
            DeviceKind::Computer,
            now,
        )?;
        Ok((
            manager,
            JoinedDevice {
                roster,
                relay_pass,
                acknowledgement: String::new(),
            },
            recovery,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Invitation, InviteExchange, InviteProgress, JoinExchange, JoinProgress};
    use ed25519_dalek::Signer;

    #[test]
    fn a_paired_device_requires_a_recovery_proof_for_its_current_group() -> Result<()> {
        let now = 1_797_811_200_000;
        let later = now + 7 * 86_400_000 + 1;
        let account = "fixture-account";
        let old = GroupDraft::new("dev-scope", account, "Original computer")?;
        let (manager, original, _) = old.membership(now)?;
        let original = original.store_payload(&manager, "dev-scope", now)?;
        assert!(JoinedDevice::restore(&original, "dev-scope", later).is_err());
        let next = GroupDraft::new("dev-scope", account, "Replacement computer")?;
        let (replacement, mut recovered, recovery) = next.membership(later)?;
        let relay = RelayEndpoint::parse("wss://togle-courier.togle.app/v1")?;
        assert!(
            recovered
                .verify_saved_replacement(&original, "dev-scope", &relay, later)
                .is_err()
        );
        let mut proof = crate::roster::RecoveryProof {
            origin: relay.origin().into(),
            account: account.into(),
            owner: replacement.public_keys(),
            recovery,
            previous_owner: manager.public_keys().device,
            at: later,
            recovery_proof: String::new(),
        };
        proof.recovery_proof = URL_SAFE_NO_PAD.encode(
            SigningKey::from_bytes(&old.recovery)
                .sign(proof.message()?.as_bytes())
                .to_bytes(),
        );
        recovered.roster.record_recovery(proof)?;
        recovered.verify_saved_replacement(&original, "dev-scope", &relay, later)?;
        let different_relay = RelayEndpoint::parse("wss://other.togle.app/v1")?;
        assert!(
            recovered
                .verify_saved_replacement(&original, "dev-scope", &different_relay, later)
                .is_err()
        );
        let (identity, another, _) =
            GroupDraft::new("dev-scope", account, "Other computer")?.membership(now)?;
        let another = another.store_payload(&identity, "dev-scope", now)?;
        assert!(
            recovered
                .verify_saved_replacement(&another, "dev-scope", &relay, later)
                .is_err()
        );
        Ok(())
    }

    /// DEV-06: a removed device, or one whose lease ran out, comes back with a
    /// new invitation from the computer that managed its group.
    #[test]
    fn a_device_pairs_again_with_the_computer_that_removed_it() -> Result<()> {
        let now = 1_797_811_200_000;
        let account = "fixture-account";
        let relay = RelayEndpoint::parse("wss://togle-courier.togle.app/v1")?;
        let draft = GroupDraft::new("dev-scope", account, "Desk")?;
        let (manager, mut desk, _) = draft.membership(now)?;
        // The group as the phone gets it, with what the phone keeps of it.
        let phone = |desk: &mut JoinedDevice, at| -> Result<_> {
            let identity = Identity::generate()?;
            let candidate = crate::Candidate {
                keys: identity.public_keys(),
                kind: DeviceKind::Phone,
                name: "Phone".into(),
                presence: None,
            };
            let pass = desk.roster.add_approved(&manager, candidate, at)?;
            let credential = MemberPass::issue(&manager, account, &pass)?;
            let relay_pass = MemberPass::verify(
                manager.public_keys(),
                account.into(),
                credential,
                &identity,
                DeviceKind::Phone,
                at,
            )?;
            let joined = JoinedDevice {
                roster: desk.roster.clone(),
                relay_pass,
                acknowledgement: String::new(),
            };
            Ok((identity, joined))
        };
        let (identity, mut joined) = phone(&mut desk, now)?;
        let expired = joined.store_payload(&identity, "dev-scope", now)?;
        let device = identity.public_keys().device;
        desk.roster.remove(&manager, &device, now + 1)?;
        let update = serde_json::from_value(serde_json::json!({"book": desk.roster.snapshot()}))?;
        let owner = manager.public_keys().device;
        assert!(
            joined
                .update_roster(&identity, &owner, update, now + 2)
                .is_err()
        );
        assert!(
            joined
                .store_payload(&identity, "dev-scope", now + 2)
                .is_err()
        );
        let removed = joined.ended_payload("dev-scope")?;
        assert!(JoinedDevice::has_ended(&removed, "dev-scope")?);
        assert!(!JoinedDevice::has_ended(&expired, "dev-scope")?);
        assert!(JoinedDevice::restore(&removed, "dev-scope", now + 2).is_err());
        assert!(JoinedDevice::restore_manager(&removed, "dev-scope", now + 2).is_err());

        let later = now + 3;
        let (_, again) = phone(&mut desk, later)?;
        let other = GroupDraft::new("dev-scope", account, "Other computer")?;
        let (_, other, _) = other.membership(later)?;
        for saved in [&removed, &expired] {
            again.verify_saved_replacement(saved, "dev-scope", &relay, later)?;
            // Another computer still has to prove that it replaces this one.
            assert!(
                other
                    .verify_saved_replacement(saved, "dev-scope", &relay, later)
                    .is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn a_group_keeps_its_manager_and_only_enrolls_the_reviewed_device() -> Result<()> {
        let now = 1_797_811_200_000;
        let draft = GroupDraft::new("dev-scope", "fixture-account", "Fixture owner")?;
        let stored = draft.store_payload()?;
        assert!(GroupDraft::restore(&stored, "other-scope", "fixture-account").is_err());
        let (manager, mut group, _) =
            GroupDraft::restore(&stored, "dev-scope", "fixture-account")?.membership(now)?;
        let (restored, _) = JoinedDevice::restore(
            &group.store_payload(&manager, "dev-scope", now)?,
            "dev-scope",
            now,
        )?;
        assert_eq!(manager.public_keys(), restored.public_keys());
        let phone = Identity::generate()?;
        let code = format!("togle-pair:v2:eA.{}:{}", "A".repeat(86), "AB".repeat(32));
        let (mut invite, frame) = InviteExchange::open(Invitation::parse(&code)?, &[7; 16])?;
        let mut join = JoinExchange::new(
            Invitation::parse(&code)?,
            &[7; 16],
            &phone,
            DeviceKind::Phone,
            "Test phone",
            None,
        )?;
        let JoinProgress::Reply(frame) = join.receive(&frame, &phone, now)? else {
            panic!("Phone did not send its offer");
        };
        let InviteProgress::Reply(frame) = invite.receive(&frame)? else {
            panic!("Managing computer did not confirm the exchange");
        };
        let JoinProgress::Reply(frame) = join.receive(&frame, &phone, now)? else {
            panic!("Phone did not send its identity");
        };
        assert!(matches!(invite.receive(&frame)?, InviteProgress::Review));
        assert!(
            group
                .roster
                .trusted(&phone.public_keys().device, now)
                .is_none()
        );
        let reviewed = invite.candidate().unwrap();
        assert_eq!(reviewed.keys, phone.public_keys());
        let approved = group.roster.add_approved(&manager, reviewed.clone(), now)?;
        let frame = invite.welcome(&group.roster, &approved, "fixture-account", &manager, now)?;
        let JoinProgress::Joined(joined) = join.receive(&frame, &phone, now)? else {
            panic!("Phone did not verify its welcome");
        };
        assert_eq!(joined.roster.owner(), &manager.public_keys());
        assert!(matches!(
            invite.receive(&joined.acknowledgement)?,
            InviteProgress::Done
        ));
        assert!(invite.receive(&joined.acknowledgement).is_err());
        let week = 7 * 86_400_000;
        let expired = group.store_payload(&manager, "dev-scope", now)?;
        assert!(JoinedDevice::restore(&expired, "dev-scope", now + week).is_err());
        let (same_manager, restored_group) =
            JoinedDevice::restore_manager(&expired, "dev-scope", now + week)?;
        assert_eq!(same_manager.public_keys(), manager.public_keys());
        let still_member = restored_group
            .roster
            .trusted(&phone.public_keys().device, now + week)
            .unwrap();
        assert_eq!(still_member.membership(), approved.membership());
        assert!(group.renew_manager(&manager, now + week - 50_000)?);
        let renewal =
            group.roster_note(&manager, &phone.public_keys().device, now + week - 50_000)?;
        let mut joined = *joined;
        assert!(joined.update_roster(
            &phone,
            &manager.public_keys().device,
            serde_json::from_value(renewal)?,
            now + week - 50_000
        )?);
        assert!(
            joined
                .store_payload(&phone, "dev-scope", now + week)
                .is_ok()
        );
        Ok(())
    }
}
