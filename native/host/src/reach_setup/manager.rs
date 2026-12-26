use super::{
    now,
    vault::{Record, Vault},
};
use anyhow::{Context, Result, anyhow, ensure};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use togle_native_reach::{
    Candidate, Courier, DeviceKind, Identity, InviteExchange, InviteProgress, JoinedDevice,
    OpenInvitation, RoomEvent, Roster,
};
use togle_session::{DeviceInvitation, DeviceManager, ManageDevices, SecretText};

#[derive(Default)]
pub struct Manager {
    pub status: DeviceManager,
    pub notice: Option<String>,
    request: Option<ManageDevices>,
    applying: bool,
}

impl Manager {
    pub fn applying(&self) -> bool {
        self.applying || self.request.is_some()
    }

    pub fn queue(&mut self, request: ManageDevices) -> Result<()> {
        ensure!(
            self.status.online,
            "Open Devices on the connected managing computer"
        );
        ensure!(
            self.request.is_none() && !self.applying,
            "Wait for the current device change"
        );
        self.request = Some(request);
        self.notice = None;
        Ok(())
    }
}

struct Pending {
    exchange: InviteExchange,
    hello: Option<String>,
    expires: u64,
}

pub struct Owner {
    state: Arc<Mutex<Manager>>,
    pending: Option<Pending>,
}

impl Owner {
    pub fn connect(state: Arc<Mutex<Manager>>) -> Self {
        state.lock().unwrap().status.online = true;
        Self {
            state,
            pending: None,
        }
    }

    pub fn service(
        &mut self,
        relay: &mut Courier,
        identity: &Identity,
        joined: &mut JoinedDevice,
        vault: &Vault,
        scope: &str,
    ) -> Result<Option<Roster>> {
        let at = now()?;
        let request = {
            let mut state = self.state.lock().unwrap();
            let request = state.request.take();
            state.applying = request.is_some();
            request
        };
        let previous = if let Some(request) = request {
            let previous = matches!(
                &request,
                ManageDevices::Approve { .. }
                    | ManageDevices::Remove { .. }
                    | ManageDevices::Rename { .. }
            )
            .then(|| joined.roster.clone());
            let result = match request {
                ManageDevices::Invite => self.invite(relay),
                ManageDevices::Cancel => self.close(relay, None),
                ManageDevices::Approve { device } => {
                    self.approve(relay, identity, joined, vault, scope, at, &device)
                }
                ManageDevices::Remove { device } => {
                    self.remove(relay, identity, joined, vault, scope, &device)
                }
                ManageDevices::Rename { device, name } => rename(
                    identity,
                    joined,
                    vault,
                    (scope, at),
                    device.as_deref(),
                    &name,
                ),
            };
            let mut state = self.state.lock().unwrap();
            state.applying = false;
            if let Err(error) = result {
                state.notice = Some(error.to_string());
            }
            previous
        } else {
            None
        };
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.expires <= at)
        {
            self.close(relay, Some("The invitation expired"))?;
        }
        while let Some(event) = relay.next_room_event() {
            if let Err(error) = self.receive(event, relay) {
                self.close(relay, Some(&error.to_string()))?;
            }
        }
        Ok(previous)
    }

    fn invite(&mut self, relay: &mut Courier) -> Result<()> {
        ensure!(self.pending.is_none(), "Close the current invitation first");
        let open = OpenInvitation::create(relay)?;
        self.pending = Some(Pending {
            exchange: open.exchange,
            hello: Some(open.hello),
            expires: open.expires,
        });
        self.state.lock().unwrap().status.invite = Some(DeviceInvitation::Share {
            code: SecretText(open.code.to_string()),
            expires_at: open.expires,
        });
        Ok(())
    }

    fn receive(&mut self, event: RoomEvent, relay: &mut Courier) -> Result<()> {
        let Some(pending) = self.pending.as_mut() else {
            return Ok(());
        };
        match event {
            RoomEvent::Peer => {
                if let Some(hello) = pending.hello.take() {
                    relay.room_message(&hello)?;
                }
            }
            RoomEvent::Message(frame) => match pending.exchange.receive(&frame)? {
                InviteProgress::Reply(reply) => relay.room_message(&reply)?,
                InviteProgress::Review => {
                    let candidate = pending
                        .exchange
                        .candidate()
                        .context("The invitation could not be reviewed")?;
                    let role = match candidate.kind {
                        DeviceKind::Computer => "Computer",
                        DeviceKind::Phone => "Phone",
                        DeviceKind::Server => "Server",
                    };
                    self.state.lock().unwrap().status.invite = Some(DeviceInvitation::Review {
                        device: candidate.keys.device.clone(),
                        name: candidate.name.clone(),
                        role: role.into(),
                        expires_at: pending.expires,
                    });
                }
                InviteProgress::Done => self.close(relay, Some("Device paired"))?,
            },
            RoomEvent::Closed => self.close(relay, Some("The invitation closed"))?,
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn approve(
        &mut self,
        relay: &mut Courier,
        identity: &Identity,
        joined: &mut JoinedDevice,
        vault: &Vault,
        scope: &str,
        at: u64,
        device: &str,
    ) -> Result<()> {
        let pending = self
            .pending
            .as_mut()
            .filter(|pending| pending.expires > at)
            .context("The invitation expired")?;
        let candidate = pending
            .exchange
            .candidate()
            .filter(|candidate| candidate.keys.device == device)
            .context("Review the device in the current invitation")?
            .clone();
        let mut next =
            JoinedDevice::restore(&joined.store_payload(identity, scope, at)?, scope, at)?.1;
        let existing = next.roster.trusted(device, at).is_some();
        one_phone(&next.roster, &candidate, at)?;
        let pass = next.roster.add_approved(identity, candidate.clone(), at)?;
        let welcome = pending.exchange.welcome(
            &next.roster,
            &pass,
            next.relay_pass.account_id(),
            identity,
            at,
        )?;
        let snapshot = next.store_payload(identity, scope, at)?;
        self.state.lock().unwrap().status.invite = Some(DeviceInvitation::Enrolling {
            name: candidate.name.clone(),
            expires_at: pending.expires,
        });
        if let Err(error) = relay.enroll(&candidate) {
            let _ = self.close(relay, None);
            return Err(error);
        }
        if let Err(error) = vault.save(Record::Membership, &snapshot) {
            if !existing {
                let _ = relay.forget(device);
            }
            let _ = self.close(relay, None);
            return Err(error);
        }
        *joined = next;
        relay.room_message(&welcome)?;
        Ok(())
    }

    /// A device of the group reviewed another device on its own screen and asks
    /// for a pass. The relay checks that it opened this invitation. Returns the
    /// answer and whether the group changed.
    #[allow(clippy::too_many_arguments)]
    pub fn admit(
        &mut self,
        relay: &mut Courier,
        identity: &Identity,
        joined: &mut JoinedDevice,
        vault: &Vault,
        scope: &str,
        inviter: &str,
        request: &Value,
    ) -> Option<(Value, bool)> {
        let room = request["room"].as_str()?;
        let answer = (|| {
            let at = now()?;
            let candidate: Candidate = serde_json::from_value(request["candidate"].clone())
                .map_err(|_| anyhow!("The new device could not be checked."))?;
            let mut next =
                JoinedDevice::restore(&joined.store_payload(identity, scope, at)?, scope, at)?.1;
            one_phone(&next.roster, &candidate, at)?;
            let welcome = next.admit_invited(identity, inviter, candidate.clone(), at)?;
            let snapshot = next.store_payload(identity, scope, at)?;
            relay
                .enroll_invited(&candidate, room, inviter)
                .context("Pair this device through a current invitation.")?;
            if let Err(error) = vault.save(Record::Membership, &snapshot) {
                // It was no member before, so the relay can forget it again.
                let _ = relay.forget(&candidate.keys.device);
                return Err(error);
            }
            *joined = next;
            anyhow::Ok(welcome)
        })();
        let mut reply = json!({ "kind": "pair-decision", "room": room });
        let added = answer.is_ok();
        match answer {
            Ok(welcome) => reply["welcome"] = welcome,
            Err(error) => reply["error"] = error.to_string().into(),
        }
        Some((reply, added))
    }

    fn remove(
        &mut self,
        relay: &mut Courier,
        identity: &Identity,
        joined: &mut JoinedDevice,
        vault: &Vault,
        scope: &str,
        device: &str,
    ) -> Result<()> {
        ensure!(self.pending.is_none(), "Close the current invitation first");
        let at = now()?;
        let current = joined.store_payload(identity, scope, at)?;
        let mut next = JoinedDevice::restore(&current, scope, at)?.1;
        next.roster.remove(identity, device, at)?;
        vault.save(
            Record::Membership,
            &next.store_payload(identity, scope, at)?,
        )?;
        *joined = next;
        // Persist the local revocation before the network command. Peer authorization
        // stops here even if the relay cannot confirm the removal.
        relay.forget(device)?;
        self.state.lock().unwrap().notice = Some("Device removed".into());
        Ok(())
    }

    fn close(&mut self, relay: &mut Courier, notice: Option<&str>) -> Result<()> {
        self.pending = None;
        let mut state = self.state.lock().unwrap();
        state.status.invite = None;
        state.notice = notice.map(str::to_owned);
        drop(state);
        relay.close_invite()
    }
}

/// Removes a device while no relay connects this computer, so that its access
/// ends here at once. The relay hears of it with the next connection.
pub fn remove_offline(vault: &Vault, scope: &str, device: &str, at: u64) -> Result<()> {
    let (identity, mut joined) = reopened(vault, scope, at)?;
    joined.roster.remove(&identity, device, at)?;
    vault.save(
        Record::Membership,
        &joined.store_payload(&identity, scope, at)?,
    )
}

/// Gives a device its new name while no relay connects this computer. The
/// others hear of it with the next connection.
pub fn rename_offline(
    vault: &Vault,
    scope: &str,
    device: Option<&str>,
    name: &str,
    at: u64,
) -> Result<()> {
    let (identity, mut joined) = reopened(vault, scope, at)?;
    rename(&identity, &mut joined, vault, (scope, at), device, name)
}

/// The group as this computer keeps it.
fn reopened(vault: &Vault, scope: &str, at: u64) -> Result<(Identity, JoinedDevice)> {
    let data = vault
        .read(Record::Membership)?
        .context("Pair this computer first")?;
    JoinedDevice::restore(&data, scope, at)
        .or_else(|_| JoinedDevice::restore_manager(&data, scope, at))
}

/// A group has one phone. A phone that is in it already can pair again.
fn one_phone(roster: &Roster, candidate: &Candidate, at: u64) -> Result<()> {
    let other = |pass: &togle_native_reach::Pass| {
        pass.role == DeviceKind::Phone && pass.keys.device != candidate.keys.device
    };
    ensure!(
        candidate.kind != DeviceKind::Phone || !roster.devices(at).any(other),
        "You already have a paired phone. Remove it before pairing another."
    );
    Ok(())
}

/// Saves the new name of a device. Without a device it is this computer.
fn rename(
    identity: &Identity,
    joined: &mut JoinedDevice,
    vault: &Vault,
    (scope, at): (&str, u64),
    device: Option<&str>,
    name: &str,
) -> Result<()> {
    let own = identity.public_keys().device;
    let device = device.unwrap_or(&own);
    let current = joined.store_payload(identity, scope, at)?;
    let mut next = JoinedDevice::restore(&current, scope, at)?.1;
    next.roster.rename(identity, device, name, at)?;
    vault.save(
        Record::Membership,
        &next.store_payload(identity, scope, at)?,
    )?;
    *joined = next;
    // Geni and the other windows on this computer use its new name too.
    if device == own {
        crate::computer::rename(name.trim())?;
    }
    Ok(())
}

impl Drop for Owner {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.status.online = false;
        state.status.invite = None;
        let request = state.request.take();
        state.applying = false;
        if matches!(request, Some(ManageDevices::Remove { .. })) {
            state.notice = Some("The connection closed first. Remove the device again.".into());
        } else if self.pending.is_some() {
            state.notice = Some(
                "The connection closed. Open a new invitation when the computer reconnects.".into(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_native_reach::GroupDraft;

    const NOW: u64 = 1_797_811_200_000;

    #[test]
    fn a_group_takes_one_phone() -> Result<()> {
        let draft = GroupDraft::new("dev-scope", "fixture-account", "Desk")?;
        let (manager, mut book) = draft.preview(NOW)?;
        let device = |kind, name: &str| -> Result<Candidate> {
            Ok(Candidate {
                keys: Identity::generate()?.public_keys(),
                kind,
                name: name.into(),
                presence: None,
            })
        };
        let first = device(DeviceKind::Phone, "Phone")?;
        one_phone(&book.roster, &first, NOW)?;
        book.roster.add_approved(&manager, first.clone(), NOW)?;
        // The same phone can pair again.
        one_phone(&book.roster, &first, NOW)?;
        let second = device(DeviceKind::Phone, "Tablet")?;
        assert!(one_phone(&book.roster, &second, NOW).is_err());
        one_phone(&book.roster, &device(DeviceKind::Computer, "Laptop")?, NOW)?;
        Ok(())
    }

    /// PLN cancel: after the end of Pro the relay connects nobody, and the
    /// managing computer can still take a device out of its group.
    #[test]
    fn a_device_leaves_the_group_without_a_connection() -> Result<()> {
        let root = tempfile::tempdir()?;
        let vault = Vault::new(root.path())?;
        let draft = GroupDraft::new("dev-scope", "fixture-account", "Desk")?;
        let (manager, mut book) = draft.preview(NOW)?;
        let phone = Identity::generate()?.public_keys();
        let candidate = Candidate {
            keys: phone.clone(),
            kind: DeviceKind::Phone,
            name: "Phone".into(),
            presence: None,
        };
        book.roster.add_approved(&manager, candidate, NOW)?;
        let saved = book.store_payload(&manager, "dev-scope", NOW)?;
        const DAY: u64 = 86_400_000;
        // It can also get another name there.
        vault.save(Record::Membership, &saved)?;
        let at = NOW + DAY;
        rename_offline(&vault, "dev-scope", Some(&phone.device), "Pixel", at)?;
        assert!(rename_offline(&vault, "dev-scope", Some("nobody"), "Pixel", at).is_err());
        let named = vault.read(Record::Membership)?.unwrap();
        let (_, joined) = JoinedDevice::restore(&named, "dev-scope", at)?;
        let pass = joined.roster.trusted(&phone.device, at).unwrap();
        assert_eq!(pass.name, "Pixel");
        // The second time the membership ran out meanwhile.
        for at in [NOW + DAY, NOW + 30 * DAY] {
            vault.save(Record::Membership, &saved)?;
            remove_offline(&vault, "dev-scope", &phone.device, at)?;
            let left = vault.read(Record::Membership)?.unwrap();
            let (_, joined) = JoinedDevice::restore(&left, "dev-scope", at)?;
            assert!(joined.roster.trusted(&phone.device, at).is_none());
            assert!(joined.roster.was_removed(&phone.device));
            let own = &manager.public_keys().device;
            assert!(joined.roster.trusted(own, at).is_some());
            assert!(remove_offline(&vault, "dev-scope", own, at).is_err());
        }
        vault.remove_test_key()
    }
}
