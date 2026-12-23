//! The host can be waiting for a disk read or another client. A slow chat
//! snapshot should never hold up typing, scrolling or resizing the window.
use super::{Action, Chat, Client, Reply, Session};
use eframe::egui::Context;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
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

// Only the UI asks for work. No timers run on the worker and it never writes
// a draft, acts on a prompt, or retries a failed request.
struct Worker {
    start: SyncSender<()>,
    done: Receiver<(Instant, Snapshot)>,
}

impl Worker {
    fn start(ctx: &Context, source: &Source) -> Option<Self> {
        let (start, requests) = sync_channel(1);
        let (results, done) = sync_channel(1);
        let endpoint = source.endpoint.clone();
        let session = source.session;
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("togle-chat".into())
            .spawn(move || {
                let mut client = None;
                while requests.recv_timeout(IDLE).is_ok() {
                    if client.is_none() {
                        client = Client::connect(&endpoint).ok();
                    }
                    let result = match client
                        .as_mut()
                        .map(|c| c.call(Action::CodexChat { session }))
                    {
                        Some(Ok(Reply::Chat(view))) => Ok(view),
                        _ => {
                            client = None;
                            Err(())
                        }
                    };
                    if results.send((Instant::now(), result)).is_err() {
                        break;
                    }
                    wake.request_repaint();
                }
            })
            .ok()?;
        Some(Self { start, done })
    }
}

#[derive(Default)]
pub(super) struct Reader {
    source: Option<Source>,
    worker: Option<Worker>,
    updated: Option<Instant>,
    /// The local draft's version when the only outstanding read began.
    waiting: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    Same,
    Reconnected,
    Different,
}

impl Reader {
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
        let left = self.updated.map_or(Duration::ZERO, |time| {
            INTERVAL.saturating_sub(time.elapsed())
        });
        if self.waiting.is_some() || !left.is_zero() {
            ctx.request_repaint_after(if left.is_zero() { INTERVAL } else { left });
            return result;
        }
        self.updated = Some(Instant::now());
        ctx.request_repaint_after(INTERVAL);
        // A panel hidden for a while may need a fresh worker and connection.
        if !self
            .worker
            .as_ref()
            .is_some_and(|io| io.start.try_send(()).is_ok())
        {
            self.worker = Worker::start(ctx, self.source.as_ref()?);
            if !self
                .worker
                .as_ref()
                .is_some_and(|io| io.start.try_send(()).is_ok())
            {
                return Some(Err(()));
            }
        }
        self.waiting = Some(draft);
        result
    }
}
