//! Local two-device interoperability fixture. Only the loopback port is configurable.

use super::*;
use crate::{PeerExchange, PeerMessage, roster};
use serde_json::json;

#[test]
#[ignore = "requires the local relay fixture (npm run test:native in courier/cloudflare)"]
fn native_clients() -> Result<()> {
    let port: u16 = std::env::var("TOGLE_TEST_RELAY_PORT")?.parse()?;
    ensure!(port != 0, "Missing loopback relay port");
    let host = format!("127.0.0.1:{port}");
    let relay = RelayEndpoint {
        origin: format!("http://{host}"),
        host,
        local: true,
    };

    let computer = Identity::generate()?;
    let phone = Identity::generate()?;
    let owner = computer.public_keys();
    let mobile = phone.public_keys();
    let roster = roster::tests::fixture_at(&computer, &phone, now()?)?;

    // The local account service needs only the public directory entries.
    println!("\nTOGLE_TEST_DEVICES={}", json!([owner, mobile]));
    std::io::stdout().flush()?;

    let connect = |identity: &Identity| -> Result<Courier> {
        let account = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let at = now()?;
        let member = roster
            .trusted(&identity.public_keys().device, at)
            .context("Missing test membership")?;
        let pass = MemberPass::verify(
            owner.clone(),
            account.into(),
            MemberPass::issue(&computer, account, member)?,
            identity,
            member.role,
            at,
        )?;
        relay.connect_member(
            identity,
            &pass,
            RelayAuthorization::Account("local.fixture.account.access-token"),
        )
    };
    let mut desktop = connect(&computer).context("Computer admission")?;
    let handset = connect(&phone).context("Phone admission")?;
    assert!(
        desktop
            .roster()?
            .iter()
            .any(|entry| entry.device == mobile.device
                && entry.kind == DeviceKind::Phone
                && entry.online)
    );

    // Deliver every handshake record through Courier, including confirmations.
    let (first, hello) = PeerExchange::begin(&computer, &roster, &mobile.device, now()?)?;
    let (second, reply) = PeerExchange::begin(&phone, &roster, &owner.device, now()?)?;
    let mut devices = [(&computer, desktop, first), (&phone, handset, second)];
    let mut pending = VecDeque::from([(0, hello), (1, reply)]);
    for _ in 0..20 {
        let Some((from, packet)) = pending.pop_front() else {
            break;
        };
        devices[from].1.send(packet)?;
        let to = 1 - from;
        let (identity, courier, peer) = &mut devices[to];
        if let PeerMessage::Send(packets) =
            peer.receive(identity, &roster, now()?, courier.receive()?)?
        {
            pending.extend(packets.into_iter().map(|packet| (to, packet)));
        }
    }
    assert!(pending.is_empty() && devices.iter().all(|(_, _, peer)| peer.ready()));

    for size in [96, 3072, 49152] {
        for from in [0, 1] {
            let message = json!({"kind": "fixture", "from": from, "text": "x".repeat(size)});
            let (_, sender, peer) = &mut devices[from];
            sender.send(peer.seal(&message, &roster, now()?)?)?;
            let (identity, receiver, peer) = &mut devices[1 - from];
            let event = peer.receive(identity, &roster, now()?, receiver.receive()?)?;
            assert!(matches!(event, PeerMessage::Application(received) if received == message));
        }
    }
    Ok(())
}
