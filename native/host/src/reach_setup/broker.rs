use super::{
    Connection,
    manager::{Manager, Owner},
    now,
    reads::{Read, ReadProgress},
    vault::{Record, Vault},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use togle_native_reach::{
    Account, Courier, DeviceKind, Identity, JoinedDevice, PeerExchange, PeerMessage,
    RelayAuthorization, RelayEndpoint, Roster, stamp_device_protocol,
};

pub struct Broker(Arc<AtomicBool>);

type Respond = dyn Fn(&Path, &Roster, &str, &str, Value) -> Result<Vec<Value>> + Send + Sync;

/// The folder in which paired devices start work here. Unless this computer
/// shares every project, it also limits what they see.
pub fn shared_folder() -> Option<PathBuf> {
    let folder = std::env::var_os("TOGLE_NATIVE_SHARED_FOLDER").map(PathBuf::from)?;
    if !folder.is_absolute() {
        return None;
    }
    let folder = folder.canonicalize().ok()?;
    folder.is_dir().then_some(folder)
}

/// A computer shows its paired devices the agents of all its projects. A
/// server shows them the folder that was chosen for it.
pub(crate) fn shares_everything() -> bool {
    #[cfg(test)]
    if tests::EVERYTHING.get() {
        return true;
    }
    match std::env::var_os("TOGLE_NATIVE_SHARE_ALL") {
        Some(value) => value == "1",
        None => !cfg!(debug_assertions) && std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
    }
}

/// Whether paired devices may see work that happens in `place`.
pub(crate) fn shares(folder: &Path, place: &Path) -> bool {
    shares_everything()
        || place
            .canonicalize()
            .is_ok_and(|place| place.starts_with(folder))
}

impl Broker {
    pub fn start(
        root: PathBuf,
        reads: Receiver<Read>,
        manager: Arc<Mutex<Manager>>,
        respond: impl Fn(&Path, &Roster, &str, &str, Value) -> Result<Vec<Value>>
        + Send
        + Sync
        + 'static,
    ) -> Option<Self> {
        let folder = shared_folder();
        let connection = Connection::configured()?;
        let running = Arc::new(AtomicBool::new(true));
        let worker = running.clone();
        std::thread::Builder::new()
            .name("togle-device-connection".into())
            .spawn(move || {
                while worker.load(Ordering::Acquire) {
                    if let Err(error) = connect(
                        &root,
                        folder.as_deref(),
                        &connection,
                        &worker,
                        &respond,
                        &reads,
                        &manager,
                    ) {
                        trace(|| format!("Device relay disconnected: {error}"));
                    }
                    std::thread::sleep(Duration::from_secs(3));
                }
            })
            .ok()?;
        Some(Self(running))
    }
}

fn trace(message: impl FnOnce() -> String) {
    if std::env::var_os("TOGLE_NATIVE_TRACE_DEVICES").is_some() {
        eprintln!("{}", message());
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct Link {
    relay: Courier,
    peers: BTreeMap<String, PeerExchange>,
    identity: Identity,
    joined: JoinedDevice,
    refresh: Instant,
    reads: Vec<Read>,
    headless: bool,
}

fn connect(
    root: &Path,
    folder: Option<&Path>,
    connection: &Connection,
    running: &AtomicBool,
    respond: &Respond,
    reads: &Receiver<Read>,
    manager: &Arc<Mutex<Manager>>,
) -> Result<()> {
    let vault = Vault::new(root)?;
    let scope = connection.scope();
    let data = vault
        .read(Record::Membership)?
        .context("This host is waiting for a device invitation")?;
    let at = now()?;
    let headless = std::env::var_os("TOGLE_NATIVE_HEADLESS").is_some();
    let ((identity, mut joined), restored) = match JoinedDevice::restore(&data, &scope, at) {
        Ok(opened) => (opened, false),
        Err(_) if !headless => (JoinedDevice::restore_manager(&data, &scope, at)?, true),
        Err(error) => return Err(error),
    };
    let renewed = !headless && joined.renew_manager(&identity, at)?;
    trace(|| "Device membership restored".into());
    let endpoint_relay = RelayEndpoint::parse(&connection.relay)?;
    let relay = if headless {
        let registration = vault.read(Record::ServerRegistration)?;
        let relay = endpoint_relay.connect_member(
            &identity,
            &joined.relay_pass,
            RelayAuthorization::Server {
                registration: registration.as_deref().map(String::as_str),
            },
        )?;
        if let Some(new) = relay.server_registration()
            && registration.as_deref().is_none_or(|old| old != new)
        {
            vault.save(Record::ServerRegistration, new)?;
        }
        relay
    } else {
        let account = Account::new(&connection.account_origin, &connection.public_key)?;
        let data = vault
            .read(Record::Account)?
            .context("Sign in to the Togle account that paired this computer")?;
        let mut signed_in = account.restore(&data)?;
        let at = now()?;
        if signed_in.access(at).is_none() {
            signed_in = account
                .refresh(&signed_in, at)?
                .context("Sign in to the Togle account again")?;
            vault.save(Record::Account, &signed_in.store_payload()?)?;
        }
        ensure!(
            signed_in.user() == joined.relay_pass.account_id(),
            "This pairing belongs to a different account"
        );
        let access = signed_in.access(at).context("The Togle sign-in expired")?;
        endpoint_relay.connect_member(
            &identity,
            &joined.relay_pass,
            RelayAuthorization::Account(access),
        )?
    };
    if restored || renewed {
        vault.save(
            Record::Membership,
            &joined.store_payload(&identity, &scope, at)?,
        )?;
    }
    relay.set_idle_poll(Duration::from_millis(500))?;
    trace(|| "Device relay connected".into());
    let mut link = Link {
        relay,
        peers: BTreeMap::new(),
        identity,
        joined,
        refresh: Instant::now(),
        reads: Vec::new(),
        headless,
    };
    let mut owner = (!headless && link.identity.public_keys() == *link.joined.roster.owner())
        .then(|| Owner::connect(manager.clone()));
    link.refresh_peers()?;
    while running.load(Ordering::Acquire) {
        if let Some(owner) = &mut owner
            && let Some(previous) = owner.service(
                &mut link.relay,
                &link.identity,
                &mut link.joined,
                &vault,
                &scope,
            )?
        {
            link.share_roster(&previous);
            link.peers.clear();
            link.reads.retain_mut(Read::reset);
            link.refresh_peers()?;
        }
        link.send_reads(reads)?;
        if let Some(packet) = link.relay.next_packet()? {
            let id = packet.from.clone();
            let at = now()?;
            if !link.peers.contains_key(&id)
                && link
                    .joined
                    .roster
                    .trusted(&id, at)
                    .is_some_and(|pass| allowed_peer(link.headless, pass.role))
            {
                let (peer, hello) =
                    PeerExchange::begin(&link.identity, &link.joined.roster, &id, at)?;
                if link.relay.send(hello).is_ok() {
                    link.peers.insert(id.clone(), peer);
                }
            }
            let Some(peer) = link.peers.get_mut(&id) else {
                continue;
            };
            let event = match peer.receive(&link.identity, &link.joined.roster, at, packet) {
                Ok(event) => event,
                Err(error) => {
                    trace(|| format!("Device packet rejected: {error}"));
                    link.peers.remove(&id);
                    link.reads
                        .retain_mut(|read| read.host != id || read.reset());
                    continue;
                }
            };
            match event {
                PeerMessage::Send(outbound) => {
                    for packet in outbound {
                        link.relay.send(packet)?;
                    }
                }
                PeerMessage::Application(request) => {
                    trace(|| match request["kind"].as_str() {
                        Some("want") => "Device session list requested".into(),
                        Some("tasks") => "Device session list received".into(),
                        Some("phone-report") => "Device conversation report received".into(),
                        _ => "Device application request received".into(),
                    });
                    if !running.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    if request["kind"] == "pair-approval" {
                        let previous = link.joined.roster.clone();
                        let answer = owner.as_mut().and_then(|owner| {
                            let (relay, me) = (&mut link.relay, &link.identity);
                            owner.admit(relay, me, &mut link.joined, &vault, &scope, &id, &request)
                        });
                        if let Some((mut answer, added)) = answer {
                            stamp_device_protocol(&mut answer);
                            link.relay.send(peer.seal(&answer, &previous, now()?)?)?;
                            if added {
                                link.share_roster(&previous);
                                link.peers.clear();
                                link.reads.retain_mut(Read::reset);
                                link.refresh_peers()?;
                            }
                        }
                        continue;
                    }
                    if let Some((index, progress)) =
                        link.reads.iter_mut().enumerate().find_map(|(index, read)| {
                            (read.host == id && !read.expired())
                                .then(|| read.receive(&request))
                                .flatten()
                                .map(|progress| (index, progress))
                        })
                    {
                        if matches!(progress, ReadProgress::Complete) {
                            link.reads.remove(index);
                        }
                        continue;
                    }
                    if request["kind"] == "native-update-required" {
                        // A late reply cannot start a new request to the peer.
                        continue;
                    }
                    let Some(folder) = folder else { continue };
                    ensure!(
                        folder.canonicalize()? == folder,
                        "The shared project folder moved"
                    );
                    if let Ok(responses) = respond(
                        folder,
                        &link.joined.roster,
                        &id,
                        peer.connection_id(),
                        request,
                    ) {
                        for mut response in responses {
                            stamp_device_protocol(&mut response);
                            let packet = peer.seal(&response, &link.joined.roster, now()?)?;
                            link.relay.send(packet)?;
                        }
                    }
                }
                PeerMessage::Roster(update) => {
                    trace(|| "Device book received".into());
                    let changed = match link.joined.update_roster(&link.identity, &id, *update, at)
                    {
                        Ok(changed) => changed,
                        Err(error) => {
                            if link
                                .joined
                                .store_payload(&link.identity, &scope, at)
                                .is_err()
                            {
                                // Never reopen with the superseded authorization.
                                vault.save(Record::Membership, "pairing-refresh-required")?;
                            }
                            return Err(error);
                        }
                    };
                    if changed {
                        let data = link.joined.store_payload(&link.identity, &scope, at)?;
                        vault.save(Record::Membership, &data)?;
                        link.peers.clear();
                        link.reads.clear();
                        link.refresh_peers()?;
                    }
                }
                PeerMessage::Ignore => {}
            }
        }
        if link.refresh.elapsed() >= Duration::from_secs(12) {
            if owner.is_some() {
                let at = now()?;
                let previous = link.joined.roster.clone();
                if link.joined.renew_manager(&link.identity, at)? {
                    vault.save(
                        Record::Membership,
                        &link.joined.store_payload(&link.identity, &scope, at)?,
                    )?;
                    link.share_roster(&previous);
                    link.peers.clear();
                    link.reads.retain_mut(Read::reset);
                }
            }
            link.refresh_peers()?;
        }
    }
    Ok(())
}

fn allowed_peer(headless: bool, kind: DeviceKind) -> bool {
    matches!(kind, DeviceKind::Phone | DeviceKind::Computer)
        || (!headless && kind == DeviceKind::Server)
}

impl Link {
    fn share_roster(&mut self, previous: &Roster) {
        let Ok(at) = now() else { return };
        for (device, peer) in &mut self.peers {
            if peer.ready()
                && let Ok(note) = self.joined.roster_note(&self.identity, device, at)
                && let Ok(packet) = peer.seal(&note, previous, at)
            {
                let _ = self.relay.send(packet);
            }
        }
    }

    fn send_reads(&mut self, queue: &Receiver<Read>) -> Result<()> {
        self.reads.retain(|read| !read.expired());
        self.reads
            .extend(queue.try_iter().take(16 - self.reads.len()));
        let at = now()?;
        for index in 0..self.reads.len() {
            let (earlier, next) = self.reads.split_at_mut(index);
            let read = &mut next[0];
            if read.sent
                || earlier
                    .iter()
                    .any(|other| other.sent && other.same_list(read))
            {
                continue;
            }
            let roster = &self.joined.roster;
            if !roster
                .trusted(&read.host, at)
                .is_some_and(|pass| matches!(pass.role, DeviceKind::Computer | DeviceKind::Server))
                || read.binding.as_ref().is_some_and(|binding| {
                    !binding.matches(
                        roster,
                        &self.identity.public_keys().device,
                        self.joined.relay_pass.account_id(),
                        at,
                    )
                })
            {
                continue;
            }
            if let Some(peer) = self.peers.get_mut(&read.host).filter(|peer| peer.ready()) {
                let packet = peer.seal(&read.note(at), roster, at)?;
                // A write can fail after the relay has received the packet.
                // Mutating reads must keep that outcome uncertain on reconnect.
                read.sent = true;
                self.relay.send(packet)?;
                trace(|| "Paired workspace read sent".into());
            }
        }
        Ok(())
    }

    fn refresh_peers(&mut self) -> Result<()> {
        let devices = self.relay.roster()?;
        let at = now()?;
        let roster: &Roster = &self.joined.roster;
        let me = self.identity.public_keys().device;
        if me == roster.owner().device {
            for device in &devices {
                if roster.was_removed(&device.device) {
                    self.relay.forget(&device.device)?;
                }
            }
        }
        let online: Vec<_> = devices
            .into_iter()
            .filter(|device| {
                device.device != me
                    && device.online
                    && allowed_peer(self.headless, device.kind)
                    && roster
                        .trusted(&device.device, at)
                        .is_some_and(|pass| pass.role == device.kind)
            })
            .map(|device| device.device)
            .collect();
        trace(|| format!("Trusted online devices: {}", online.len()));
        self.reads.retain_mut(|read| {
            !self.peers.contains_key(&read.host) || online.contains(&read.host) || read.reset()
        });
        self.peers.retain(|id, _| online.contains(id));
        for id in online {
            if let Some(peer) = self.peers.get_mut(&id) {
                if !peer.ready() {
                    self.relay.send(peer.greet(roster, at)?)?;
                }
            } else {
                let (peer, hello) = PeerExchange::begin(&self.identity, roster, &id, at)?;
                self.relay.send(hello)?;
                self.peers.insert(id, peer);
            }
        }
        self.refresh = Instant::now();
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        pub(super) static EVERYTHING: Cell<bool> = const { Cell::new(false) };
    }

    /// What this computer shows other devices when it shares every project.
    pub(crate) fn sharing_everything<T>(work: impl FnOnce() -> T) -> T {
        struct Back;
        impl Drop for Back {
            fn drop(&mut self) {
                EVERYTHING.set(false);
            }
        }
        EVERYTHING.set(true);
        let _back = Back;
        work()
    }

    #[test]
    fn a_chosen_folder_limits_what_devices_see() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let inside = shared.join("app");
        let beside = root.path().join("shared-notes");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir(&beside).unwrap();
        let shared = shared.canonicalize().unwrap();
        let gone = shared.join("gone");
        assert!(shares(&shared, &shared) && shares(&shared, &inside));
        assert!(!shares(&shared, &beside) && !shares(&shared, &gone));
        assert!(!shares(
            &shared,
            &inside.join("..").join("..").join("shared-notes")
        ));
        sharing_everything(|| {
            assert!(
                [&shared, &inside, &beside, &gone]
                    .iter()
                    .all(|place| shares(&shared, place))
            );
        });
        assert!(!shares(&shared, &beside));
    }
}
