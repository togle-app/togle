use super::{
    Caller, Connection, Setup, SharedFolder, Signal, View,
    manager::{Manager, Owner},
    now, pace,
    reads::{FOR_ANSWERS, Follows, Read, ReadProgress, Way},
    signed_in,
    vault::{Record, Vault},
};
mod channel;

use crate::save::Saves;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use togle_native_reach::{
    Account, AccountRefused, Courier, DeviceKind, DevicePresence, Identity, JoinedDevice,
    PeerExchange, PeerMessage, RelayAuthorization, RelayEndpoint, Roster, stamp_device_protocol,
};

/// How often to ask who is online, and sooner after a device got lost.
const REFRESH: Duration = Duration::from_secs(12);
const SEARCH: Duration = Duration::from_secs(2);
/// How soon to look again whether a change is on the disk.
const SAVING: Duration = Duration::from_millis(15);
/// Nothing waits longer than this for a look at the rest.
const IDLE: Duration = Duration::from_millis(500);
/// The relay takes so many messages in a second. Screens leave this room for
/// answers and keys.
const FOR_OTHERS: usize = 8;
/// A terminal in which nobody types leaves this room for the others, so a
/// letter shows at once beside a program that prints all the time.
const FOR_KEYS: usize = 3;
/// Echoes that go out evenly leave another place for a terminal that waited
/// too long. It takes its turn between two of them.
const FOR_TURNS: usize = 1;
/// A connection that held this long comes back at once.
const STEADY: Duration = Duration::from_secs(30);

pub struct Broker(Arc<AtomicBool>);

/// The host, as its paired devices use it.
pub(crate) trait Service: Send + 'static {
    fn respond(&self, folder: &SharedFolder, from: &Caller<'_>, request: Value) -> Result<Answers>;
    /// No project selected. Only the typed agent mailbox can answer here.
    #[cfg(feature = "geni-api")]
    fn mailbox(&self, from: &Caller<'_>, request: Value) -> Result<Answers>;
    /// What devices hear without asking.
    fn news(&self, book: &Roster, room: Room) -> Result<News>;
    /// The secure channel of this view ended.
    fn left(&self, view: &View);
}

/// The answers to one request. A device gets them once its change is saved.
#[derive(Default)]
pub(crate) struct Answers {
    pub notes: Vec<Value>,
    pub saves: Saves,
}

impl From<Vec<Value>> for Answers {
    fn from(notes: Vec<Value>) -> Self {
        let saves = Saves::default();
        Self { notes, saves }
    }
}

/// Answers that wait for the disk, and the connection they belong to.
struct Late {
    device: String,
    connection: String,
    answers: Answers,
}

#[derive(Default)]
pub(crate) struct News<N = Value> {
    pub notes: Vec<(View, N)>,
    /// When there is more to say about a terminal in which someone types, or
    /// about one that waited too long.
    pub next: Option<Instant>,
    /// The same for all the others.
    pub rest: Option<Instant>,
}

/// How many messages can go out now that nobody asked for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    /// For the terminals in which someone types.
    pub keys: usize,
    /// For all the others.
    pub rest: usize,
    /// How far apart echoes go so that each of them finds room.
    pub apart: Duration,
}

impl Room {
    /// `spare` is what the relay takes now.
    pub fn of(spare: usize) -> Self {
        let keys = spare.saturating_sub(FOR_OTHERS);
        let rest = keys.saturating_sub(FOR_KEYS);
        Self {
            keys,
            rest,
            apart: Duration::ZERO,
        }
    }

    /// The same with a look at the second that comes. As long as echoes could
    /// not go out evenly in it, terminals in which nobody types wait.
    pub fn ahead(spare: usize, spare_in: impl FnMut(usize) -> Duration) -> Self {
        let room = Self::of(spare);
        let apart = pace::apart(FOR_OTHERS + FOR_TURNS, spare_in);
        let rest = if apart > pace::EVEN { 0 } else { room.rest };
        Self {
            rest,
            apart,
            ..room
        }
    }

    pub fn less(self, sent: usize) -> Self {
        Self {
            keys: self.keys.saturating_sub(sent),
            rest: self.rest.saturating_sub(sent),
            ..self
        }
    }
}

/// When the terminals have more to say and there is room for it. `due` are the
/// two times of `News`, and `spare_in` says how long until the relay takes so
/// many messages more.
pub(super) fn wakes(
    due: (Option<Instant>, Option<Instant>),
    now: Instant,
    mut spare_in: impl FnMut(usize) -> Duration,
) -> Option<Instant> {
    // Without room a terminal has to wait, however long ago it drew.
    let mut once =
        |due: Option<Instant>, others: usize| due.map(|at| at.max(now + spare_in(others + 1)));
    let next = once(due.0, FOR_OTHERS);
    let rest = once(due.1, FOR_OTHERS + FOR_KEYS);
    let calm = now + pace::calm(FOR_OTHERS + FOR_TURNS, spare_in);
    let rest = rest.map(|at| at.max(calm));
    next.into_iter().chain(rest).min()
}

/// The folder in which paired devices start work here. Unless this computer
/// shares every project, it also limits what they see.
pub fn shared_folder() -> Option<PathBuf> {
    if let Some(choice) = super::sharing::local() {
        return choice.folder.filter(|folder| {
            folder.is_dir() && folder.canonicalize().as_ref().ok() == Some(folder)
        });
    }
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
    if let Some(all) = super::sharing::all() {
        return all;
    }
    match std::env::var_os("TOGLE_NATIVE_SHARE_ALL") {
        Some(value) => value == "1",
        None => !cfg!(debug_assertions) && std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
    }
}

/// Whether paired devices may see work that happens in `place`.
pub(crate) fn shares(folder: &SharedFolder, place: &Path) -> bool {
    folder.everything
        || place
            .canonicalize()
            .is_ok_and(|place| place.starts_with(&folder.folder))
}

/// A greeting also establishes protocol compatibility. Even a host with
/// no project to show must answer, without exposing capabilities or paths.
pub(super) fn unshared_report(request: &Value, at: u64) -> Option<Value> {
    (request["kind"] == "want").then(|| {
        json!({
            "kind": "tasks", "at": at, "canAct": false,
            "phoneReports": true, "desktopReports": true, "tasks": [],
            "agentUsage": false, "nativeUsageShared": false
        })
    })
}

/// All that the connection works with, whatever relay it is on.
struct Work {
    root: PathBuf,
    connection: Connection,
    running: Arc<AtomicBool>,
    service: Box<dyn Service>,
    reads: Receiver<Read>,
    follows: Follows,
    signal: Signal,
    manager: Arc<Mutex<Manager>>,
}

impl Broker {
    pub(crate) fn start(
        root: PathBuf,
        setup: &mut Setup,
        service: impl Service,
    ) -> Result<Option<Self>> {
        let taken = setup.reads().take();
        let (reads, follows) = taken.context("Device connection already started")?;
        let Some(connection) = Connection::configured() else {
            return Ok(None);
        };
        let running = Arc::new(AtomicBool::new(true));
        let work = Work {
            root,
            connection,
            running: running.clone(),
            service: Box::new(service),
            reads,
            follows,
            signal: setup.signal.clone(),
            manager: setup.manager.clone(),
        };
        let worker = std::thread::Builder::new().name("togle-device-connection".into());
        let worker = worker.spawn(move || work.run());
        Ok(worker.ok().map(|_| Self(running)))
    }
}

impl Work {
    fn run(&self) {
        while self.running.load(Ordering::Acquire) {
            let start = Instant::now();
            let ended = self.connect();
            self.signal.attach(None);
            self.follows.lost(None);
            if let Err(error) = ended {
                match error.downcast_ref::<AccountRefused>() {
                    Some(why) => self.signal.refuse(Some(*why)),
                    None => self.signal.unheard(),
                }
                trace(|| format!("Device relay disconnected: {error}"));
            }
            let steady = start.elapsed() > STEADY;
            std::thread::sleep(if steady { IDLE } else { Duration::from_secs(3) });
        }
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

struct Link<'a> {
    relay: Courier,
    peers: BTreeMap<String, PeerExchange>,
    identity: Identity,
    joined: JoinedDevice,
    /// When to ask next who is online.
    refresh: Instant,
    reads: Vec<Read>,
    headless: bool,
    /// When a device hears something next without asking.
    news: Option<Instant>,
    late: Vec<Late>,
    work: &'a Work,
}

impl Work {
    fn connect(&self) -> Result<()> {
        let Self {
            root,
            connection,
            running,
            service,
            reads,
            follows,
            signal,
            manager,
        } = self;
        let vault = Vault::of(root, &connection.service())?;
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
            let at = now()?;
            let session = signed_in(&vault, &account, at)?;
            ensure!(
                session.user() == joined.relay_pass.account_id(),
                "This pairing belongs to a different account"
            );
            let access = session.access(at).context("The Togle sign-in expired")?;
            let opened = endpoint_relay.connect_member(
                &identity,
                &joined.relay_pass,
                RelayAuthorization::Account(access),
            );
            // The relay can refuse the account for longer than a membership
            // runs. This computer still manages its group and takes devices
            // out of it, unless a recovery gave the group to another one.
            let refused = opened.as_ref().err();
            let refused = refused.and_then(|error| error.downcast_ref::<AccountRefused>());
            if refused.is_some_and(|why| *why != AccountRefused::GroupChanged)
                && (restored || renewed)
            {
                let _changes = manager.lock().unwrap();
                if same_group(&vault, &data)? {
                    let renewed = joined.store_payload(&identity, &scope, at)?;
                    vault.save(Record::Membership, &renewed)?;
                }
            }
            opened?
        };
        let mut owner = (!headless && identity.public_keys() == *joined.roster.owner())
            .then(|| Owner::connect(manager.clone()));
        // From here on a device leaves the group through this connection. One
        // that left before is in the saved group only.
        if !same_group(&vault, &data)? {
            return Ok(());
        }
        if restored || renewed {
            vault.save(
                Record::Membership,
                &joined.store_payload(&identity, &scope, at)?,
            )?;
        }
        signal.attach(Some(relay.waker()));
        signal.refuse(None);
        trace(|| "Device relay connected".into());
        let mut link = Link {
            relay,
            peers: BTreeMap::new(),
            identity,
            joined,
            refresh: Instant::now(),
            reads: Vec::new(),
            headless,
            news: Some(Instant::now()),
            late: Vec::new(),
            work: self,
        };
        link.refresh_peers()?;
        // Whether all that came was heard.
        let mut heard = false;
        while running.load(Ordering::Acquire) {
            if signal.take_left() {
                return Ok(());
            }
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
                link.start_over();
                link.refresh_peers()?;
            }
            // A terminal closes before the same one opens again.
            let follows_on = link.follow(heard)?;
            link.send_reads(reads)?;
            let (news, late) = {
                let _serving = signal.0.serving.lock().unwrap();
                if signal.take_left() {
                    return Ok(());
                }
                let news = link.tell(signal.take_changed())?;
                (news, link.answer_late()?)
            };
            let next = follows_on.into_iter().chain(news).chain(late).min();
            let wait = next.map_or(IDLE, |at| {
                at.saturating_duration_since(Instant::now()).min(IDLE)
            });
            let packet = link.relay.wait(wait)?;
            heard = packet.is_none();
            while let Some(device) = link.relay.undelivered() {
                trace(|| "A device did not get a message".into());
                link.lose(&device);
            }
            if let Some(devices) = link.relay.devices() {
                link.meet(devices)?;
            }
            if let Some(packet) = packet {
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
                    link.relay.post(hello)?;
                    link.peers.insert(id.clone(), peer);
                }
                let Some(peer) = link.peers.get_mut(&id) else {
                    continue;
                };
                let before = peer.connection_id().to_owned();
                let side = channel::Side {
                    identity: &link.identity,
                    joined: &link.joined,
                };
                let mut out = Vec::new();
                let event = channel::take(side, peer, packet, at, &mut out);
                for packet in out {
                    link.relay.post(packet)?;
                }
                let event = match event {
                    Ok(event) => event,
                    Err(error) => {
                        trace(|| format!("Device packet rejected: {error}"));
                        link.lose(&id);
                        continue;
                    }
                };
                if peer.connection_id() != before {
                    // It started again, so it knows nothing of what was open.
                    follows.lost(Some(&id));
                }
                match event {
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
                                owner.admit(
                                    relay,
                                    me,
                                    &mut link.joined,
                                    &vault,
                                    &scope,
                                    &id,
                                    &request,
                                )
                            });
                            if let Some((mut answer, added)) = answer {
                                stamp_device_protocol(&mut answer);
                                link.relay.post(peer.seal(&answer, &previous, now()?)?)?;
                                if added {
                                    link.share_roster(&previous);
                                    link.start_over();
                                    link.refresh_peers()?;
                                }
                            }
                            continue;
                        }
                        if follows.receive(&id, &request, Instant::now()) {
                            continue;
                        }
                        let opened = link.reads.iter().filter(|read| read.host == id);
                        let came = Instant::now();
                        if let Some((binding, live)) =
                            { opened }.find_map(|read| read.follows(&request, came))
                        {
                            follows.add(binding, live, came);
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
                        let _serving = signal.0.serving.lock().unwrap();
                        if signal.take_left() {
                            return Ok(());
                        }
                        let Some(pass) = link.joined.roster.trusted(&id, at) else {
                            continue;
                        };
                        let folder = SharedFolder::for_peer(&link.joined.roster, pass);
                        // Servers are never passed through the desktop request
                        // path, even if a project is shared with that device.
                        #[cfg(feature = "geni-api")]
                        if (folder.is_none() || pass.role == DeviceKind::Server)
                            && request["kind"] == "native-goal-sources"
                            && request["request"]["query"]["op"] == "partners"
                        {
                            let caller = Caller {
                                book: &link.joined.roster,
                                device: &id,
                                connection: peer.connection_id(),
                            };
                            if let Ok(answers) = service.mailbox(&caller, request) {
                                link.late.push(Late {
                                    device: id,
                                    connection: peer.connection_id().to_owned(),
                                    answers,
                                });
                                link.answer_late()?;
                            }
                            continue;
                        }
                        let Some(folder) = folder else {
                            if let Some(empty) = unshared_report(&request, now()?) {
                                link.late.push(Late {
                                    device: id,
                                    connection: peer.connection_id().to_owned(),
                                    answers: vec![empty].into(),
                                });
                                link.answer_late()?;
                            }
                            continue;
                        };
                        if request["kind"] == "terminal-request" {
                            // What it asked can be the start of more.
                            link.news = Some(Instant::now());
                        }
                        let from = Caller {
                            book: &link.joined.roster,
                            device: &id,
                            connection: peer.connection_id(),
                        };
                        let connection = peer.connection_id().to_owned();
                        if let Ok(answers) = service.respond(&folder, &from, request) {
                            link.late.push(Late {
                                device: id,
                                connection,
                                answers,
                            });
                            // Most requests save nothing, so they answer now.
                            link.answer_late()?;
                        }
                    }
                    PeerMessage::Roster(update) => {
                        trace(|| "Device book received".into());
                        let changed =
                            match link.joined.update_roster(&link.identity, &id, *update, at) {
                                Ok(changed) => changed,
                                Err(error) => {
                                    if link
                                        .joined
                                        .store_payload(&link.identity, &scope, at)
                                        .is_err()
                                    {
                                        // Never reopen with the superseded authorization.
                                        let ended = link.joined.ended_payload(&scope)?;
                                        vault.save(Record::Membership, &ended)?;
                                    }
                                    return Err(error);
                                }
                            };
                        if changed {
                            let data = link.joined.store_payload(&link.identity, &scope, at)?;
                            vault.save(Record::Membership, &data)?;
                            link.start_over();
                            link.reads.clear();
                            link.refresh_peers()?;
                        }
                    }
                    PeerMessage::Send(_) | PeerMessage::Ignore => {}
                }
            }
            if link.refresh <= Instant::now() {
                if owner.is_some() {
                    let at = now()?;
                    let previous = link.joined.roster.clone();
                    if link.joined.renew_manager(&link.identity, at)? {
                        vault.save(
                            Record::Membership,
                            &link.joined.store_payload(&link.identity, &scope, at)?,
                        )?;
                        link.share_roster(&previous);
                        link.start_over();
                    }
                }
                link.relay.ask_devices()?;
                link.refresh = Instant::now() + REFRESH;
            }
        }
        Ok(())
    }
}

/// Whether nobody changed the saved group since this connection read it.
fn same_group(vault: &Vault, read: &str) -> Result<bool> {
    let saved = vault.read(Record::Membership)?;
    Ok(saved.is_some_and(|saved| saved.as_str() == read))
}

fn allowed_peer(headless: bool, kind: DeviceKind) -> bool {
    matches!(kind, DeviceKind::Phone | DeviceKind::Computer)
        || (!headless && kind == DeviceKind::Server)
}

impl Link<'_> {
    /// Every device needs a new secure channel.
    fn start_over(&mut self) {
        self.peers.clear();
        self.reads.retain_mut(Read::reset);
        self.work.follows.lost(None);
    }

    /// The secure channel to this device misses something. It gets a new one
    /// as soon as the device is there.
    fn lose(&mut self, device: &str) {
        self.peers.remove(device);
        self.reads
            .retain_mut(|read| read.host != device || read.reset());
        self.work.follows.lost(Some(device));
        self.refresh = self.refresh.min(Instant::now() + SEARCH);
    }

    /// Says what the terminals need that a window here follows. `heard`
    /// says that nothing waits in the connection. Returns when there is more to
    /// say.
    fn follow(&mut self, heard: bool) -> Result<Option<Instant>> {
        let follows = &self.work.follows;
        let clock = Instant::now();
        let spare = self.relay.spare();
        let way = Way::of(spare, |messages| self.relay.spare_in(messages), heard);
        let at = now()?;
        let roster = &self.joined.roster;
        let me = self.identity.public_keys().device;
        let account = self.joined.relay_pass.account_id();
        let due = follows.due(clock, way, |binding| {
            binding.matches(roster, &me, account, at)
        })?;
        for (device, id, request) in due {
            let peer = self.peers.get_mut(&device).filter(|peer| peer.ready());
            let Some(peer) = peer else {
                follows.lost(Some(&device));
                continue;
            };
            let mut note =
                json!({"kind": "terminal-request", "id": id, "at": at, "request": request});
            stamp_device_protocol(&mut note);
            self.relay.post(peer.seal(&note, roster, at)?)?;
        }
        let room = self.relay.spare_in(FOR_ANSWERS + 1);
        Ok(follows.wait(clock).map(|wait| clock + wait.max(room)))
    }

    /// Tells devices what they hear without asking. Returns when there is
    /// more to say.
    fn tell(&mut self, changed: bool) -> Result<Option<Instant>> {
        let clock = Instant::now();
        if !changed && self.news.is_none_or(|at| at > clock) {
            return Ok(self.news);
        }
        let spare = self.relay.spare();
        let room = Room::ahead(spare, |messages| self.relay.spare_in(messages));
        if room.keys == 0 {
            let due = (Some(clock), None);
            self.news = wakes(due, clock, |messages| self.relay.spare_in(messages));
            return Ok(self.news);
        }
        let service = &self.work.service;
        let roster = &self.joined.roster;
        let Ok(news) = service.news(roster, room) else {
            self.news = None;
            return Ok(None);
        };
        let at = now()?;
        for (view, mut note) in news.notes {
            let peer = self.peers.get_mut(&view.device);
            let peer = peer.filter(|peer| peer.ready() && peer.connection_id() == view.connection);
            let Some(peer) = peer else {
                service.left(&view);
                continue;
            };
            stamp_device_protocol(&mut note);
            self.relay.post(peer.seal(&note, roster, at)?)?;
        }
        let due = (news.next, news.rest);
        let spare_in = |messages| self.relay.spare_in(messages);
        self.news = wakes(due, Instant::now(), spare_in);
        Ok(self.news)
    }

    /// Sends the answers whose changes are on the disk now. The terminals of
    /// other devices go on while one waits. Returns when to look again.
    fn answer_late(&mut self) -> Result<Option<Instant>> {
        let ready = self.late.extract_if(.., |late| late.answers.saves.ready());
        for late in ready.collect::<Vec<_>>() {
            let peer = self.peers.get_mut(&late.device);
            let peer = peer.filter(|peer| peer.ready() && peer.connection_id() == late.connection);
            let Some(peer) = peer else { continue };
            if late.answers.saves.wait().is_err() {
                continue;
            }
            for mut note in late.answers.notes {
                stamp_device_protocol(&mut note);
                let packet = peer.seal(&note, &self.joined.roster, now()?)?;
                self.relay.post(packet)?;
            }
        }
        Ok((!self.late.is_empty()).then(|| Instant::now() + SAVING))
    }

    /// Tells the devices that are connected now. Every other one gets the list
    /// as soon as its channel is open.
    fn share_roster(&mut self, previous: &Roster) {
        let Ok(at) = now() else { return };
        for (device, peer) in &mut self.peers {
            if peer.ready()
                && let Ok(note) = self.joined.roster_note(&self.identity, device, at)
                && let Ok(packet) = peer.seal(&note, previous, at)
            {
                let _ = self.relay.post(packet);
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
                    !binding.matches_route(
                        roster,
                        &self.identity.public_keys().device,
                        self.joined.relay_pass.account_id(),
                        at,
                        read.agent_mail(),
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
                self.relay.post(packet)?;
                trace(|| "Paired workspace read sent".into());
            }
        }
        Ok(())
    }

    fn refresh_peers(&mut self) -> Result<()> {
        let devices = self.relay.roster()?;
        self.meet(devices)
    }

    fn meet(&mut self, devices: Vec<DevicePresence>) -> Result<()> {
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
        self.work.signal.meet(online.iter().cloned().collect());
        self.reads.retain_mut(|read| {
            !self.peers.contains_key(&read.host) || online.contains(&read.host) || read.reset()
        });
        self.peers.retain(|id, _| {
            let there = online.contains(id);
            if !there {
                self.work.follows.lost(Some(id));
            }
            there
        });
        for id in online {
            if let Some(peer) = self.peers.get_mut(&id) {
                if !peer.ready() {
                    self.relay.post(peer.greet(roster, at)?)?;
                }
            } else {
                let (peer, hello) = PeerExchange::begin(&self.identity, roster, &id, at)?;
                self.relay.post(hello)?;
                self.peers.insert(id, peer);
            }
        }
        self.refresh = Instant::now() + REFRESH;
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
    fn the_broker_wakes_up_when_there_is_room_for_what_is_due() {
        const MESSAGES: usize = 34;
        let start = Instant::now();
        let at = |count: usize| start + Duration::from_millis(count as u64);
        let now = at(900);
        // So many messages went out, one each 20 ms.
        for sent in 0..=MESSAGES {
            let spare_in = |when: Instant, messages: usize| {
                let missing = messages.saturating_sub(MESSAGES - sent);
                let last = missing.checked_sub(1).map(|last| at(1_000 + last * 20));
                last.map_or(Duration::ZERO, |last| last.saturating_duration_since(when))
            };
            let room = |when: Instant| {
                let gone = (0..sent).filter(|sent| at(1_000 + sent * 20) <= when);
                let spare = MESSAGES - sent + gone.count();
                Room::ahead(spare, |messages| spare_in(when, messages))
            };
            let spare_in = |messages: usize| spare_in(now, messages);
            for due in [at(700), at(1_110)] {
                let first = due.max(now);
                let echo = wakes((Some(due), None), now, spare_in).unwrap();
                let rest = wakes((None, Some(due)), now, spare_in).unwrap();
                assert!(first <= echo && echo <= rest, "{sent}");
                // It never wakes up for nothing, and never too late.
                assert!(room(echo).keys > 0 && room(rest).rest > 0, "{sent}");
                let before = |when: Instant| room(when - Duration::from_millis(1));
                assert!(echo == first || before(echo).keys == 0, "{sent}");
                assert!(rest == first || before(rest).rest == 0, "{sent}");
                let both = wakes((Some(due), Some(due)), now, spare_in);
                assert_eq!(both, Some(echo));
            }
        }
        assert_eq!(wakes((None, None), now, |_| Duration::ZERO), None);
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
        assert!(
            shares(&SharedFolder::test(&shared), &shared)
                && shares(&SharedFolder::test(&shared), &inside)
        );
        assert!(
            !shares(&SharedFolder::test(&shared), &beside)
                && !shares(&SharedFolder::test(&shared), &gone)
        );
        assert!(!shares(
            &SharedFolder::test(&shared),
            &inside.join("..").join("..").join("shared-notes")
        ));
        sharing_everything(|| {
            assert!(
                [&shared, &inside, &beside, &gone]
                    .iter()
                    .all(|place| shares(&SharedFolder::test(&shared), place))
            );
        });
        assert!(!shares(&SharedFolder::test(&shared), &beside));
    }
}
