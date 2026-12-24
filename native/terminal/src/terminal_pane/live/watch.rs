//! Read-only screen updates. All panes on one host share one extra client.
//! The client that owns the keyboard stays on the UI thread. Each watch has
//! exactly one answer, so a slow or hidden window cannot collect a backlog.
use eframe::egui::{Context, Id};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Reply, Screen};

const ACTIVE: Duration = Duration::from_millis(8);
const QUIET: Duration = Duration::from_millis(40);
pub(super) const BURST: Duration = Duration::from_millis(180);
pub(super) const BACKOFF: Duration = Duration::from_secs(5);

pub(super) struct Watch {
    // Dropping the last reference cancels this exact request, including an
    // in-flight read that returns after a resize, a scroll or a reconnect.
    _alive: Arc<Context>,
    answer: Receiver<Option<Screen>>,
}

struct Request {
    alive: Weak<Context>,
    answer: SyncSender<Option<Screen>>,
    session: u64,
    revision: u64,
    history_rows: u32,
    next: Instant,
    active_until: Instant,
}

impl Watch {
    pub(super) fn start(
        ctx: &Context,
        endpoint: &Path,
        session: u64,
        revision: u64,
        history_rows: u32,
        active: bool,
    ) -> Option<Self> {
        let id = Id::new(("terminal-screen-reader", endpoint));
        let sender = ctx.data(|d| d.get_temp::<SyncSender<Request>>(id));
        let sender = match sender {
            Some(sender) => sender,
            None => {
                // Never connect to the host or start a thread under a UI lock.
                let endpoint = endpoint.to_owned();
                let (sender, requests) = mpsc::sync_channel(32);
                std::thread::Builder::new()
                    .name("terminal-screen-reader".into())
                    .spawn(move || read(endpoint, requests))
                    .ok()?;
                ctx.data_mut(|d| d.insert_temp(id, sender.clone()));
                sender
            }
        };
        let (watch, request) = Self::new(ctx, session, revision, history_rows, active);
        sender.try_send(request).ok()?;
        Some(watch)
    }

    fn new(
        ctx: &Context,
        session: u64,
        revision: u64,
        history_rows: u32,
        active: bool,
    ) -> (Self, Request) {
        let alive = Arc::new(ctx.clone());
        let (answer, receive) = mpsc::sync_channel(1);
        let now = Instant::now();
        let request = Request {
            alive: Arc::downgrade(&alive),
            answer,
            session,
            revision,
            history_rows,
            next: if active { now } else { now + QUIET },
            active_until: if active { now + BURST } else { now },
        };
        (
            Self {
                _alive: alive,
                answer: receive,
            },
            request,
        )
    }

    /// Empty until the revision changes or the process exits. A failed
    /// second connection falls back to the pane's original client.
    pub(super) fn update(&self) -> Result<Screen, TryRecvError> {
        self.answer.try_recv()?.ok_or(TryRecvError::Disconnected)
    }
}

impl Request {
    fn finish(&self, screen: Option<Screen>) {
        if let Some(ctx) = self.alive.upgrade()
            && self.answer.try_send(screen).is_ok()
        {
            // A nonzero delay asks egui for one pass. Its usual next-frame
            // allowance makes this immediate without a second idle redraw.
            ctx.request_repaint_after(Duration::from_millis(1));
        }
    }

    /// True while we are still waiting for a change.
    fn poll(&mut self, now: Instant, call: impl FnOnce(Action) -> Option<Reply>) -> bool {
        if self.alive.strong_count() == 0 {
            return false;
        }
        if now < self.next {
            return true;
        }
        let reply = call(Action::Screen {
            session: self.session,
            revision: Some(self.revision),
            history_rows: self.history_rows,
            packed: true,
        });
        match reply {
            Some(Reply::Screen(mut screen))
                if screen.revision != self.revision || screen.exit_code.is_some() =>
            {
                // Unpack once, here, before waking the window.
                let frame = screen.picture();
                self.finish(frame.ok().map(|frame| {
                    screen.frame = frame;
                    screen
                }));
                return false;
            }
            Some(Reply::Screen(_)) => {}
            Some(Reply::Error(message)) if message == "Ghostty renderer is busy" => {}
            _ => {
                self.finish(None);
                return false;
            }
        }
        self.next = now
            + if now < self.active_until {
                ACTIVE
            } else {
                QUIET
            };
        true
    }
}

fn read(endpoint: PathBuf, requests: Receiver<Request>) {
    let mut client = None;
    let mut current: Vec<Request> = Vec::new();
    loop {
        let next = current.iter().map(|request| request.next).min();
        let incoming = match next {
            Some(next) => requests.recv_timeout(next.saturating_duration_since(Instant::now())),
            None if client.is_some() => requests.recv_timeout(Duration::from_secs(2)),
            None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match incoming {
            Ok(request) => current.push(request),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) if current.is_empty() => {
                // Give the connection back when no terminal is visible.
                client = None;
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let mut lost = false;
        current.retain_mut(|request| {
            request.poll(Instant::now(), |action| {
                if lost {
                    return None;
                }
                if client.is_none() {
                    client = Client::connect(&endpoint).ok();
                }
                let reply = client.as_mut().and_then(|client| client.call(action).ok());
                lost = reply.is_none();
                reply
            })
        });
        if lost {
            // Verify every pane on its own connection after a host restart.
            // Do not silently reuse an old session on a new connection.
            client = None;
            for request in current.drain(..).chain(requests.try_iter()) {
                request.finish(None);
            }
        }
    }
}

#[cfg(test)]
mod tests;
