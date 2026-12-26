//! The host can be waiting for a disk read or another client. A slow chat
//! snapshot should never hold up typing, scrolling or resizing the window.
use super::{Action, Chat, Client, Reply, Session};
use eframe::egui::Context;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_session::{Outside, Provider};

#[cfg(test)]
mod tests;

const INTERVAL: Duration = Duration::from_millis(180);
const IDLE: Duration = Duration::from_secs(15);
pub(super) const FAILED: &str = "Could not read the conversation. Reopen the window to reconnect.";

#[derive(Debug, PartialEq, Eq)]
struct Source {
    endpoint: PathBuf,
    generation: u64,
    session: u64,
    pid: u32,
    ended: bool,
    outside: Option<Outside>,
    profile: Option<(Provider, String)>,
}

impl Source {
    fn new(endpoint: &Path, generation: u64, session: &Session) -> Self {
        Self {
            endpoint: endpoint.to_owned(),
            generation,
            session: session.id,
            pid: session.pid,
            ended: session.ended,
            outside: session.outside,
            profile: session
                .cli
                .as_ref()
                .map(|cli| (cli.provider, cli.id.clone()))
                .or_else(|| {
                    session
                        .codex_profile
                        .clone()
                        .map(|id| (Provider::Codex, id))
                }),
        }
    }
}

type Snapshot = Result<Chat, ()>;

// Only compare what is visible over the terminal. Opening the conversation
// always asks for its full up-to-date history, including edits to old rows.
fn terminal_state(chat: &Chat) -> Option<Vec<u8>> {
    serde_json::to_vec(&(
        chat.ready,
        chat.working,
        chat.disconnected,
        chat.can_resume,
        &chat.progress,
        &chat.pending,
        &chat.notice,
        chat.draft.version,
        &chat.usage,
        &chat.yolo,
        chat.can_interrupt,
        &chat.asks,
        chat.messages.last().map(|row| &row.id),
    ))
    .ok()
}

// The UI asks for a single conversation snapshot or for the next change
// above a visible terminal. Never write a draft or act on a prompt here.
struct Worker {
    start: SyncSender<()>,
    done: Receiver<(Instant, Snapshot)>,
}

impl Worker {
    fn start(ctx: &Context, source: &Source, terminal: bool) -> Option<Self> {
        let (start, requests) = sync_channel(1);
        let (results, done) = sync_channel(1);
        let endpoint = source.endpoint.clone();
        let session = source.session;
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("togle-chat".into())
            .spawn(move || {
                let mut client = None;
                let mut steady = crate::launcher::steady::Working::default();
                read(
                    terminal,
                    requests,
                    || {
                        if client.is_none() {
                            client = Client::connect(&endpoint).ok();
                        }
                        match client
                            .as_mut()
                            .map(|c| c.call(Action::CodexChat { session }))
                        {
                            Some(Ok(Reply::Chat(mut view))) => {
                                // The read connection has completed a handshake.
                                // The control connection on a quiet terminal may
                                // not have issued its first request yet.
                                if terminal
                                    && client
                                        .as_ref()
                                        .is_some_and(|client| !client.knows_agent_states())
                                {
                                    steady.settle(&mut view, Instant::now());
                                }
                                Ok(view)
                            }
                            _ => {
                                client = None;
                                Err(())
                            }
                        }
                    },
                    |result| {
                        if results.send((Instant::now(), result)).is_err() {
                            return false;
                        }
                        wake.request_repaint_after(Duration::from_millis(1));
                        true
                    },
                );
            })
            .ok()?;
        Some(Self { start, done })
    }
}

fn read(
    terminal: bool,
    requests: Receiver<()>,
    mut snapshot: impl FnMut() -> Snapshot,
    mut deliver: impl FnMut(Snapshot) -> bool,
) {
    let mut previous = None;
    let mut first = true;
    while requests.recv_timeout(IDLE).is_ok() {
        loop {
            if terminal
                && !first
                && !matches!(
                    requests.recv_timeout(INTERVAL),
                    Err(RecvTimeoutError::Timeout)
                )
            {
                // Changing session or hiding the terminal drops the sender.
                return;
            }
            first = false;
            let result = snapshot();
            if terminal {
                let state = result.as_ref().ok().and_then(terminal_state);
                if state.is_some() && state == previous {
                    continue;
                }
                previous = state;
            }
            if !deliver(result) {
                return;
            }
            break;
        }
    }
}

#[derive(Default)]
pub(crate) struct Reader {
    source: Option<Source>,
    worker: Option<Worker>,
    terminal: bool,
    updated: Option<Instant>,
    /// The local draft's version when the only outstanding read began.
    waiting: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Same,
    Reconnected,
    Different,
}

impl Reader {
    pub fn pause(&mut self) {
        self.worker = None;
        self.waiting = None;
        self.updated = None;
    }

    pub fn terminal(&mut self, visible: bool) {
        if self.terminal != visible {
            self.pause();
            self.terminal = visible;
        }
    }

    pub fn select(&mut self, endpoint: &Path, generation: u64, session: &Session) -> Change {
        let next = Source::new(endpoint, generation, session);
        let change = match &self.source {
            Some(previous) if previous == &next => return Change::Same,
            Some(previous)
                if previous.endpoint != next.endpoint
                    || previous.session != next.session
                    || previous.profile != next.profile =>
            {
                Change::Different
            }
            Some(_) => Change::Reconnected,
            None => Change::Same,
        };
        // Dropping both ends owned by this panel discards late results. The
        // old worker exits on its own, even if it was in the middle of a read.
        *self = Self {
            source: Some(next),
            ..Self::default()
        };
        change
    }

    /// After an action, drain any earlier read without ever displaying it.
    pub fn invalidate(&mut self) {
        if self.terminal {
            self.pause();
        }
        self.updated = None;
    }

    fn receive(&mut self, draft: u64) -> Option<Snapshot> {
        let requested = self.waiting?;
        let response = self.worker.as_ref()?.done.try_recv();
        let (completed, snapshot) = match response {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                (Instant::now(), Err(()))
            }
        };
        self.waiting = None;
        // A tab can remain hidden after a result arrived. Never bring old
        // controls or a draft that was already edited back into view.
        if self.updated.is_none() || completed.elapsed() > INTERVAL * 2 {
            self.invalidate();
            return None;
        }
        if requested != draft
            && snapshot
                .as_ref()
                .is_ok_and(|view| view.draft.version != draft)
        {
            return None;
        }
        Some(snapshot)
    }

    pub fn poll(&mut self, ctx: &Context, draft: u64) -> Option<Snapshot> {
        let result = self.receive(draft);
        if !self.terminal {
            let left = self.updated.map_or(Duration::ZERO, |time| {
                INTERVAL.saturating_sub(time.elapsed())
            });
            let delay = if left.is_zero() { INTERVAL } else { left };
            let allowance =
                ctx.input(|i| Duration::try_from_secs_f32(i.predicted_dt).unwrap_or_default());
            ctx.request_repaint_after(delay.saturating_add(allowance));
            if !left.is_zero() {
                return result;
            }
        }
        if self.waiting.is_some() {
            return result;
        }
        self.updated = Some(Instant::now());
        // A panel hidden for a while may need a fresh worker and connection.
        if !self
            .worker
            .as_ref()
            .is_some_and(|io| io.start.try_send(()).is_ok())
        {
            self.worker = Worker::start(ctx, self.source.as_ref()?, self.terminal);
            if !self
                .worker
                .as_ref()
                .is_some_and(|io| io.start.try_send(()).is_ok())
            {
                ctx.request_repaint_after(INTERVAL);
                return Some(Err(()));
            }
        }
        self.waiting = Some(draft);
        result
    }
}
