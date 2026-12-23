//! Adds another device from this one. This device opens the invitation and shows
//! who answered. The managing computer issues the pass.
use super::{Arrived, DeviceReader, now};
use crate::{
    DeviceKind, DeviceUpdateRequired, InviteProgress, OpenInvitation, PeerExchange, RoomEvent,
};
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::json;
use std::time::{Duration, Instant};

const EXPIRED: &str = "The invitation ran out of time. Create a new one.";
const INTERRUPTED: &str = "The connection was interrupted. Create a new invitation.";
const DECISION: Duration = Duration::from_secs(20);

pub enum InviteStep {
    /// Another device entered the invitation.
    Joined,
    /// Show this device before `approve`.
    Review {
        name: String,
        kind: DeviceKind,
    },
    Added,
}

pub struct DeviceInvite {
    reader: DeviceReader,
    open: OpenInvitation,
    joined: bool,
    greeted: Instant,
    /// When the person said yes, and whether the computer was asked.
    approved: Option<(Instant, bool)>,
}

impl DeviceReader {
    /// The reader has to be connected to the managing computer.
    pub fn invite(mut self) -> Result<DeviceInvite> {
        ensure!(
            self.remote == self.joined.roster.owner().device,
            "Add devices through the managing computer"
        );
        self.relay.set_idle_poll(Duration::from_millis(200))?;
        let open = OpenInvitation::create(&mut self.relay)?;
        Ok(DeviceInvite {
            reader: self,
            open,
            joined: false,
            greeted: Instant::now(),
            approved: None,
        })
    }
}

impl DeviceInvite {
    pub fn code(&self) -> &str {
        &self.open.code
    }

    pub fn expires(&self) -> u64 {
        self.open.expires
    }

    /// Handles what arrived in the last moment.
    pub fn poll(&mut self) -> Result<Option<InviteStep>> {
        ensure!(now()? < self.open.expires, EXPIRED);
        self.reach_computer()?;
        match self
            .reader
            .arrive(Instant::now() + Duration::from_secs(10))
            .map_err(interrupted)?
        {
            Arrived::Nothing => {}
            Arrived::Note(note) => {
                let mine = note["kind"] == "pair-decision" && note["room"] == *self.open.room;
                if mine && self.approved.take().is_some() {
                    if let Some(problem) = note["error"].as_str() {
                        bail!("{}", problem.chars().take(200).collect::<String>());
                    }
                    let joined = &self.reader.joined;
                    let welcome = self.open.exchange.pass_on(
                        &note["welcome"],
                        &joined.roster,
                        joined.relay_pass.account_id(),
                        now()?,
                    )?;
                    self.reader
                        .relay
                        .room_message(&welcome)
                        .map_err(interrupted)?;
                }
            }
            Arrived::Membership => {
                let reader = &mut self.reader;
                let roster = &reader.joined.roster;
                let (peer, hello) =
                    PeerExchange::begin(&reader.local, roster, &reader.remote, now()?)?;
                reader.relay.send(hello).map_err(interrupted)?;
                reader.peer = peer;
                self.greeted = Instant::now();
            }
        }
        while let Some(event) = self.reader.relay.next_room_event() {
            if let Some(step) = self.room(event)? {
                return Ok(Some(step));
            }
        }
        Ok(None)
    }

    fn room(&mut self, event: RoomEvent) -> Result<Option<InviteStep>> {
        let relay = &mut self.reader.relay;
        Ok(match event {
            RoomEvent::Peer if !self.joined => {
                self.joined = true;
                relay.room_message(&self.open.hello).map_err(interrupted)?;
                Some(InviteStep::Joined)
            }
            RoomEvent::Peer => None,
            RoomEvent::Message(frame) => match self.open.exchange.receive(&frame)? {
                InviteProgress::Reply(reply) => {
                    relay.room_message(&reply).map_err(interrupted)?;
                    None
                }
                InviteProgress::Review => {
                    self.open
                        .exchange
                        .candidate()
                        .map(|candidate| InviteStep::Review {
                            name: candidate.name.clone(),
                            kind: candidate.kind,
                        })
                }
                InviteProgress::Done => {
                    // The device is in the group, whatever becomes of the room.
                    let _ = relay.close_invite();
                    Some(InviteStep::Added)
                }
            },
            RoomEvent::Closed => bail!(if now()? >= self.open.expires {
                EXPIRED
            } else {
                "The other device left. Create a new invitation to try again."
            }),
        })
    }

    /// Keeps the connection to the managing computer, and asks it for the pass
    /// once the person said yes.
    fn reach_computer(&mut self) -> Result<()> {
        let reader = &mut self.reader;
        if !reader.peer.ready() {
            if self.greeted.elapsed() >= Duration::from_secs(2) {
                let hello = reader.peer.greet(&reader.joined.roster, now()?)?;
                reader.relay.send(hello).map_err(interrupted)?;
                self.greeted = Instant::now();
            }
        } else if let Some((_, asked @ false)) = &mut self.approved {
            let candidate = self
                .open
                .exchange
                .candidate()
                .ok_or_else(|| anyhow!("There is no device waiting to be added."))?;
            let request = json!({
                "kind": "pair-approval", "room": self.open.room, "candidate": candidate,
            });
            *asked = true;
            reader.send(&request).map_err(interrupted)?;
        }
        ensure!(
            self.approved
                .is_none_or(|(since, _)| since.elapsed() < DECISION),
            "Keep Togle open and up to date on your managing computer, then try again."
        );
        Ok(())
    }

    /// The person said yes to the device that `Review` named.
    pub fn approve(&mut self) -> Result<()> {
        ensure!(
            self.open.exchange.candidate().is_some(),
            "There is no device waiting to be added."
        );
        self.approved.get_or_insert((Instant::now(), false));
        Ok(())
    }

    /// Ends the invitation. The other device learns that it was turned away.
    pub fn cancel(mut self) {
        let relay = &mut self.reader.relay;
        if self.joined
            && let Ok(no) = self.open.exchange.refuse()
        {
            let _ = relay.room_message(&no);
        }
        let _ = relay.close_invite();
    }
}

/// A person can act on this and not on what the network said. An old host
/// keeps its own message.
fn interrupted(error: anyhow::Error) -> anyhow::Error {
    if error.is::<DeviceUpdateRequired>() {
        error
    } else {
        anyhow!(INTERRUPTED)
    }
}
