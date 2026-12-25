//! Lend the pane's connection to one worker. The original connection owns
//! the keyboard lease. A second client must never replay ambiguous input.
use super::{Action, Client, Duration, Instant, Reply, egui, writes::Writes};
use anyhow::{Result, bail};
use std::{
    io,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
};

type Job = Box<dyn FnOnce() + Send>;
pub(super) enum Done {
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
            .map_err(|_| io::Error::other("Terminal worker stopped"))?;
        self.answer = Some(answer);
        Ok(())
    }

    fn poll(&mut self) -> io::Result<Option<T>> {
        let Some(read) = self.answer.as_ref() else {
            return Ok(None);
        };
        let result = match read.try_recv() {
            Ok(done) => Ok(Some(done)),
            Err(TryRecvError::Empty) => return Ok(None),
            Err(TryRecvError::Disconnected) => Err(io::Error::other("Terminal worker stopped")),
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
        let mut client = self
            .client
            .take()
            .ok_or_else(|| io::Error::other("The terminal is disconnected."))?;
        self.work.start(ctx, move || {
            let done = job(&mut client);
            (client, done)
        })?;
        self.sending = bytes;
        Ok(())
    }

    pub(super) fn poll(&mut self) -> io::Result<Option<Done>> {
        let Some((client, done)) = self.work.poll()? else {
            if !self.busy() && self.client.is_none() {
                return Err(io::Error::other(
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
    if result.is_err() {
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
        assert!(connection.poll().is_err());
        assert!(!connection.busy());
        assert!(connection.poll().is_err());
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
        assert!(work.poll().unwrap().is_none());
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
