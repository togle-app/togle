//! Slow, read-only sidebar queries share one connection. Keyboard input,
//! device tickets and commands stay on their original connections.
use eframe::egui::{Context, Id};
use std::{
    io,
    path::Path,
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_session::{Action, Reply};

#[derive(Clone, Copy)]
pub(crate) enum Query {
    Sessions,
    AgentGroups(Option<u64>),
    Tasks,
    Devices,
    Attention,
}

impl Query {
    fn action(self) -> Action {
        match self {
            Self::Sessions => Action::List,
            Self::AgentGroups(known) => Action::AgentGroups { known },
            Self::Tasks => Action::Tasks,
            Self::Devices => Action::DeviceSetup,
            Self::Attention => Action::Attention,
        }
    }
}

struct Request {
    query: Query,
    ctx: Context,
    answer: SyncSender<Reply>,
}

fn reader(ctx: &Context, endpoint: &Path) -> Option<SyncSender<Request>> {
    let id = Id::new(("terminal-sidebar", endpoint));
    if let Some(sender) = ctx.data(|data| data.get_temp(id)) {
        return Some(sender);
    }
    let (sender, requests) = sync_channel::<Request>(5);
    let path = endpoint.to_owned();
    std::thread::Builder::new()
        .name("terminal-sidebar".into())
        .spawn(move || {
            let mut connection = None;
            loop {
                // Keep one connection for a burst of queries. Give the slot
                // back before the next periodic refresh or if the UI is idle.
                let request = match requests.recv_timeout(Duration::from_millis(600)) {
                    Ok(request) => request,
                    Err(RecvTimeoutError::Timeout) => {
                        connection = None;
                        let Ok(request) = requests.recv() else { break };
                        request
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                if connection.is_none() {
                    connection = Client::connect(&path).ok();
                }
                let reply = connection
                    .as_mut()
                    .and_then(|client| client.call(request.query.action()).ok());
                if let Some(reply) = reply {
                    let _ = request.answer.send(reply);
                } else {
                    connection = None;
                }
                drop(request.answer);
                request.ctx.request_repaint_after(Duration::from_millis(1));
            }
        })
        .ok()?;
    ctx.data_mut(|data| data.insert_temp(id, sender.clone()));
    Some(sender)
}

type Version = (u64, Instant);

#[derive(Default)]
pub(crate) struct Pending {
    read: Option<(Version, Receiver<Reply>)>,
    missed: Option<(Version, Instant, Instant)>,
}

impl Pending {
    pub(crate) fn cancel(&mut self) {
        self.read = None;
        self.missed = None;
    }

    pub(crate) fn stale(&self) -> bool {
        self.missed
            .is_some_and(|(_, since, _)| since.elapsed() >= Duration::from_secs(1))
    }

    fn retry_in(&mut self, version: Version, now: Instant) -> Option<Duration> {
        if let Some((old, _, retry)) = self.missed {
            if old == version {
                return retry.checked_duration_since(now);
            }
            self.missed = None;
        }
        None
    }

    fn failed(&mut self, version: Version, now: Instant) -> Duration {
        let since = self
            .missed
            .filter(|(old, _, _)| *old == version)
            .map_or(now, |(_, at, _)| at);
        let delay = if now.duration_since(since) < Duration::from_secs(1) {
            Duration::from_millis(250)
        } else {
            Duration::from_secs(1)
        };
        self.missed = Some((version, since, now + delay));
        delay
    }

    /// At most one outstanding read for this list. An explicit refresh or
    /// host change wins even if an old answer arrives in the same frame.
    pub(crate) fn poll(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        last: Instant,
        query: Query,
    ) -> Option<io::Result<Reply>> {
        let version = (client.generation(), last);
        let now = Instant::now();
        if let Some(delay) = self.retry_in(version, now) {
            ctx.request_repaint_after(delay);
            return None;
        }
        let reply = self.receive(version, || {
            let (answer, replies) = sync_channel(1);
            reader(ctx, client.endpoint())?
                .try_send(Request {
                    query,
                    ctx: ctx.clone(),
                    answer,
                })
                .ok()?;
            Some(replies)
        })?;
        if let Some(reply) = reply {
            self.missed = None;
            Some(Ok(reply))
        } else {
            // Keep the lists intact while the host cannot admit a
            // reader. Never issue their potentially slow queries in a frame.
            ctx.request_repaint_after(self.failed(version, now));
            None
        }
    }

    fn receive(
        &mut self,
        version: Version,
        start: impl FnOnce() -> Option<Receiver<Reply>>,
    ) -> Option<Option<Reply>> {
        if let Some((current, replies)) = &self.read
            && *current == version
        {
            let ready = match replies.try_recv() {
                Ok(reply) => Some(reply),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => None,
            };
            self.read = None;
            return Some(ready);
        }
        self.read = start().map(|replies| (version, replies));
        self.read.is_none().then_some(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_list_never_blocks_or_queues_another_read_per_frame() {
        let mut list = Pending::default();
        let state = (3, Instant::now());
        let (tx, rx) = sync_channel(1);
        assert!(list.receive(state, || Some(rx)).is_none());
        for _ in 0..240 {
            assert!(list.receive(state, || panic!("duplicate read")).is_none());
        }
        tx.send(Reply::Ok).unwrap();
        assert!(matches!(
            list.receive(state, || unreachable!()),
            Some(Some(Reply::Ok))
        ));
    }

    #[test]
    fn host_changes_and_explicit_refreshes_discard_pending_answers() {
        let mut list = Pending::default();
        let at = Instant::now();
        for version in [(2, at), (3, at), (3, at + Duration::from_secs(1))] {
            let (tx, rx) = sync_channel(1);
            tx.send(Reply::Ok).unwrap();
            assert!(list.receive(version, || Some(rx)).is_none());
        }
        list.cancel();
        assert!(matches!(list.receive((3, at), || None), Some(None)));
        let (_, rx) = sync_channel(1);
        assert!(list.receive((3, at), || Some(rx)).is_none());
        assert!(matches!(
            list.receive((3, at), || unreachable!()),
            Some(None)
        ));
    }

    #[test]
    fn refused_reader_backs_off_without_losing_the_last_list_version() {
        let mut list = Pending::default();
        let now = Instant::now();
        let state = (3, now);
        let first = list.failed(state, now);
        assert_eq!(list.retry_in(state, now), Some(first));
        let later = now + Duration::from_secs(2);
        assert!(list.retry_in(state, later).is_none());
        assert!(list.failed(state, later) > first);
        assert!(list.retry_in((4, now), later).is_none());
        assert!(list.missed.is_none());
    }
}
