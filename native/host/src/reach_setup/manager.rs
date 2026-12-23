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
                ManageDevices::Approve { .. } | ManageDevices::Remove { .. }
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
            let device = candidate.keys.device.clone();
            let existing = next.roster.trusted(&device, at).is_some();
            let welcome = next.admit_invited(identity, inviter, candidate.clone(), at)?;
            let snapshot = next.store_payload(identity, scope, at)?;
            relay
                .enroll_invited(&candidate, room, inviter)
                .context("Pair this device through a current invitation.")?;
            if let Err(error) = vault.save(Record::Membership, &snapshot) {
                if !existing {
                    let _ = relay.forget(&device);
                }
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

impl Drop for Owner {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap();
        state.status.online = false;
        state.status.invite = None;
        state.request = None;
        state.applying = false;
        if self.pending.is_some() {
            state.notice = Some(
                "The connection closed. Open a new invitation when the computer reconnects.".into(),
            );
        }
    }
}
