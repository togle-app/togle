//! A second index into the live terminals. Reading a screen or typing into
//! an already acquired terminal must not wait for task, journal or network
//! work on the host. The host still admits sessions and grants ownership.
//! Every writer uses the same per-terminal owner and input sequence.
mod shell;

#[cfg(feature = "reach-setup")]
pub(super) use shell::Found;

use super::{Host, Reply, Result, gate_closed, interactive, table};
use crate::{
    process::{Line, LookFirst, Process, ahead},
    renderer::{Want, patience},
};
use anyhow::{Context, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, RwLock},
    time::{Duration, Instant},
};
use togle_session::{Action, INPUT_BYTES, Provider};

/// How long a departed viewer's size remains the main size before falling back.
pub(crate) const DEPARTURE_GRACE: Duration = Duration::from_secs(120);

/// How long an incomplete bracketed paste holds the writer gate before expiring.
pub(crate) const PASTE_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum WriterId {
    Local(u64),
    #[cfg(feature = "reach-setup")]
    Paired(String),
}

struct ActivePaste {
    writer: WriterId,
    since: Instant,
    tail: Vec<u8>,
}

/// Another writer currently holds an open bracketed paste.
#[derive(Debug)]
pub(crate) struct WriterBusy;

impl std::fmt::Display for WriterBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Another device is finishing a paste")
    }
}

impl std::error::Error for WriterBusy {}

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// Scans `[tail, bytes]` sequentially for bracketed paste start/end markers,
/// returning `(still_in_paste, next_tail)`.
fn update_paste_buffer(mut in_paste: bool, tail: &[u8], bytes: &[u8]) -> (bool, Vec<u8>) {
    let mut combined = Vec::with_capacity(tail.len() + bytes.len());
    combined.extend_from_slice(tail);
    combined.extend_from_slice(bytes);
    let mut i = 0;
    while i + PASTE_START.len() <= combined.len() {
        let window = &combined[i..i + PASTE_START.len()];
        if window == PASTE_START {
            in_paste = true;
            i += PASTE_START.len();
        } else if window == PASTE_END {
            in_paste = false;
            i += PASTE_END.len();
        } else {
            i += 1;
        }
    }
    let keep = (PASTE_START.len() - 1).min(combined.len());
    let next_tail = combined[combined.len() - keep..].to_vec();
    (in_paste, next_tail)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ViewerKey {
    Local(u64),
    #[cfg(feature = "reach-setup")]
    Paired(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViewerGrid {
    size: (u16, u16),
    is_phone: bool,
    left_at: Option<Instant>,
}

fn clamp_size((cols, mut rows): (u16, u16)) -> (u16, u16) {
    if u32::from(cols) * u32::from(rows) > togle_session::LARGE_TERMINAL_CELLS {
        rows = (togle_session::LARGE_TERMINAL_CELLS / u32::from(cols)).max(1) as u16;
    }
    (cols, rows)
}

fn rank((cols, rows): (u16, u16)) -> (u32, u16, u16) {
    (u32::from(cols) * u32::from(rows), cols, rows)
}

fn is_expired(grid: &ViewerGrid, now: Instant) -> bool {
    grid.left_at
        .is_some_and(|at| now.saturating_duration_since(at) >= DEPARTURE_GRACE)
}

/// Who views or types into a terminal, per-client input sequences, and active paste framing.
#[derive(Default)]
pub(crate) struct Hold {
    /// Local desktop clients actively holding or viewing this session.
    local_viewers: BTreeSet<u64>,
    /// Paired device IDs with an open lease on this session.
    #[cfg(feature = "reach-setup")]
    paired_viewers: BTreeSet<String>,
    /// Per-client next expected input sequence for acquired local clients.
    local_writers: BTreeMap<u64, u64>,
    /// Monotonic count of accepted writes (local + paired).
    total_inputs: u64,
    /// Writer currently inside an unclosed bracketed paste (`\x1b[200~`..`\x1b[201~`).
    active_paste: Option<ActivePaste>,
    /// Preferred grids of viewing devices, keyed by viewer identity.
    /// The main size is always one device's exact `(cols, rows)`.
    grids: BTreeMap<ViewerKey, ViewerGrid>,
}

impl Hold {
    #[cfg(test)]
    pub fn set_local_grid(&mut self, client: u64, size: (u16, u16)) -> (u16, u16) {
        self.set_local_grid_at(client, size, Instant::now())
    }

    pub fn set_local_grid_at(&mut self, client: u64, size: (u16, u16), now: Instant) -> (u16, u16) {
        self.grids.insert(
            ViewerKey::Local(client),
            ViewerGrid {
                size,
                is_phone: false,
                left_at: None,
            },
        );
        self.prune_at(now);
        self.target_size_at(now).unwrap_or_else(|| clamp_size(size))
    }

    pub fn leave_local_grid_at(&mut self, client: u64, now: Instant) {
        if let Some(grid) = self.grids.get_mut(&ViewerKey::Local(client))
            && grid.left_at.is_none()
        {
            grid.left_at = Some(now);
        }
    }

    #[cfg(feature = "reach-setup")]
    pub fn set_paired_grid_at(
        &mut self,
        device: &str,
        size: (u16, u16),
        is_phone: bool,
        now: Instant,
    ) -> (u16, u16) {
        self.grids.insert(
            ViewerKey::Paired(device.to_owned()),
            ViewerGrid {
                size,
                is_phone,
                left_at: None,
            },
        );
        self.prune_at(now);
        self.target_size_at(now).unwrap_or_else(|| clamp_size(size))
    }

    #[cfg(feature = "reach-setup")]
    pub fn leave_paired_grid_at(&mut self, device: &str, now: Instant) {
        if let Some(grid) = self.grids.get_mut(&ViewerKey::Paired(device.to_owned()))
            && grid.left_at.is_none()
        {
            grid.left_at = Some(now);
        }
    }

    #[cfg(feature = "reach-setup")]
    pub fn remove_paired_grid(&mut self, device: &str) {
        self.grids.remove(&ViewerKey::Paired(device.to_owned()));
        self.paired_viewers.remove(device);
    }

    #[cfg(feature = "reach-setup")]
    pub fn reconcile_paired(
        &mut self,
        active_devices: &std::collections::BTreeSet<&str>,
        now: Instant,
    ) {
        self.paired_viewers
            .retain(|device| active_devices.contains(device.as_str()));
        for (key, grid) in &mut self.grids {
            if let ViewerKey::Paired(device) = key
                && grid.left_at.is_none()
                && !active_devices.contains(device.as_str())
            {
                grid.left_at = Some(now);
            }
        }
    }

    pub fn prune_at(&mut self, now: Instant) -> bool {
        let before = self.grids.len();
        self.grids.retain(|_, grid| !is_expired(grid, now));
        self.grids.len() != before
    }

    /// The size that this local viewer asked for, unless the main screen has
    /// it. A window can also `say` one that it asked for on another connection.
    pub fn local_grid(&self, client: u64, say: Option<(u16, u16)>) -> Option<(u16, u16)> {
        let here = |grid: &&ViewerGrid| grid.left_at.is_none();
        let own = self.grids.get(&ViewerKey::Local(client)).filter(here);
        let own = own.map(|grid| clamp_size(grid.size));
        let said = say.map(clamp_size).filter(|say| {
            let mut all = self.grids.values().filter(here);
            all.any(|grid| clamp_size(grid.size) == *say)
        });
        let main = self.target_size_at(Instant::now());
        own.or(said).filter(|size| Some(*size) != main)
    }

    /// The size of a paired device, unless the main screen has it.
    #[cfg(feature = "reach-setup")]
    pub fn paired_grid(&self, device: &str) -> Option<(u16, u16)> {
        let own = self.grids.get(&ViewerKey::Paired(device.to_owned()))?;
        let main = self.target_size_at(Instant::now());
        Some(clamp_size(own.size)).filter(|size| Some(*size) != main)
    }

    #[cfg(test)]
    pub fn target_size(&self) -> Option<(u16, u16)> {
        self.target_size_at(Instant::now())
    }

    pub fn target_size_at(&self, now: Instant) -> Option<(u16, u16)> {
        let live_computers = self
            .grids
            .values()
            .filter(|grid| !is_expired(grid, now) && !grid.is_phone)
            .map(|grid| grid.size)
            .max_by_key(|&size| rank(size));
        let chosen = live_computers.or_else(|| {
            self.grids
                .values()
                .filter(|grid| !is_expired(grid, now) && grid.is_phone)
                .map(|grid| grid.size)
                .max_by_key(|&size| rank(size))
        });
        chosen.map(clamp_size)
    }

    /// The sizes of all active viewers but the main one, used by Step 3 turns.
    /// The main size is among them if somebody else has it too.
    pub fn other_sizes_at(&self, now: Instant) -> Vec<(u16, u16)> {
        let mut main = self.target_size_at(now);
        let mut sizes = Vec::new();
        for grid in self.grids.values() {
            if grid.left_at.is_none() {
                let size = clamp_size(grid.size);
                if Some(size) == main {
                    main = None;
                } else if !sizes.contains(&size) {
                    sizes.push(size);
                }
            }
        }
        sizes
    }

    #[cfg(test)]
    pub fn add_local_viewer(&mut self, client: u64) {
        self.local_viewers.insert(client);
    }

    #[cfg(feature = "reach-setup")]
    pub fn add_paired_viewer(&mut self, device: &str) {
        self.paired_viewers.insert(device.to_owned());
    }

    #[cfg(feature = "reach-setup")]
    pub fn remove_paired_viewer(&mut self, device: &str) {
        self.paired_viewers.remove(device);
    }

    pub fn has_viewers(&self) -> bool {
        #[cfg(feature = "reach-setup")]
        if !self.paired_viewers.is_empty() {
            return true;
        }
        !self.local_viewers.is_empty()
    }

    pub fn has_local_viewers(&self) -> bool {
        !self.local_viewers.is_empty()
    }

    pub fn has_other_local_viewer(&self, client: u64) -> bool {
        self.local_viewers.iter().any(|&id| id != client)
    }

    pub fn has_other_local_viewer_opt(&self, client: Option<u64>) -> bool {
        self.local_viewers.iter().any(|&id| Some(id) != client)
    }

    pub fn has_typed(&self) -> bool {
        self.total_inputs > 0
    }

    pub fn next_input_for(&self, client: u64) -> Option<u64> {
        self.local_writers.get(&client).copied()
    }

    pub fn advance_if(&mut self, client: u64, sequence: u64) {
        if let Some(next) = self.local_writers.get_mut(&client)
            && *next == sequence
        {
            *next += 1;
            self.total_inputs += 1;
        }
    }

    pub fn clear_all(&mut self) {
        self.local_viewers.clear();
        #[cfg(feature = "reach-setup")]
        self.paired_viewers.clear();
        self.local_writers.clear();
        self.active_paste = None;
    }

    pub fn disconnect_local(&mut self, client: u64, now: Instant) {
        self.local_viewers.remove(&client);
        self.local_writers.remove(&client);
        self.clear_paste_for(&WriterId::Local(client));
        self.leave_local_grid_at(client, now);
    }

    pub fn can_write(&mut self, writer: &WriterId, now: Instant) -> bool {
        if let Some(paste) = &self.active_paste
            && now.saturating_duration_since(paste.since) >= PASTE_LOCK_TIMEOUT
        {
            self.active_paste = None;
        }
        self.active_paste
            .as_ref()
            .is_none_or(|paste| &paste.writer == writer)
    }

    pub fn record_write(&mut self, writer: WriterId, bytes: &[u8], now: Instant) {
        self.total_inputs += 1;
        let (in_paste, tail, since) = match &self.active_paste {
            Some(paste) if paste.writer == writer => (true, paste.tail.as_slice(), paste.since),
            _ => (false, &[][..], now),
        };
        let (still_in_paste, next_tail) = update_paste_buffer(in_paste, tail, bytes);
        if still_in_paste {
            self.active_paste = Some(ActivePaste {
                writer,
                since,
                tail: next_tail,
            });
        } else if self
            .active_paste
            .as_ref()
            .is_some_and(|paste| paste.writer == writer)
        {
            self.active_paste = None;
        }
    }

    pub fn clear_paste_for(&mut self, writer: &WriterId) {
        if self
            .active_paste
            .as_ref()
            .is_some_and(|paste| &paste.writer == writer)
        {
            self.active_paste = None;
        }
    }

    /// Any window can acquire input with its own sequence counter.
    pub fn take(&mut self, client: u64) -> Result<u64> {
        self.local_viewers.insert(client);
        Ok(*self
            .local_writers
            .entry(client)
            .or_insert(self.total_inputs))
    }

    pub fn release(&mut self, client: u64) -> Result<()> {
        ensure!(
            self.local_writers.remove(&client).is_some(),
            "Acquire terminal input first"
        );
        self.local_viewers.remove(&client);
        self.clear_paste_for(&WriterId::Local(client));
        Ok(())
    }

    pub fn check(&self, client: u64) -> Result<()> {
        ensure!(
            self.local_writers.contains_key(&client),
            "Acquire terminal input first"
        );
        Ok(())
    }

    /// The keys that this window sends next. After an error the same number
    /// can come again.
    pub fn send(
        &mut self,
        client: u64,
        sequence: u64,
        bytes: Vec<u8>,
        send: impl FnOnce(Vec<u8>) -> Result<Option<String>>,
    ) -> Result<Reply> {
        self.check(client)?;
        ensure!(
            self.local_writers.get(&client) == Some(&sequence),
            "Stale or out-of-order input"
        );
        ensure!(
            !bytes.is_empty() && bytes.len() <= INPUT_BYTES,
            "Invalid terminal input length"
        );
        let now = Instant::now();
        let writer = WriterId::Local(client);
        ensure!(self.can_write(&writer, now), WriterBusy);
        let notice = send(bytes.clone())?;
        if let Some(next) = self.local_writers.get_mut(&client) {
            *next += 1;
        }
        self.record_write(writer, &bytes, Instant::now());
        Ok(notice.map_or(Reply::Queued, Reply::InputNotice))
    }
}

/// The columns and rows that a window may ask for.
pub(super) fn check_size(cols: u16, rows: u16) -> Result<()> {
    ensure!(
        (1..=500).contains(&cols) && (1..=500).contains(&rows),
        "Invalid terminal dimensions"
    );
    Ok(())
}

struct Row {
    line: Arc<Line>,
    pid: u32,
    agent: Option<Provider>,
    program: bool,
    /// Only the host itself types into a scheduled run.
    job: bool,
    /// Only the person reads an account agent.
    account: bool,
    hold: Arc<Mutex<Hold>>,
    seen: Option<crate::cli::Seen>,
}

#[derive(Default)]
struct Rows {
    /// Closed while the host decides whether it can restart.
    closed: bool,
    rows: BTreeMap<u64, Row>,
}

#[derive(Clone, Default)]
pub(super) struct Terminals {
    rows: Arc<RwLock<Rows>>,
    gate: Option<PathBuf>,
}

/// Takes its session out again when the session table drops it.
pub(crate) struct Entry {
    id: u64,
    rows: Arc<RwLock<Rows>>,
    hold: Arc<Mutex<Hold>>,
}

impl Entry {
    pub fn hold(&self) -> MutexGuard<'_, Hold> {
        self.hold.lock().unwrap()
    }

    /// For whoever counts its keys without the session table.
    pub fn keys(&self) -> Arc<Mutex<Hold>> {
        self.hold.clone()
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let mut rows = self.rows.write().unwrap_or_else(|error| error.into_inner());
        // A program that runs again under the same number has a new row.
        if rows
            .rows
            .get(&self.id)
            .is_some_and(|row| Arc::ptr_eq(&row.hold, &self.hold))
        {
            rows.rows.remove(&self.id);
        }
    }
}

impl Terminals {
    pub fn new(gate: Option<PathBuf>) -> Self {
        Self {
            rows: Arc::default(),
            gate,
        }
    }

    pub fn enter(&self, process: &Process, agent: Option<&crate::cli::Journal>) -> Entry {
        let session = &process.session;
        let hold = Arc::<Mutex<Hold>>::default();
        let row = Row {
            line: process.line(),
            pid: session.pid,
            agent: process.agent(),
            program: session.program.is_some(),
            job: session.background_job.is_some(),
            account: session.account_agent,
            hold: hold.clone(),
            seen: agent.map(crate::cli::Journal::seen),
        };
        self.rows.write().unwrap().rows.insert(session.id, row);
        Entry {
            id: session.id,
            rows: self.rows.clone(),
            hold,
        }
    }

    /// Whether this running terminal is an account agent's. Nothing when
    /// none runs under this number.
    pub fn of_an_account(&self, session: u64) -> Option<bool> {
        let rows = self.rows.read().unwrap();
        rows.rows.get(&session).map(|row| row.account)
    }

    /// A person has this terminal on the screen.
    pub fn viewed(&self, session: u64) {
        let rows = self.rows.read().unwrap();
        let Some(row) = rows.rows.get(&session) else {
            return;
        };
        row.line.looked();
        if let Some(seen) = &row.seen {
            seen.viewed();
        }
    }

    /// Looks at the agents that drew something, for whoever shows next what
    /// they do. All are asked at once, so their waits do not add up. `session`
    /// is the only one that counts.
    pub fn look_ahead(&self, session: Option<u64>) {
        let until = Instant::now() + patience();
        // One that draws again meanwhile gets another look.
        for _ in 0..2 {
            let rows = self.rows.read().unwrap();
            let looks: Vec<_> = rows
                .rows
                .iter()
                .filter(|(id, _)| session.is_none_or(|session| session == **id))
                .filter_map(|(_, row)| row.seen.as_ref().and_then(|_| row.line.ask()))
                .collect();
            drop(rows);
            for look in looks {
                look.keep(until);
            }
        }
    }

    /// The same for `work`, which takes the session table then and waits for
    /// no renderer.
    pub fn ahead<T>(&self, session: Option<u64>, work: impl FnOnce() -> T) -> T {
        self.look_ahead(session);
        ahead::only(work)
    }

    /// While it is closed every request goes through the session table.
    pub fn close(&self, closed: bool) {
        self.rows.write().unwrap().closed = closed;
    }

    /// Whether requests can be answered without the host at all.
    #[cfg(feature = "reach-setup")]
    pub fn open(&self) -> bool {
        !self.rows.read().unwrap().closed && !gate_closed(self.gate.as_deref())
    }

    /// If an update is pending or the terminal is missing, let the host
    /// perform its normal admission checks and explain the result.
    pub fn request(
        &self,
        host: &table::Mutex<Host>,
        client: u64,
        mut action: Action,
    ) -> Result<Reply> {
        if let Some(reply) = self.answer(client, &mut action) {
            return reply;
        }
        match action {
            Action::Screen {
                session,
                revision,
                history_rows,
                packed,
                drawing,
                grid,
            } => {
                let want = Want {
                    seen: revision,
                    back: history_rows,
                    size: grid,
                    drawing,
                    ..Want::default()
                };
                interactive::screen(host, client, session, want, packed)
            }
            action => host.lock().unwrap().request(client, action),
        }
    }

    /// Someone who turns to another terminal types at once, so taking the
    /// keys is quick as well. The host explains why it refuses a scheduled run
    /// or a program that ended. Each client handles one request at a time, so a
    /// release cannot race a key from that same connection.
    fn answer(&self, client: u64, action: &mut Action) -> Option<Result<Reply>> {
        let session = match action {
            Action::Screen { session, .. }
            | Action::Read { session, .. }
            | Action::Acquire { session }
            | Action::Release { session }
            | Action::Input { session, .. }
            | Action::Resize { session, .. }
            | Action::ClearGrid { session } => *session,
            _ => return None,
        };
        if let Action::Input {
            sequence, bytes, ..
        } = action
        {
            return self.keys(client, session, *sequence, bytes);
        }
        // No code here may lock the host. Rendering releases the guard and
        // checks the actual PTY again before returning any pixels.
        let rows = self.rows.read().unwrap();
        if rows.closed || gate_closed(self.gate.as_deref()) {
            return None;
        }
        let row = rows.rows.get(&session)?;
        Some(match action {
            Action::Screen {
                revision,
                history_rows,
                packed,
                drawing,
                grid,
                ..
            } => {
                let Some(reader) = row.line.screen_read(row.program) else {
                    return Some(Ok(Reply::ScreenUnavailable));
                };
                let want = Want {
                    seen: *revision,
                    back: *history_rows,
                    size: row.hold.lock().unwrap().local_grid(client, *grid),
                    drawing: *drawing,
                    ..Want::default()
                };
                drop(rows);
                reader.show(want, *packed).and_then(|screen| {
                    let rows = self.rows.read().unwrap();
                    let now = rows.rows.get(&session).context("Unknown session")?;
                    ensure!(
                        !rows.closed && reader.current(&now.line),
                        "The terminal changed. Open the current session."
                    );
                    Ok(Reply::Screen(screen))
                })
            }
            Action::Read { after, .. } => row.line.read(*after).map(Reply::Output),
            Action::Acquire { .. } if !row.job && !row.line.ended() => {
                let taken = row.hold.lock().unwrap().take(client);
                taken.map(|next_input| Reply::Acquired { next_input })
            }
            Action::Release { .. } => row.hold.lock().unwrap().release(client).map(|()| Reply::Ok),
            Action::Resize { cols, rows, .. } => {
                let target = {
                    let now = Instant::now();
                    let mut hold = row.hold.lock().unwrap();
                    check_size(*cols, *rows)
                        .and_then(|()| hold.check(client))
                        .map(|()| {
                            let target = hold.set_local_grid_at(client, (*cols, *rows), now);
                            (target, hold.other_sizes_at(now))
                        })
                };
                target
                    .and_then(|((cols, rows), others)| {
                        row.line.set_other_sizes(others);
                        row.line.resize(cols, rows)
                    })
                    .map(|()| Reply::Ok)
            }
            Action::ClearGrid { .. } => {
                let now = Instant::now();
                let others = {
                    let mut hold = row.hold.lock().unwrap();
                    hold.leave_local_grid_at(client, now);
                    hold.other_sizes_at(now)
                };
                row.line.set_other_sizes(others);
                Ok(Reply::Ok)
            }
            _ => return None,
        })
    }

    /// Some keys of an agent depend on what its terminal shows. Its renderer
    /// can need a moment for that. Nothing is held meanwhile, and the owner,
    /// the number and the terminal are checked again after it.
    fn keys(
        &self,
        client: u64,
        session: u64,
        sequence: u64,
        bytes: &[u8],
    ) -> Option<Result<Reply>> {
        let mut look = None;
        let started = Instant::now();
        let wait_limit = patience().min(PASTE_LOCK_TIMEOUT);
        loop {
            // The read guard prevents a shutdown or replacement during a write.
            let rows = self.rows.read().unwrap();
            if rows.closed || gate_closed(self.gate.as_deref()) {
                return None;
            }
            let row = rows.rows.get(&session)?;
            let send = |bytes| row.line.send(row.agent, bytes, None, look.as_ref());
            let mut hold = row.hold.lock().unwrap();
            row.line.types_on(hold.local_grid(client, None));
            let sent = hold.send(client, sequence, bytes.to_vec(), send);
            drop(hold);
            match (&sent, row.agent) {
                (Err(error), Some(agent)) if error.is::<LookFirst>() => {
                    let line = row.line.clone();
                    drop(rows);
                    look = Some(line.look(agent, look));
                    continue;
                }
                (Err(error), _)
                    if (error.is::<WriterBusy>() || error.is::<crate::process::InputFull>())
                        && started.elapsed() < wait_limit =>
                {
                    drop(rows);
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                (Ok(_), _) if bytes.contains(&b'\r') => {
                    if let Some(seen) = &row.seen {
                        seen.person_acts();
                    }
                }
                _ => {}
            }
            return Some(sent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cli::scripted::screen,
        renderer::{Renderer, with_patience},
    };
    use std::{sync::mpsc, thread, time::Duration};
    use togle_session::Screen;

    fn terminal(id: u64) -> Result<Process> {
        #[cfg(windows)]
        let (program, args) = {
            let root = std::env::var_os("SystemRoot").context("Windows folder")?;
            let program = PathBuf::from(root).join("System32/cmd.exe");
            (program, vec!["/D".into(), "/Q".into()])
        };
        #[cfg(unix)]
        let (program, args) = ("/bin/sh".into(), Vec::new());
        Process::spawn(id, program, args, std::env::temp_dir())
    }

    fn ask(terminals: &Terminals, client: u64, mut action: Action) -> Result<Reply> {
        terminals
            .answer(client, &mut action)
            .context("The session table has to answer")?
    }

    #[test]
    fn keys_go_in_order_to_one_window_without_the_session_table() -> Result<()> {
        let terminals = Terminals::default();
        let process = terminal(7)?;
        let entry = terminals.enter(&process, None);
        let session = 7;
        let input = |sequence, text: &str| Action::Input {
            session,
            sequence,
            bytes: text.into(),
        };
        let refused = |reply: Result<Reply>, words: &str| {
            let error = reply.unwrap_err().to_string();
            assert!(error.contains(words), "{error}");
        };
        refused(ask(&terminals, 1, input(0, "a")), "Acquire terminal input");
        let take = |client| ask(&terminals, client, Action::Acquire { session });
        assert!(matches!(take(1)?, Reply::Acquired { next_input: 0 }));
        // A second local client can acquire concurrently with its own sequence.
        assert!(matches!(take(2)?, Reply::Acquired { next_input: 0 }));
        assert!(matches!(ask(&terminals, 1, input(0, "a"))?, Reply::Queued));
        refused(ask(&terminals, 1, input(0, "a")), "out-of-order");
        refused(ask(&terminals, 1, input(1, "")), "input length");
        assert!(matches!(ask(&terminals, 1, input(1, "b"))?, Reply::Queued));
        // Client 2 uses its own independent sequence counter starting at 0.
        assert!(matches!(ask(&terminals, 2, input(0, "x"))?, Reply::Queued));
        let resize = |cols| Action::Resize {
            session,
            cols,
            rows: 30,
            force: false,
        };
        refused(ask(&terminals, 3, resize(90)), "Acquire terminal input");
        refused(ask(&terminals, 1, resize(0)), "dimensions");
        assert!(matches!(ask(&terminals, 1, resize(90))?, Reply::Ok));
        // Releasing client 1 leaves client 2 active with its own sequence.
        let hold = entry.hold();
        assert_eq!(hold.next_input_for(1), Some(2));
        assert_eq!(hold.next_input_for(2), Some(1));
        assert!(hold.has_local_viewers());
        drop(hold);
        let release = || Action::Release { session };
        refused(ask(&terminals, 3, release()), "Acquire terminal input");
        ask(&terminals, 1, release())?;
        refused(ask(&terminals, 1, input(2, "c")), "Acquire terminal input");
        assert!(matches!(ask(&terminals, 2, input(1, "y"))?, Reply::Queued));
        assert!(entry.hold().has_local_viewers());
        ask(&terminals, 2, release())?;
        assert!(!entry.hold().has_local_viewers());
        // A newly acquiring client starts from total_inputs (4).
        assert!(matches!(take(3)?, Reply::Acquired { next_input: 4 }));
        Ok(())
    }

    #[test]
    fn a_session_that_goes_or_runs_again_takes_its_own_row_only() -> Result<()> {
        let terminals = Terminals::default();
        let session = 7;
        let first = terminal(session)?;
        let old = terminals.enter(&first, None);
        let second = terminal(session)?;
        let new = terminals.enter(&second, None);
        old.hold().take(1)?;
        drop(old);
        assert!(!new.hold().has_viewers());
        let input = || Action::Input {
            session,
            sequence: 0,
            bytes: b"a".to_vec(),
        };
        assert!(ask(&terminals, 1, input()).is_err());
        new.hold().take(2)?;
        terminals.close(true);
        assert!(terminals.answer(2, &mut input()).is_none());
        let mut take = Action::Acquire { session };
        assert!(terminals.answer(2, &mut take).is_none());
        terminals.close(false);
        assert!(matches!(ask(&terminals, 2, input())?, Reply::Queued));
        drop(new);
        assert!(terminals.answer(2, &mut input()).is_none());
        Ok(())
    }

    /// An agent whose screen comes only when the test shows it.
    struct Agent {
        process: Process,
        typed: mpsc::Receiver<Vec<u8>>,
        asked: mpsc::Receiver<()>,
        show: mpsc::Sender<togle_session::Frame>,
    }

    impl Agent {
        fn new(id: u64) -> Result<Self> {
            let (renderer, asked, show) = Renderer::held();
            let mut process = terminal(id)?;
            let typed = process.as_agent(Provider::Claude, renderer);
            Ok(Self {
                process,
                typed,
                asked,
                show,
            })
        }

        fn shows(&self, line: &str) {
            self.show.send(screen(&format!("❯ {line}"))).unwrap();
        }

        fn typed(&self) -> Vec<u8> {
            self.typed.try_iter().flatten().collect()
        }
    }

    fn keys(session: u64, sequence: u64, bytes: &[u8]) -> Action {
        Action::Input {
            session,
            sequence,
            bytes: bytes.to_vec(),
        }
    }

    #[test]
    fn a_key_that_needs_the_screen_holds_up_nobody() -> Result<()> {
        let terminals = Terminals::default();
        let agent = Agent::new(7)?;
        let shell = terminal(8)?;
        let entry = terminals.enter(&agent.process, None);
        let other = terminals.enter(&shell, None);
        entry.hold().take(1)?;
        other.hold().take(2)?;
        thread::scope(|scope| -> Result<()> {
            let first = scope.spawn(|| ask(&terminals, 1, keys(7, 0, b"\r")));
            agent.asked.recv()?;
            // Another terminal takes keys, starts and goes, and a window that
            // leaves gives its keys back.
            assert!(matches!(
                ask(&terminals, 2, keys(8, 0, b"a"))?,
                Reply::Queued
            ));
            drop(terminals.enter(&shell, None));
            assert!(entry.hold().has_local_viewers());
            // The next key can't overtake the one that waits.
            let early = ask(&terminals, 1, keys(7, 1, b"b")).unwrap_err();
            assert!(early.to_string().contains("out-of-order"), "{early}");
            assert!(!first.is_finished() && agent.typed().is_empty());
            agent.shows("words");
            assert!(matches!(first.join().unwrap()?, Reply::Queued));
            assert!(matches!(
                ask(&terminals, 1, keys(7, 1, b"b"))?,
                Reply::Queued
            ));
            assert_eq!(agent.typed(), b"\rb");
            Ok(())
        })
    }

    #[test]
    fn a_key_is_judged_by_the_screen_that_it_goes_into() -> Result<()> {
        let left = |shown: &[(&str, bool)]| -> Result<(Reply, Vec<u8>)> {
            let terminals = Terminals::default();
            let agent = Agent::new(7)?;
            let entry = terminals.enter(&agent.process, None);
            entry.hold().take(1)?;
            let reply = thread::scope(|scope| -> Result<Reply> {
                let key = scope.spawn(|| ask(&terminals, 1, keys(7, 0, b"\x04")));
                for (line, more) in shown {
                    agent.asked.recv_timeout(Duration::from_secs(20))?;
                    if *more {
                        agent.process.prints(b"more");
                    }
                    agent.shows(line);
                }
                key.join().unwrap()
            })?;
            assert_eq!(entry.hold().next_input_for(1), Some(1));
            Ok((reply, agent.typed()))
        };
        let goes = |shown: &[(&str, bool)]| -> Result<()> {
            let (reply, typed) = left(shown)?;
            assert!(matches!(reply, Reply::Queued), "{shown:?}");
            assert_eq!(typed, b"\x04", "{shown:?}");
            Ok(())
        };
        let stays = |shown: &[(&str, bool)]| -> Result<()> {
            let (reply, typed) = left(shown)?;
            assert!(matches!(reply, Reply::InputNotice(_)), "{shown:?}");
            assert!(typed.is_empty(), "{shown:?}");
            Ok(())
        };
        goes(&[("words", false)])?;
        stays(&[("", false)])?;
        // The line changed after the first look.
        stays(&[("words", true), ("", false)])?;
        goes(&[("", true), ("words", false)])?;
        // Nobody can say what is in the line when it goes in.
        stays(&[("words", true), ("words", true), ("words", true)])
    }

    #[test]
    fn a_key_goes_on_without_a_picture_after_a_while() -> Result<()> {
        let terminals = Terminals::default();
        let agent = Agent::new(7)?;
        let entry = terminals.enter(&agent.process, None);
        entry.hold().take(1)?;
        let send = |sequence, bytes: &[u8]| {
            let limit = Duration::from_millis(20);
            with_patience(limit, || ask(&terminals, 1, keys(7, sequence, bytes)))
        };
        // Its line can be empty, so it stays with its agent.
        assert!(matches!(send(0, b"\x04")?, Reply::InputNotice(_)));
        assert!(matches!(send(1, b"\r")?, Reply::Queued));
        assert_eq!(agent.typed(), b"\r");
        Ok(())
    }

    #[test]
    fn a_key_that_waited_goes_only_where_it_was_typed() -> Result<()> {
        let wait = |between: &dyn Fn(&Terminals, &Entry)| -> Result<_> {
            let terminals = Terminals::default();
            let agent = Agent::new(7)?;
            let entry = terminals.enter(&agent.process, None);
            entry.hold().take(1)?;
            let reply = thread::scope(|scope| -> Result<_> {
                let waits = scope.spawn(|| terminals.answer(1, &mut keys(7, 0, b"\r")));
                agent.asked.recv()?;
                between(&terminals, &entry);
                agent.shows("words");
                Ok(waits.join().unwrap())
            })?;
            assert!(agent.typed().is_empty());
            assert!(!entry.hold().has_typed());
            Ok(reply)
        };
        let refused = |reply: Option<Result<Reply>>| {
            let error = reply.unwrap().unwrap_err().to_string();
            assert!(error.contains("Acquire terminal input"), "{error}");
        };
        // The host decides now, because it ends or an update came.
        assert!(wait(&|terminals, _| terminals.close(true))?.is_none());
        refused(wait(&|_, entry| {
            let _ = entry.hold().release(1);
        })?);
        // A program that started again under this number has other keys.
        let next = terminal(7)?;
        let started = Mutex::new(None);
        refused(wait(&|terminals, _| {
            *started.lock().unwrap() = Some(terminals.enter(&next, None));
        })?);
        Ok(())
    }

    #[test]
    fn update_gate_prevents_input_without_consuming_the_sequence() -> Result<()> {
        let root = tempfile::tempdir()?;
        let gate = root.path().join("updating");
        let terminals = Terminals::new(Some(gate.clone()));
        let process = terminal(7)?;
        let entry = terminals.enter(&process, None);
        entry.hold().take(1)?;
        let mut input = Action::Input {
            session: 7,
            sequence: 0,
            bytes: b"x".to_vec(),
        };
        std::fs::write(&gate, b"staged")?;
        assert!(terminals.answer(1, &mut input).is_none());
        assert_eq!(entry.hold().next_input_for(1), Some(0));
        std::fs::remove_file(gate)?;
        assert!(matches!(ask(&terminals, 1, input)?, Reply::Queued));
        Ok(())
    }

    #[test]
    fn an_open_terminal_works_while_the_session_table_is_taken() -> Result<()> {
        use crate::workspace::Workspace;
        use std::time::Duration;

        let root = tempfile::tempdir()?;
        let mut state = Host::new(Workspace::open(root.path())?, root.path().to_owned())?;
        state.insert(terminal(7)?)?;
        let terminals = state.terminals.clone();
        let table = table::Mutex::new(state);
        let busy = table.lock().unwrap();
        let (tx, rx) = mpsc::channel();
        thread::scope(|scope| -> Result<()> {
            scope.spawn(|| {
                let work = || -> Result<()> {
                    let ask = |action| terminals.request(&table, 1, action);
                    let input = Action::Input {
                        session: 7,
                        sequence: 0,
                        bytes: b"a".to_vec(),
                    };
                    let take = Action::Acquire { session: 7 };
                    assert!(matches!(ask(take)?, Reply::Acquired { .. }));
                    assert!(matches!(ask(input)?, Reply::Queued));
                    assert!(matches!(
                        ask(Action::Read {
                            session: 7,
                            after: 0
                        })?,
                        Reply::Output(_)
                    ));
                    let resize = Action::Resize {
                        session: 7,
                        cols: 80,
                        rows: 24,
                        force: false,
                    };
                    assert!(matches!(ask(resize)?, Reply::Ok));
                    if std::env::var_os("TOGLE_GHOSTTY_VT").is_some() {
                        let screen = Action::Screen {
                            session: 7,
                            revision: None,
                            history_rows: 0,
                            packed: true,
                            drawing: None,
                            grid: None,
                        };
                        assert!(matches!(ask(screen)?, Reply::Screen(Screen { .. })));
                    }
                    Ok(())
                };
                let _ = tx.send(work());
            });
            let done = rx.recv_timeout(Duration::from_secs(4));
            drop(busy);
            done?
        })
    }

    #[test]
    fn hold_picks_one_main_device_with_departure_grace_and_phone_fallback() -> Result<()> {
        let t0 = Instant::now();
        let terminals = Terminals::default();
        let process = terminal(7)?;
        let entry = terminals.enter(&process, None);
        {
            let mut hold = entry.hold();
            // Two computers: picks the single device with the largest area, never mixing cols/rows.
            assert_eq!(hold.set_local_grid_at(1, (120, 48), t0), (120, 48));
            #[cfg(feature = "reach-setup")]
            {
                assert_eq!(
                    hold.set_paired_grid_at("pc-b", (140, 42), false, t0),
                    (140, 42)
                );
                assert_eq!(hold.target_size_at(t0), Some((140, 42)));
                assert_eq!(hold.other_sizes_at(t0), vec![(120, 48)]);
                // All windows read over one connection, so each says its size.
                assert_eq!(hold.local_grid(1, None), Some((120, 48)));
                assert_eq!(hold.local_grid(9, Some((120, 48))), Some((120, 48)));
                assert_eq!(hold.local_grid(9, Some((140, 42))), None, "the main one");
                assert_eq!(hold.local_grid(9, Some((99, 9))), None, "nobody has it");
                // Someone else with the main size reads for themselves too.
                hold.set_paired_grid_at("pc-c", (140, 42), false, t0);
                assert_eq!(hold.other_sizes_at(t0), vec![(120, 48), (140, 42)]);
                hold.remove_paired_grid("pc-c");

                // Smaller computer and phone never change the main size, and are kept for Step 3.
                assert_eq!(
                    hold.set_paired_grid_at("mac-small", (105, 30), false, t0),
                    (140, 42)
                );
                assert_eq!(
                    hold.set_paired_grid_at("phone", (46, 28), true, t0),
                    (140, 42)
                );
                assert_eq!(
                    hold.other_sizes_at(t0),
                    vec![(120, 48), (105, 30), (46, 28)]
                );

                // Departed largest computer keeps its size for 2 minutes.
                hold.leave_paired_grid_at("pc-b", t0);
                let almost = t0 + DEPARTURE_GRACE - Duration::from_secs(1);
                assert!(!hold.prune_at(almost));
                assert_eq!(hold.target_size_at(almost), Some((140, 42)));
                assert_eq!(
                    hold.other_sizes_at(almost),
                    vec![(120, 48), (105, 30), (46, 28)]
                );

                // Rejoining within 2 minutes clears the grace timer.
                let rejoin = t0 + Duration::from_secs(60);
                assert_eq!(
                    hold.set_paired_grid_at("pc-b", (140, 42), false, rejoin),
                    (140, 42)
                );
                assert!(!hold.prune_at(t0 + Duration::from_secs(180)));
                assert_eq!(
                    hold.target_size_at(t0 + Duration::from_secs(180)),
                    Some((140, 42))
                );

                // Leaving again and waiting the full 2 minutes falls back to the next computer.
                hold.leave_paired_grid_at("pc-b", rejoin);
                let after = rejoin + DEPARTURE_GRACE;
                assert!(hold.prune_at(after));
                assert_eq!(hold.target_size_at(after), Some((120, 48)));

                // Revocation removes immediately.
                hold.remove_paired_grid("mac-small");
                assert_eq!(hold.other_sizes_at(after), vec![(46, 28)]);

                // Once the last computer expires, a phone alone uses its own size.
                hold.leave_local_grid_at(1, after);
                assert!(hold.prune_at(after + DEPARTURE_GRACE));
                assert_eq!(hold.target_size_at(after + DEPARTURE_GRACE), Some((46, 28)));
                assert!(hold.other_sizes_at(after + DEPARTURE_GRACE).is_empty());

                // A computer joining takes main over the phone immediately.
                assert_eq!(
                    hold.set_paired_grid_at("mac", (105, 30), false, after + DEPARTURE_GRACE),
                    (105, 30)
                );
                assert_eq!(hold.other_sizes_at(after + DEPARTURE_GRACE), vec![(46, 28)]);
            }
            #[cfg(not(feature = "reach-setup"))]
            {
                assert_eq!(hold.set_local_grid_at(2, (140, 42), t0), (140, 42));
                assert_eq!(hold.other_sizes_at(t0), vec![(120, 48)]);
                hold.leave_local_grid_at(2, t0);
                assert!(!hold.prune_at(t0 + DEPARTURE_GRACE - Duration::from_secs(1)));
                assert_eq!(
                    hold.target_size_at(t0 + DEPARTURE_GRACE - Duration::from_secs(1)),
                    Some((140, 42))
                );
                assert!(hold.prune_at(t0 + DEPARTURE_GRACE));
                assert_eq!(hold.target_size_at(t0 + DEPARTURE_GRACE), Some((120, 48)));
            }
        }
        // ClearGrid marks the local viewer as departed instead of shrinking immediately.
        assert!(matches!(
            ask(&terminals, 1, Action::ClearGrid { session: 7 })?,
            Reply::Ok
        ));
        #[cfg(not(feature = "reach-setup"))]
        assert!(entry.hold().target_size().is_some());
        Ok(())
    }

    #[test]
    fn multi_client_sequences_and_atomic_bracketed_paste_never_interleave() -> Result<()> {
        let terminals = Terminals::default();
        let mut process = terminal(7)?;
        let typed = process.draws_with(Renderer::drawn(Arc::new(Mutex::new(screen("")))));
        let entry = terminals.enter(&process, None);
        assert!(matches!(
            ask(&terminals, 1, Action::Acquire { session: 7 })?,
            Reply::Acquired { next_input: 0 }
        ));
        assert!(matches!(
            ask(&terminals, 2, Action::Acquire { session: 7 })?,
            Reply::Acquired { next_input: 0 }
        ));
        // Client 1 opens a bracketed paste without closing it yet.
        assert!(matches!(
            ask(&terminals, 1, keys(7, 0, b"\x1b[200~hello "))?,
            Reply::Queued
        ));
        let (started_tx, started_rx) = mpsc::channel();
        let result = thread::scope(|scope| -> Result<()> {
            let other = scope.spawn(|| {
                let _ = started_tx.send(());
                ask(&terminals, 2, keys(7, 0, b"X"))
            });
            started_rx.recv()?;
            thread::sleep(Duration::from_millis(30));
            // Client 2 must wait while client 1 finishes its paste.
            assert_eq!(
                typed.try_iter().flatten().collect::<Vec<_>>(),
                b"\x1b[200~hello "
            );
            assert!(matches!(
                ask(&terminals, 1, keys(7, 1, b"world\x1b[201~"))?,
                Reply::Queued
            ));
            assert!(matches!(other.join().unwrap()?, Reply::Queued));
            Ok(())
        });
        result?;
        let got: Vec<u8> = typed.try_iter().flatten().collect();
        assert_eq!(got, b"world\x1b[201~X");
        assert_eq!(entry.hold().next_input_for(1), Some(2));
        assert_eq!(entry.hold().next_input_for(2), Some(1));
        Ok(())
    }

    #[test]
    fn active_viewers_prevent_reaping_until_all_local_and_paired_leave() -> Result<()> {
        let now = Instant::now();
        let mut hold = Hold::default();
        assert!(!hold.has_viewers());
        hold.take(1)?;
        hold.take(2)?;
        assert!(hold.has_viewers());
        hold.release(1)?;
        assert!(hold.has_viewers());
        #[cfg(feature = "reach-setup")]
        {
            hold.add_paired_viewer("phone-1");
            assert!(hold.has_viewers());
            hold.disconnect_local(2, now);
            assert!(hold.has_viewers(), "paired viewer still open");
            hold.remove_paired_viewer("phone-1");
            assert!(!hold.has_viewers());
            hold.add_paired_viewer("pc-2");
            let active = std::collections::BTreeSet::new();
            hold.reconcile_paired(&active, now);
            assert!(!hold.has_viewers());
        }
        #[cfg(not(feature = "reach-setup"))]
        {
            hold.disconnect_local(2, now);
            assert!(!hold.has_viewers());
        }
        Ok(())
    }
}
