//! Lend the pane's connection to one worker. The original connection owns
//! the keyboard lease. A second client must never replay ambiguous input.
use super::{Action, Client, Duration, Instant, Reply, egui, writes::Writes};
use crate::parting::Open;
use anyhow::{Result, anyhow, bail};
use std::{
    io,
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread,
};

type Job = Box<dyn FnOnce() + Send>;

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "Terminal worker stopped")
}

pub(super) enum Done {
    /// What the host said to an order, and the input that is left after it.
    Ordered(Result<Option<PathBuf>>, Option<u64>),
    Denied(anyhow::Error),
    Input(Result<(u64, Option<String>)>),
    Read(u64, io::Result<Box<Reply>>),
}

pub(crate) struct Connection {
    client: Option<Client>,
    work: Worker<(Client, Done)>,
    pub(super) sending: usize,
}

#[derive(Default)]
struct Worker<T> {
    queue: Option<SyncSender<Job>>,
    answer: Option<Receiver<T>>,
}

impl<T: Send + 'static> Worker<T> {
    fn start(
        &mut self,
        ctx: &egui::Context,
        run: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<()> {
        debug_assert!(self.answer.is_none());
        if self.queue.is_none() {
            let (queue, jobs) = mpsc::sync_channel::<Job>(1);
            thread::Builder::new()
                .name("terminal-input".into())
                .spawn(move || {
                    for job in jobs {
                        job();
                    }
                })?;
            self.queue = Some(queue);
        }
        let (send, answer) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        self.queue
            .as_ref()
            .unwrap()
            .try_send(Box::new(move || {
                if send.send(run()).is_ok() {
                    ctx.request_repaint_after(Duration::from_millis(1));
                }
            }))
            .map_err(|_| stopped())?;
        self.answer = Some(answer);
        Ok(())
    }

    /// Waits as long as `left` for what the worker has done.
    fn poll(&mut self, left: Duration) -> io::Result<Option<T>> {
        let Some(read) = self.answer.as_ref() else {
            return Ok(None);
        };
        let result = match read.recv_timeout(left) {
            Ok(done) => Ok(Some(done)),
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(stopped()),
        };
        self.answer = None;
        result
    }
}

impl From<Client> for Connection {
    fn from(client: Client) -> Self {
        Self {
            client: Some(client),
            work: Worker {
                queue: None,
                answer: None,
            },
            sending: 0,
        }
    }
}

impl Connection {
    pub(crate) fn idle(&mut self) -> io::Result<&mut Client> {
        self.client
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::WouldBlock, "The terminal is still busy."))
    }
    pub(crate) fn call(&mut self, action: Action) -> io::Result<Reply> {
        self.idle()?.call(action)
    }
    pub(crate) fn supports_hand_back(&self) -> bool {
        self.client.as_ref().is_some_and(Client::supports_hand_back)
    }
    /// The host tells what a shell printed. False while a worker has the
    /// connection.
    pub(crate) fn supports_shell_output(&self) -> bool {
        let client = self.client.as_ref();
        client.is_some_and(Client::supports_shell_output)
    }
    pub(super) fn reading(&self) -> bool {
        self.busy() && self.sending == 0
    }

    pub(super) fn busy(&self) -> bool {
        self.work.answer.is_some()
    }

    pub(super) fn start(
        &mut self,
        ctx: &egui::Context,
        bytes: usize,
        job: impl FnOnce(&mut Client) -> Done + Send + 'static,
    ) -> io::Result<()> {
        let mut client = self.client.take().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotConnected, "The terminal is disconnected.")
        })?;
        self.work.start(ctx, move || {
            let done = job(&mut client);
            (client, done)
        })?;
        self.sending = bytes;
        Ok(())
    }

    pub(super) fn poll(&mut self, left: Duration) -> io::Result<Option<Done>> {
        let Some((client, done)) = self.work.poll(left)? else {
            if !self.busy() && self.client.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::NotConnected,
                    "The terminal connection stopped. Reconnect to continue.",
                ));
            }
            return Ok(None);
        };
        self.client = Some(client);
        self.sending = 0;
        Ok(Some(done))
    }

    pub(super) fn abandon(&mut self) {
        self.work.answer = None;
        self.sending = 0;
    }

    pub(super) fn disconnect(&mut self) {
        // Closing this connection lets the host give back the keyboard,
        // even when the last acknowledgement was lost.
        self.abandon();
        self.client = None;
        self.work.queue = None;
    }
}

/// What someone asks of the program in a pane. Only the connection that types
/// there may do it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    /// The agent with this process finishes by itself.
    Finish(u32),
    Stop,
    /// Someone goes on with the agent in a terminal of their own.
    HandBack(u32),
    /// The words of the task go into the terminal.
    Type,
}

impl Order {
    pub(crate) fn says(self) -> &'static str {
        match self {
            Self::Finish(_) => "Asking the agent to finish…",
            Self::Stop => "Stopping…",
            Self::HandBack(_) => "Handing over the terminal…",
            Self::Type => "Typing your words in…",
        }
    }

    /// Why it can't go out before the last keys are through.
    pub(super) fn waits_for_keys(self) -> &'static str {
        match self {
            Self::Finish(_) => "Wait for the paste to finish before ending the agent.",
            Self::HandBack(_) => "Wait for the paste to finish before handing back the terminal.",
            Self::Stop | Self::Type => "The terminal is busy. Try again in a moment.",
        }
    }

    pub(super) fn unconfirmed(self) -> &'static str {
        match self {
            Self::Finish(_) | Self::Stop => {
                "Togle did not confirm the end. Check the terminal before trying again."
            }
            Self::HandBack(_) => {
                "Togle did not confirm the handover. Check the terminal before trying again."
            }
            Self::Type => {
                "Togle did not confirm the words. Check the terminal before typing them again."
            }
        }
    }
}

/// Carries out an order once. To end a program, a pane without the input takes
/// it for as long as that needs.
pub(super) fn carry_out(
    client: &mut Client,
    session: u64,
    pid: Option<u32>,
    mut input: Option<u64>,
    order: Order,
) -> Done {
    let _open = Open::new();
    let borrows = input.is_none() && matches!(order, Order::Finish(_) | Order::Stop);
    if borrows {
        match crate::pane_input::acquire(client, session, pid) {
            Ok(next) => input = Some(next),
            Err(error) => return Done::Ordered(Err(error), None),
        }
    }
    let action = match order {
        Order::Finish(pid) => Action::FinishAgent {
            session,
            pid,
            sequence: input.unwrap_or_default(),
        },
        Order::Stop => Action::Stop { session },
        Order::HandBack(pid) => Action::HandBackAgent { session, pid },
        Order::Type => Action::TypeAgentTask { session },
    };
    let reply = client.call(action);
    // The input goes with the connection that had it.
    let lost = reply.is_err();
    let result = match (order, reply) {
        (Order::Finish(_), Ok(Reply::Queued)) => {
            input = input.map(|next| next + 1);
            Ok(None)
        }
        (Order::Stop | Order::Type, Ok(Reply::Ok)) => Ok(None),
        (Order::HandBack(_), Ok(Reply::AttachProgram(program))) => {
            input = None;
            Ok(Some(program))
        }
        (_, Ok(Reply::Error(error))) => Err(anyhow!("{error}")),
        _ => Err(anyhow!("{}", order.unconfirmed())),
    };
    let gone = order == Order::Stop && result.is_ok();
    if borrows && !gone && !lost {
        let _ = client.call(Action::Release { session });
        input = None;
    }
    if lost {
        input = None;
    }
    Done::Ordered(result, input)
}

pub(super) fn write(
    client: &mut Client,
    session: u64,
    pid: Option<u32>,
    input: Option<u64>,
    batch: Writes,
) -> Done {
    let sequence = match input {
        Some(next) => next,
        None => match crate::pane_input::acquire(client, session, pid) {
            Ok(next) => next,
            Err(error) => return Done::Denied(error),
        },
    };
    let result = deliver(batch, sequence, |sequence, bytes| {
        client.call(Action::Input {
            session,
            sequence,
            bytes: bytes.to_vec(),
        })
    });
    // A broken socket already gave up its lease. A release now would
    // silently open a new, unverified connection.
    if result.as_ref().is_err_and(|error| !error.is::<io::Error>()) {
        let _ = client.call(Action::Release { session });
    }
    Done::Input(result)
}

fn deliver(
    mut batch: Writes,
    first: u64,
    mut send: impl FnMut(u64, &[u8]) -> io::Result<Reply>,
) -> Result<(u64, Option<String>)> {
    let mut next = Some(first);
    let mut progress = Instant::now();
    let mut note = None;
    while !batch.is_empty() {
        let before = next;
        note = batch.flush(&mut next, &mut send)?.or(note);
        if before == next {
            // Only an explicit queue-full receipt leaves a packet pending.
            if progress.elapsed() >= Duration::from_secs(5) {
                bail!("The terminal input queue stayed full. Check the last paste.");
            }
            thread::sleep(Duration::from_millis(4));
        } else {
            progress = Instant::now();
        }
    }
    Ok((
        next.expect("successful writes advance the input sequence"),
        note,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_worker_returns_a_reconnect_error_instead_of_hanging() {
        let (tx, answer) = mpsc::sync_channel(1);
        let mut connection = Connection {
            client: None,
            work: Worker {
                queue: None,
                answer: Some(answer),
            },
            sending: 0,
        };
        assert!(connection.reading());
        drop(tx);
        assert!(connection.poll(Duration::ZERO).is_err());
        assert!(!connection.busy());
        assert!(connection.poll(Duration::ZERO).is_err());
    }

    #[test]
    fn stalled_acknowledgement_does_not_block_poll_or_replay() {
        let mut work = Worker::default();
        let (unlock, hold) = mpsc::channel();
        let (entered, started) = mpsc::channel();
        work.start(&egui::Context::default(), move || {
            let mut batch = Writes::default();
            batch.append("first").unwrap();
            let mut attempts = 0;
            let result = deliver(batch, 9, |id, bytes| {
                assert_eq!((id, bytes), (9, b"first".as_slice()));
                attempts += 1;
                assert_eq!(attempts, 1);
                entered.send(()).unwrap();
                hold.recv_timeout(Duration::from_secs(5)).unwrap();
                Err(io::Error::other("lost receipt"))
            });
            (attempts, result.is_err())
        })
        .unwrap();
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(work.poll(Duration::ZERO).unwrap().is_none());
        unlock.send(()).unwrap();
        assert_eq!(
            work.answer
                .as_ref()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            (1, true)
        );
    }

    #[test]
    fn only_rejected_packets_retry_in_place_and_capacity_counts_inflight_bytes() {
        let mut batch = Writes::default();
        let paste = "x".repeat(super::super::super::PASTE);
        batch.append(&paste).unwrap();
        assert!(Writes::default().enqueue(&paste, batch.len()).is_err());
        let mut expected = 17;
        let mut full = true;
        let mut count = 0;
        let (next, notice) = deliver(batch, expected, |sequence, bytes| {
            assert_eq!(sequence, expected);
            if std::mem::take(&mut full) {
                return Ok(Reply::Error("Terminal input queue is full".into()));
            }
            expected += 1;
            count += bytes.len();
            Ok(if sequence == 17 {
                Reply::InputNotice("notice".into())
            } else {
                Reply::Queued
            })
        })
        .unwrap();
        assert_eq!(notice.as_deref(), Some("notice"));
        assert_eq!((next, count), (expected, paste.len()));
    }
}
