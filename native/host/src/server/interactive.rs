//! Local requests that can wait on a particular terminal. The session table
//! protects admission and identity, but no renderer or editor waits on it.
use super::{Host, Mutex, Reply, Result};
use anyhow::ensure;
use std::sync::MutexGuard;

/// Autosave and history need the committed journal. Release the table until
/// the editor is done, then recheck identity before the usual admission and
/// draft version checks. New sends reserve under this same table lock.
pub(super) fn after_send(host: &Mutex<Host>, session: u64) -> Result<MutexGuard<'_, Host>> {
    after_editor(host, |table| table.cli.get(&session))
}

fn after_editor<T>(
    host: &Mutex<T>,
    find: impl Fn(&T) -> Option<&crate::cli::Journal>,
) -> Result<MutexGuard<'_, T>> {
    let mut table = host.lock().unwrap();
    while let Some(send) = find(&table).and_then(|agent| agent.pending_send()) {
        drop(table);
        send.wait();
        table = host.lock().unwrap();
        ensure!(
            find(&table).is_some_and(|agent| send.current(agent)),
            "The agent changed. Reopen the current conversation."
        );
    }
    Ok(table)
}

pub(super) fn send(
    host: &Mutex<Host>,
    session: u64,
    text: String,
    version: Option<u64>,
    quote: Option<togle_session::Quote>,
    interrupt: bool,
) -> Result<Reply> {
    let outgoing = {
        let mut host = host.lock().unwrap();
        host.admit(false)?;
        host.ensure_job_idle(session)?;
        host.journal(session)?.outgoing()?
    };
    outgoing.send(text, version, quote, interrupt)?;
    Ok(Reply::Queued)
}

pub(super) fn screen(
    host: &Mutex<Host>,
    session: u64,
    revision: Option<u64>,
    history_rows: u32,
    packed: bool,
) -> Result<Reply> {
    let reader = {
        let mut host = host.lock().unwrap();
        host.admit(false)?;
        host.session(session)?.process.screen_read()
    };
    let Some(reader) = reader else {
        return Ok(Reply::ScreenUnavailable);
    };
    let screen = reader.viewer(revision, history_rows)?.sent(packed);
    // A resumed terminal can reuse the same logical ID and even a PID.
    // Do not deliver its predecessor's pixels or mark the new one viewed.
    let mut host = host.lock().unwrap();
    ensure!(
        reader.current(&host.session(session)?.process),
        "The terminal changed. Open the current session."
    );
    if let Some(agent) = host.cli.get(&session) {
        agent.viewed();
    }
    Ok(Reply::Screen(screen))
}

#[cfg(test)]
#[test]
fn autosave_releases_the_table_and_rechecks_the_editor_and_version() -> Result<()> {
    use crate::cli::scripted::{Cli, Mode};
    use std::{sync::mpsc, thread, time::Duration};

    for replace in [false, true] {
        let cli = Cli::new(Mode::Idle);
        let draft = cli.journal.draft("Original".into(), None, 0)?;
        let outgoing = cli.journal.outgoing()?;
        let host = Mutex::new(cli);
        let (started, rx) = mpsc::channel();
        thread::scope(|scope| -> Result<()> {
            let saving = scope.spawn(|| {
                let table = after_editor(&host, |table| {
                    started.send(()).unwrap();
                    Some(&table.journal)
                })?;
                table.journal.draft("Stale".into(), None, draft.version)
            });
            let limit = Duration::from_secs(3);
            rx.recv_timeout(limit)?;
            let start = std::time::Instant::now();
            let mut table = loop {
                if let Ok(table) = host.try_lock() {
                    break table;
                }
                ensure!(start.elapsed() < limit, "Autosave blocked terminal input");
                thread::yield_now();
            };
            assert!(!saving.is_finished());
            let expected = if replace {
                *table = Cli::new(Mode::Idle); // Same ID and PID.
                drop(table);
                drop(outgoing);
                "agent changed"
            } else {
                drop(table);
                outgoing.send(draft.text, Some(draft.version), None, false)?;
                "draft changed"
            };
            let error = saving.join().unwrap().err().expect("refuse a stale draft");
            assert!(error.to_string().contains(expected), "{error}");
            Ok(())
        })?;
    }
    Ok(())
}
