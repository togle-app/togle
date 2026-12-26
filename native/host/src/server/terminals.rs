//! A second index into the live terminals. Reading a screen or typing into
//! an already acquired terminal must not wait for task, journal or network
//! work on the host. The host still admits sessions and grants ownership.
//! Every writer uses the same per-terminal owner and input sequence.
mod shell;

#[cfg(feature = "reach-setup")]
pub(super) use shell::Found;

use super::{Host, Reply, Result, gate_closed, interactive, table};
use crate::process::{Line, Process};
use anyhow::{Context, ensure};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, RwLock},
};
use togle_session::{Action, INPUT_BYTES, Provider};

/// Who types into a terminal, and the number of its next keys.
#[derive(Default)]
pub(crate) struct Hold {
    pub owner: Option<u64>,
    pub next_input: u64,
}

impl Hold {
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
            | Action::Resize { session, .. } => *session,
            _ => return None,
        };
        // The read guard prevents a shutdown or replacement during a write.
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
            Action::Input {
                sequence, bytes, ..
            } => {
                let bytes = std::mem::take(bytes);
                let enters = bytes.contains(&b'\r');
                let mut hold = row.hold.lock().unwrap();
                let sent = hold.send(client, *sequence, bytes, |bytes| {
                    row.line.send(row.agent, bytes, None)
                });
                if enters
                    && sent.is_ok()
                    && let Some(seen) = &row.seen
                {
                    seen.person_acts();
                }
                sent
            }
            Action::Resize { cols, rows, .. } => {
                let hold = row.hold.lock().unwrap();
                check_size(*cols, *rows)
                    .and_then(|()| hold.check(client))
                    .and_then(|()| row.line.resize(*cols, *rows))
                    .map(|()| Reply::Ok)
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        use std::{sync::mpsc, thread, time::Duration};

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
}
