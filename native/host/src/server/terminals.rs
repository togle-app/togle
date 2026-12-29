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
    renderer::patience,
};
use anyhow::{Context, ensure};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, RwLock},
    time::Instant,
};
use togle_session::{Action, INPUT_BYTES, Provider};

/// Who types into a terminal, and the number of its next keys.
#[derive(Default)]
pub(crate) struct Hold {
    pub owner: Option<u64>,
    pub next_input: u64,
    /// Preferred grid of the local desktop window viewing this terminal.
    local_grid: Option<(u64, (u16, u16))>,
    /// Preferred grids of active paired desktop viewers (`Weak` drops when closed).
    paired_grids: Vec<(std::sync::Weak<()>, (u16, u16))>,
}

impl Hold {
    fn prune_paired(&mut self) {
        self.paired_grids.retain(|(weak, _)| weak.strong_count() > 0);
    }

    pub fn set_local_grid(&mut self, client: u64, size: (u16, u16)) -> (u16, u16) {
        self.local_grid = Some((client, size));
        self.target_size().unwrap_or(size)
    }

    pub fn clear_local_grid(&mut self, client: u64) -> Option<(u16, u16)> {
        if self.local_grid.is_some_and(|(id, _)| id == client) {
            self.local_grid = None;
            self.target_size()
        } else {
            None
        }
    }

    #[cfg(feature = "reach-setup")]
    pub fn set_paired_grid(&mut self, lease: &Arc<()>, size: (u16, u16)) -> (u16, u16) {
        self.prune_paired();
        let ptr = Arc::as_ptr(lease);
        if let Some((_, existing)) = self
            .paired_grids
            .iter_mut()
            .find(|(weak, _)| weak.as_ptr() == ptr)
        {
            *existing = size;
        } else {
            self.paired_grids.push((Arc::downgrade(lease), size));
        }
        self.target_size().unwrap_or(size)
    }

    pub fn target_size(&mut self) -> Option<(u16, u16)> {
        self.prune_paired();
        let mut max_cols = 0u16;
        let mut max_rows = 0u16;
        let mut any = false;
        for (cols, rows) in self
            .local_grid
            .map(|(_, size)| size)
            .into_iter()
            .chain(self.paired_grids.iter().map(|(_, size)| *size))
        {
            any = true;
            max_cols = max_cols.max(cols);
            max_rows = max_rows.max(rows);
        }
        if !any {
            return None;
        }
        if u32::from(max_cols) * u32::from(max_rows) > togle_session::LARGE_TERMINAL_CELLS {
            max_rows = (togle_session::LARGE_TERMINAL_CELLS / u32::from(max_cols)).max(1) as u16;
        }
        Some((max_cols, max_rows))
    }

    /// Only one window at a time holds the keys.
    pub fn take(&mut self, client: u64) -> Result<u64> {
        ensure!(
            self.owner.is_none() || self.owner == Some(client),
            "Another client holds input"
        );
        self.owner = Some(client);
        Ok(self.next_input)
    }

    pub fn check(&self, client: u64) -> Result<()> {
        ensure!(self.owner == Some(client), "Acquire terminal input first");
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
        ensure!(sequence == self.next_input, "Stale or out-of-order input");
        ensure!(
            !bytes.is_empty() && bytes.len() <= INPUT_BYTES,
            "Invalid terminal input length"
        );
        let notice = send(bytes)?;
        self.next_input += 1;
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
            } => interactive::screen(host, session, revision, history_rows, packed),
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
                ..
            } => {
                let Some(reader) = row.line.screen_read(row.program) else {
                    return Some(Ok(Reply::ScreenUnavailable));
                };
                drop(rows);
                reader
                    .viewer(*revision, *history_rows, *packed)
                    .and_then(|screen| {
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
            Action::Release { .. } => {
                let mut hold = row.hold.lock().unwrap();
                hold.check(client).map(|()| {
                    hold.owner = None;
                    Reply::Ok
                })
            }
            Action::Resize { cols, rows, .. } => {
                let target = {
                    let mut hold = row.hold.lock().unwrap();
                    check_size(*cols, *rows)
                        .and_then(|()| hold.check(client))
                        .map(|()| hold.set_local_grid(client, (*cols, *rows)))
                };
                target
                    .and_then(|(cols, rows)| row.line.resize(cols, rows))
                    .map(|()| Reply::Ok)
            }
            Action::ClearGrid { .. } => {
                let target = row.hold.lock().unwrap().clear_local_grid(client);
                if let Some((cols, rows)) = target {
                    let _ = row.line.resize(cols, rows);
                }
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
        loop {
            // The read guard prevents a shutdown or replacement during a write.
            let rows = self.rows.read().unwrap();
            if rows.closed || gate_closed(self.gate.as_deref()) {
                return None;
            }
            let row = rows.rows.get(&session)?;
            let send = |bytes| row.line.send(row.agent, bytes, None, look.as_ref());
            let mut hold = row.hold.lock().unwrap();
            let sent = hold.send(client, sequence, bytes.to_vec(), send);
            drop(hold);
            match (&sent, row.agent) {
                (Err(error), Some(agent)) if error.is::<LookFirst>() => {
                    let line = row.line.clone();
                    drop(rows);
                    look = Some(line.look(agent, look));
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
        refused(take(2), "Another client holds input");
        refused(ask(&terminals, 2, input(0, "a")), "Acquire terminal input");
        assert!(matches!(ask(&terminals, 1, input(0, "a"))?, Reply::Queued));
        refused(ask(&terminals, 1, input(0, "a")), "out-of-order");
        refused(ask(&terminals, 1, input(1, "")), "input length");
        assert!(matches!(ask(&terminals, 1, input(1, "b"))?, Reply::Queued));
        let resize = |cols| Action::Resize {
            session,
            cols,
            rows: 30,
            force: false,
        };
        refused(ask(&terminals, 2, resize(90)), "Acquire terminal input");
        refused(ask(&terminals, 1, resize(0)), "dimensions");
        assert!(matches!(ask(&terminals, 1, resize(90))?, Reply::Ok));
        // The session table sees the same owner and the same number.
        let hold = entry.hold();
        assert_eq!((hold.owner, hold.next_input), (Some(1), 2));
        drop(hold);
        let release = || Action::Release { session };
        refused(ask(&terminals, 2, release()), "Acquire terminal input");
        ask(&terminals, 1, release())?;
        assert!(matches!(take(2)?, Reply::Acquired { next_input: 2 }));
        refused(ask(&terminals, 1, input(2, "c")), "Acquire terminal input");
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
        assert_eq!(new.hold().owner, None);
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
            assert_eq!(entry.hold().owner, Some(1));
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
            assert_eq!(entry.hold().next_input, 1);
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
            assert_eq!(entry.hold().next_input, 0);
            Ok(reply)
        };
        let refused = |reply: Option<Result<Reply>>| {
            let error = reply.unwrap().unwrap_err().to_string();
            assert!(error.contains("Acquire terminal input"), "{error}");
        };
        // The host decides now, because it ends or an update came.
        assert!(wait(&|terminals, _| terminals.close(true))?.is_none());
        refused(wait(&|_, entry| entry.hold().owner = None)?);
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
        assert_eq!(entry.hold().next_input, 0);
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
    fn hold_uses_max_grid_consensus_and_settles_on_clear_grid() -> Result<()> {
        let terminals = Terminals::default();
        let process = terminal(7)?;
        let entry = terminals.enter(&process, None);
        let paired_lease = Arc::new(());
        {
            let mut hold = entry.hold();
            assert_eq!(hold.set_local_grid(1, (105, 30)), (105, 30));
            #[cfg(feature = "reach-setup")]
            {
                assert_eq!(hold.set_paired_grid(&paired_lease, (190, 45)), (190, 45));
                // Smaller local update never shrinks below the active paired desktop.
                assert_eq!(hold.set_local_grid(1, (110, 32)), (190, 45));
                // Dropping the paired lease settles back to the local desktop size.
                drop(paired_lease);
                assert_eq!(hold.target_size(), Some((110, 32)));
            }
        }
        // ClearGrid removes the local registration without requiring input ownership.
        assert!(matches!(
            ask(&terminals, 1, Action::ClearGrid { session: 7 })?,
            Reply::Ok
        ));
        assert_eq!(entry.hold().target_size(), None);
        Ok(())
    }
}
