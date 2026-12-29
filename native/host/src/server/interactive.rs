//! Local requests that can wait on a particular terminal. The session table
//! protects admission and identity, but no renderer or editor waits on it.
use super::table::MutexGuard;
use super::{Host, Mutex, Reply, Result, terminals::Terminals};
use crate::cli::Outgoing;
use anyhow::{Context, ensure};
use std::path::Path;
use togle_session::Action;

/// Autosave and history need the committed journal. Release the table until
/// the editor is done, then recheck identity before the usual admission and
/// draft version checks. New sends reserve under this same table lock.
pub(super) fn after_send(host: &Mutex<Host>, session: u64) -> Result<MutexGuard<'_, Host>> {
    after_editor(host, |table| table.cli.get(&session))
}

/// An agent can answer a message while the host still looks whether it
/// arrived. Its tools wait until that is known, or its answer would go to a
/// message that nobody received.
#[cfg(feature = "geni-api")]
pub(super) fn after_message<'a>(
    host: &'a Mutex<Host>,
    key: &togle_session::SecretText,
) -> Result<MutexGuard<'a, Host>> {
    after_editor(host, |table| {
        table.cli.values().find(|journal| journal.holds(&key.0))
    })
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
    let outgoing = reserve(host.lock().unwrap(), session)?;
    outgoing.send(text, version, quote, interrupt)?;
    Ok(Reply::Queued)
}

/// The table is free again after this. Only the agent's own editor is taken.
fn reserve(mut host: MutexGuard<'_, Host>, session: u64) -> Result<Outgoing> {
    host.admit(false)?;
    host.ensure_job_idle(session)?;
    host.journal(session)?.outgoing()
}

/// Sends a picture now, or not at all.
pub(super) fn send_picture(
    host: &Mutex<Host>,
    session: u64,
    text: String,
    source: &Path,
) -> Result<Reply> {
    #[cfg(feature = "reach-setup")]
    {
        let image = crate::codex::images::selected(source)?;
        let outgoing = reserve(after_send(host, session)?, session)?;
        outgoing.send_image(text, image.name(), &image.bytes)?;
        Ok(Reply::Queued)
    }
    #[cfg(not(feature = "reach-setup"))]
    {
        let _ = (host, session, text, source);
        anyhow::bail!("This build of Togle can’t send pictures")
    }
}

/// Answers what the agent asked. A second answer waits for the first one, and
/// finds no question then.
pub(super) fn answer(
    host: &Mutex<Host>,
    session: u64,
    request: u64,
    answers: &[(String, String)],
) -> Result<Reply> {
    let outgoing = {
        let mut host = after_send(host, session)?;
        host.admit(false)?;
        host.journal(session)?.outgoing()?
    };
    outgoing.answer(request, answers)?;
    Ok(Reply::Ok)
}

/// Types the command that ends the agent. Nobody else types into its terminal
/// or starts it again before that is over.
pub(super) fn finish(
    host: &Mutex<Host>,
    client: u64,
    session: u64,
    sequence: u64,
    pid: u32,
) -> Result<Reply> {
    let (outgoing, keys) = {
        let mut host = after_send(host, session)?;
        host.admit(false)?;
        let state = host.writer(session, client)?;
        ensure!(
            state.entry.hold().next_input_for(client) == Some(sequence)
                && state.process.session.pid == pid,
            "The agent terminal changed. Review the current session."
        );
        ensure!(
            state.process.session.agent_item() && !state.process.ended(),
            "Choose a running agent session"
        );
        let keys = state.entry.keys();
        let agent = host.cli.get(&session);
        let agent = agent.context("This session has no attached agent")?;
        (agent.outgoing()?, keys)
    };
    outgoing.finish()?;
    let mut hold = keys.lock().unwrap();
    // Someone else can have the terminal by now, with numbers of its own.
    hold.advance_if(client, sequence);
    Ok(Reply::Queued)
}

/// Stops a turn or sends what waits. The agent can take a moment to show it.
pub(super) fn control(
    host: &Mutex<Host>,
    session: u64,
    control: togle_session::TurnControl,
) -> Result<Reply> {
    let outgoing = reserve(after_send(host, session)?, session)?;
    let draft = outgoing.control(control)?;
    Ok(draft.map_or(Reply::Ok, Reply::Draft))
}

pub(super) fn screen(
    host: &Mutex<Host>,
    client: u64,
    session: u64,
    revision: Option<u64>,
    history_rows: u32,
    packed: bool,
) -> Result<Reply> {
    let (reader, viewer_size) = {
        let mut host = host.lock().unwrap();
        host.admit(false)?;
        let state = host.session(session)?;
        let size = state.entry.hold().local_grid(client);
        (state.process.screen_read(), size)
    };
    let Some(reader) = reader else {
        return Ok(Reply::ScreenUnavailable);
    };
    let screen = reader.viewer_for(viewer_size, revision, history_rows, packed)?;
    // A resumed terminal can reuse the same logical ID and even a PID.
    // Do not deliver its predecessor's pixels.
    let mut host = host.lock().unwrap();
    ensure!(
        reader.current(&host.session(session)?.process),
        "The terminal changed. Open the current session."
    );
    Ok(Reply::Screen(screen))
}

/// What the agents do. Their screens are read before the table is taken.
pub(super) fn states(
    host: &Mutex<Host>,
    terminals: &Terminals,
    client: u64,
    action: Action,
) -> Result<Reply> {
    let only = match action {
        Action::CodexChat { session } => Some(session),
        _ => None,
    };
    terminals.ahead(only, || host.lock().unwrap().request(client, action))
}

/// A host that runs this agent in a terminal.
#[cfg(test)]
pub(super) fn host_with(
    root: &Path,
    cli: crate::cli::scripted::Cli,
) -> Result<(Host, crate::cli::scripted::Program)> {
    let workspace = crate::workspace::Workspace::open(root)?;
    let mut host = Host::new(workspace, root.to_owned())?;
    let process = cli.terminal();
    host.cli.insert(process.session.id, cli.journal);
    host.insert(process)?;
    Ok((host, cli.program))
}

#[cfg(test)]
#[test]
fn whoever_shows_the_agents_waits_for_their_screens_beside_the_table() -> Result<()> {
    use crate::cli::scripted::{Cli, Mode};
    use crate::process::ahead;
    use std::{thread, time::Duration};

    let root = tempfile::tempdir()?;
    let (host, program) = host_with(root.path(), Cli::new(Mode::Idle))?;
    let line = host.sessions[&7].process.line();
    let terminals = host.terminals.clone();
    let host = Mutex::new(host);
    let ready = |reply| match reply {
        Reply::Chat(chat) => chat.ready,
        _ => panic!("no chat"),
    };
    for action in [Action::Attention, Action::CodexChat { session: 7 }] {
        let chat = || states(&host, &terminals, 1, Action::CodexChat { session: 7 });
        assert!(ready(chat()?));
        let held = program.hold();
        line.prints(b"more");
        let holders = line.holders();
        thread::scope(|scope| -> Result<()> {
            let asks = scope.spawn(|| states(&host, &terminals, 1, action));
            let start = std::time::Instant::now();
            while line.holders() == holders {
                ensure!(
                    start.elapsed() < Duration::from_secs(10),
                    "Nobody asked for the screen beside the table"
                );
                thread::yield_now();
            }
            // Someone else gets the table and the last state meanwhile.
            let mut table = host.try_lock().expect("The table is free");
            let other = Action::CodexChat { session: 7 };
            assert!(ready(ahead::only(|| table.request(2, other))?));
            drop(table);
            assert!(!asks.is_finished());
            drop(held);
            asks.join().unwrap()?;
            Ok(())
        })?;
        assert!(!host.lock().unwrap().cli[&7].unread());
        // The next one sees at once what the agent does now.
        program.act(|script| script.mode = Mode::Working);
        assert!(!ready(chat()?));
        program.act(|script| script.mode = Mode::Idle);
        host.lock().unwrap().cli[&7].stays();
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn an_agent_finishes_beside_the_table_and_starts_again_only_after_that() -> Result<()> {
    use crate::cli::scripted::{Cli, Mode};
    use std::{thread, time::Duration};

    for (ends, other) in [(false, false), (false, true), (true, false)] {
        let root = tempfile::tempdir()?;
        let (host, program) = host_with(root.path(), Cli::new(Mode::Idle))?;
        let line = host.sessions[&7].process.line();
        host.sessions[&7].entry.hold().take(1)?;
        let host = Mutex::new(host);
        thread::scope(|scope| -> Result<()> {
            // Its prompt has to be read again, and that does not come yet.
            let held = program.hold();
            line.prints(b"more");
            let work = scope.spawn(|| finish(&host, 1, 7, 0, 21));
            let start = std::time::Instant::now();
            while !host
                .try_lock()
                .is_ok_and(|table| table.cli[&7].pending_send().is_some())
            {
                ensure!(
                    start.elapsed() < Duration::from_secs(10),
                    "The table was taken while the agent finished"
                );
                thread::yield_now();
            }
            if ends {
                program.end();
                assert!(!line.ended(), "It could start again already");
            }
            if other {
                let table = host.lock().unwrap();
                let mut hold = table.sessions[&7].entry.hold();
                let _ = hold.release(1);
                hold.take(2)?;
            }
            drop(held);
            let refused = work.join().unwrap().err();
            assert_eq!(refused.is_some(), ends, "{refused:?} {other}");
            Ok(())
        })?;
        assert_eq!(line.ended(), ends);
        let next = host.lock().unwrap().sessions[&7]
            .entry
            .hold()
            .next_input_for(if other { 2 } else { 1 });
        assert_eq!(next, Some(u64::from(!ends && !other)));
        if !ends {
            program.until(|script| script.sent == ["/exit"]);
        }
        // The same keys never count twice.
        assert!(finish(&host, 1, 7, 0, 21).is_err());
    }
    Ok(())
}

/// The journal sees to this too. Here nobody gives it up on the way there.
#[cfg(test)]
#[test]
fn only_the_first_of_two_answers_reaches_the_agent() -> Result<()> {
    use crate::cli::scripted::{Cli, Mode};

    let root = tempfile::tempdir()?;
    let (host, _program) = host_with(root.path(), Cli::new(Mode::Working))?;
    let ask = serde_json::json!({"questions": [
        {"question": "Which one?", "options": [{"label": "First"}]}]});
    let request = host.cli[&7].asks_for("AskUserQuestion", ask);
    let host = Mutex::new(host);
    let answers = |words: &str| answer(&host, 7, request, &[("0".into(), words.into())]);
    let (first, second) = std::thread::scope(|scope| {
        let other = scope.spawn(|| answers("First").is_ok());
        (answers("Another").is_ok(), other.join().unwrap())
    });
    assert!(first != second, "{first} {second}");
    assert!(answers("Again").is_err());
    Ok(())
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
            let error = saving.join().unwrap().expect_err("refuse a stale draft");
            assert!(error.to_string().contains(expected), "{error}");
            Ok(())
        })?;
    }
    Ok(())
}
