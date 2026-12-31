use super::pace::{EVEN, Pace};
use super::reports::{Caller, Peer, in_scope, read_id, sees};
use super::{Room, Signal};
use crate::cli::{Journal, YoloLease};
use crate::process::{InputFull, Look, LookFirst, Tell, picture::Coming};
use crate::renderer::{Snapshot, Want};
use crate::server::SessionState;
use crate::terminal_ansi;
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flate2::{Compression, write::DeflateEncoder};
use serde::Deserialize as _;
use serde_json::{Value, json};
#[cfg(test)]
use std::path::Path;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    io::Write as _,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use togle_native_reach::{CHANGES, DeviceKind, Rows, Sent};
use togle_session::{
    CursorShape, Frame, INPUT_BYTES, NEW_DRAWING, ScreenView, SeenRequest, SharedTerminalPane,
    TERMINAL_SIDE, TerminalMarks, Wheel, stands_still,
};

mod asks;
mod edit;
mod live;
mod shell;
mod unsent;
pub(crate) use edit::Edit as PaneEdit;
pub(crate) use shell::Question as ShellQuestion;
#[cfg(test)]
pub(crate) use unsent::while_writing;
use unsent::{Shot, Source};
pub(crate) use unsent::{Unsent, Written};

const LEASE: u64 = 24_000;
const DISCONNECTED: &str = "The terminal was disconnected.";
/// What a viewer unpacks, and what fits one message to it.
const SCREEN: usize = 384 * 1024;
const MESSAGE: usize = 48_000;
/// A screen that goes out as it is. A viewer that cannot unpack takes more.
const SMALL: usize = 1_000;
const PLAIN: usize = 12_000;
/// Room for the links of one screen in that message.
const LINKS: usize = 6_000;

/// Why a viewer is turned away, where it has to act on the reason.
#[derive(Debug, PartialEq)]
enum Refusal {
    Closed,
    /// Someone types in it on this computer. The view goes on.
    InUse,
    /// The same for an earlier viewer. It would use the numbers of the
    /// refused keys again, so its view ends here.
    Earlier,
    /// This device may not see it, or not any more.
    NoAccess(&'static str),
}

impl Refusal {
    fn code(&self) -> &'static str {
        match self {
            Self::Closed => "pane-closed",
            Self::InUse => "in-use",
            Self::Earlier => "update",
            Self::NoAccess(_) => "no-access",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Closed => "This terminal closed",
            Self::InUse => "The terminal is in use on the host",
            Self::Earlier => {
                "Someone typed in this terminal, so your keys were not sent. \
                 Update Togle here, or open the terminal again."
            }
            Self::NoAccess(reason) => reason,
        })
    }
}

impl std::error::Error for Refusal {}

pub struct Terminals {
    leases: BTreeMap<String, Lease>,
    /// Views that ended here. Their devices do not know it yet.
    ended: Vec<(View, String)>,
    /// A terminal in which nobody types sends nothing before this.
    rest: Instant,
    /// The time between two echoes. All terminals in which someone types share
    /// it, because they share the relay.
    echo: Pace,
    tell: Tell,
    /// What the request that goes on now waited for.
    ready: Option<Coming>,
    /// What a request needs first.
    needs: Option<Coming>,
}

/// A device over one secure channel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct View {
    pub device: String,
    pub connection: String,
}

/// What this device may do in a terminal.
pub(crate) struct TerminalAccess<'a> {
    pub input: bool,
    pub yolo: bool,
    pub agent_usage: bool,
    pub agents: &'a BTreeMap<u64, Journal>,
}

struct Lease {
    /// The device gets each new screen without asking.
    live: Option<live::Live>,
    /// Its picture took too long for the others that were due with it.
    coming: Option<Coming>,
    /// What it knows of all that belongs to the terminal.
    told: Value,
    /// The previous observation while the agent journal is busy.
    activity: Option<togle_session::AgentStatus>,
    review: Option<edit::Review>,
    /// The YOLO that this view switched on. It ends when the view goes.
    yolo: Option<Arc<YoloLease>>,
    view: View,
    revision: u64,
    until: u64,
    session: u64,
    primary: u64,
    sequence: u64,
    /// The first attempt whose keys can still go in. Every refusal ends one,
    /// and the viewer then uses the numbers of the refused keys again. None
    /// for a view that waits for each answer, and for an earlier viewer.
    attempt: Option<u64>,
    /// Only for live leases. Neither the sequence nor byte receipts move
    /// until the host actually accepts this contiguous input. Holds `None`
    /// when waiting for another writer's bracketed paste to close.
    held: Option<(Option<InputFull>, Burst)>,
    compressed: bool,
    /// The screens on which the next one can build. Only for a viewer that
    /// puts its screens together. The text is written without the host, so
    /// they have a lock of their own.
    sent: Option<Arc<Mutex<Sent>>>,
    /// A preference for the next write. Earlier viewers say it on a
    /// keep-alive and then omit it from the keys themselves.
    size: Option<(u16, u16)>,
    /// Goes with the view. Whoever writes the text of a picture sees by this
    /// that the view is over, also without the host.
    here: Arc<()>,
}

struct Burst {
    request: String,
    words: String,
    /// A later keep-alive cannot change the grid requested by these keys.
    size: Option<(u16, u16)>,
    count: u64,
    retry: Instant,
    expires: Instant,
    /// These keys depend on what the terminal shows. `look` came too late.
    looks: bool,
    look: Option<Look>,
}

impl Burst {
    const RETRY: Duration = Duration::from_millis(24);

    fn new(request: &str, words: &str, now: Instant, size: Option<(u16, u16)>) -> Self {
        Self {
            request: request.to_owned(),
            words: words.to_owned(),
            size,
            count: 1,
            retry: now + Self::RETRY,
            expires: now + Duration::from_millis(1500),
            looks: false,
            look: None,
        }
    }

    fn extend(&mut self, words: &str, now: Instant, size: Option<(u16, u16)>) -> Result<()> {
        ensure!(
            now < self.expires && self.words.len() + words.len() <= INPUT_BYTES,
            Refusal::InUse
        );
        self.words.push_str(words);
        if !Wheel::navigation_only(words) {
            self.size = size;
        }
        self.count += 1;
        Ok(())
    }

    fn ready(&self, now: Instant, free: bool) -> Result<bool> {
        ensure!(free && now < self.expires, Refusal::InUse);
        Ok(now >= self.retry)
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(yolo) = &self.yolo {
            yolo.sustain(false);
        }
    }
}

#[cfg(test)]
impl Lease {
    fn followed(view: View, session: u64, now: Instant) -> Self {
        Self {
            live: Some(live::Live::new(1, now)),
            coming: None,
            told: Value::Null,
            activity: None,
            review: None,
            yolo: None,
            view,
            revision: 0,
            until: 0,
            session,
            primary: session,
            sequence: 0,
            attempt: None,
            held: None,
            compressed: true,
            sent: None,
            size: None,
            here: Arc::default(),
        }
    }
}

impl Lease {
    /// Whether someone types there. Its screens are the echo of those keys.
    fn types(&self, now: Instant) -> bool {
        self.held.is_some() || self.live.as_ref().is_some_and(|live| live.types(now))
    }

    fn due(&self, now: Instant) -> Option<Instant> {
        let draw = self.live.as_ref()?.due(now);
        Some(
            self.held
                .as_ref()
                .map_or(draw, |(_, burst)| draw.min(burst.retry)),
        )
    }

    /// The peer, access, expiry, and project scope have just been checked
    /// again. Never retry a write that might have reached the PTY.
    /// `look` is what `asks` asked for, if they need one.
    fn retry(
        &mut self,
        lease_id: &str,
        state: &SessionState,
        role: DeviceKind,
        now: Instant,
        look: Option<Look>,
    ) -> Result<Option<Value>> {
        let Some((guard, burst)) = self.held.as_mut() else {
            return Ok(None);
        };
        let writer = crate::server::terminals::WriterId::Paired(lease_id.to_owned());
        let mut hold = state.entry.hold();
        let can_write = hold.can_write(&writer, now);
        if !can_write && now < burst.expires {
            burst.retry = (now + Burst::RETRY).min(burst.expires);
            return Ok(None);
        }
        let ready = burst.ready(now, can_write);
        // A look in hand does not wait for the next try. It would be lost.
        if look.is_none() && (matches!(ready, Ok(false)) || ready.is_ok() && burst.looks) {
            return Ok(None);
        }
        if ready.is_ok() {
            let words = burst.words.as_bytes().to_vec();
            (state.process).types_on(hold.paired_grid(&self.view.device));
            match state.process.send_by(words, guard.as_ref(), look.as_ref()) {
                Ok(notice) => {
                    self.sequence += burst.count;
                    hold.record_write(writer, burst.words.as_bytes(), Instant::now());
                    let now_inst = Instant::now();
                    let target = (notice.is_none()
                        && !Wheel::navigation_only(&burst.words)
                        && !state.process.ended())
                    .then_some(burst.size)
                    .flatten()
                    .map(|size| {
                        let target = hold.set_paired_grid_at(
                            &self.view.device,
                            size,
                            role == DeviceKind::Phone,
                            now_inst,
                        );
                        (target, hold.other_sizes_at(now_inst))
                    });
                    drop(hold);
                    if let Some(((cols, rows), others)) = target {
                        state.process.set_other_sizes(others);
                        let _ = state.process.resize_changed(cols, rows);
                    }
                    let live = self.live.as_mut().expect("live input");
                    live.typed(burst.words.len(), now);
                    live.notice = notice.or(live.notice.take());
                    self.held = None;
                    return Ok(None);
                }
                Err(error) if error.is::<InputFull>() => {
                    burst.retry = (now + Burst::RETRY).min(burst.expires);
                    return Ok(None);
                }
                Err(error) if error.is::<LookFirst>() => {
                    (burst.looks, burst.look) = (true, look);
                    self.coming = None;
                    return Ok(None);
                }
                Err(_) => {}
            }
        }
        let note = refused(&burst.request, &Refusal::InUse.into());
        (self.held, self.coming) = (None, None);
        ensure!(self.turn_away(None), Refusal::Earlier);
        Ok(Some(note))
    }

    /// The number of these keys, if they are the next ones. A relay can hand
    /// over keys late that the viewer already heard to be refused.
    fn admits(&mut self, request: &Value) -> Result<u64> {
        let next = request["sequence"]
            .as_u64()
            .context("Invalid terminal input sequence")?;
        let mut attempt = self.attempt;
        if let Some(first) = &mut attempt {
            let said = request["attempt"]
                .as_u64()
                .context("Invalid terminal input attempt")?;
            ensure!(said >= *first, Refusal::InUse);
            *first = said;
        }
        let held = self.held.as_ref().map_or(0, |(_, burst)| burst.count);
        ensure!(
            next == self.sequence.saturating_add(held).saturating_add(1),
            "Stale terminal input"
        );
        self.attempt = attempt;
        Ok(next)
    }

    /// The viewer hears that keys were refused. Everything that it sent until
    /// then stays refused. `said` is the attempt of the refused keys, or None
    /// for the latest. False says that this viewer does not count them.
    fn turn_away(&mut self, said: Option<u64>) -> bool {
        let Some(first) = &mut self.attempt else {
            return false;
        };
        *first = (*first).max(said.unwrap_or(*first).saturating_add(1));
        true
    }

    /// What a followed terminal says when its screen is not asked for.
    fn word(&self, id: &str, screen: u64) -> Value {
        json!({"lease": id, "data": "", "next": screen, "end": screen, "live": true,
            "sequence": self.sequence})
    }
}

impl Terminals {
    pub(super) fn new(signal: &Signal) -> Self {
        let signal = signal.clone();
        Self {
            leases: BTreeMap::new(),
            ended: Vec::new(),
            rest: Instant::now(),
            echo: Pace::default(),
            tell: Arc::new(move || signal.changed()),
            ready: None,
            needs: None,
        }
    }

    pub(crate) fn has_live_lease(&self, session: u64, now: u64) -> bool {
        self.leases.values().any(|lease| {
            lease.until > now && (lease.session == session || lease.primary == session)
        })
    }

    pub(crate) fn active_devices(&self, session: u64) -> BTreeSet<&str> {
        self.leases
            .values()
            .filter(|lease| lease.session == session)
            .map(|lease| lease.view.device.as_str())
            .collect()
    }

    pub fn clear(&mut self, device: &str) {
        self.leases.retain(|_, lease| lease.view.device != device);
    }

    /// The secure channel of this view ended.
    pub(crate) fn left(&mut self, view: &View) {
        self.leases.retain(|_, lease| lease.view != *view);
        self.ended.retain(|(ended, _)| ended != view);
    }

    /// Everyone who hears of a terminal without asking.
    pub(crate) fn views(&self) -> BTreeSet<View> {
        let live = self.leases.values().filter(|lease| lease.live.is_some());
        let live = live.map(|lease| &lease.view);
        live.chain(self.ended.iter().map(|(view, _)| view))
            .cloned()
            .collect()
    }

    /// When one of them hears something next about a terminal in which someone
    /// types or that waited too long, and when about another one.
    pub(crate) fn due(&self, now: Instant) -> (Option<Instant>, Option<Instant>) {
        let next = |types: bool| {
            let leases = self.leases.values();
            let leases = leases.filter(|lease| lease.types(now) == types);
            leases.filter_map(|lease| self.turn(lease, now)).min()
        };
        let ended = (!self.ended.is_empty()).then_some(now);
        // One that waits too long needs no more room than an echo.
        let keys = [next(true), self.overdue(now), ended];
        let keys = keys.into_iter().flatten().min();
        (keys, next(false).map(|at| at.max(self.rest)))
    }

    /// When this one has its turn. An echo waits until the ones after it find
    /// room as well. Keys that the program did not take yet never wait.
    fn turn(&self, lease: &Lease, now: Instant) -> Option<Instant> {
        let due = lease.due(now)?;
        let echo = lease.types(now) && lease.held.is_none();
        let next = self.echo.next().filter(|_| echo);
        Some(next.map_or(due, |next| due.max(next)))
    }

    /// When a terminal in which nobody types goes out before the next echo.
    fn overdue(&self, now: Instant) -> Option<Instant> {
        let rest = self.leases.values().filter(|lease| !lease.types(now));
        let next = rest.filter_map(|lease| Some(lease.live.as_ref()?.overdue(now)));
        next.min().map(|at| at.max(self.rest + live::PATIENCE))
    }

    /// Notes which of the followed terminals drew something. A program says it
    /// only once, so sample each unique session once and fan out to all leases.
    pub(crate) fn notice(&mut self, sessions: &BTreeMap<u64, SessionState>, now: Instant) {
        let session_ids: BTreeSet<u64> = self
            .leases
            .values()
            .filter(|lease| lease.live.is_some())
            .map(|lease| lease.session)
            .collect();
        let changed: BTreeSet<u64> = session_ids
            .into_iter()
            .filter(|id| sessions.get(id).is_none_or(|state| state.process.changed()))
            .collect();
        for lease in self.leases.values_mut() {
            if let Some(live) = &mut lease.live
                && changed.contains(&lease.session)
            {
                live.changed(now);
            }
        }
    }

    /// Goes through the followed terminals of all devices that are due, as far
    /// as there is room. One in which someone types comes first, unless another
    /// one waits too long. Of two such ones the one that waits longer comes
    /// first. `say` returns nothing if there is nothing new.
    pub(crate) fn speak<T>(
        &mut self,
        now: Instant,
        room: Room,
        mut say: impl FnMut(&mut Self, &View, &str) -> Option<T>,
    ) -> Vec<(View, T)> {
        let overdue = self.overdue(now).is_some_and(|at| at <= now);
        let turns = self.leases.iter().filter_map(|(id, lease)| {
            let due = lease.due(now).filter(|due| *due <= now)?;
            // A picture that takes long costs a terminal no place in the row.
            let since = lease.live.as_ref()?.waits(now).min(due);
            let types = lease.types(now);
            let later = types == overdue;
            Some((later, since, id.clone(), lease.view.clone(), types))
        });
        let mut turns: Vec<_> = turns.collect();
        // The one that waits longest goes first when there is little room.
        turns.sort_unstable();
        let mut said = Vec::new();
        for (_, _, id, view, types) in turns {
            if said.len() >= room.keys {
                break;
            }
            // An echo waits only for a picture that is overdue. Any other one
            // follows at once.
            let paced = !overdue && (room.rest == 0 || self.rest > now);
            if !types && (paced || !said.is_empty()) {
                continue;
            }
            // Of two echoes only the first one can have its turn now.
            let turn = self.leases.get(&id);
            let turn = turn.and_then(|lease| self.turn(lease, now));
            if turn.is_none_or(|at| at > now) {
                continue;
            }
            if let Some(note) = say(self, &view, &id) {
                if types {
                    let live = self.leases.get(&id);
                    let live = live.and_then(|lease| lease.live.as_ref());
                    let drew = live.is_some_and(|live| live.drew(now));
                    self.echo.went(now, room.apart.max(EVEN), drew);
                } else {
                    self.rest = now + live::STREAMING;
                }
                said.push((view, note));
            }
        }
        said
    }

    /// Ends the followed views of this device that may not go on. Returns what
    /// it hears about all that ended.
    pub(crate) fn over(&mut self, peer: &Peer<'_>, input: bool) -> Vec<Value> {
        let current =
            |lease: &Lease| lease.until > peer.now && lease.revision == peer.book.revision();
        let ended = self.leases.iter().filter(|(_, lease)| {
            lease.live.is_some() && owns(lease, peer) && !(input && current(lease))
        });
        let ended: Vec<_> = ended.map(|(id, _)| id.clone()).collect();
        for id in ended {
            self.end(&id);
        }
        let mut notes = Vec::new();
        self.ended.retain(|(view, id)| {
            let told = is(view, peer);
            if told {
                notes.push(turned_out(id, &gone(input)));
            }
            !told
        });
        notes
    }

    /// What a device hears now about one terminal that it follows. `coming` is
    /// what `asks` asked for.
    pub(crate) fn news(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        access: &TerminalAccess<'_>,
        id: &str,
        coming: Option<Coming>,
    ) -> Option<Unsent> {
        self.next(sessions, root, peer, access, id, coming)
            .unwrap_or_else(|error| {
                self.close(id);
                Some(turned_out(id, &error).into())
            })
    }

    /// Whether this device still has the view, with the same list of devices.
    pub(crate) fn holds(&self, id: &str, from: &Caller<'_>) -> bool {
        self.leases.get(id).is_some_and(|lease| {
            lease.view.device == from.device
                && lease.view.connection == from.connection
                && lease.revision == from.book.revision()
        })
    }

    /// Its device can't show this view, or needs it no more.
    pub(crate) fn close(&mut self, id: &str) {
        self.leases.remove(id);
    }

    /// The next word about one followed terminal, if it is time for one.
    fn next(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        access: &TerminalAccess<'_>,
        id: &str,
        coming: Option<Coming>,
    ) -> Result<Option<Unsent>> {
        let now = Instant::now();
        let lease = self.leases.get_mut(id).context(DISCONNECTED)?;
        let state = scoped(sessions, root, lease.primary, lease.session)?;
        // Another program or another size can have come meanwhile. That one is
        // asked in the next round.
        let mut coming = coming.filter(|coming| coming.shows(&state.process));
        if coming.as_mut().is_some_and(|coming| !coming.here(now)) {
            lease.coming = coming.take();
        }
        let look = coming.take_if(|coming| coming.for_keys());
        let look = look.and_then(|coming| coming.look(state.process.agent()));
        if let Some(refusal) = lease.retry(id, state, peer.pass.role, now, look)? {
            return Ok(Some(refusal.into()));
        }
        // A retry can have accepted the keys and resized the process.
        // Never publish a picture of the previous grid after that handoff.
        let coming = coming.filter(|coming| coming.shows(&state.process));
        let (compressed, before) = (lease.compressed, lease.sent.clone());
        let here = Arc::downgrade(&lease.here);
        let types = lease.types(now);
        let live = lease.live.as_mut().context(DISCONNECTED)?;
        let looks = live.looks(now);
        if looks && let Some(agent) = access.agents.get(&lease.session) {
            agent.viewed();
        }
        if lease.coming.is_some() {
            live.later(now);
        }
        let asked = coming.as_ref().map(|coming| coming.asked);
        if asked.is_none() && !looks {
            return Ok(None);
        }
        let session_id = lease.session;
        let mut saw_change = false;
        let mut shown = None;
        if let Some(coming) = coming {
            if live.after().is_none()
                && let Some(before) = &before
            {
                // Something did not arrive, so nothing builds on it.
                before.lock().unwrap().clear();
            }
            match coming.wait().and_then(|picture| screen(id, picture)) {
                Ok((frame, picture)) => {
                    let new = picture.is_some();
                    live.drawn(frame["next"].as_u64().filter(|_| new), now);
                    // The program said this only once; fan out to all viewers.
                    if state.process.changed() {
                        live.changed(now);
                        saw_change = true;
                    }
                    shown = new.then_some((frame, picture));
                }
                // A program that draws a lot keeps the screen busy.
                Err(error) if error.is::<Unfit>() => return Err(error),
                Err(_) => {
                    live.later(now);
                    return Ok(None);
                }
            }
        }
        let (sent, notice) = (live.sent(), live.notice.take());
        // The same picture again is no news, unless someone waits for a word
        // about their keys. The others can use this turn.
        let says =
            notice.is_some() || asked.is_some() && (shown.is_some() || types || live.wants(now));
        // The picture knows nothing of the keys that came after it.
        let taken = asked.filter(|_| says).map(|asked| live.tell(asked));
        let mut frame = lease.word(id, sent);
        if saw_change {
            for other in self.leases.values_mut() {
                if other.session == session_id
                    && let Some(other_live) = &mut other.live
                {
                    other_live.changed(now);
                }
            }
        }
        let shot = shown.map(|shown| {
            let source = Source {
                lease: id.to_owned(),
                here,
                request: None,
                ends: true,
            };
            Shot {
                source,
                compressed,
                before,
                shown: Box::new(|| Ok(shown)),
            }
        });
        if let Some(taken) = taken {
            frame["taken"] = json!(taken);
        }
        if let Some(notice) = notice {
            frame["inputNotice"] = json!(notice);
        }
        let same = !self.dress(sessions, peer, access, &mut frame, true)?;
        Ok((says || !same).then(|| {
            let note = json!({"kind": "terminal-output", "frame": frame});
            Unsent::new(vec![note], shot)
        }))
    }

    /// Ends a view that its device still follows.
    fn end(&mut self, id: &str) {
        if let Some(lease) = self.leases.remove(id)
            && lease.live.is_some()
        {
            self.ended.push((lease.view.clone(), id.to_owned()));
        }
    }

    /// Adds what belongs to the terminal beside its screen. Tells whether
    /// the device hears something new.
    fn dress(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        peer: &Peer<'_>,
        access: &TerminalAccess<'_>,
        frame: &mut Value,
        live_message: bool,
    ) -> Result<bool> {
        let key = frame["lease"].as_str().unwrap_or_default();
        let Some(lease) = self.leases.get_mut(key) else {
            return Ok(false);
        };
        let mut beside = json!({});
        if let Some(primary) = sessions.get(&lease.primary)
            && primary.process.session.agent_item()
        {
            let process = &primary.process;
            // Consult cached observations only. A second clock here could
            // swallow the final status of a program that stopped drawing.
            let status = if process.ended() {
                match process.exit() {
                    Some(togle_session::ProgramExit::Failed(_)) => {
                        togle_session::AgentStatus::Failed
                    }
                    _ => togle_session::AgentStatus::Stopped,
                }
            } else if let Some(journal) = access.agents.get(&lease.primary) {
                journal
                    .reported_status()
                    .or(lease.activity)
                    .unwrap_or_else(|| process.session.agent_status())
            } else if process.session.program.is_some() {
                process.program_status()
            } else {
                process
                    .terminal_status()
                    .unwrap_or_else(|| process.session.agent_status())
            };
            lease.activity = Some(status);
            beside["agentStatus"] = json!(status);
            if access.agent_usage
                && lease.session == lease.primary
                && let Some(journal) = access.agents.get(&lease.primary)
                && let Some(usage) = journal.cached_usage()
                && (usage.session_tokens.is_some()
                    || usage.context.is_some()
                    || usage.primary.is_some()
                    || usage.secondary.is_some())
            {
                beside["usage"] = json!(usage);
            }
        }
        if peer.pass.role == DeviceKind::Computer {
            // Files for this terminal can come here. Their paths go back.
            beside["files"] = json!(true);
            beside["canFit"] = json!(true);
            if lease.session == lease.primary {
                beside["desktopPanes"] = json!(panes(sessions, lease.primary));
            }
        }
        lease.offer(sessions, &mut beside)?;
        if sessions.get(&lease.session).is_some_and(shell::plain) {
            beside["shellHelp"] = json!(true);
        }
        if access.yolo
            && lease.session == lease.primary
            && let Some(agent) = access.agents.get(&lease.session)
            && let Some((state, controlled)) = agent.paired_yolo(lease.yolo.as_ref())
        {
            beside["nativeYolo"] = json!({"state": state, "controlled": controlled});
        }
        let new = announced(&mut lease.told, &beside, live_message);
        merge(frame, beside);
        Ok(new)
    }

    pub fn request(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        access: &TerminalAccess<'_>,
        note: Value,
    ) -> Result<Unsent> {
        let id = note["id"]
            .as_str()
            .filter(|id| valid_id(id))
            .context("Invalid terminal request ID")?;
        let at = note["at"]
            .as_u64()
            .context("Missing terminal request time")?;
        let request = &note["request"];
        let operation = request["op"]
            .as_str()
            .context("Missing terminal operation")?;
        self.expire(peer);
        if !access.input || !fresh(at, peer.now) {
            self.clear(&peer.pass.keys.device);
            let refusal = Refusal::NoAccess("Terminal access is unavailable.");
            return Ok(refused(id, &refusal.into()).into());
        }
        if let "close" | "receipt" = operation {
            if operation == "close"
                && let Some(id) = request["lease"].as_str()
                && let Some(lease) = self.leases.get(id).filter(|lease| owns(lease, peer))
            {
                let session_id = lease.session;
                self.close(id);
                let still_open = self.leases.values().any(|other| {
                    other.session == session_id && other.view.device == peer.pass.keys.device
                });
                if let Some(state) = sessions.get(&session_id) {
                    let now = Instant::now();
                    let others = {
                        let mut hold = state.entry.hold();
                        hold.clear_paste_for(&crate::server::terminals::WriterId::Paired(
                            id.to_owned(),
                        ));
                        if !still_open {
                            hold.remove_paired_viewer(&peer.pass.keys.device);
                            hold.leave_paired_grid_at(&peer.pass.keys.device, now);
                        }
                        hold.other_sizes_at(now)
                    };
                    state.process.set_other_sizes(others);
                }
            }
            if operation == "close" && peer.pass.role == DeviceKind::Computer {
                return Ok(json!({"kind": "terminal-response", "id": id, "closed": true}).into());
            }
            return Ok(Unsent::default());
        }
        let result = if operation == "open" {
            self.open(sessions, root, peer, request)
        } else {
            self.update(sessions, root, peer, operation, &note, access)
        };
        let (mut frame, shown) = match result {
            // A followed terminal says with its next screen that it got them.
            Ok(None) => return Ok(Unsent::default()),
            Ok(Some(answer)) => answer,
            Err(mut error) => {
                let own = request["lease"].as_str().and_then(|id| {
                    let lease = self.leases.get_mut(id);
                    Some((id, lease.filter(|lease| owns(lease, peer))?))
                });
                if let Some((lease, own)) = own {
                    if operation == "sync"
                        && own.live.is_some()
                        && error.downcast_ref() == Some(&Refusal::InUse)
                        && !own.turn_away(request["attempt"].as_u64())
                    {
                        error = Refusal::Earlier.into();
                    }
                    let refusal = error.downcast_ref::<Refusal>();
                    if matches!(refusal, Some(Refusal::Closed | Refusal::Earlier)) {
                        self.close(lease);
                    }
                }
                return Ok(refused(id, &error).into());
            }
        };
        self.dress(sessions, peer, access, &mut frame, operation == "open")?;
        let lease = frame["lease"].as_str().unwrap_or_default();
        let own = self.leases.get(lease);
        let compressed = own.is_some_and(|own| own.compressed);
        // A page of the history is no screen to build on.
        let before = own.filter(|_| operation == "open");
        let before = before.and_then(|own| own.sent.clone());
        let source = Source {
            lease: lease.to_owned(),
            here: own.map_or_else(Weak::new, |own| Arc::downgrade(&own.here)),
            request: Some(id.to_owned()),
            ends: operation == "open",
        };
        let shot = shown.map(|shown| Shot {
            source,
            compressed,
            before,
            shown,
        });
        let mut notes = Vec::new();
        if !matches!(operation, "open" | "history") && shot.is_some() {
            notes.push(json!({"kind": "terminal-output", "frame": frame}));
        }
        notes.push(json!({"kind": "terminal-response", "id": id, "frame": frame}));
        Ok(Unsent::new(notes, shot))
    }

    fn open(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: &Value,
    ) -> Result<Option<Answer>> {
        let primary = read_id(request, "task").context("Invalid primary session")?;
        let session = match request["shell"].as_str() {
            None => primary,
            Some(shell) => pane_session(sessions, shell).context("Invalid split")?,
        };
        let state = scoped(sessions, root, primary, session)?;
        if peer.pass.role == DeviceKind::Phone {
            self.clear(&peer.pass.keys.device);
        }
        // Its earlier connection is gone. It cannot come back for these.
        self.leases.retain(|_, lease| {
            lease.view.device != peer.pass.keys.device || lease.view.connection == peer.connection
        });
        ensure!(self.leases.len() < 16, "Too many remote terminals are open");
        // Allow different paired devices/connections (e.g. phone and desktop)
        // to attach to the same terminal simultaneously. Only prevent a single
        // connection from opening duplicate leases on the same pane.
        ensure!(
            !self.leases.values().any(|lease| lease.session == session
                && lease.view.device == peer.pass.keys.device
                && lease.view.connection == peer.connection),
            "Another paired view is using this terminal"
        );
        let mut random = [0; 16];
        getrandom::fill(&mut random)
            .map_err(|_| anyhow::anyhow!("Could not open terminal lease"))?;
        let id = URL_SAFE_NO_PAD.encode(random);
        let compressed = request["screenCompression"] == true;
        let size = preferred_size(request, None);
        if let Some((cols, rows)) = size
            && !state.process.ended()
        {
            let now = Instant::now();
            let ((target_cols, target_rows), others) = {
                let mut hold = state.entry.hold();
                (
                    hold.set_paired_grid_at(
                        &peer.pass.keys.device,
                        (cols, rows),
                        peer.pass.role == DeviceKind::Phone,
                        now,
                    ),
                    hold.other_sizes_at(now),
                )
            };
            state.process.set_other_sizes(others);
            let _ = state.process.resize_changed(target_cols, target_rows);
        }
        let follows = request["live"] == true;
        let attempt = (follows && request["attempts"] == true).then_some(0);
        let builds = follows && compressed && request["changes"] == CHANGES;
        let came = self.ready.take();
        let Some(came) = came.filter(|came| came.shows(&state.process)) else {
            if follows {
                state.process.watch(&self.tell);
            }
            let want = Want {
                size,
                ..Want::default()
            };
            self.needs = Some(state.process.pictures().ask_for(want));
            anyhow::bail!(LookFirst);
        };
        let (mut frame, picture) = screen(&id, came.wait()?)?;
        let live = follows.then(|| {
            frame["live"] = json!(true);
            frame["attempts"] = json!(attempt.is_some());
            // A device can say at any time how large its view is.
            frame["sizes"] = json!(true);
            if builds {
                frame["changes"] = json!(CHANGES);
            }
            live::Live::new(frame["next"].as_u64().unwrap_or_default(), Instant::now())
        });
        state.entry.hold().add_paired_viewer(&peer.pass.keys.device);
        self.leases.insert(
            id,
            Lease {
                live,
                coming: None,
                told: Value::Null,
                activity: None,
                review: None,
                yolo: None,
                view: View {
                    device: peer.pass.keys.device.clone(),
                    connection: peer.connection.to_owned(),
                },
                revision: peer.book.revision(),
                until: peer.now.saturating_add(LEASE),
                session,
                primary,
                sequence: 0,
                attempt,
                held: None,
                compressed,
                sent: builds.then(Arc::default),
                size,
                here: Arc::default(),
            },
        );
        let shown: Later = Box::new(|| Ok((json!({}), picture)));
        Ok(Some((frame, Some(shown))))
    }

    /// A view that is open already, for tests without a screen.
    #[cfg(test)]
    pub(crate) fn follow(&mut self, peer: &Peer<'_>, session: u64, attempts: bool) -> String {
        let id = format!("{session:a>22}");
        let view = View {
            device: peer.pass.keys.device.clone(),
            connection: peer.connection.to_owned(),
        };
        let mut lease = Lease::followed(view, session, Instant::now());
        lease.revision = peer.book.revision();
        lease.until = peer.now.saturating_add(LEASE);
        lease.attempt = attempts.then_some(0);
        self.leases.insert(id.clone(), lease);
        id
    }

    /// Whether an echo took a quick place that is not free again.
    #[cfg(test)]
    pub(crate) fn echoed(&self) -> bool {
        self.echo.took()
    }

    /// Keys that the program did not take yet wait so long. A busy computer
    /// needs more time than a person has.
    #[cfg(test)]
    pub(crate) fn keep_keys(&mut self, id: &str, time: Duration) {
        let held = self
            .leases
            .get_mut(id)
            .and_then(|lease| lease.held.as_mut());
        let burst = &mut held.expect("keys that wait").1;
        burst.expires = Instant::now() + time;
        burst.retry = burst.retry.min(burst.expires);
    }

    /// Whether a picture is on its way for keys that wait. Their own time to
    /// try again then lies far ahead.
    #[cfg(test)]
    pub(crate) fn put_off_keys(&mut self, id: &str) -> bool {
        let lease = self.leases.get_mut(id).expect("a lease");
        let looks = lease
            .coming
            .as_ref()
            .is_some_and(|coming| coming.for_keys());
        let held = lease.held.as_mut().filter(|_| looks);
        held.map(|(_, keys)| keys.retry = Instant::now() + Duration::from_secs(60))
            .is_some()
    }

    fn expire(&mut self, peer: &Peer<'_>) {
        let over = self
            .leases
            .iter()
            .filter(|(_, lease)| lease.until <= peer.now || lease.revision != peer.book.revision());
        let over: Vec<_> = over.map(|(id, _)| id.clone()).collect();
        for id in over {
            self.end(&id);
        }
    }

    fn update(
        &mut self,
        sessions: &BTreeMap<u64, SessionState>,
        root: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        operation: &str,
        note: &Value,
        access: &TerminalAccess<'_>,
    ) -> Result<Option<Answer>> {
        let request = &note["request"];
        let id = request["lease"]
            .as_str()
            .filter(|id| valid_id(id))
            .context("Invalid terminal lease")?;
        let lease = self
            .leases
            .get_mut(id)
            .filter(|lease| owns(lease, peer))
            .context(DISCONNECTED)?;
        let state = scoped(sessions, root, lease.primary, lease.session)?;
        if let Some(agent) = access.agents.get(&lease.session) {
            agent.viewed();
        }
        // A stopped master stays visible beside its surviving shells, but it
        // cannot receive keys or be used to authorize any new CLI action.
        if operation == "sync" {
            ensure!(!state.process.ended(), "This agent session ended");
        }
        if operation == "yolo" {
            const NO_ACCESS: &str = "This computer does not allow YOLO from this device.";
            ensure!(access.yolo && lease.session == lease.primary, NO_ACCESS);
            ensure!(!state.entry.hold().has_local_viewers(), Refusal::InUse);
            let agent = access.agents.get(&lease.session);
            let agent = agent.context("This terminal has no YOLO setting")?;
            let enabled = request["enabled"]
                .as_bool()
                .context("Missing YOLO decision")?;
            let version = request["version"]
                .as_u64()
                .context("Missing YOLO version")?;
            // An earlier device doesn't say what it showed.
            let seen = match &request["seen"] {
                Value::Null => None,
                seen => Some(Vec::<SeenRequest>::deserialize(seen).context("Invalid YOLO review")?),
            };
            let current = lease.yolo.as_ref();
            lease.yolo =
                agent.set_paired_yolo(current, enabled, version, sees(root), seen.as_deref())?;
        } else if let Some(yolo) = &lease.yolo {
            yolo.sustain(access.yolo && request["keepYolo"] == true);
        }
        if operation == "history" {
            let rows = request["rows"]
                .as_u64()
                .filter(|rows| *rows <= 50_000)
                .context("Invalid terminal history position")?;
            lease.until = peer.now.saturating_add(LEASE);
            let printed = request["printed"].as_u64();
            let drawing = request["drawing"].as_u64();
            let (id, pictures, size) = (id.to_owned(), state.process.pictures(), lease.size);
            let frame = json!({"lease": id});
            let shown: Later = Box::new(move || {
                page(rows as u32, printed, |back| {
                    let want = Want {
                        back,
                        size,
                        drawing,
                        ..Want::default()
                    };
                    // An agent can take a moment to draw for someone who goes up.
                    let mut picture = pictures.ask_for(want).wait();
                    for _ in 0..3 {
                        if picture.is_err() && drawing == Some(NEW_DRAWING) {
                            picture = pictures.ask_for(want).wait();
                        }
                    }
                    let shown = screen(&id, picture?)?;
                    // A drawing stands still. Only lines go on.
                    let still = stands_still(shown.0["drawing"].as_u64());
                    let lines = shown.0["scrolled"].as_u64().filter(|_| !still);
                    Ok((lines.unwrap_or_default(), shown))
                })
            });
            return Ok(Some((frame, Some(shown))));
        }
        let after = request["from"]
            .as_u64()
            .context("Invalid terminal position")?;
        let mut notice = None;
        let size = preferred_size(request, lease.size);
        if operation == "sync" {
            let input = request["input"]
                .as_str()
                .context("Invalid terminal input")?;
            let next = lease.admits(request)?;
            let mut hold = state.entry.hold();
            ensure!(
                !input.is_empty() && input.len() <= INPUT_BYTES && !input.contains('\0'),
                "Invalid terminal input length"
            );
            let now = Instant::now();
            if input.contains('\r')
                && let Some(agent) = access.agents.get(&lease.session)
            {
                agent.person_acts();
            }
            let writer = crate::server::terminals::WriterId::Paired(id.to_owned());
            if let Some((_, burst)) = &mut lease.held {
                burst.extend(input, now, size)?;
            } else if !hold.can_write(&writer, now) {
                ensure!(lease.live.is_some(), Refusal::InUse);
                let request = note["id"].as_str().context("Missing terminal request ID")?;
                lease.held = Some((None, Burst::new(request, input, now, size)));
            } else {
                let look = self.ready.take();
                let look = look.and_then(|coming| coming.look(state.process.agent()));
                let words = input.as_bytes().to_vec();
                (state.process).types_on(hold.paired_grid(&peer.pass.keys.device));
                match state.process.send_by(words, None, look.as_ref()) {
                    Ok(sent) => {
                        // A lost response cannot repeat the keys.
                        notice = sent;
                        lease.sequence = next;
                        hold.record_write(writer, input.as_bytes(), now);
                        let target = (notice.is_none()
                            && !Wheel::navigation_only(input)
                            && !state.process.ended())
                        .then_some(size)
                        .flatten()
                        .map(|size| {
                            let target = hold.set_paired_grid_at(
                                &peer.pass.keys.device,
                                size,
                                peer.pass.role == DeviceKind::Phone,
                                now,
                            );
                            (target, hold.other_sizes_at(now))
                        });
                        drop(hold);
                        if let Some(((cols, rows), others)) = target {
                            state.process.set_other_sizes(others);
                            let _ = state.process.resize_changed(cols, rows);
                        }
                        if let Some(live) = &mut lease.live {
                            live.typed(input.len(), now);
                        }
                    }
                    Err(error) if error.is::<LookFirst>() => {
                        self.needs = Some(state.process.pictures().ask_for_keys(look));
                        return Err(error);
                    }
                    Err(error) => {
                        let full = error.downcast::<InputFull>()?;
                        ensure!(lease.live.is_some(), Refusal::InUse);
                        let request = note["id"].as_str().context("Missing terminal request ID")?;
                        lease.held = Some((Some(full), Burst::new(request, input, now, size)));
                    }
                }
            }
        } else if operation == "fit" {
            ensure!(
                peer.pass.role == DeviceKind::Computer,
                Refusal::NoAccess("Only paired computers can resize this terminal.")
            );
            ensure!(!state.process.ended(), "This agent session ended");
            let (cols, rows) =
                preferred_size(request, None).context("Invalid terminal dimensions")?;
            let now = Instant::now();
            let ((target_cols, target_rows), others) = {
                let mut hold = state.entry.hold();
                (
                    hold.set_paired_grid_at(&peer.pass.keys.device, (cols, rows), false, now),
                    hold.other_sizes_at(now),
                )
            };
            state.process.set_other_sizes(others);
            let changed = state.process.resize_changed(target_cols, target_rows)?;
            lease.until = peer.now.saturating_add(LEASE);
            lease.size = Some((cols, rows));
            let session_id = lease.session;
            let resized_at = Instant::now();
            let live_sent = lease.live.as_mut().map(|live| {
                live.confirmed(after);
                live.sent()
            });
            let live_reply = live_sent.map(|sent| lease.word(id, sent));
            if changed {
                for other in self.leases.values_mut() {
                    if other.session == session_id
                        && let Some(other_live) = &mut other.live
                    {
                        other_live.changed(resized_at);
                    }
                }
            }
            if let Some(frame) = live_reply {
                return Ok(Some((frame, None)));
            }
            let coming = state.process.pictures().ask_for(Want {
                size: Some((cols, rows)),
                ..Want::default()
            });
            let id = id.to_owned();
            let frame = json!({"lease": id});
            let shown: Later = Box::new(move || screen(&id, coming.wait()?));
            return Ok(Some((frame, Some(shown))));
        } else {
            ensure!(
                matches!(operation, "watch" | "keep" | "read" | "yolo"),
                "Unknown terminal operation"
            );
            if size != lease.size
                && let Some((cols, rows)) = size
                && !state.process.ended()
            {
                let now = Instant::now();
                let ((target_cols, target_rows), others) = {
                    let mut hold = state.entry.hold();
                    (
                        hold.set_paired_grid_at(
                            &peer.pass.keys.device,
                            (cols, rows),
                            peer.pass.role == DeviceKind::Phone,
                            now,
                        ),
                        hold.other_sizes_at(now),
                    )
                };
                state.process.set_other_sizes(others);
                let _ = state.process.resize_changed(target_cols, target_rows);
            }
        }
        lease.until = peer.now.saturating_add(LEASE);
        lease.size = size;
        if let Some(live) = &mut lease.live {
            live.confirmed(after);
            if let Some(sent) = &lease.sent {
                sent.lock().unwrap().confirmed(after);
                if request["whole"] == true {
                    live.whole();
                }
            }
            live.notice = notice.or(live.notice.take());
            let sent = live.sent();
            return Ok((operation != "sync").then(|| (lease.word(id, sent), None)));
        }
        // The host asks after the keys went in, and nobody else waits with it.
        let coming = state.process.pictures().ask_for(Want {
            seen: Some(after),
            size: lease.size,
            ..Want::default()
        });
        let id = id.to_owned();
        let mut frame = json!({"lease": id});
        if let Some(note) = notice {
            frame["inputNotice"] = json!(note);
        }
        let shown: Later = Box::new(move || screen(&id, coming.wait()?));
        Ok(Some((frame, Some(shown))))
    }
}

/// Keep a stopped CLI visible until its last project shell closes. The
/// process table retains its exact record for as long as a shell needs it.
pub(super) fn retained_master(
    sessions: &BTreeMap<u64, SessionState>,
    master: &togle_session::Session,
) -> bool {
    master.cli.is_some()
        && master.agent_item()
        && sessions.values().any(|state| {
            state.pane_key.is_some()
                && state.process.session.shell_of(master)
                && !state.process.ended()
        })
}

pub(super) fn panes(
    sessions: &BTreeMap<u64, SessionState>,
    primary: u64,
) -> Vec<SharedTerminalPane> {
    let Some(master) = sessions.get(&primary) else {
        return Vec::new();
    };
    sessions
        .values()
        .filter_map(|state| {
            let key = state.pane_key.as_ref()?;
            let row = &state.process.session;
            (row.shell_of(&master.process.session) && !state.process.ended()).then(|| {
                SharedTerminalPane {
                    id: key.clone(),
                    label: row.label.clone().unwrap_or_else(|| "Project shell".into()),
                }
            })
        })
        .collect()
}

/// Why a view is over. `input` says whether its device may use terminals.
fn gone(input: bool) -> anyhow::Error {
    if input {
        anyhow::anyhow!(DISCONNECTED)
    } else {
        Refusal::NoAccess("Terminal access is unavailable.").into()
    }
}

fn refused(id: &str, error: &anyhow::Error) -> Value {
    reasoned(json!({"kind": "terminal-response", "id": id}), error)
}

/// A device follows this terminal no more.
fn turned_out(lease: &str, error: &anyhow::Error) -> Value {
    reasoned(json!({"kind": "terminal-output", "lease": lease}), error)
}

fn reasoned(mut note: Value, error: &anyhow::Error) -> Value {
    note["error"] = json!(error.to_string());
    if let Some(refusal) = error.downcast_ref::<Refusal>() {
        note["code"] = json!(refusal.code());
    }
    note
}

fn fresh(at: u64, now: u64) -> bool {
    now.saturating_sub(at) <= LEASE && at <= now.saturating_add(10_000)
}

fn owns(lease: &Lease, peer: &Peer<'_>) -> bool {
    is(&lease.view, peer)
}

fn is(view: &View, peer: &Peer<'_>) -> bool {
    view.device == peer.pass.keys.device && view.connection == peer.connection
}

fn scoped<'a>(
    sessions: &'a BTreeMap<u64, SessionState>,
    root: &crate::reach_setup::SharedFolder,
    primary: u64,
    session: u64,
) -> Result<&'a SessionState> {
    let parent = sessions
        .get(&primary)
        .ok_or(Refusal::NoAccess("This session has no open terminal"))?;
    let pane = sessions.get(&session).ok_or(Refusal::Closed)?;
    ensure!(
        in_scope(&parent.process.session, root)
            && (primary == session || pane.process.session.shell_of(&parent.process.session)),
        Refusal::NoAccess("This terminal is outside the shared folder")
    );
    if pane.process.ended() {
        ensure!(
            primary == session && retained_master(sessions, &parent.process.session),
            Refusal::Closed
        );
    }
    Ok(pane)
}

/// Merely viewing the program must never resize its shared terminal when a
/// larger device is already viewing it. Each viewer's own size is stored on
/// `Hold` so the main size picks one device and other sizes stay available.
fn preferred_size(request: &Value, previous: Option<(u16, u16)>) -> Option<(u16, u16)> {
    if request.get("size").is_none() {
        return previous;
    }
    let side = |name: &str| {
        let side = request["size"][name].as_u64()?;
        (2..=u64::from(TERMINAL_SIDE))
            .contains(&side)
            .then_some(side as u16)
    };
    side("cols").zip(side("rows"))
}

/// Only after input was accepted, with the same entry lock still held.
/// The process compares against its actual grid, which another writer
/// may have changed. A busy renderer cannot undo an accepted write.
/// What a device reads about a screen, and the picture if there is a new one.
/// The text of the picture is still missing.
type Shown = (Value, Option<Snapshot>);

/// The same for whoever writes the answer. That can wait for the renderer, so
/// never call it while the host holds its table.
type Later = Box<dyn FnOnce() -> Result<Shown>>;

/// What the host knows at once, and what follows without it.
type Answer = (Value, Option<Later>);

fn screen(lease: &str, snapshot: Snapshot) -> Result<Shown> {
    let screen = snapshot.screen();
    let revision = screen.revision;
    let Some(frame) = snapshot.frame() else {
        let same = json!({"lease": lease, "data": "", "next": revision, "end": revision});
        return Ok((same, None));
    };
    let cols = frame.rows.first().map_or(0, Vec::len);
    let rows = frame.rows.len();
    ensure!(
        (2..=500).contains(&cols) && (2..=500).contains(&rows),
        Unfit("Invalid terminal size")
    );
    let view = screen.view.as_ref();
    let (scrolled, wheel) = view
        .map(|view| (view.scrolled, view.wheel))
        .unwrap_or_default();
    let mut about = json!({"lease": lease, "next": revision, "end": revision, "reset": true,
        "historyRows": screen.history_rows, "scrolled": scrolled, "kept": screen.kept,
        "wheel": wheel, "size": {"cols": cols, "rows": rows}});
    if let Some(drawing) = view.and_then(|view| view.drawing) {
        about["drawing"] = json!(drawing);
    }
    if let Some(clicks) = view.and_then(|view| view.clicks) {
        about["clicks"] = json!(clicks);
    }
    if view.is_some_and(|view| view.fills) {
        about["fills"] = json!(true);
    }
    Ok((about, Some(snapshot)))
}

fn merge(frame: &mut Value, more: Value) {
    if let Value::Object(more) = more {
        frame.as_object_mut().expect("a frame").extend(more);
    }
}

/// Earlier rows. The program can print while the request is on its way, and
/// every new line pushes them further back. `printed` says how many lines
/// there were when the device counted the `rows`. `read` returns how many
/// there are now, and the page.
fn page<T>(
    rows: u32,
    printed: Option<u64>,
    mut read: impl FnMut(u32) -> Result<(u64, T)>,
) -> Result<T> {
    let mut back = rows;
    let (mut now, mut page) = read(back)?;
    for _ in 0..3 {
        let more = printed.map_or(0, |printed| now.saturating_sub(printed));
        let exact = u64::from(rows).saturating_add(more).min(50_000) as u32;
        if rows == 0 || exact == back {
            break;
        }
        back = exact;
        (now, page) = read(back)?;
    }
    Ok(page)
}

/// A screen that no device can show. Another try does not help.
#[derive(Debug)]
struct Unfit(&'static str);

impl std::fmt::Display for Unfit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}

impl std::error::Error for Unfit {}

/// The rows of a screen and all that follows them.
fn drawn(frame: &Frame, cursor: CursorShape, pastes: bool) -> Result<Rows> {
    let mut end = terminal_ansi::cursor(frame);
    // Standard DECSCUSR travels in the same snapshot on old and new
    // devices. Each viewer schedules blinking on its own display clock.
    if frame.cursor.is_some() {
        end.push_str(match cursor {
            CursorShape::Block => "\x1b[1 q",
            CursorShape::Bar => "\x1b[5 q",
            CursorShape::Underline => "\x1b[3 q",
        });
    }
    if pastes {
        // The viewer sends a paste the way the program takes it.
        end.push_str("\x1b[?2004h");
    }
    let cols = frame.rows.first().map_or(0, Vec::len);
    Ok(Rows::new(cols as u16, terminal_ansi::rows(frame)?, end))
}

/// A screen full of colors loses them before it is refused. This takes longer
/// than a key may wait, so never call it while the host holds its table.
/// `goes` puts the rows into a message and tells whether they fit.
fn fitted(
    frame: &Frame,
    cursor: CursorShape,
    pastes: bool,
    mut goes: impl FnMut(Rows) -> Result<bool>,
) -> Result<()> {
    let mut frame = Cow::Borrowed(frame);
    for plain in [false, true] {
        if plain {
            frame.to_mut().plain();
        }
        if goes(drawn(&frame, cursor, pastes)?)? {
            return Ok(());
        }
    }
    anyhow::bail!(Unfit("This terminal screen is too large"))
}

/// A screen for a viewer that shows each one by itself.
fn picture(
    response: &mut Value,
    frame: &Frame,
    cursor: CursorShape,
    pastes: bool,
    compressed: bool,
) -> Result<()> {
    fitted(frame, cursor, pastes, |rows| {
        packed(response, rows.text(), compressed)
    })
}

/// The same for a viewer that puts its screens together. It gets only the
/// rows that changed since the last one that it confirmed. What went out
/// without colors is compared without them too.
fn change(
    response: &mut Value,
    sent: &mut Sent,
    number: u64,
    frame: &Frame,
    view: ScreenView,
) -> Result<()> {
    let marks = shortened(view.marks);
    fitted(frame, view.cursor, view.pastes, |rows| {
        let new = togle_native_reach::Shown {
            number,
            scrolled: view.scrolled,
            rows,
            marks: marks.clone(),
        };
        let (about, text) = sent.next(&new);
        let fits = new.rows.text().len() <= SCREEN && packed(response, text, true)?;
        if fits {
            if about["marks"] != true {
                merge(response, json!(marks));
            }
            response["rows"] = about;
            sent.keep(new);
        }
        Ok(fits)
    })
}

/// Puts this text into the message, if it fits.
fn packed(response: &mut Value, text: String, compressed: bool) -> Result<bool> {
    if text.len() <= if compressed { SMALL } else { PLAIN } {
        response["data"] = Value::String(text);
        return Ok(true);
    }
    ensure!(
        compressed,
        Unfit("Update this phone to display the terminal")
    );
    if text.len() > SCREEN {
        return Ok(false);
    }
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(text.as_bytes())?;
    let data = STANDARD.encode(encoder.finish()?);
    let fits = data.len() <= MESSAGE;
    if fits {
        response["data"] = Value::String(data);
        response["compressed"] = json!(true);
    }
    Ok(fits)
}

fn links(response: &mut Value, marks: TerminalMarks) {
    merge(response, json!(shortened(marks)));
}

/// Only as many links as fit beside the screen.
fn shortened(mut marks: TerminalMarks) -> TerminalMarks {
    let mut room = LINKS;
    let fits = marks.links.into_iter().take_while(|link| {
        let size = link.url.len() + 48;
        let fits = size <= room;
        room = room.saturating_sub(size);
        fits
    });
    marks.links = fits.collect();
    marks
}

/// Replies to requests such as history and tab edits travel independently
/// of the live screen. Their metadata cannot acknowledge a status push.
fn announced(previous: &mut Value, current: &Value, live_message: bool) -> bool {
    let changed = previous != current;
    if changed && live_message {
        previous.clone_from(current);
    }
    changed
}

fn valid_id(s: &str) -> bool {
    s.len() == 22
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// The host can reuse numeric session IDs after a restart. Issue a separate
/// opaque key for the lifetime of each child PTY and none for its parent.
pub fn pane_key() -> Result<String> {
    let mut key = [0u8; 16];
    getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("Cannot identify the new terminal"))?;
    Ok(format!("pane/{}", URL_SAFE_NO_PAD.encode(key)))
}

fn pane_session(sessions: &BTreeMap<u64, SessionState>, key: &str) -> Option<u64> {
    sessions
        .iter()
        .find_map(|(id, state)| (state.pane_key.as_deref() == Some(key)).then_some(*id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reach_setup::broker::wakes;
    use flate2::read::DeflateDecoder;
    use std::{collections::VecDeque, io::Read as _};
    use togle_native_reach::Screens;
    use togle_session::{Cell, CellStyle, ColorSource, Rgb, TerminalLink};

    #[test]
    fn a_held_burst_retains_order_but_never_grows_or_extends_its_deadline() {
        let now = Instant::now();
        let mut burst = Burst::new("first", "go", now, Some((90, 30)));
        let expires = burst.expires;
        assert!(!burst.ready(now, true).unwrap());
        let due = now + Burst::RETRY;
        burst.extend("é", due, Some((90, 30))).unwrap();
        burst.extend("\r", due, Some((120, 48))).unwrap();
        assert_eq!(burst.words, "goé\r");
        assert_eq!(burst.count, 3);
        assert!(burst.ready(due, true).unwrap());
        assert!(burst.ready(due, false).is_err());
        assert!(burst.extend(&"x".repeat(INPUT_BYTES), due, None).is_err());
        assert!(burst.extend("x", expires, None).is_err());
        assert_eq!(burst.size, Some((120, 48)));
        assert!(burst.ready(expires, true).is_err());
        assert_eq!(burst.count, 3);
        assert_eq!(burst.request, "first");
    }

    /// The terminals of several devices on one relay. Someone types in the
    /// first one, and each device confirms its screens at once.
    struct Shared {
        terminals: Terminals,
        /// The terminals with something that their devices do not have.
        drew: BTreeSet<String>,
        sent: VecDeque<Instant>,
        /// A program drew, or someone typed.
        changed: bool,
        wakes: Option<Instant>,
        /// How often the broker looked for something to say.
        rounds: usize,
        /// The host asks for each picture, and it is there after this. None
        /// if the host has it without asking.
        takes: Option<Duration>,
        asked: BTreeMap<String, Instant>,
    }

    impl Shared {
        /// What the relay takes from this computer in a second.
        const MESSAGES: usize = 34;
        const SECOND: Duration = Duration::from_secs(1);

        fn new(devices: u64, start: Instant) -> Self {
            let mut terminals = Terminals::new(&Signal::default());
            terminals.rest = start;
            for session in 0..devices {
                let view = View {
                    device: session.to_string(),
                    connection: "test".into(),
                };
                let lease = Lease::followed(view, session, start);
                terminals.leases.insert(session.to_string(), lease);
            }
            Self {
                terminals,
                drew: BTreeSet::new(),
                sent: VecDeque::new(),
                changed: true,
                wakes: None,
                rounds: 0,
                takes: Some(Duration::ZERO),
                asked: BTreeMap::new(),
            }
        }

        fn live(&mut self, id: &str) -> &mut live::Live {
            let lease = self.terminals.leases.get_mut(id).unwrap();
            lease.live.as_mut().unwrap()
        }

        fn types(&mut self, session: u64, now: Instant) {
            self.live(&session.to_string()).typed(1, now);
            self.changed = true;
        }

        fn draws(&mut self, session: u64, now: Instant) {
            let id = session.to_string();
            self.live(&id).changed(now);
            // A program says it once, until someone looks at its screen.
            self.changed |= self.drew.insert(id);
        }

        /// How long until the relay takes so many messages more.
        fn spare_in(sent: &VecDeque<Instant>, now: Instant, messages: usize) -> Duration {
            let missing = messages.saturating_sub(Self::MESSAGES - sent.len());
            let at = missing.checked_sub(1).map(|at| sent[at]);
            at.map_or(Duration::ZERO, |at| at + Self::SECOND - now)
        }

        /// The broker goes round once. Returns who hears something, and
        /// whether it is a new screen.
        fn tell(&mut self, now: Instant) -> Vec<(String, bool)> {
            let sent = &mut self.sent;
            while sent.front().is_some_and(|at| now >= *at + Self::SECOND) {
                sent.pop_front();
            }
            for lease in self.terminals.leases.values_mut() {
                let live = lease.live.as_mut().unwrap();
                live.confirmed(live.sent());
            }
            let changed = std::mem::take(&mut self.changed);
            if !changed && self.wakes.is_none_or(|at| at > now) {
                return Vec::new();
            }
            self.rounds += 1;
            let room = Room::ahead(Self::MESSAGES - sent.len(), |messages| {
                Self::spare_in(sent, now, messages)
            });
            if room.keys == 0 {
                self.wakes = wakes((Some(now), None), now, |messages| {
                    Self::spare_in(sent, now, messages)
                });
                return Vec::new();
            }
            let (takes, asked) = (self.takes, &mut self.asked);
            let on_its_way = |asked: &BTreeMap<String, Instant>, id: &str| {
                asked.get(id).is_some_and(|at| now < *at + takes.unwrap())
            };
            if takes.is_some() {
                self.terminals.asking(now, room, |terminals, _, id| {
                    let live = terminals.leases.get_mut(id)?.live.as_mut()?;
                    if !asked.contains_key(id) && live.wants(now) {
                        asked.insert(id.to_owned(), now);
                    }
                    if on_its_way(asked, id) {
                        live.later(now);
                        return None;
                    }
                    asked.contains_key(id).then_some(())
                });
            }
            let drew = &mut self.drew;
            let said = self.terminals.speak(now, room, |terminals, _, id| {
                let live = terminals.leases.get_mut(id)?.live.as_mut()?;
                live.looks(now);
                let wants = match takes {
                    Some(_) => !on_its_way(asked, id) && asked.remove(id).is_some(),
                    None => live.wants(now),
                };
                if !wants {
                    return None;
                }
                let drew = drew.remove(id);
                live.drawn(drew.then_some(live.sent() + 1), now);
                live.tell(now);
                Some(drew)
            });
            sent.extend(said.iter().map(|_| now));
            let due = self.terminals.due(now);
            self.wakes = wakes(due, now, |messages| Self::spare_in(sent, now, messages));
            let said = said.into_iter();
            said.map(|(view, drew)| (view.device, drew)).collect()
        }
    }

    #[test]
    fn a_letter_shows_at_once_beside_terminals_that_print_all_the_time() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        // Someone types on one device while the others only watch.
        for watched in [1, 2, 6] {
            let mut shared = Shared::new(watched + 1, start);
            let (mut echo, mut echoes, mut slowest) = (None, 0, Duration::ZERO);
            let mut others = BTreeMap::<String, usize>::new();
            for step in 0..6_000 {
                let now = start + ms(step);
                for session in 1..=watched {
                    shared.draws(session, now);
                }
                // A letter each 120 ms. The program shows it after 6 ms.
                match step.checked_sub(2_500).map(|step| step % 120) {
                    Some(0) => shared.types(0, now),
                    Some(6) => {
                        shared.draws(0, now);
                        echo.get_or_insert(now);
                    }
                    _ => {}
                }
                for (device, drew) in shared.tell(now) {
                    if device != "0" {
                        if step < 2_500 {
                            *others.entry(device).or_default() += 1;
                        }
                    } else if drew {
                        slowest = slowest.max(now - echo.take().unwrap());
                        echoes += 1;
                    }
                }
            }
            assert_eq!(echoes, 30, "{watched}");
            assert!(slowest < ms(20), "{watched}: {slowest:?}");
            // While nobody types, the others share the pace of one stream.
            let all: usize = others.values().sum();
            assert!((50..=56).contains(&all), "{watched}: {others:?}");
            let least = others.values().min().unwrap();
            assert!(others.len() as u64 == watched && least * others.len() + 6 >= all);
        }
    }

    #[test]
    fn terminals_go_on_beside_someone_who_types_into_a_program_that_never_rests() {
        const STEPS: u64 = 6_000;
        let ms = Duration::from_millis;
        let start = Instant::now();
        // A wheel, a key that stays down, letters, and slow letters.
        for every in [16, 33, 120, 300] {
            for watched in [1, 2, 6] {
                let mut shared = Shared::new(watched + 1, start);
                let mut echoes = 0;
                // When any of the others got something, and when each one did.
                let mut any = vec![0];
                let mut each = vec![vec![0]; watched as usize + 1];
                for step in 0..STEPS {
                    let now = start + ms(step);
                    if step % every == 0 {
                        shared.types(0, now);
                    }
                    for session in 0..=watched {
                        shared.draws(session, now);
                    }
                    for (device, drew) in shared.tell(now) {
                        if device == "0" {
                            echoes += usize::from(drew);
                        } else {
                            any.push(step);
                            each[device.parse::<usize>().unwrap()].push(step);
                        }
                    }
                }
                let longest = |mut told: Vec<u64>| {
                    told.push(STEPS);
                    told.windows(2).map(|pair| pair[1] - pair[0]).max().unwrap()
                };
                let longest_of_all = longest(any);
                assert!(longest_of_all < 450, "{every} {watched}: {longest_of_all}");
                // They take turns.
                for told in each.into_iter().skip(1) {
                    let own = longest(told);
                    assert!(own < 450 * watched, "{every} {watched}: {own}");
                }
                // The echo keeps the most of its 26 messages in a second.
                assert!(echoes >= 120, "{every} {watched}: {echoes}");
            }
        }
    }

    /// What a relay has to carry while someone types.
    struct Held {
        /// The terminals in which someone types, and how often.
        typed: u64,
        every: u64,
        /// The terminals of the others. All programs draw all the time.
        watched: u64,
        /// The first key comes then.
        first: u64,
        /// The time between two answers that go out as well.
        answers: Option<u64>,
    }

    impl Held {
        const STEPS: u64 = 6_000;

        /// When each of the typed terminals showed something, and the longest
        /// time in which one of them did not.
        fn echoes(&self) -> (Vec<Vec<u64>>, u64) {
            self.echoes_after(Some(0))
        }

        /// The same with pictures that come so long after the question.
        fn echoes_after(&self, takes: Option<u64>) -> (Vec<Vec<u64>>, u64) {
            let start = Instant::now();
            let mut shared = Shared::new(self.typed + self.watched, start);
            shared.takes = takes.map(Duration::from_millis);
            let mut echoes = vec![Vec::new(); self.typed as usize];
            let mut all = Vec::new();
            for step in 0..Self::STEPS {
                let now = start + Duration::from_millis(step);
                let typed = if step < self.first { 0 } else { self.typed };
                if step.wrapping_sub(self.first).is_multiple_of(self.every) {
                    (0..typed).for_each(|session| shared.types(session, now));
                }
                let watched = self.typed..self.typed + self.watched;
                for session in (0..typed).chain(watched) {
                    shared.draws(session, now);
                }
                if self.answers.is_some_and(|every| step.is_multiple_of(every)) {
                    shared.sent.push_back(now);
                }
                for (device, drew) in shared.tell(now) {
                    all.push(step);
                    let echoes = echoes.get_mut(device.parse::<usize>().unwrap());
                    if let Some(echoes) = echoes.filter(|_| drew) {
                        echoes.push(step);
                    }
                }
            }
            // The relay takes 34 in a second, and 8 of them are for others.
            assert!(all.windows(27).all(|some| some[26] - some[0] >= 1_000));
            // The broker does not look again and again while one waits.
            let seconds = Self::STEPS as usize / 1_000;
            assert!(shared.rounds < 150 * seconds, "{}", shared.rounds);
            let longest = echoes.iter().flat_map(|echoes| {
                let next = echoes[1..].iter().chain([&Self::STEPS]);
                echoes.iter().zip(next).map(|(one, next)| next - one)
            });
            let longest = longest.max().unwrap();
            (echoes, longest)
        }
    }

    #[test]
    fn asking_for_a_picture_uses_up_no_turn() {
        for every in [16, 33, 120] {
            for (typed, watched) in [(1, 0), (1, 1), (2, 2)] {
                let held = Held {
                    typed,
                    every,
                    watched,
                    first: 0,
                    answers: None,
                };
                let (asked, told) = (held.echoes_after(Some(0)), held.echoes_after(None));
                assert_eq!(asked, told, "{every} {typed} {watched}");
            }
        }
    }

    #[test]
    fn echoes_of_programs_that_draw_all_the_time_come_evenly() {
        // A wheel, a key that stays down, and letters.
        for every in [16, 33, 120] {
            for (typed, watched) in [(1, 0), (1, 1), (1, 6), (2, 0), (2, 2)] {
                // At once, and after the others had the relay for a while.
                for first in [0, 3_000] {
                    let held = Held {
                        typed,
                        every,
                        watched,
                        first,
                        answers: None,
                    };
                    comes_evenly(&held, 0);
                    // A picture can come only in the next round.
                    comes_evenly(&held, 5);
                }
            }
        }
    }

    fn comes_evenly(held: &Held, takes: u64) {
        let &Held {
            typed,
            every,
            watched,
            first,
            ..
        } = held;
        let name = format!("{every} {typed} {watched} {first} {takes}");
        let (echoes, longest) = held.echoes_after(Some(takes));
        // One terminal never waits for 60 ms, and two of them share the room.
        assert!(longest < 60 * typed, "{name}: {longest}");
        let counts = echoes.iter().map(Vec::len);
        let (most, least) = (counts.clone().max(), counts.min());
        assert!(most.unwrap() - least.unwrap() <= 1, "{name}");
        // Every second has its share.
        for from in (first..Held::STEPS - 1_000).step_by(100) {
            let second = from..from + 1_000;
            let echoes = echoes.iter().flatten();
            let count = echoes.filter(|at| second.contains(*at)).count();
            assert!(count >= 19, "{name}: {count} from {from}");
        }
        if typed == 1 && takes == 0 {
            // The first ones after a pause follow the display.
            let first = &echoes[0][..4];
            let quick = first.windows(2).all(|pair| pair[1] - pair[0] == 16);
            assert!(quick, "{name}: {first:?}");
        }
    }

    #[test]
    fn an_answer_in_between_holds_up_no_echo_for_long() {
        for every in [700, 1_000] {
            for watched in [0, 1] {
                let held = Held {
                    typed: 1,
                    every: 33,
                    watched,
                    first: 0,
                    answers: Some(every),
                };
                let longest = held.echoes().1;
                assert!(longest < 110, "{every} {watched}: {longest}");
            }
        }
    }

    #[test]
    fn a_terminal_that_waits_too_long_needs_no_more_room_than_an_echo() {
        let start = Instant::now();
        let at = |count| Some(start + Duration::from_millis(count));
        let mut shared = Shared::new(1, start);
        shared.draws(0, at(60).unwrap());
        // The second time counts while there is room for all of them.
        let due = |shared: &Shared| shared.terminals.due(at(410).unwrap());
        assert_eq!(due(&shared), (at(415), at(65)));
        // A program that is busy then does not have to wait all over again.
        shared.live("0").later(at(410).unwrap());
        assert_eq!(due(&shared), (at(425), at(425)));
        // Another one went out before it.
        shared.terminals.rest = at(445).unwrap();
        assert_eq!(due(&shared), (at(795), at(445)));
    }

    #[test]
    fn earlier_rows_stay_the_same_ones_while_the_program_prints() {
        // The line at the top of the page that someone gets.
        let top = |rows, printed, mut growth: Vec<u64>| {
            let (mut lines, mut reads) = (1000, 0);
            let page = page(rows, printed, |back| {
                lines += growth.pop().unwrap_or_default();
                reads += 1;
                Ok((lines, (lines, back)))
            });
            let (scrolled, back) = page.unwrap();
            (scrolled - u64::from(back), reads)
        };
        assert_eq!(top(30, Some(1000), vec![]), (970, 1));
        assert_eq!(top(30, Some(1000), vec![16]), (970, 2));
        assert_eq!(top(30, Some(1000), vec![2, 16]), (970, 3));
        // Someone wants the newest lines, or the device does not count them.
        assert_eq!(top(0, Some(1000), vec![16]), (1016, 1));
        assert_eq!(top(30, None, vec![16]), (986, 1));
        // A program that never rests cannot hold up the answer.
        assert_eq!(top(30, Some(1000), vec![9; 9]).1, 4);
    }

    #[test]
    fn history_cannot_consume_the_only_live_status_change() {
        let mut sent = Value::Null;
        let work = json!({"agentStatus": "working"});
        let answer = json!({"agentStatus": "ready"});
        assert!(announced(&mut sent, &work, true));
        assert!(announced(&mut sent, &answer, false));
        assert_eq!(sent, work);
        assert!(announced(&mut sent, &answer, true));
        assert!(!announced(&mut sent, &answer, true));
        assert!(announced(&mut sent, &work, false));
        assert!(!announced(&mut sent, &answer, true));
    }

    #[test]
    fn a_remote_snapshot_keeps_its_cursor_and_cannot_inherit_a_partial_escape() -> Result<()> {
        let Some(path) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let mut previous =
            unsafe { togle_native_ghostty::Terminal::load(Path::new(&path), 80, 25)? };
        previous.write(b"earlier text\x1b[?2004h\x1b]0;unfinished");
        let engine = previous.engine();
        drop(previous);
        assert!(engine.terminal(0, 25).is_err());
        let mut source = engine.terminal(60, 12)?;
        source.write(b"this pane\x1b[4;7H");
        let frame = source.frame()?;
        for shape in [CursorShape::Bar, CursorShape::Underline, CursorShape::Block] {
            let mut sent = json!({});
            picture(&mut sent, &frame, shape, false, false)?;
            let mut reader = engine.terminal(60, 12)?;
            reader.write(sent["data"].as_str().unwrap().as_bytes());
            let shown = reader.frame()?;
            assert_eq!(shown.cursor, Some((6, 3)));
            assert_eq!(reader.cursor_shape()?, shape);
            assert!(!reader.pastes()?);
            let first = shown.rows[0]
                .iter()
                .map(|c| c.text.as_str())
                .collect::<String>();
            assert_eq!(first.trim_end(), "this pane");
        }
        Ok(())
    }

    /// The message of this screen to a device that puts its screens together.
    fn sends(sent: &mut Sent, number: u64, frame: &Frame, view: &ScreenView) -> Result<Value> {
        let (cols, rows) = (frame.rows[0].len(), frame.rows.len());
        let mut message = json!({"next": number, "scrolled": view.scrolled,
            "size": {"cols": cols, "rows": rows}});
        change(&mut message, sent, number, frame, view.clone())?;
        Ok(message)
    }

    /// The text of a screen for a device that shows each one by itself.
    fn alone(frame: &Frame, view: &ScreenView) -> Result<String> {
        let mut sent = json!({});
        picture(&mut sent, frame, view.cursor, view.pastes, true)?;
        let data = sent["data"].as_str().context("No text")?;
        if sent["compressed"] != true {
            return Ok(data.to_owned());
        }
        let mut text = String::new();
        DeflateDecoder::new(STANDARD.decode(data)?.as_slice()).read_to_string(&mut text)?;
        Ok(text)
    }

    #[test]
    fn a_screen_from_its_changed_rows_looks_like_the_one_on_its_host() -> Result<()> {
        let Some(path) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let load = || unsafe { togle_native_ghostty::Terminal::load(Path::new(&path), 30, 6) };
        let (mut host, mut device) = (load()?, load()?);
        let (mut sent, mut screens) = (Sent::default(), Screens::default());
        let red = format!("\x1b[41;1m{}\x1b[0m\r\n", "x".repeat(30));
        let first = "雪雪 x\u{301} snow\r\n\x1b[32mgreen\x1b[0m and plain\r\nthe last row";
        let mut changes = 0;
        const RED_IS_GREEN: &str = "\x1b]4;1;rgb:00/ff/00\x1b\\";
        for (number, drawn) in [
            format!("{red}{first}"),
            // Another wide letter in color, and the row ends without one.
            "\x1b[2;1H\x1b[44m雪\x1b[0m!".into(),
            // A row that is full of color.
            "\x1b[3;1H\x1b[1;7mnew words to the end of row 3!\x1b[0m".into(),
            // Another color for the same number changes no row.
            RED_IS_GREEN.into(),
            "\x1b[4;9Hx\u{301}".into(),
            "\x1b[1;1H\x1b[2K".into(),
            // Three lines scroll out, and one comes in.
            "\x1b[6;1H\r\n\r\n\r\nprinted".into(),
            // A program takes the whole screen and gives it back.
            "\x1b[?1049h\x1b[2J\x1b[1;1H\x1b[45mother\x1b[0m".into(),
            "\x1b[?1049l".into(),
        ]
        .into_iter()
        .enumerate()
        {
            host.write(drawn.as_bytes());
            let (frame, view) = host.screen()?;
            let number = number as u64 + 1;
            let message = sends(&mut sent, number, &frame, &view)?;
            changes += usize::from(!message["rows"]["base"].is_null());
            if drawn == RED_IS_GREEN {
                assert!(message["rows"]["base"] == number - 1);
                assert!(message["rows"]["at"].is_null(), "{message}");
            }
            let whole = screens.take(&message)?.context("A late screen")?;
            sent.confirmed(number);
            assert_eq!(whole["data"], alone(&frame, &view)?);
            device.write(whole["data"].as_str().unwrap().as_bytes());
            let shown = device.frame()?;
            assert_eq!(shown.cursor, frame.cursor, "{number}");
            for (own, other) in frame.rows.iter().flatten().zip(shown.rows.iter().flatten()) {
                assert_eq!(own.style, other.style, "{number}");
                assert_eq!(own.text.trim(), other.text.trim(), "{number}");
            }
        }
        assert!(changes >= 5, "{changes}");
        Ok(())
    }

    fn noise(at: usize) -> u32 {
        ((at as u32 + 1).wrapping_mul(2_654_435_761) >> 16) % 26
    }

    #[test]
    fn a_letter_in_a_large_window_costs_one_row() -> Result<()> {
        let cell = |x: usize, y: usize| Cell {
            style: CellStyle {
                foreground: ColorSource::Palette((x / 7 % 9) as u8),
                ..CellStyle::default()
            },
            // Letters that hardly repeat, as in real text.
            text: char::from(b'a' + noise(x + 313 * y) as u8).into(),
            foreground: Rgb::default(),
            background: Rgb::default(),
            selected: false,
        };
        let rows = (0..86).map(|y| (0..313).map(|x| cell(x, y)).collect());
        let mut frame = Frame {
            rows: rows.collect(),
            background: Rgb::default(),
            cursor: Some((4, 85)),
        };
        let view = ScreenView {
            pastes: true,
            marks: TerminalMarks {
                links: Vec::new(),
                wrapped: vec![3],
            },
            ..ScreenView::default()
        };
        let (mut sent, mut screens) = (Sent::default(), Screens::default());
        let whole = sends(&mut sent, 7, &frame, &view)?;
        assert_eq!(whole["wrapped"], json!([3]));
        let shown = screens.take(&whole)?.context("A late screen")?;
        assert_eq!(shown["data"], alone(&frame, &view)?);
        sent.confirmed(7);
        frame.rows[85][4].text = "!".into();
        frame.cursor = Some((5, 85));
        let letter = sends(&mut sent, 8, &frame, &view)?;
        assert_eq!(letter["rows"]["at"], json!([85]));
        assert!(letter["wrapped"].is_null());
        let (letter_bytes, bytes) = (letter.to_string().len(), whole.to_string().len());
        assert!(letter_bytes * 8 < bytes, "{letter_bytes} of {bytes}");
        let shown = screens.take(&letter)?.context("A late screen")?;
        assert_eq!(shown["data"], alone(&frame, &view)?);
        assert_eq!(shown["wrapped"], json!([3]));
        Ok(())
    }

    #[test]
    fn a_screen_without_its_colors_is_one_to_build_on() -> Result<()> {
        let mut frame = colorful();
        let view = ScreenView::default();
        let (mut sent, mut screens) = (Sent::default(), Screens::default());
        for number in 1..4 {
            let message = sends(&mut sent, number, &frame, &view)?;
            assert_eq!(message["rows"]["base"].is_null(), number == 1);
            let shown = screens.take(&message)?.context("A late screen")?;
            let text = shown["data"].as_str().context("No text")?;
            assert!(!text.contains(";2;"));
            assert_eq!(text, alone(&frame, &view)?);
            sent.confirmed(number);
            frame.rows[9][number as usize].text = "!".into();
        }
        // The colors come back with a screen that has room for them.
        for cell in frame.rows.iter_mut().skip(1).flatten() {
            cell.style = CellStyle::default();
        }
        let message = sends(&mut sent, 4, &frame, &view)?;
        let shown = screens.take(&message)?.context("A late screen")?;
        assert!(
            shown["data"]
                .as_str()
                .is_some_and(|text| text.contains(";2;"))
        );
        assert_eq!(shown["data"], alone(&frame, &view)?);
        Ok(())
    }

    /// More colors than fit one message.
    fn colorful() -> Frame {
        let cell = |x: u32, y: u32| Cell {
            style: CellStyle {
                foreground: ColorSource::Direct,
                background: ColorSource::Direct,
                ..Default::default()
            },
            text: char::from(b'a' + (x % 26) as u8).into(),
            foreground: Rgb((x * 7) as u8, (y * 13) as u8, (x * y) as u8),
            background: Rgb((y * 3) as u8, (x * 11) as u8, 9),
            selected: false,
        };
        let rows = (0..110).map(|y| (0..426).map(|x| cell(x, y)).collect());
        Frame {
            rows: rows.collect(),
            background: Rgb(0, 0, 0),
            cursor: Some((3, 4)),
        }
    }

    #[test]
    fn a_large_screen_reaches_another_device_even_without_its_colors() {
        let frame = colorful();
        let mut sent = json!({});
        picture(&mut sent, &frame, CursorShape::Bar, true, true).unwrap();
        let bytes = STANDARD.decode(sent["data"].as_str().unwrap()).unwrap();
        let mut text = String::new();
        DeflateDecoder::new(bytes.as_slice())
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.ends_with("\x1b[?2004h") && !text.contains(";2;"));
        assert_eq!(text.matches("abcdefghijklmnopqrstuvwxyz").count(), 110 * 16);
        assert!(text.contains("\x1b[5 q"));
        assert!(picture(&mut json!({}), &frame, CursorShape::Bar, true, false).is_err());
    }

    #[test]
    fn links_never_crowd_out_the_screen() {
        let link = |row| TerminalLink {
            row,
            from: 1,
            to: 9,
            url: format!("https://example.test/{}", "a".repeat(900)),
        };
        let mut sent = json!({});
        let marks = TerminalMarks {
            links: (0..40).map(link).collect(),
            wrapped: vec![2, 5],
        };
        links(&mut sent, marks);
        assert_eq!(sent["wrapped"], json!([2, 5]));
        assert_eq!(sent["links"].as_array().unwrap().len(), 6);
        let mut none = json!({});
        links(&mut none, TerminalMarks::default());
        assert_eq!(none, json!({}));
    }

    #[test]
    fn a_viewer_can_tell_why_it_is_turned_away() {
        let code = |error: anyhow::Error| refused("id", &error)["code"].clone();
        assert_eq!(code(Refusal::Closed.into()), "pane-closed");
        assert_eq!(code(Refusal::InUse.into()), "in-use");
        assert_eq!(code(Refusal::Earlier.into()), "update");
        let gone = scoped(
            &BTreeMap::new(),
            &crate::reach_setup::SharedFolder::test(Path::new("folder")),
            7,
            7,
        )
        .err();
        let gone = refused("id", &gone.unwrap());
        assert_eq!(gone["code"], "no-access");
        assert_eq!(gone["error"], "This session has no open terminal");
        assert_eq!(code(anyhow::anyhow!("Stale terminal input")), Value::Null);
    }

    #[test]
    fn restarting_a_host_cannot_reassign_a_shell_tab() {
        let a = pane_key().unwrap();
        assert_ne!(a, pane_key().unwrap());
        assert_eq!(a.len(), 27);
    }

    #[test]
    fn two_paired_devices_watching_the_same_session_both_receive_live_updates() {
        let now = Instant::now();
        let mut terminals = Terminals::new(&Signal::default());
        let make_lease = |device: &str, connection: &str| {
            let mut lease = Lease::followed(
                View {
                    device: device.into(),
                    connection: connection.into(),
                },
                7,
                now,
            );
            lease.live = Some(live::Live::new(1, now));
            lease
        };
        terminals
            .leases
            .insert("aaaaaaaaaaaaaaaaaaaaaa".into(), make_lease("phone", "c1"));
        terminals
            .leases
            .insert("bbbbbbbbbbbbbbbbbbbbbb".into(), make_lease("desktop", "c2"));
        // Even with a single session missing from the map (which counts as changed),
        // both leases must be marked dirty by `notice`.
        let sessions = BTreeMap::new();
        terminals.notice(&sessions, now);
        assert!(
            terminals
                .leases
                .values()
                .all(|lease| lease.due(now + live::STREAMING).is_some())
        );
    }
}
