//! A member can invite another device. The managing computer issues the pass,
//! and the member hands it to the device that it reviewed on its own screen.
use super::{
    Candidate, InviteExchange, InviteState, JoinedDevice, Message, Welcome, sealed_welcome,
    valid_name,
};
use crate::{Courier, Identity, Invitation, MemberPass, Roster};
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::Value;
use zeroize::Zeroizing;

const UNVERIFIED: &str =
    "The managing computer could not verify this device. Try a new invitation.";

/// An invitation that waits at the relay for one device.
pub struct OpenInvitation {
    pub code: Zeroizing<String>,
    pub room: String,
    pub expires: u64,
    pub exchange: InviteExchange,
    /// The first message, for the device that enters the invitation.
    pub hello: String,
}

impl OpenInvitation {
    pub fn create(relay: &mut Courier) -> Result<Self> {
        let mut session = [0; 16];
        let mut secret = Zeroizing::new([0; 32]);
        getrandom::fill(&mut session).map_err(|_| anyhow!("Could not create the invitation"))?;
        getrandom::fill(secret.as_mut()).map_err(|_| anyhow!("Could not create the invitation"))?;
        let (room, expires) = relay.open_invite(&session)?;
        let mut code = Zeroizing::new(format!("togle-pair:v2:{room}:"));
        for byte in secret.iter() {
            use std::fmt::Write;
            write!(code, "{byte:02X}")?;
        }
        let opened =
            Invitation::parse(&code).and_then(|invite| InviteExchange::open(invite, &session));
        match opened {
            Ok((exchange, hello)) => Ok(Self {
                code,
                room,
                expires,
                exchange,
                hello,
            }),
            Err(error) => {
                relay.close_invite()?;
                Err(error)
            }
        }
    }
}

impl JoinedDevice {
    /// Adds the device that the member `inviter` reviewed. The answer is for
    /// that member alone.
    pub fn admit_invited(
        &mut self,
        manager: &Identity,
        inviter: &str,
        candidate: Candidate,
        now: u64,
    ) -> Result<Value> {
        ensure!(
            valid_name(candidate.name.trim()),
            "The other device sent an invalid name"
        );
        let pass = self.roster.add_invited(manager, candidate, inviter, now)?;
        let account = self.relay_pass.account_id();
        let welcome = Welcome::issue(&self.roster, &pass, account, manager, now)?;
        Ok(serde_json::to_value(welcome)?)
    }
}

impl InviteExchange {
    /// The person turned the device away.
    pub fn refuse(&mut self) -> Result<String> {
        self.0 = InviteState::Closed;
        Ok(serde_json::to_string(&Message::No)?)
    }

    /// Checks the pass that the managing computer issued and seals it for the
    /// device under review.
    pub fn pass_on(
        &mut self,
        welcome: &Value,
        roster: &Roster,
        account: &str,
        now: u64,
    ) -> Result<String> {
        let InviteState::Reviewing(key, candidate) =
            std::mem::replace(&mut self.0, InviteState::Closed)
        else {
            bail!("There is no device waiting to be added.");
        };
        let welcome: Welcome =
            serde_json::from_value(welcome.clone()).map_err(|_| anyhow!(UNVERIFIED))?;
        let owner = roster.owner();
        let holds = welcome.adder.keys == *owner
            && welcome.adder.verify(owner, now).is_ok()
            && welcome.pass.keys == candidate.keys
            && welcome.pass.role == candidate.kind
            && welcome.pass.verify(owner, now).is_ok()
            && welcome.relay_pass.account == account
            && MemberPass::covers(owner, account, &welcome.relay_pass.pass, &welcome.pass, now);
        if !holds {
            bail!(UNVERIFIED);
        }
        let frame = sealed_welcome(&key, &welcome)?;
        self.0 = InviteState::Welcomed;
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DeviceKind, GroupDraft, InviteProgress, JoinExchange, JoinProgress, PeerExchange,
        PeerMessage,
    };
    use anyhow::Context;

    const NOW: u64 = 1_797_811_200_000;
    const ACCOUNT: &str = "fixture-account";

    struct Group {
        manager: Identity,
        book: JoinedDevice,
        phone: Identity,
        roster: Roster,
    }

    fn group() -> Result<Group> {
        let draft = GroupDraft::new("dev-scope", ACCOUNT, "Desk")?;
        let (manager, mut book) = draft.preview(NOW)?;
        let phone = Identity::generate()?;
        let member = Candidate {
            keys: phone.public_keys(),
            kind: DeviceKind::Phone,
            name: "My phone".into(),
            presence: None,
        };
        book.roster.add_approved(&manager, member, NOW)?;
        let roster = Roster::open(manager.public_keys(), book.roster.snapshot(), NOW)?;
        Ok(Group {
            manager,
            book,
            phone,
            roster,
        })
    }

    /// Runs the exchange until this phone shows who wants to join.
    fn reviewed(guest: &Identity) -> Result<(InviteExchange, JoinExchange)> {
        let code = format!("togle-pair:v2:eA.{}:{}", "A".repeat(86), "AB".repeat(32));
        let (mut invite, mut frame) = InviteExchange::open(Invitation::parse(&code)?, &[7; 16])?;
        let mut join = JoinExchange::new(
            Invitation::parse(&code)?,
            &[7; 16],
            guest,
            DeviceKind::Computer,
            "Laptop",
            None,
        )?;
        for _ in 0..2 {
            let JoinProgress::Reply(answer) = join.receive(&frame, guest, NOW)? else {
                bail!("The new device joined too early");
            };
            match invite.receive(&answer)? {
                InviteProgress::Reply(next) => frame = next,
                InviteProgress::Review => return Ok((invite, join)),
                InviteProgress::Done => bail!("The invitation ended too early"),
            }
        }
        bail!("The invitation showed no device")
    }

    #[test]
    fn a_phone_adds_a_device_with_the_pass_of_the_managing_computer() -> Result<()> {
        let mut group = group()?;
        let inviter = group.phone.public_keys().device;
        let guest = Identity::generate()?;
        let (mut invite, mut join) = reviewed(&guest)?;
        let candidate = invite.candidate().context("No device to review")?.clone();
        assert_eq!(candidate.name, "Laptop");
        let welcome = group
            .book
            .admit_invited(&group.manager, &inviter, candidate, NOW)?;
        let frame = invite.pass_on(&welcome, &group.roster, ACCOUNT, NOW)?;
        let JoinProgress::Joined(joined) = join.receive(&frame, &guest, NOW)? else {
            bail!("The new device did not join");
        };
        let id = guest.public_keys().device;
        let pass = joined.roster.trusted(&id, NOW).context("No membership")?;
        assert_eq!(pass.paired_by.as_deref(), Some(inviter.as_str()));
        assert_eq!(
            joined.roster.added_by(pass).map(|by| by.name.as_str()),
            Some("My phone")
        );
        assert!(matches!(
            invite.receive(&joined.acknowledgement)?,
            InviteProgress::Done
        ));
        // Removing the phone removes what it added.
        group
            .book
            .roster
            .remove(&group.manager, &inviter, NOW + 1)?;
        assert!(group.book.roster.trusted(&id, NOW + 1).is_none());
        Ok(())
    }

    #[test]
    fn a_pass_for_another_device_never_reaches_the_new_one() -> Result<()> {
        let mut group = group()?;
        let inviter = group.phone.public_keys().device;
        let other = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind: DeviceKind::Computer,
            name: "Laptop".into(),
            presence: None,
        };
        let wrong = group
            .book
            .admit_invited(&group.manager, &inviter, other, NOW)?;
        for (welcome, account) in [
            (&wrong, ACCOUNT),
            (&Value::Null, ACCOUNT),
            (&wrong, "another-account"),
        ] {
            let (mut invite, _) = reviewed(&Identity::generate()?)?;
            let problem = invite
                .pass_on(welcome, &group.roster, account, NOW)
                .unwrap_err();
            assert_eq!(problem.to_string(), UNVERIFIED);
        }
        Ok(())
    }

    #[test]
    fn only_a_member_invites_and_a_removed_device_needs_the_managing_computer() -> Result<()> {
        let mut group = group()?;
        let inviter = group.phone.public_keys().device;
        let guest = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind: DeviceKind::Phone,
            name: "Tablet".into(),
            presence: None,
        };
        let id = guest.keys.device.clone();
        let stranger = Identity::generate()?.public_keys().device;
        assert!(
            group
                .book
                .admit_invited(&group.manager, &stranger, guest.clone(), NOW)
                .is_err()
        );
        group
            .book
            .admit_invited(&group.manager, &inviter, guest.clone(), NOW)?;
        group.book.roster.remove(&group.manager, &id, NOW + 1)?;
        let again = group
            .book
            .admit_invited(&group.manager, &inviter, guest, NOW + 2);
        assert_eq!(
            again.unwrap_err().to_string(),
            "Approve this previously removed device on your managing computer."
        );
        Ok(())
    }

    #[test]
    fn a_member_cannot_change_a_device_that_is_in_the_group() -> Result<()> {
        let mut group = group()?;
        let inviter = group.phone.public_keys().device;
        let laptop = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind: DeviceKind::Computer,
            name: "Laptop".into(),
            presence: None,
        };
        let id = laptop.keys.device.clone();
        let roster = &mut group.book.roster;
        roster.add_approved(&group.manager, laptop.clone(), NOW)?;
        let before = roster.trusted(&id, NOW).context("No laptop")?.clone();
        for name in ["Desk 2", "Laptop"] {
            let renamed = Candidate {
                name: name.into(),
                ..laptop.clone()
            };
            let answer = group
                .book
                .admit_invited(&group.manager, &inviter, renamed, NOW + 1);
            assert_eq!(
                answer.unwrap_err().to_string(),
                "This device is in your group already. Change it on your managing computer."
            );
        }
        let after = group.book.roster.trusted(&id, NOW + 1);
        let after = after.context("No laptop")?;
        assert_eq!((&after.name, after.issued_at), (&before.name, NOW));
        Ok(())
    }

    #[test]
    fn a_device_that_a_member_adds_has_a_name_of_its_own() -> Result<()> {
        let mut group = group()?;
        let inviter = group.phone.public_keys().device;
        let mut guest = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind: DeviceKind::Computer,
            name: " desk ".into(),
            presence: None,
        };
        let answer = group
            .book
            .admit_invited(&group.manager, &inviter, guest.clone(), NOW);
        assert_eq!(
            answer.unwrap_err().to_string(),
            "Another device is called \u{201c}desk\u{201d}. Give the new device its own name, \
             then invite it again."
        );
        let id = guest.keys.device.clone();
        assert!(group.book.roster.trusted(&id, NOW).is_none());
        guest.name = " Laptop ".into();
        group
            .book
            .admit_invited(&group.manager, &inviter, guest, NOW)?;
        let pass = group.book.roster.trusted(&id, NOW).context("No laptop")?;
        assert_eq!(pass.name, "Laptop");
        assert_eq!(pass.paired_by.as_deref(), Some(inviter.as_str()));
        Ok(())
    }

    /// The decision travels on the connection that both devices already have.
    #[test]
    fn the_decision_arrives_before_the_new_book_replaces_the_connection() -> Result<()> {
        let mut group = group()?;
        let owner = group.manager.public_keys().device;
        let inviter = group.phone.public_keys().device;
        let (mut desk, first) = PeerExchange::begin(&group.manager, &group.roster, &inviter, NOW)?;
        let (mut phone, second) = PeerExchange::begin(&group.phone, &group.roster, &owner, NOW)?;
        let mut waiting = std::collections::VecDeque::from([(false, first), (true, second)]);
        while let Some((to_desk, packet)) = waiting.pop_front() {
            let event = if to_desk {
                desk.receive(&group.manager, &group.roster, NOW, packet)?
            } else {
                phone.receive(&group.phone, &group.roster, NOW, packet)?
            };
            if let PeerMessage::Send(packets) = event {
                waiting.extend(packets.into_iter().map(|packet| (!to_desk, packet)));
            }
        }
        let guest = Candidate {
            keys: Identity::generate()?.public_keys(),
            kind: DeviceKind::Phone,
            name: "Tablet".into(),
            presence: None,
        };
        let request = serde_json::json!({
            "kind": "pair-approval", "room": "room", "candidate": guest,
        });
        let asked = phone.seal(&request, &group.roster, NOW)?;
        let PeerMessage::Application(note) =
            desk.receive(&group.manager, &group.roster, NOW, asked)?
        else {
            bail!("The computer did not get the request");
        };
        let candidate = serde_json::from_value(note["candidate"].clone())?;
        let welcome = group
            .book
            .admit_invited(&group.manager, &inviter, candidate, NOW)?;
        ensure!(desk.seal(&welcome, &group.book.roster, NOW).is_err());
        Ok(())
    }
}
