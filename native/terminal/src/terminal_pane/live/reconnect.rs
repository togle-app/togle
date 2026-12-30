//! Reopen a local pane by reading its original program. A disconnected
//! writer and its queued input never move to the replacement connection.
use super::{Action, Client, Duration, Instant, Live, Reply, Session, after, egui};
use anyhow::{Result, bail, ensure};
use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use togle_session::Provider;

const FIRST: Duration = Duration::from_millis(150);
const MAX: Duration = Duration::from_secs(5);

/// A conversation can continue under the same session number with a new
/// process. A shell can belong to a different project. Labels can change.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Program {
    session: u64,
    pid: u32,
    folder: PathBuf,
    parent: Option<u64>,
    agent: Option<(Provider, String)>,
    program: Option<String>,
    sign_in: bool,
    /// An account agent, which only the list of account agents has.
    account: bool,
}

impl Program {
    pub(super) fn of(row: &Session) -> Self {
        Self {
            session: row.id,
            pid: row.pid,
            folder: row.folder.clone(),
            parent: row.parent,
            agent: row.cli.as_ref().map(|cli| (cli.provider, cli.id.clone())),
            program: row.program.as_ref().map(|program| program.id.clone()),
            sign_in: row.sign_in,
            account: row.account_agent,
        }
    }

    fn open(&self, endpoint: &Path, read: Action) -> Result<Opened> {
        let mut client = Client::connect(endpoint)?;
        let ask = match self.account {
            true => Action::AccountAgents,
            false => Action::List,
        };
        let rows = match client.call(ask)? {
            Reply::Sessions(rows) => rows,
            Reply::AccountAgents(rows) => rows.into_iter().map(|row| row.session).collect(),
            Reply::Error(error) => bail!("{error}"),
            _ => bail!("Could not check this terminal. Open it from Sessions."),
        };
        let row = rows.iter().find(|row| row.id == self.session);
        ensure!(
            row.is_some_and(|row| Self::of(row) == *self && !row.elsewhere()),
            "The terminal changed. Open the current session."
        );
        let picture = client.call(read)?;
        match &picture {
            Reply::Error(error) if super::watch::late(error) => {
                Err(io::Error::new(io::ErrorKind::TimedOut, error.clone()).into())
            }
            Reply::Error(error) => bail!("{error}"),
            _ => Ok((client, Box::new(picture))),
        }
    }
}

type Opened = (Client, Box<Reply>);

pub(super) struct Retry {
    at: Instant,
    delay: Duration,
    waiting: Option<Receiver<Result<Opened>>>,
}

fn transient(error: &anyhow::Error) -> bool {
    match error.downcast_ref::<io::Error>() {
        Some(error) => connection_lost(error),
        None => host_changing(&error.to_string()),
    }
}

// The socket can still answer while the host changes over. Both local
// and paired panes can see these replies before the socket goes away.
pub(crate) fn host_changing(message: &str) -> bool {
    matches!(
        message,
        "Host is stopping"
            | "The native host is restarting"
            | "Togle is checking an update. Try again in a moment."
    )
}

pub(crate) fn connection_lost(error: &io::Error) -> bool {
    use io::ErrorKind::*;
    matches!(
        error.kind(),
        BrokenPipe
            | ConnectionAborted
            | ConnectionRefused
            | ConnectionReset
            | Interrupted
            | NotConnected
            | NotFound
            | TimedOut
            | UnexpectedEof
            | WouldBlock
    )
}

impl Retry {
    fn new(delay: Duration) -> Self {
        Self {
            at: Instant::now() + delay,
            delay,
            waiting: None,
        }
    }

    fn poll(
        &mut self,
        ctx: &egui::Context,
        endpoint: &Path,
        program: &Program,
        read: Action,
    ) -> Result<Option<Opened>> {
        if let Some(waiting) = &self.waiting {
            let result = match waiting.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => bail!("Could not reconnect to the terminal."),
            };
            match result {
                Ok(opened) => return Ok(Some(opened)),
                Err(error) if transient(&error) => {
                    *self = Self::new((self.delay * 2).clamp(FIRST, MAX));
                }
                Err(error) => return Err(error),
            }
        }
        if let Some(left) = self.at.checked_duration_since(Instant::now()) {
            after(ctx, left);
            return Ok(None);
        }
        // The host may be busy or starting up. Never wait on the UI thread.
        let endpoint = endpoint.to_owned();
        let program = program.clone();
        let wake = ctx.clone();
        let (send, answer) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("terminal-reconnect".into())
            .spawn(move || {
                if send.send(program.open(&endpoint, read)).is_ok() {
                    wake.request_repaint();
                }
            })?;
        self.waiting = Some(answer);
        Ok(None)
    }
}

impl Live {
    fn disconnect(&mut self) {
        self.pause_screen();
        self.lose_order();
        self.client.disconnect();
        self.input = None;
        self.typed = None;
        self.outbox.clear();
        self.retry = None;
    }

    pub(in crate::terminal_pane) fn lost(&mut self, error: &anyhow::Error) -> bool {
        self.disconnect();
        if self.ended || !transient(error) {
            return false;
        }
        self.retry = Some(Retry::new(FIRST));
        true
    }

    pub(in crate::terminal_pane) fn reconnect(&mut self) {
        if self.checking() {
            return;
        }
        self.disconnect();
        self.retry = Some(Retry::new(Duration::ZERO));
    }

    pub(in crate::terminal_pane) fn recovering(&self) -> bool {
        self.retry.is_some()
    }

    pub(in crate::terminal_pane) fn checking(&self) -> bool {
        self.retry
            .as_ref()
            .is_some_and(|retry| retry.waiting.is_some())
    }

    pub(in crate::terminal_pane) fn recovered(&mut self, ctx: &egui::Context) -> Result<bool> {
        let Some(retry) = &mut self.retry else {
            return Ok(false);
        };
        let read = if self.host_screen {
            Action::Screen {
                session: self.session,
                revision: None,
                history_rows: self.history_rows,
                packed: true,
                drawing: None,
                grid: None,
            }
        } else {
            // A compatibility terminal already has every byte before output.
            Action::Read {
                session: self.session,
                after: self.output,
            }
        };
        let (client, reply) = match retry.poll(ctx, &self.endpoint, &self.original, read) {
            Ok(None) => return Ok(false),
            Ok(Some(opened)) => opened,
            Err(error) => {
                self.retry = None;
                return Err(error);
            }
        };
        self.retry = None;
        self.client = client.into();
        self.revision = None;
        self.retry_after = None;
        self.resize_retry = None;
        self.grid = None;
        self.shown = None;
        self.fallback = Some(reply);
        Ok(true)
    }
}
