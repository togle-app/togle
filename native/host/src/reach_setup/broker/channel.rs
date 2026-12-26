//! One packet of another device, without the relay that carried it.
use anyhow::Result;
use togle_native_reach::{EncryptedBox, Identity, JoinedDevice, PeerExchange, PeerMessage};

/// This device with its group, as it is now.
#[derive(Clone, Copy)]
pub struct Side<'a> {
    pub identity: &'a Identity,
    pub joined: &'a JoinedDevice,
}

/// Takes a packet for this secure channel. What lands in `out` goes to the
/// relay in that order and before any answer, also after an error.
///
/// The computer that manages the group sends its list as soon as a channel is
/// open. The other device may have been away when a device was removed, renamed
/// or renewed, or this host may have started again since then. Nobody can say
/// which list the other one has, so it always gets this one. A device that has
/// it already changes nothing, and so does every earlier version.
///
/// The two can know different lists here. A channel rests on the keys of both
/// and on what each of them trusts by itself. So the note is sealed with the
/// list of this side, which is the one that its channel began with.
pub fn take(
    side: Side<'_>,
    peer: &mut PeerExchange,
    packet: EncryptedBox,
    at: u64,
    out: &mut Vec<EncryptedBox>,
) -> Result<PeerMessage> {
    let device = packet.from.clone();
    let roster = &side.joined.roster;
    let was_open = peer.ready();
    let event = match peer.receive(side.identity, roster, at, packet)? {
        PeerMessage::Send(packets) => {
            out.extend(packets);
            PeerMessage::Ignore
        }
        event => event,
    };
    let opened = !was_open && peer.ready();
    if opened && side.identity.public_keys() == *roster.owner() {
        let note = side.joined.roster_note(side.identity, &device, at)?;
        out.push(peer.seal(&note, roster, at)?);
    }
    Ok(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context, bail};
    use std::collections::{BTreeSet, VecDeque};
    use togle_native_reach::{
        DeviceKind, GroupDraft, Invitation, InviteExchange, InviteProgress, JoinExchange,
        JoinProgress, RosterUpdate,
    };

    const NOW: u64 = 1_797_811_200_000;
    const DAY: u64 = 86_400_000;
    const SCOPE: &str = "dev-scope";

    struct Device {
        identity: Identity,
        joined: JoinedDevice,
    }

    impl Device {
        fn id(&self) -> String {
            self.identity.public_keys().device
        }

        fn side(&self) -> Side<'_> {
            Side {
                identity: &self.identity,
                joined: &self.joined,
            }
        }

        fn trusts(&self, other: &str, at: u64) -> bool {
            self.joined.roster.trusted(other, at).is_some()
        }

        /// Its host starts again with what it saved.
        fn starts_again(&mut self, at: u64) -> Result<()> {
            let saved = self.joined.store_payload(&self.identity, SCOPE, at)?;
            (self.identity, self.joined) = JoinedDevice::restore(&saved, SCOPE, at)?;
            Ok(())
        }

        /// Takes a list from this device. True if something changed.
        fn takes(&mut self, source: &str, list: RosterUpdate, at: u64) -> Result<bool> {
            self.joined.update_roster(&self.identity, source, list, at)
        }
    }

    fn desk() -> Result<Device> {
        let (identity, joined) = GroupDraft::new(SCOPE, "fixture-account", "Desk")?.preview(NOW)?;
        Ok(Device { identity, joined })
    }

    /// Adds a device with an invitation. Nobody tells the others.
    fn joins(desk: &mut Device, kind: DeviceKind, name: &str, at: u64) -> Result<Device> {
        let identity = Identity::generate()?;
        let code = format!("togle-pair:v2:eA.{}:{}", "A".repeat(86), "AB".repeat(32));
        let (mut invite, mut frame) = InviteExchange::open(Invitation::parse(&code)?, &[7; 16])?;
        let mut join = JoinExchange::new(
            Invitation::parse(&code)?,
            &[7; 16],
            &identity,
            kind,
            name,
            None,
        )?;
        loop {
            let JoinProgress::Reply(answer) = join.receive(&frame, &identity, at)? else {
                bail!("It joined too early");
            };
            match invite.receive(&answer)? {
                InviteProgress::Reply(next) => frame = next,
                InviteProgress::Review => break,
                InviteProgress::Done => bail!("The invitation ended too early"),
            }
        }
        let candidate = invite.candidate().context("No device")?.clone();
        let roster = &mut desk.joined.roster;
        let pass = roster.add_approved(&desk.identity, candidate, at)?;
        let account = desk.joined.relay_pass.account_id();
        let welcome = invite.welcome(roster, &pass, account, &desk.identity, at)?;
        let JoinProgress::Joined(joined) = join.receive(&welcome, &identity, at)? else {
            bail!("It did not join");
        };
        let joined = *joined;
        Ok(Device { identity, joined })
    }

    /// Both connect anew. Returns the lists that `two` gets from `one`.
    fn meet(one: &Device, two: &Device, at: u64) -> Result<Vec<RosterUpdate>> {
        let begin = |device: &Device, other: &Device| {
            PeerExchange::begin(&device.identity, &device.joined.roster, &other.id(), at)
        };
        let (mut first, to_two) = begin(one, two)?;
        let (mut second, to_one) = begin(two, one)?;
        let mut way = VecDeque::from([(false, to_two), (true, to_one)]);
        let mut lists = Vec::new();
        while let Some((to_one, packet)) = way.pop_front() {
            let mut out = Vec::new();
            let (side, peer) = match to_one {
                true => (one.side(), &mut first),
                false => (two.side(), &mut second),
            };
            match take(side, peer, packet, at, &mut out)? {
                PeerMessage::Roster(list) if !to_one => lists.push(*list),
                PeerMessage::Ignore => {}
                _ => bail!("Nobody asked for this"),
            }
            way.extend(out.into_iter().map(|packet| (!to_one, packet)));
        }
        assert!(first.ready() && second.ready());
        Ok(lists)
    }

    /// The managing computer meets a device, which takes its list.
    fn learns(desk: &Device, other: &mut Device, at: u64) -> Result<bool> {
        let mut lists = meet(desk, other, at)?;
        assert_eq!(lists.len(), 1, "One list for each connection");
        other.takes(&desk.id(), lists.remove(0), at)
    }

    #[test]
    fn a_server_that_was_away_learns_that_a_phone_was_removed() -> Result<()> {
        // The device with the smaller id begins the handshake.
        let mut orders = BTreeSet::new();
        while orders.len() < 2 {
            let mut desk = desk()?;
            let mut server = joins(&mut desk, DeviceKind::Server, "VPS", NOW)?;
            let phone = joins(&mut desk, DeviceKind::Phone, "Phone", NOW + 1)?;
            orders.insert(desk.id() < server.id());
            assert!(!server.trusts(&phone.id(), NOW + 1));
            assert!(learns(&desk, &mut server, NOW + 1)?);
            assert!(server.trusts(&phone.id(), NOW + 1));
            let earlier = desk
                .joined
                .roster_note(&desk.identity, &server.id(), NOW + 1)?;

            // The server is away, and the computer has no relay either.
            let roster = &mut desk.joined.roster;
            roster.remove(&desk.identity, &phone.id(), NOW + 2)?;
            roster.rename(&desk.identity, &server.id(), "Office VPS", NOW + 2)?;
            desk.starts_again(NOW + 3)?;
            server.starts_again(NOW + 3)?;
            assert!(server.trusts(&phone.id(), NOW + 3));

            assert!(learns(&desk, &mut server, NOW + 4)?);
            assert!(!server.trusts(&phone.id(), NOW + 4));
            server.starts_again(NOW + 5)?;
            assert!(!server.trusts(&phone.id(), NOW + 5));
            let own = server.joined.roster.trusted(&server.id(), NOW + 5);
            assert_eq!(own.context("Still paired")?.name, "Office VPS");

            // The same list changes nothing, so no connection starts over.
            assert!(!learns(&desk, &mut server, NOW + 6)?);
            // An earlier list brings nobody back.
            let earlier = serde_json::from_value(earlier)?;
            assert!(!server.takes(&desk.id(), earlier, NOW + 7)?);
            assert!(!server.trusts(&phone.id(), NOW + 7));
        }
        Ok(())
    }

    #[test]
    fn a_server_that_missed_a_renewal_gets_it_while_it_is_still_trusted() -> Result<()> {
        let mut desk = desk()?;
        let mut server = joins(&mut desk, DeviceKind::Server, "VPS", NOW)?;
        let late = NOW + 6 * DAY + DAY / 2;
        assert!(desk.joined.renew_manager(&desk.identity, late)?);
        assert!(learns(&desk, &mut server, late + 1)?);
        server.starts_again(NOW + 8 * DAY)?;
        assert!(server.trusts(&desk.id(), NOW + 8 * DAY));
        Ok(())
    }

    #[test]
    fn only_the_managing_computer_sends_a_list() -> Result<()> {
        let mut desk = desk()?;
        let mut laptop = joins(&mut desk, DeviceKind::Computer, "Laptop", NOW)?;
        let mut phone = joins(&mut desk, DeviceKind::Phone, "Phone", NOW + 1)?;
        learns(&desk, &mut laptop, NOW + 2)?;
        learns(&desk, &mut phone, NOW + 2)?;
        assert!(meet(&laptop, &phone, NOW + 3)?.is_empty());
        assert!(meet(&phone, &laptop, NOW + 3)?.is_empty());
        Ok(())
    }
}
