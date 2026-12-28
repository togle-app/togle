//! Slow queries of the window run beside the drawing thread. The lists of the
//! sidebar and the questions for other computers share one connection.
//! Keyboard input stays on its original connection, an errand gets one of its
//! own, and a page keeps a line for questions that the host answers in parts.
use crate::parting::Open;
use eframe::egui::Context;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{
            Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError, channel, sync_channel,
        },
    },
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::lend::{self, lock};
use togle_session::{Action, Reply, Task, TaskChanges, TaskMark, account_plan::PlanRequest};

#[derive(Clone, Copy)]
pub(crate) enum Query {
    Sessions,
    AgentGroups(Option<u64>),
    Devices,
    PairingDevices,
    Attention,
    Tasks,
    Jobs,
    Goals,
    /// The Geni sessions of this computer.
    Leads,
    /// The Togle account and what it includes.
    Account(PlanRequest),
}

impl Query {
    fn action(self) -> Action {
        match self {
            Self::Sessions => Action::List,
            Self::AgentGroups(known) => Action::AgentGroups { known },
            Self::Devices => Action::DeviceSetup,
            Self::PairingDevices => Action::PairingDevices,
            Self::Attention => Action::Attention,
            Self::Tasks => Action::Tasks,
            Self::Jobs => Action::ScheduledJobs,
            Self::Goals => Action::Plans {
                command: togle_session::plans::Command::List,
            },
            Self::Leads => Action::GeniSessions {
                request: togle_session::team::Request::List,
            },
            Self::Account(request) => Action::AccountPlan { request },
        }
    }
}

struct Request {
    actions: Vec<Action>,
    ctx: Context,
    answer: SyncSender<Vec<Reply>>,
}

enum Job {
    Read(Request),
    /// Another computer answers this in its own time. A ticket of the host
    /// belongs to the connection that asked, so this thread also collects it.
    /// A change goes out also when its page closes.
    Ask(u64, Box<Action>, Option<Open>),
    /// A short question that a page asks again and again.
    Look(Box<Action>, SyncSender<io::Result<Reply>>),
}

/// How often the thread looks for the answer of another computer.
const LOOK: Duration = Duration::from_millis(100);
const SILENT: &str = "Togle did not answer.";
/// How long an answer waits for the page that asked for it.
const KEPT: Duration = Duration::from_secs(60);
/// The tickets of this thread start here. A host never counts that far.
const FIRST: u64 = 1 << 63;

struct Asked {
    at: Instant,
    /// The thread took it out of its queue.
    out: bool,
    answer: Option<io::Result<Reply>>,
}

impl Asked {
    fn new(out: bool) -> Self {
        Self {
            at: Instant::now(),
            out,
            answer: None,
        }
    }
}

fn next_ticket() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(FIRST);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The window owns its worker. A ticket never crosses a reconnect, even
/// if another host starts listening on the same socket.
#[derive(Default)]
pub(crate) struct Window(Option<Arc<Reader>>);

thread_local! {
    static CURRENT: RefCell<Weak<Reader>> = const { RefCell::new(Weak::new()) };
}

impl Window {
    pub(crate) fn prepare(&mut self, ctx: &Context, client: &Client) {
        if self.0.as_ref().is_none_or(|reader| !reader.serves(client)) {
            self.0 = Reader::new(ctx, client);
        }
        CURRENT.with(|current| {
            *current.borrow_mut() = self.0.as_ref().map(Arc::downgrade).unwrap_or_default();
        });
    }
}

struct Reader {
    ctx: Context,
    endpoint: PathBuf,
    generation: u64,
    jobs: SyncSender<Job>,
    asked: Arc<Mutex<BTreeMap<u64, Asked>>>,
}

impl Reader {
    fn serves(&self, client: &Client) -> bool {
        self.endpoint == client.endpoint() && self.generation == client.generation()
    }

    fn of(client: &Client) -> Option<Arc<Self>> {
        CURRENT
            .with(|current| current.borrow().upgrade())
            .filter(|reader| reader.serves(client))
    }

    fn new(ctx: &Context, client: &Client) -> Option<Arc<Self>> {
        let (jobs, queue) = sync_channel(64);
        let reader = Arc::new(Self {
            ctx: ctx.clone(),
            endpoint: client.endpoint().to_owned(),
            generation: client.generation(),
            jobs,
            asked: Arc::default(),
        });
        let mut thread = Thread {
            path: reader.endpoint.clone(),
            owner: Arc::downgrade(&reader),
            queue,
            asked: Arc::clone(&reader.asked),
            connection: None,
            broken: false,
            running: Vec::new(),
            ctx: ctx.clone(),
        };
        std::thread::Builder::new()
            .name("terminal-sidebar".into())
            .spawn(move || lend::steps(&mut thread, Thread::step, Thread::failed))
            .ok()?;
        Some(reader)
    }
}

struct Thread {
    owner: Weak<Reader>,
    path: PathBuf,
    queue: Receiver<Job>,
    asked: Arc<Mutex<BTreeMap<u64, Asked>>>,
    connection: Option<Client>,
    /// The last request got no answer.
    broken: bool,
    /// The tickets of this window with those of the host.
    running: Vec<(u64, u64)>,
    ctx: Context,
}

impl Thread {
    fn step(&mut self) -> Option<()> {
        // Keep one connection for a burst of queries. Give the slot back
        // before the next periodic refresh or if the window is idle.
        let wait = match self.running.is_empty() {
            true => Duration::from_millis(600),
            false => LOOK,
        };
        let job = match self.queue.recv_timeout(wait) {
            Ok(job) => Some(job),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if self.running.is_empty() => {
                self.connection = None;
                Some(self.queue.recv().ok()?)
            }
            Err(RecvTimeoutError::Timeout) => None,
        };
        if self.owner.strong_count() == 0 {
            // A host that listens at this place now does not know the window.
            if !self.broken
                && let Some(Job::Ask(_, action, Some(_open))) = job
            {
                let _ = self.call(*action);
                return Some(());
            }
            return job.is_some().then_some(());
        }
        if let Some(Job::Ask(ticket, ..)) = &job
            && let Some(asked) = lock(&self.asked).get_mut(ticket)
        {
            asked.out = true;
        }
        match job {
            Some(Job::Read(request)) => self.read(request),
            Some(Job::Ask(ticket, action, _open)) => match self.call(*action) {
                Ok(Reply::DeviceReadTicket(theirs)) => self.running.push((ticket, theirs)),
                Ok(Reply::DeviceChatTicket {
                    ticket: theirs,
                    message_id,
                }) => {
                    let reply = Reply::DeviceChatTicket {
                        ticket: self.follow(theirs),
                        message_id,
                    };
                    self.answer(ticket, Ok(reply));
                }
                Ok(Reply::PairedChatDraftTicket {
                    draft,
                    ticket: theirs,
                    notice,
                }) => {
                    let reply = Reply::PairedChatDraftTicket {
                        draft,
                        ticket: theirs.map(|theirs| self.follow(theirs)),
                        notice,
                    };
                    self.answer(ticket, Ok(reply));
                }
                reply => self.answer(ticket, reply),
            },
            Some(Job::Look(action, answer)) => {
                let _ = answer.send(self.call(*action));
                self.ctx.request_repaint();
                self.look();
            }
            None => self.look(),
        }
        Some(())
    }

    /// A step failed. The pages hear the same as after a lost connection,
    /// because nobody knows what the host still did. What waits in the queue
    /// goes out later.
    fn failed(&mut self) {
        self.connection = None;
        self.running.clear();
        for asked in lock(&self.asked).values_mut() {
            if asked.out && asked.answer.is_none() {
                asked.at = Instant::now();
                asked.answer = Some(Err(lost()));
            }
        }
        self.ctx.request_repaint();
    }

    /// A change that the host took goes on at another computer. The page looks
    /// for the end of it by a ticket of its own.
    fn follow(&mut self, theirs: u64) -> u64 {
        let ticket = next_ticket();
        lock(&self.asked).insert(ticket, Asked::new(true));
        self.running.push((ticket, theirs));
        ticket
    }

    fn call(&mut self, action: Action) -> io::Result<Reply> {
        self.broken = true;
        if self.connection.is_none() {
            self.connection = Some(Client::connect(&self.path)?);
        }
        let reply = self.connection.as_mut().expect("connected").call(action);
        if reply.is_err() {
            // The host forgets every ticket of a lost connection.
            self.connection = None;
            for (ticket, _) in std::mem::take(&mut self.running) {
                self.answer(ticket, Err(lost()));
            }
        }
        self.broken = reply.is_err();
        reply
    }

    fn read(&mut self, request: Request) {
        let actions = request.actions.into_iter();
        let replies = actions.map(|action| self.call(action));
        if let Ok(replies) = replies.collect::<io::Result<Vec<_>>>() {
            let _ = request.answer.send(replies);
        }
        drop(request.answer);
        request.ctx.request_repaint_after(Duration::from_millis(1));
        // A steady run of lists must not keep an answer waiting.
        self.look();
    }

    fn look(&mut self) {
        let mut tickets = std::mem::take(&mut self.running).into_iter();
        while let Some((ticket, theirs)) = tickets.next() {
            if self.owner.strong_count() == 0 {
                return;
            }
            let expired = lock(&self.asked)
                .get(&ticket)
                .is_none_or(|entry| entry.at.elapsed() >= KEPT);
            if expired {
                lock(&self.asked).remove(&ticket);
                continue;
            }
            match self.call(Action::DeviceRead { ticket: theirs }) {
                Ok(Reply::DeviceReadPending) => self.running.push((ticket, theirs)),
                Err(error) => {
                    self.answer(ticket, Err(error));
                    // A new connection may reuse an old ticket number.
                    for (other, _) in tickets {
                        self.answer(other, Err(lost()));
                    }
                    return;
                }
                reply => self.answer(ticket, reply),
            }
        }
    }

    fn answer(&self, ticket: u64, reply: io::Result<Reply>) {
        if let Some(asked) = lock(&self.asked).get_mut(&ticket) {
            asked.at = Instant::now();
            asked.answer = Some(reply);
        }
        self.ctx.request_repaint();
    }
}

fn lost() -> io::Error {
    io::Error::other("The connection to Togle was lost")
}

/// Sends a request for another computer without waiting for the host. It
/// says `DeviceReadTicket` at once, and `answered` has the answer later.
pub(crate) fn ask(client: &Client, action: Action) -> io::Result<Reply> {
    hand(client, action, None)
}

/// The same for a change. It goes out after those that were asked before it,
/// and also when its page closes in the meantime. The program waits a moment for
/// it when it ends, see `parting`.
pub(crate) fn change(client: &Client, action: Action) -> io::Result<Reply> {
    client.changed();
    hand(client, action, Some(Open::new()))
}

fn hand(client: &Client, action: Action, open: Option<Open>) -> io::Result<Reply> {
    let busy = || io::Error::new(io::ErrorKind::WouldBlock, "The window is still busy.");
    let reader = Reader::of(client).ok_or_else(busy)?;
    let ticket = next_ticket();
    let mut asked = lock(&reader.asked);
    asked.retain(|_, old| old.at.elapsed() < KEPT);
    if asked.len() >= 128 {
        return Err(busy());
    }
    asked.insert(ticket, Asked::new(false));
    let job = Job::Ask(ticket, Box::new(action), open);
    if reader.jobs.try_send(job).is_err() {
        asked.remove(&ticket);
        return Err(busy());
    }
    Ok(Reply::DeviceReadTicket(ticket))
}

/// The answer to `ask`, or `DeviceReadPending`. A ticket that came straight
/// from the host is asked there.
fn answered(client: &mut Client, ticket: u64) -> io::Result<Reply> {
    if ticket < FIRST {
        return client.call(Action::DeviceRead { ticket });
    }
    let gone = || io::Error::new(io::ErrorKind::NotFound, "This request is over.");
    let reader = Reader::of(client).ok_or_else(gone)?;
    let mut asked = lock(&reader.asked);
    if asked.get(&ticket).ok_or_else(gone)?.answer.is_none() {
        return Ok(Reply::DeviceReadPending);
    }
    asked
        .remove(&ticket)
        .and_then(|row| row.answer)
        .ok_or_else(gone)?
}

/// Like `Client::call`, but requests for other computers never wait for the
/// host. They say `DeviceReadTicket` at once. A change goes out also when its
/// page closes in the meantime.
pub(crate) fn call(client: &mut Client, action: Action) -> io::Result<Reply> {
    match action {
        Action::DeviceRead { ticket } => answered(client, ticket),
        Action::StartDeviceRead { .. }
        | Action::StartDeviceHistory { .. }
        | Action::StartEarlierPairedChat { .. }
        | Action::StartPairedAgentUsage { .. }
        | Action::StartPairedProjectTasks { .. } => ask(client, action),
        Action::StartDeviceAgentRequest { ref request, .. } if !request.mutates() => {
            ask(client, action)
        }
        Action::StartDeviceAgentRequest { .. } | Action::StartPairedMessage { .. } => {
            change(client, action)
        }
        Action::StartPairedPlans { ref command, .. } if !command.writes() => ask(client, action),
        Action::StartPairedService { ref request, .. } if request.reads() => ask(client, action),
        action => client.call(action),
    }
}

/// A press that the host can need long for, with every request that belongs to
/// it. The steps go out in their order, over a connection and a thread of their
/// own, so nothing else waits behind them. They run once and to their end, also
/// when the page closes in the meantime. The program waits a moment for them when
/// it ends, and what takes longer is lost.
pub(crate) struct Course<T> {
    /// A frame waits for the end until then.
    until: Instant,
    changes: bool,
    end: Receiver<io::Result<T>>,
}

impl<T: Send + 'static> Course<T> {
    pub(crate) fn start(
        client: &mut Client,
        steps: impl FnOnce(&mut Client) -> T + Send + 'static,
    ) -> Self {
        Self::run(client, true, |host| Ok(steps(host)))
    }

    /// The same for steps that only read.
    pub(crate) fn read(
        client: &mut Client,
        steps: impl FnOnce(&mut Client) -> T + Send + 'static,
    ) -> Self {
        Self::run(client, false, |host| Ok(steps(host)))
    }

    fn run(
        client: &mut Client,
        changes: bool,
        steps: impl FnOnce(&mut Client) -> io::Result<T> + Send + 'static,
    ) -> Self {
        let (tell, end) = sync_channel(1);
        let course = Self {
            until: Instant::now() + MOMENT,
            changes,
            end,
        };
        let Some(reader) = Reader::of(client) else {
            // Without a window there is no frame that has to go on.
            let _ = tell.send(steps(client));
            return course;
        };
        let open = changes.then(|| {
            client.changed();
            Open::new()
        });
        let (path, ctx) = (reader.endpoint.clone(), reader.ctx.clone());
        // Without the thread nobody holds `tell`, and `take` says so.
        let _ = std::thread::Builder::new()
            .name("togle-errand".into())
            .spawn(move || {
                let _open = open;
                let end = Client::connect(&path).and_then(|mut host| {
                    // The steps can ask what this host knows.
                    host.call(Action::HostInfo)?;
                    steps(&mut host)
                });
                let _ = tell.send(end);
                ctx.request_repaint();
            });
        course
    }

    /// What came of it, once. A quick host answers in the frame of the press.
    /// Without a connection to the host none of the steps ran.
    pub(crate) fn take(&self, client: &Client) -> Option<io::Result<T>> {
        self.within(self.until.saturating_duration_since(Instant::now()), client)
    }

    fn within(&self, left: Duration, client: &Client) -> Option<io::Result<T>> {
        let end = match self.end.recv_timeout(left) {
            Ok(end) => end,
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::other(SILENT)),
        };
        if self.changes {
            // A list that was read in the meantime can be from before it.
            client.changed();
        }
        Some(end)
    }
}

/// Changes that need what the one before them made. Each has a course of its
/// own, and they go out one at a time and in their order. The program waits a
/// moment for all of them together when it ends, so the quit question names what
/// still waits here.
pub(crate) struct Chain<M>(Option<Receiver<M>>);

impl<M> Default for Chain<M> {
    fn default() -> Self {
        Self(None)
    }
}

impl<M: Send + 'static> Chain<M> {
    /// `steps` gets what the change before it made, or nothing when that one
    /// did not count or never went out. It returns what came of this one, and
    /// what the next one gets.
    pub(crate) fn start<T: Send + 'static>(
        &mut self,
        client: &mut Client,
        steps: impl FnOnce(&mut Client, Option<M>) -> (T, Option<M>) + Send + 'static,
    ) -> Course<T> {
        let (tell, told) = sync_channel(1);
        let before = self.0.replace(told);
        Course::start(client, move |host| {
            let made = before.and_then(|before| before.recv().ok());
            let (end, made) = steps(host, made);
            if let Some(made) = made {
                let _ = tell.send(made);
            }
            end
        })
    }
}

/// A course of one request.
pub(crate) struct Errand(Course<Reply>);

impl Errand {
    pub(crate) fn start(client: &mut Client, action: Action) -> Self {
        let changes = !action.only_looks();
        Self(Course::run(client, changes, |host| host.call(action)))
    }

    /// A question that the host may need long for. It changes nothing, so what
    /// was read meanwhile still counts.
    pub(crate) fn read(client: &mut Client, action: Action) -> Self {
        Self(Course::run(client, false, |host| host.call(action)))
    }

    /// A short question that comes back often. It shares the connection of the
    /// lists, so it costs no thread and no connection of its own.
    pub(crate) fn look(client: &mut Client, action: Action) -> Self {
        let Some(reader) = Reader::of(client) else {
            return Self::start(client, action);
        };
        let (tell, end) = sync_channel(1);
        // A full queue drops `tell`, and `take` says so.
        let _ = reader.jobs.try_send(Job::Look(Box::new(action), tell));
        Self(Course {
            until: Instant::now() + MOMENT,
            changes: false,
            end,
        })
    }

    /// The answer, once. A quick one comes in the frame of the press.
    pub(crate) fn take(&self, client: &Client) -> Option<io::Result<Reply>> {
        self.0.take(client)
    }

    /// The answer if it is there already. No frame waits for this one.
    pub(crate) fn ready(&self, client: &Client) -> Option<io::Result<Reply>> {
        self.0.within(Duration::ZERO, client)
    }
}

/// A connection that a page keeps. The host gives an answer only to the
/// connection that asked, so everything about one question goes out over the
/// same line, in its order. A frame waits only for a line that is free and was
/// quick the last time.
#[derive(Default)]
pub(crate) struct Line(Option<Worker>);

struct Worker {
    endpoint: PathBuf,
    generation: u64,
    pace: Arc<Pace>,
    orders: Sender<Order>,
}

#[derive(Default)]
struct Pace {
    /// How many requests the host still has.
    open: AtomicUsize,
    slow: AtomicBool,
}

struct Order {
    at: Instant,
    action: Action,
    tell: SyncSender<io::Result<Reply>>,
    _open: Option<Open>,
}

impl Line {
    pub(crate) fn ask(&mut self, client: &mut Client, action: Action) -> Errand {
        let changes = !action.only_looks();
        self.send(client, action, changes)
    }

    /// The same for a request that only looks how far something is.
    pub(crate) fn look(&mut self, client: &mut Client, action: Action) -> Errand {
        self.send(client, action, false)
    }

    fn send(&mut self, client: &mut Client, action: Action, changes: bool) -> Errand {
        let Some(reader) = Reader::of(client) else {
            return Errand(Course::run(client, changes, |host| host.call(action)));
        };
        let same = |worker: &Worker| {
            worker.endpoint == reader.endpoint && worker.generation == reader.generation
        };
        let worker = self.0.take().filter(same);
        let worker = self
            .0
            .insert(worker.unwrap_or_else(|| Worker::new(&reader)));
        let now = Instant::now();
        let free = worker.pace.open.fetch_add(1, Ordering::Relaxed) == 0;
        let quick = free && !worker.pace.slow.load(Ordering::Relaxed);
        let (tell, end) = sync_channel(1);
        // Without the thread nobody holds `tell`, and `take` says so.
        let sent = worker.orders.send(Order {
            at: now,
            action,
            tell,
            _open: changes.then(|| {
                client.changed();
                Open::new()
            }),
        });
        if sent.is_err() {
            // The thread failed. The next question gets another one.
            self.0 = None;
        }
        Errand(Course {
            until: if quick { now + MOMENT } else { now },
            changes,
            end,
        })
    }
}

impl Worker {
    fn new(reader: &Reader) -> Self {
        let (orders, queue) = channel();
        let pace = Arc::<Pace>::default();
        let (path, ctx) = (reader.endpoint.clone(), reader.ctx.clone());
        let kept = Arc::clone(&pace);
        let _ = std::thread::Builder::new()
            .name("togle-line".into())
            .spawn(move || serve(&path, &ctx, &kept, &queue));
        Self {
            endpoint: reader.endpoint.clone(),
            generation: reader.generation,
            pace,
            orders,
        }
    }
}

/// Runs until the page is gone and everything that it asked is out.
fn serve(path: &Path, ctx: &Context, pace: &Pace, orders: &Receiver<Order>) {
    let mut host = None;
    while let Ok(order) = orders.recv() {
        let end = over(&mut host, path, order.action);
        if end.is_err() {
            // The host forgets a lost connection with all its questions. What
            // waits behind it is about them, so it never goes to another one.
            host = None;
            while orders.try_recv().is_ok() {
                pace.open.fetch_sub(1, Ordering::Relaxed);
            }
        }
        let slow = order.at.elapsed() > MOMENT;
        pace.slow.store(slow, Ordering::Relaxed);
        pace.open.fetch_sub(1, Ordering::Relaxed);
        let _ = order.tell.send(end);
        ctx.request_repaint();
    }
}

fn over(host: &mut Option<Client>, path: &Path, action: Action) -> io::Result<Reply> {
    let host = match host {
        Some(host) => host,
        None => host.insert(Client::connect(path)?),
    };
    host.call(action)
}

/// Something that a page reads again and again beside the drawing thread. It
/// goes on with what it knows until the answer is there. Unlike `Pending`, only
/// the page itself says when an answer is out of date.
#[derive(Default)]
pub(crate) struct Watch {
    read: Option<Errand>,
    last: Option<Instant>,
}

impl Watch {
    /// Whether the page still waits for its first answer, or for the first one
    /// after a change.
    pub(crate) fn first(&self) -> bool {
        self.last.is_none()
    }

    /// The answer to a read, which goes out once the last answer is older than
    /// `every`. Only the first one gives a quick host the time to answer in
    /// this frame. The host may need long for it, so it has a connection of
    /// its own.
    pub(crate) fn read(
        &mut self,
        client: &mut Client,
        every: Duration,
        action: impl FnOnce() -> Action,
    ) -> Option<io::Result<Reply>> {
        self.next(client, every, Errand::start, action)
    }

    /// The same for a short question that comes back often.
    pub(crate) fn look(
        &mut self,
        client: &mut Client,
        every: Duration,
        action: impl FnOnce() -> Action,
    ) -> Option<io::Result<Reply>> {
        self.next(client, every, Errand::look, action)
    }

    fn next(
        &mut self,
        client: &mut Client,
        every: Duration,
        start: fn(&mut Client, Action) -> Errand,
        action: impl FnOnce() -> Action,
    ) -> Option<io::Result<Reply>> {
        if self.read.is_none() {
            if self.last.is_some_and(|at| at.elapsed() < every) {
                return None;
            }
            self.read = Some(start(client, action()));
        }
        let read = self.read.as_ref()?;
        let reply = match self.last {
            None => read.take(client),
            Some(_) => read.ready(client),
        }?;
        self.known();
        Some(reply)
    }

    /// The page has the newest state from somewhere else. A read that is still
    /// on its way can be older.
    pub(crate) fn known(&mut self) {
        self.read = None;
        self.last = Some(Instant::now());
    }

    /// The next frame reads it again, whatever is on its way.
    pub(crate) fn again(&mut self) {
        *self = Self::default();
    }

    /// Nobody looks at the page now, so an answer would be old when someone
    /// comes back.
    pub(crate) fn pause(&mut self) {
        self.read = None;
    }
}

/// The connection, the changes that this window made over it, and the last
/// read. An answer to an older version shows what isn't true any more.
type Version = (u64, u64, Option<Instant>);

/// How long a frame waits for the first answer to a page or to a press.
pub(crate) const MOMENT: Duration = Duration::from_millis(40);

fn start(ctx: &Context, client: &Client, actions: Vec<Action>) -> Option<Receiver<Vec<Reply>>> {
    let (answer, replies) = sync_channel(1);
    let request = Request {
        actions,
        ctx: ctx.clone(),
        answer,
    };
    let reader = Reader::of(client)?;
    reader.jobs.try_send(Job::Read(request)).ok()?;
    Some(replies)
}

#[derive(Default)]
pub(crate) struct Pending {
    read: Option<(Version, Receiver<Vec<Reply>>)>,
    /// The read that got no answer, since when nobody answers, and when to
    /// ask again. A change of this window is a reason to ask at once. Only an
    /// answer ends the wait: a request that failed counts as a change too.
    missed: Option<(Version, Instant, Instant)>,
    /// Since when a read waits. A host that starts can leave it without an
    /// answer and without a refusal.
    asked: Option<Instant>,
    /// A list of tasks that comes in several parts, until it is complete.
    parts: Option<Parts>,
}

struct Parts {
    /// The connection and the changes that this window made over it.
    version: (u64, u64),
    mark: Option<TaskMark>,
    tasks: Vec<Task>,
}

impl Pending {
    pub(crate) fn cancel(&mut self) {
        self.read = None;
        self.missed = None;
        self.asked = None;
        self.parts = None;
    }

    /// The host has said nothing for a while, also no refusal.
    pub(crate) fn silent(&self) -> bool {
        self.silent_at(Instant::now())
    }

    fn silent_at(&self, now: Instant) -> bool {
        self.asked
            .is_some_and(|asked| now.duration_since(asked) >= Duration::from_secs(1))
    }

    pub(crate) fn stale(&self) -> bool {
        self.missed
            .is_some_and(|(_, since, _)| since.elapsed() >= Duration::from_secs(1))
    }

    fn retry_in(&self, version: Version, now: Instant) -> Option<Duration> {
        let (old, _, retry) = self.missed?;
        if old != version {
            return None;
        }
        retry.checked_duration_since(now)
    }

    fn failed(&mut self, version: Version, now: Instant) -> Duration {
        let since = self.missed.map_or(now, |(_, at, _)| at);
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
        let replies = self.poll_all(ctx, client, last, || vec![query.action()]);
        replies?.pop().map(Ok)
    }

    /// The same for several questions of one page. All answers come together,
    /// in the order of the questions.
    pub(crate) fn poll_all(
        &mut self,
        ctx: &Context,
        client: &Client,
        last: Instant,
        actions: impl FnOnce() -> Vec<Action>,
    ) -> Option<Vec<Reply>> {
        let version = (client.generation(), client.changes(), Some(last));
        self.ask(ctx, client, version, actions)
    }

    /// For an answer that the host gives only once. A change of this window
    /// doesn't make it wrong, so it is never dropped for one.
    pub(crate) fn poll_once(
        &mut self,
        ctx: &Context,
        client: &Client,
        last: Instant,
        action: impl FnOnce() -> Action,
    ) -> Option<Reply> {
        let version = (client.generation(), 0, Some(last));
        self.ask(ctx, client, version, || vec![action()])?.pop()
    }

    fn ask(
        &mut self,
        ctx: &Context,
        client: &Client,
        version: Version,
        actions: impl FnOnce() -> Vec<Action>,
    ) -> Option<Vec<Reply>> {
        let now = Instant::now();
        if let Some(delay) = self.retry_in(version, now) {
            ctx.request_repaint_after(delay);
            return None;
        }
        let reply = self.receive(version, || start(ctx, client, actions()))?;
        if reply.is_some() {
            self.missed = None;
            reply
        } else {
            // Keep all lists intact while the host cannot admit a
            // reader. Never issue their potentially slow queries in a frame.
            ctx.request_repaint_after(self.failed(version, now));
            None
        }
    }

    /// Reads a list again once it is older than `every`. `last` is when it was
    /// read, or nothing after a change of this window. The first read and the
    /// one after a change give a quick host the time to answer, so that the
    /// page shows them at once. All others come in later.
    pub(crate) fn renew(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        last: &mut Option<Instant>,
        every: Duration,
        query: Query,
    ) -> Option<io::Result<Reply>> {
        let replies = self.renew_all(ctx, client, last, every, || vec![query.action()]);
        replies?.pop()
    }

    /// The same for the tasks. The host sends what changed since the last look,
    /// and a long list in parts. The page keeps its list until all are there.
    /// Says whether anything is different.
    pub(crate) fn renew_tasks(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        last: &mut Option<Instant>,
        every: Duration,
        mark: &mut Option<TaskMark>,
        tasks: &mut Vec<Task>,
    ) -> Option<io::Result<Result<bool, String>>> {
        let unread = || Err("Could not read Tasks.".into());
        let at = match *last {
            Some(at) if at.elapsed() < every => return None,
            at if client.supports_task_changes() => at,
            _ => {
                let reply = self.renew(ctx, client, last, every, Query::Tasks)?;
                return Some(reply.map(|reply| match reply {
                    Reply::Tasks(read) => {
                        *mark = None;
                        let changed = *tasks != read;
                        *tasks = read;
                        Ok(changed)
                    }
                    Reply::Error(error) => Err(error),
                    _ => unread(),
                }));
            }
        };
        if Reader::of(client).is_none() {
            // Without a window there is no frame that has to go on.
            let read = client.read_tasks(mark, tasks);
            *last = Some(Instant::now());
            return Some(read);
        }
        let version = (client.generation(), client.changes());
        let parts = self.parts.as_ref().filter(|parts| parts.version == version);
        let since = parts.map_or(*mark, |parts| parts.mark);
        let ask = || vec![Action::TaskChanges { since }];
        let replies = match at {
            Some(at) => Some(self.poll_all(ctx, client, at, ask)?),
            None => self.first(ctx, client, ask)?,
        };
        let Some(mut replies) = replies else {
            *last = Some(Instant::now());
            return Some(Err(io::Error::other(SILENT)));
        };
        let read = match replies.pop() {
            Some(Reply::TaskChanges(part)) => {
                let Some(changed) = self.join(version, part, mark, tasks) else {
                    ctx.request_repaint();
                    return None;
                };
                Ok(changed)
            }
            Some(Reply::Error(error)) => Err(error),
            _ => unread(),
        };
        *last = Some(Instant::now());
        Some(Ok(read))
    }

    /// Adds a part to the list, once no more follow. Parts from before a
    /// change of this window don't count.
    fn join(
        &mut self,
        version: (u64, u64),
        part: TaskChanges,
        mark: &mut Option<TaskMark>,
        tasks: &mut Vec<Task>,
    ) -> Option<bool> {
        let parts = self.parts.take().filter(|parts| parts.version == version);
        if !part.more && parts.is_none() {
            return Some(part.apply(mark, tasks));
        }
        let mut parts = parts.unwrap_or_else(|| Parts {
            version,
            mark: *mark,
            tasks: tasks.clone(),
        });
        let more = part.more;
        part.apply(&mut parts.mark, &mut parts.tasks);
        if more {
            self.parts = Some(parts);
            return None;
        }
        (*mark, *tasks) = (parts.mark, parts.tasks);
        Some(true)
    }

    /// The same for several questions of one page.
    pub(crate) fn renew_all(
        &mut self,
        ctx: &Context,
        client: &mut Client,
        last: &mut Option<Instant>,
        every: Duration,
        actions: impl FnOnce() -> Vec<Action>,
    ) -> Option<Vec<io::Result<Reply>>> {
        let replies = match *last {
            Some(at) if at.elapsed() < every => return None,
            Some(at) => {
                let replies = self.poll_all(ctx, client, at, actions)?;
                replies.into_iter().map(Ok).collect()
            }
            None => match self.first(ctx, client, actions)? {
                Some(replies) => replies.into_iter().map(Ok).collect(),
                None => vec![Err(io::Error::other(SILENT))],
            },
        };
        *last = Some(Instant::now());
        Some(replies)
    }

    /// Nothing while the host still works on it. Then the next frame asks.
    fn first(
        &mut self,
        ctx: &Context,
        client: &Client,
        actions: impl FnOnce() -> Vec<Action>,
    ) -> Option<Option<Vec<Reply>>> {
        let version = (client.generation(), client.changes(), None);
        let known = matches!(&self.read, Some((asked, _)) if *asked == version);
        if known {
            return self.receive(version, || None);
        }
        self.missed = None;
        let Some(replies) = start(ctx, client, actions()) else {
            self.read = None;
            return Some(None);
        };
        match replies.recv_timeout(MOMENT) {
            Ok(replies) => Some(Some(replies)),
            Err(RecvTimeoutError::Disconnected) => Some(None),
            Err(RecvTimeoutError::Timeout) => {
                self.read = Some((version, replies));
                None
            }
        }
    }

    fn receive(
        &mut self,
        version: Version,
        start: impl FnOnce() -> Option<Receiver<Vec<Reply>>>,
    ) -> Option<Option<Vec<Reply>>> {
        if let Some((current, replies)) = &self.read
            && *current == version
        {
            let ready = match replies.try_recv() {
                Ok(reply) => Some(reply),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => None,
            };
            self.read = None;
            if ready.is_some() {
                self.asked = None;
            }
            return Some(ready);
        }
        self.asked.get_or_insert_with(Instant::now);
        self.read = start().map(|replies| (version, replies));
        self.read.is_none().then_some(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_shows_once_all_parts_are_there() {
        let task = |id: u64| -> Task {
            let task = serde_json::json!({
                "id": id, "version": 1, "title": "Report", "notes": "", "done": false,
            });
            serde_json::from_value(task).unwrap()
        };
        let part = |ids: &[u64], all, more| TaskChanges {
            mark: TaskMark { host: 1, at: 7 },
            all,
            tasks: ids.iter().map(|&id| task(id)).collect(),
            gone: Vec::new(),
            more,
        };
        let ids = |tasks: &[Task]| tasks.iter().map(|task| task.id).collect::<Vec<_>>();
        let (mut pending, mut mark, mut tasks) = (Pending::default(), None, vec![task(9)]);
        let first = pending.join((1, 0), part(&[1, 2], true, true), &mut mark, &mut tasks);
        assert!(first.is_none() && mark.is_none());
        assert_eq!(ids(&tasks), [9], "the page keeps what it had");
        let last = pending.join((1, 0), part(&[3], false, false), &mut mark, &mut tasks);
        assert_eq!(last, Some(true));
        assert_eq!(ids(&tasks), [1, 2, 3]);
        assert!(mark.is_some());
        // This window changed something between two parts.
        let first = pending.join((1, 0), part(&[4], true, true), &mut mark, &mut tasks);
        assert!(first.is_none());
        let next = pending.join((1, 1), part(&[], false, false), &mut mark, &mut tasks);
        assert_eq!(next, Some(false));
        assert_eq!(ids(&tasks), [1, 2, 3]);
    }

    #[test]
    fn a_look_that_comes_back_often_holds_no_frame_and_shares_one_connection() {
        use crate::made_up_host::MadeUpHost;
        use std::sync::Condvar;
        const STUCK: Duration = Duration::from_secs(20);
        // Whether the host holds its answers, and the connection of each look.
        let state = Arc::new((Mutex::new((true, Vec::new())), Condvar::new()));
        let kept = Arc::clone(&state);
        let host = MadeUpHost::start(move |connection, _| {
            let (state, changed) = &*kept;
            let mut state = state.lock().unwrap();
            state.1.push(connection);
            let held = changed.wait_timeout_while(state, STUCK, |state| state.0);
            assert!(!held.unwrap().1.timed_out(), "a frame waited for the host");
            Some(Reply::Ok)
        });
        let hold = |on: bool| {
            state.0.lock().unwrap().0 = on;
            state.1.notify_all();
        };
        let looks = || state.0.lock().unwrap().1.len();
        let mut client = Client::connect(&host.endpoint).unwrap();
        let (mut window, mut watch) = (Window::default(), Watch::default());
        window.prepare(&Context::default(), &client);
        let mut look = || watch.look(&mut client, Duration::ZERO, || Action::DeviceSetup);
        let started = Instant::now();
        for turn in 1..=3 {
            hold(true);
            for _ in 0..20 {
                assert!(look().is_none(), "the host has not answered yet");
            }
            while looks() < turn {
                assert!(started.elapsed() < STUCK, "nobody asked");
                std::thread::sleep(Duration::from_millis(2));
            }
            hold(false);
            while look().is_none() {
                assert!(started.elapsed() < STUCK, "no answer");
                std::thread::sleep(Duration::from_millis(2));
            }
            // The frame that takes the answer asks nothing by itself.
            assert_eq!(looks(), turn);
        }
        let connections = state.0.lock().unwrap().1.clone();
        assert!(connections.iter().all(|one| *one == connections[0]));
    }

    /// Everything that belongs to a press goes out in its order, and the
    /// window goes on until the end of it.
    #[test]
    fn a_course_runs_once_to_its_end_and_holds_no_frame() {
        use crate::made_up_host::Held;
        let host = Held::start(|_| Some(Reply::Ok));
        let (mut client, _window) = host.client();
        let steps = |host: &mut Client| {
            let first = host.call(Action::Tasks).is_ok();
            (first, host.call(Action::List).is_ok())
        };
        let course = Course::start(&mut client, steps);
        for _ in 0..20 {
            assert!(course.take(&client).is_none(), "the host still works");
        }
        host.hold(false);
        let end = Held::until(|| course.take(&client));
        assert_eq!(end.unwrap(), (true, true));
        assert_eq!(host.asked(), ["Tasks", "List"]);
        // Nobody takes this one, and it still goes out.
        drop(Course::start(&mut client, |host| host.call(Action::Tasks)));
        Held::until(|| (host.asked().len() == 3).then_some(()));
    }

    #[test]
    fn a_line_asks_everything_over_one_connection() {
        use crate::made_up_host::{Held, MadeUpHost};
        let host = MadeUpHost::start(|connection, _| Some(Reply::GeniTicket(connection)));
        let mut client = Client::connect(&host.endpoint).unwrap();
        let mut window = Window::default();
        window.prepare(&Context::default(), &client);
        let mut line = Line::default();
        let mut connection = |line: &mut Line, action| {
            let sent = line.look(&mut client, action);
            match Held::until(|| sent.take(&client)) {
                Ok(Reply::GeniTicket(connection)) => connection,
                other => panic!("{other:?}"),
            }
        };
        let first = connection(&mut line, Action::Tasks);
        assert_eq!(connection(&mut line, Action::List), first);
        assert_ne!(connection(&mut Line::default(), Action::List), first);
    }

    /// A context whose first repaint fails, in the thread that asks for it.
    fn failing() -> Context {
        let (ctx, once) = (Context::default(), AtomicBool::new(false));
        ctx.set_request_repaint_callback(move |_| {
            assert!(once.swap(true, Ordering::Relaxed), "made up");
        });
        ctx
    }

    /// Every page of the window waits for this one thread.
    #[test]
    fn a_reader_that_fails_tells_who_waits_and_answers_the_next_question() {
        use crate::made_up_host::{Held, MadeUpHost};
        let host = MadeUpHost::start(|_, action| {
            Some(match action {
                Action::Tasks => Reply::DeviceReadTicket(5),
                Action::DeviceRead { .. } => Reply::DeviceReadPending,
                _ => Reply::Ok,
            })
        });
        let mut client = Client::connect(&host.endpoint).unwrap();
        let mut window = Window::default();
        window.prepare(&failing(), &client);
        let asks = |client: &Client, action| match ask(client, action) {
            Ok(Reply::DeviceReadTicket(ticket)) => ticket,
            other => panic!("{other:?}"),
        };
        let end = |client: &mut Client, ticket| {
            Held::until(|| match answered(client, ticket) {
                Ok(Reply::DeviceReadPending) => None,
                end => Some(end),
            })
        };
        // Another computer works on the first one. The thread fails after the
        // second one.
        let first = asks(&client, Action::Tasks);
        let second = asks(&client, Action::List);
        assert!(end(&mut client, first).is_err());
        assert!(end(&mut client, second).is_ok());
        let third = asks(&client, Action::List);
        assert!(end(&mut client, third).is_ok());
    }

    #[test]
    fn a_line_goes_on_with_another_thread_after_the_first_one_failed() {
        use crate::made_up_host::{Held, MadeUpHost};
        let host = MadeUpHost::start(|_, _| Some(Reply::Ok));
        let mut client = Client::connect(&host.endpoint).unwrap();
        let mut window = Window::default();
        window.prepare(&failing(), &client);
        let mut line = Line::default();
        let first = line.look(&mut client, Action::List);
        assert!(Held::until(|| first.take(&client)).is_ok());
        Held::until(|| {
            let next = line.look(&mut client, Action::List);
            Held::until(|| next.take(&client)).ok()
        });
    }

    /// The host answers a question only over the connection that asked it.
    #[test]
    fn a_line_holds_no_frame_and_drops_what_waits_behind_a_lost_connection() {
        use crate::made_up_host::Held;
        let host = Held::start(|action| (!matches!(action, Action::Tasks)).then_some(Reply::Ok));
        let (mut client, _window) = host.client();
        let mut line = Line::default();
        let lost = line.ask(&mut client, Action::Tasks);
        let behind = line.ask(&mut client, Action::List);
        for _ in 0..20 {
            assert!(lost.take(&client).is_none() && behind.take(&client).is_none());
        }
        host.hold(false);
        assert!(Held::until(|| lost.take(&client)).is_err());
        assert!(Held::until(|| behind.take(&client)).is_err());
        let next = line.ask(&mut client, Action::Attention);
        assert!(Held::until(|| next.take(&client)).is_ok());
        assert_eq!(host.asked(), ["Tasks", "Attention"]);
    }

    #[test]
    fn a_slow_list_never_blocks_or_queues_another_read_per_frame() {
        let mut list = Pending::default();
        let state = (3, 0, Some(Instant::now()));
        let (tx, rx) = sync_channel(1);
        assert!(list.receive(state, || Some(rx)).is_none());
        for _ in 0..240 {
            assert!(list.receive(state, || panic!("duplicate read")).is_none());
        }
        tx.send(vec![Reply::Ok]).unwrap();
        let replies = list.receive(state, || unreachable!()).flatten();
        assert!(matches!(replies.as_deref(), Some([Reply::Ok])));
    }

    #[test]
    fn host_changes_and_explicit_refreshes_discard_pending_answers() {
        let mut list = Pending::default();
        let now = Instant::now();
        let (at, later) = (Some(now), Some(now + Duration::from_secs(1)));
        // Another host, a change of this window, and a later read.
        for version in [(2, 0, at), (3, 0, at), (3, 1, at), (3, 1, later)] {
            let (tx, rx) = sync_channel(1);
            tx.send(vec![Reply::Ok]).unwrap();
            assert!(list.receive(version, || Some(rx)).is_none());
        }
        list.cancel();
        assert!(matches!(list.receive((3, 0, at), || None), Some(None)));
        let (_, rx) = sync_channel(1);
        assert!(list.receive((3, 0, at), || Some(rx)).is_none());
        assert!(matches!(
            list.receive((3, 0, at), || unreachable!()),
            Some(None)
        ));
    }

    #[test]
    fn a_host_is_silent_until_it_answers_a_read() {
        let mut list = Pending::default();
        let now = Instant::now();
        let later = now + Duration::from_secs(3);
        assert!(!list.silent_at(later), "nobody asked yet");
        // The read hangs, and another one takes its place after a change.
        let (_first, rx) = sync_channel(1);
        assert!(list.receive((3, 0, Some(now)), || Some(rx)).is_none());
        assert!(!list.silent() && list.silent_at(later));
        let (tell, rx) = sync_channel(1);
        let changed = (3, 1, Some(now));
        assert!(list.receive(changed, || Some(rx)).is_none());
        assert!(list.silent_at(later));
        tell.send(vec![Reply::Ok]).unwrap();
        assert!(matches!(list.receive(changed, || None), Some(Some(_))));
        assert!(!list.silent_at(later));
    }

    #[test]
    fn refused_reader_backs_off_without_losing_the_last_list_version() {
        let mut list = Pending::default();
        let now = Instant::now();
        let state = (3, 0, Some(now));
        let first = list.failed(state, now);
        assert_eq!(list.retry_in(state, now), Some(first));
        let later = now + Duration::from_secs(2);
        assert!(list.retry_in(state, later).is_none());
        assert!(list.failed(state, later) > first);
        // A change asks again at once, and the host is still away since then.
        let changed = (3, 1, Some(now));
        assert!(list.retry_in(changed, later).is_none());
        list.failed(changed, later);
        assert_eq!(list.missed.map(|(_, since, _)| since), Some(now));
    }
}
