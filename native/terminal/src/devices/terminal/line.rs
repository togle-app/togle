//! The way of this window to the terminals of other devices. A thread of its
//! own types, follows and collects, so that no frame waits for the host. All
//! of them share its connection, because the host gives a terminal and its
//! tickets to the connection that asked.
use super::TerminalClient;
use eframe::egui;
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};
use togle_native_host::Client;
use togle_native_terminal::lend::{self, lock};
use togle_session::{Action, PairedTerminalRequest, Reply};

/// How often the thread looks for the echo of a key, and for more output.
const ECHO: Duration = Duration::from_millis(6);
const OUTPUT: Duration = Duration::from_millis(16);
/// The same in a quiet terminal that someone can see but left alone.
const QUIET: Duration = Duration::from_millis(80);
/// Someone types, or a program writes, for this long after the last time.
const LIVELY: Duration = Duration::from_secs(1);
/// What someone typed can start an answer this much later. The same goes for
/// a terminal that just came into view.
const RECENT: Duration = Duration::from_secs(60);
/// A pane in view asks much more often than this. A window that nobody can
/// see draws no pane.
const GONE: Duration = Duration::from_secs(3);
/// How often it looks for the answer to a request, at first and later.
const SOON: Duration = Duration::from_millis(10);
const LATER: Duration = Duration::from_millis(50);
/// The host may have no room for more keys.
const FULL: Duration = Duration::from_millis(12);
/// Without a terminal the connection goes back to the host after this.
const IDLE: Duration = Duration::from_secs(5);
/// The most keys that wait here. The rest of a long paste stays in its pane.
const ROOM: usize = 65_536;

const UNSURE: &str = "The last keys may have been sent. Reconnect and check the terminal.";
pub(super) const PARTLY: &str =
    "Only part of the input was sent. Reconnect and check the terminal.";

type Answer = io::Result<Reply>;
type Host = Box<dyn FnMut(Action) -> Answer + Send>;
type Connect = Box<dyn FnMut() -> io::Result<Host> + Send>;

#[derive(Clone)]
struct Batch {
    text: String,
    size: Option<(u16, u16)>,
}

enum Job {
    /// The answer comes later, under a ticket of this window.
    Ask(u64, Box<Action>),
    Keys(u64, Batch),
    /// Look whether something came.
    Look,
    Close(u64),
}

/// What this window knows of one terminal.
#[derive(Default)]
struct Lease {
    /// Only of a terminal in view.
    size: Option<(u16, u16)>,
    /// When it came into view, and when its pane last asked.
    shown: Option<Instant>,
    asked: Option<Instant>,
    /// A pane asked since the thread last looked.
    wanted: bool,
    typed: Option<Instant>,
    came: Option<Instant>,
    /// What came since the pane last asked.
    news: Option<Answer>,
    /// The bytes that the host has not taken yet.
    unsent: usize,
    /// The words that the host never took, or why nobody may send them again.
    left: Option<Result<String, String>>,
}

impl Lease {
    /// When the thread looks again, never later than `now` if a pane waits.
    fn next(&self, last: Option<Instant>, now: Instant) -> Option<Instant> {
        let within = |at: Option<Instant>, time: Duration| {
            at.is_some_and(|at| now.saturating_duration_since(at) < time)
        };
        if self.news.is_some() || self.left.is_some() {
            return None;
        }
        if self.wanted {
            return Some(now);
        }
        // A terminal behind another one only answers its pane.
        self.size?;
        if !within(self.asked, GONE) {
            return None;
        }
        let every = if within(self.typed, LIVELY) {
            ECHO
        } else if within(self.came, LIVELY) || within(self.typed.max(self.shown), RECENT) {
            OUTPUT
        } else {
            QUIET
        };
        Some(last.map_or(now, |last| last + every))
    }
}

#[derive(Default)]
struct Shared {
    ctx: Option<egui::Context>,
    last_ticket: u64,
    tickets: BTreeMap<u64, Option<Answer>>,
    leases: BTreeMap<u64, Lease>,
}

impl Shared {
    fn news(&mut self, handle: u64, answer: Answer) {
        if let Some(lease) = self.leases.get_mut(&handle) {
            lease.came = Some(Instant::now());
            lease.news = Some(answer);
            self.wake();
        }
    }

    fn wake(&self) {
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

#[derive(Clone)]
struct Way {
    jobs: Sender<Job>,
    shared: Arc<Mutex<Shared>>,
}

impl Way {
    fn open(connect: Connect) -> io::Result<Self> {
        let (jobs, queue) = channel();
        let shared = Arc::default();
        let mut worker = Worker {
            connect,
            host: None,
            queue,
            later: VecDeque::new(),
            shared: Arc::clone(&shared),
            running: Vec::new(),
            keys: BTreeMap::new(),
            looked: BTreeMap::new(),
        };
        std::thread::Builder::new()
            .name("paired-terminals".into())
            .spawn(move || lend::steps(&mut worker, Worker::step, Worker::failed))?;
        Ok(Self { jobs, shared })
    }
}

/// The terminals of other devices, as a pane sees them.
pub(in crate::devices) struct Line {
    way: io::Result<Way>,
    generation: u64,
}

impl Line {
    pub fn of(client: &Client) -> Self {
        static WAYS: LazyLock<Mutex<BTreeMap<PathBuf, Way>>> = LazyLock::new(Mutex::default);
        let mut ways = lock(&WAYS);
        let endpoint = client.endpoint();
        let way = match ways.get(endpoint) {
            Some(way) => Ok(way.clone()),
            None => {
                let path = endpoint.to_owned();
                let way = Way::open(Box::new(move || {
                    let mut client = Client::connect(&path)?;
                    Ok(Box::new(move |action| client.call(action)))
                }));
                if let Ok(way) = &way {
                    ways.insert(endpoint.to_owned(), way.clone());
                }
                way
            }
        };
        Self {
            way,
            generation: client.generation(),
        }
    }

    #[cfg(test)]
    pub fn to(connect: Connect) -> Self {
        Self {
            way: Way::open(connect),
            generation: 0,
        }
    }

    fn shared(&self) -> Option<MutexGuard<'_, Shared>> {
        Some(lock(&self.way.as_ref().ok()?.shared))
    }

    fn lease<T>(&self, handle: u64, read: impl FnOnce(&Lease) -> T) -> Option<T> {
        self.shared()?.leases.get(&handle).map(read)
    }
}

impl TerminalClient for Line {
    fn generation(&self) -> u64 {
        self.generation
    }

    fn call(&mut self, action: Action) -> Answer {
        let way = match &self.way {
            Ok(way) => way,
            Err(error) => return Err(io::Error::new(error.kind(), error.to_string())),
        };
        let gone = || io::Error::new(io::ErrorKind::NotFound, "The terminal connection is over.");
        let send = |job| way.jobs.send(job).map_err(|_| gone());
        let mut shared = lock(&way.shared);
        let (handle, request) = match action {
            Action::DeviceRead { ticket } => {
                if shared.tickets.get(&ticket).ok_or_else(gone)?.is_none() {
                    return Ok(Reply::DeviceReadPending);
                }
                let answer = shared.tickets.remove(&ticket).flatten().ok_or_else(gone)?;
                if let Ok(Reply::PairedTerminal(view)) = &answer {
                    shared.leases.entry(view.handle).or_default();
                }
                return answer;
            }
            Action::PairedTerminal { handle, request } => (handle, request),
            action => return shared.ask(action, send),
        };
        match request {
            PairedTerminalRequest::Follow { size } => {
                let lease = shared.leases.entry(handle).or_default();
                let now = Some(Instant::now());
                if lease.size.is_none() && size.is_some() {
                    lease.shown = now;
                }
                lease.size = size;
                lease.asked = now;
                let news = lease.news.take();
                // The thread rests while something waits here, even if the pane
                // asked for more by then.
                if !std::mem::replace(&mut lease.wanted, true) || news.is_some() {
                    send(Job::Look)?;
                }
                news.unwrap_or(Ok(Reply::DeviceReadPending))
            }
            PairedTerminalRequest::Input { text, size } => {
                let lease = shared.leases.entry(handle).or_default();
                if lease.left.is_some() {
                    let news = lease.news.take();
                    return news.unwrap_or_else(|| Err(gone()));
                }
                if lease.unsent >= ROOM {
                    return Ok(Reply::DeviceReadPending);
                }
                lease.unsent += text.len();
                lease.typed = Some(Instant::now());
                send(Job::Keys(handle, Batch { text, size }))?;
                Ok(Reply::Ok)
            }
            PairedTerminalRequest::Close => {
                shared.leases.remove(&handle);
                send(Job::Close(handle))?;
                Ok(Reply::Ok)
            }
            request => shared.ask(Action::PairedTerminal { handle, request }, send),
        }
    }

    fn wakes(&mut self, ctx: &egui::Context) {
        if let Some(mut shared) = self.shared()
            && shared.ctx.as_ref() != Some(ctx)
        {
            shared.ctx = Some(ctx.clone());
        }
    }

    fn arrived(&self, handle: u64) -> bool {
        self.lease(handle, |lease| lease.news.is_some()) == Some(true)
    }

    fn sending(&self, handle: u64) -> bool {
        self.lease(handle, |lease| lease.unsent > 0) == Some(true)
    }

    fn unsent(&mut self, handle: u64) -> Result<String, String> {
        let left = self
            .shared()
            .and_then(|mut shared| shared.leases.get_mut(&handle)?.left.take());
        left.unwrap_or_else(|| Ok(String::new()))
    }
}

impl Shared {
    fn ask(&mut self, action: Action, send: impl FnOnce(Job) -> io::Result<()>) -> Answer {
        self.last_ticket += 1;
        let ticket = self.last_ticket;
        send(Job::Ask(ticket, Box::new(action)))?;
        self.tickets.insert(ticket, None);
        // A pane that closed never takes its answer.
        if self.tickets.len() > 64 {
            self.tickets.pop_first();
        }
        Ok(Reply::DeviceReadTicket(ticket))
    }
}

/// The keys of one terminal that the host has not taken yet.
#[derive(Default)]
struct Keys {
    waiting: VecDeque<Batch>,
    /// The host took the start of them.
    partly: bool,
    /// The first ones are on their way, without a receipt.
    unsure: bool,
    again: Option<Instant>,
}

/// A request that another device works on.
struct Running {
    ticket: u64,
    theirs: u64,
    began: Instant,
    next: Instant,
}

struct Worker {
    connect: Connect,
    host: Option<Host>,
    queue: Receiver<Job>,
    /// Jobs that already left the queue, in their order.
    later: VecDeque<Job>,
    shared: Arc<Mutex<Shared>>,
    running: Vec<Running>,
    keys: BTreeMap<u64, Keys>,
    looked: BTreeMap<u64, Instant>,
}

impl Worker {
    fn step(&mut self) -> Option<()> {
        let job = match self.next() {
            _ if !self.later.is_empty() => self.later.pop_front(),
            Some(at) => match self.queue.recv_timeout(at.duration_since(Instant::now())) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return None,
            },
            None => match self.queue.recv_timeout(IDLE) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    if self.shared().leases.is_empty() {
                        self.host = None;
                    }
                    Some(self.queue.recv().ok()?)
                }
            },
        };
        let mut job = job;
        while let Some(now) = job {
            self.take(now);
            job = (self.later.pop_front()).or_else(|| self.queue.try_recv().ok());
        }
        self.write();
        self.follow();
        self.collect();
        Some(())
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        lock(&self.shared)
    }

    /// A step failed. The panes hear the same as after a lost connection,
    /// because nobody knows what the host still did. The next job gets another
    /// connection.
    fn failed(&mut self) {
        self.host = None;
        self.running.clear();
        let handles: Vec<_> = self.shared().leases.keys().copied().collect();
        for handle in handles {
            self.lose(handle, Err(lost()));
        }
        // The rest belongs to terminals whose pane is closed.
        self.keys.clear();
        let shared = self.shared.clone();
        let mut shared = lock(&shared);
        // A request that still waits here goes out later and gets its own
        // answer.
        self.later.extend(self.queue.try_iter());
        let waits = |ticket: u64| {
            let mut later = self.later.iter();
            later.any(|job| matches!(job, Job::Ask(asked, _) if *asked == ticket))
        };
        for (ticket, answer) in &mut shared.tickets {
            if answer.is_none() && !waits(*ticket) {
                *answer = Some(Err(lost()));
            }
        }
        shared.wake();
    }

    /// When there is something to do without a new job.
    fn next(&self) -> Option<Instant> {
        let now = Instant::now();
        let running = self.running.iter().map(|one| one.next).min();
        let keys = self.keys.values().filter_map(|keys| keys.again).min();
        let shared = self.shared();
        let looks = shared
            .leases
            .iter()
            .filter_map(|(handle, lease)| lease.next(self.looked.get(handle).copied(), now));
        running.into_iter().chain(keys).chain(looks).min()
    }

    fn take(&mut self, job: Job) {
        match job {
            Job::Look => {}
            Job::Keys(handle, text) => {
                self.keys.entry(handle).or_default().waiting.push_back(text);
                self.type_keys(handle);
            }
            Job::Ask(ticket, action) => match self.call(*action) {
                Ok(Reply::DeviceReadTicket(theirs)) => {
                    let now = Instant::now();
                    self.running.push(Running {
                        ticket,
                        theirs,
                        began: now,
                        next: now,
                    });
                }
                answer => self.answer(ticket, answer),
            },
            Job::Close(handle) => {
                self.keys.remove(&handle);
                self.looked.remove(&handle);
                let request = PairedTerminalRequest::Close;
                // Without a connection the host has let go of it already.
                if self.host.is_some() {
                    let _ = self.call(Action::PairedTerminal { handle, request });
                }
            }
        }
    }

    fn call(&mut self, action: Action) -> Answer {
        let answer = match &mut self.host {
            Some(host) => host(action),
            None => (self.connect)().and_then(|host| self.host.insert(host)(action)),
        };
        if answer.is_err() {
            // The host closes every terminal of a lost connection.
            self.host = None;
            for running in std::mem::take(&mut self.running) {
                self.answer(running.ticket, Err(lost()));
            }
            let handles: Vec<_> = self.shared().leases.keys().copied().collect();
            for handle in handles {
                self.lose(handle, Err(lost()));
            }
        }
        answer
    }

    fn answer(&self, ticket: u64, answer: Answer) {
        let mut shared = self.shared();
        if let Some(row) = shared.tickets.get_mut(&ticket) {
            *row = Some(answer);
            shared.wake();
        }
    }

    /// Nothing goes to this terminal any more. The pane gets back what the
    /// host never took, unless a part of it is there already.
    fn lose(&mut self, handle: u64, answer: Answer) {
        let mut keys = self.keys.remove(&handle).unwrap_or_default();
        let shared = self.shared.clone();
        let mut shared = lock(&shared);
        // The pane can have handed over keys that this thread didn't see yet.
        self.later.extend(self.queue.try_iter());
        let jobs = std::mem::take(&mut self.later).into_iter();
        let (typed, later): (Vec<_>, Vec<_>) =
            jobs.partition(|job| matches!(job, Job::Keys(to, _) if *to == handle));
        self.later = later.into();
        keys.waiting
            .extend(typed.into_iter().filter_map(|job| match job {
                Job::Keys(_, text) => Some(text),
                _ => None,
            }));
        if let Some(lease) = shared.leases.get_mut(&handle) {
            lease.unsent = 0;
            // The host may have taken these keys before the receipt went
            // missing. Sending them again could run a command twice.
            let left = match (keys.unsure, keys.partly) {
                (true, _) => Err(UNSURE.to_owned()),
                (_, true) => Err(PARTLY.to_owned()),
                _ => Ok(keys.waiting.into_iter().map(|batch| batch.text).collect()),
            };
            lease.left.get_or_insert(left);
            shared.news(handle, answer);
        }
    }

    fn write(&mut self) {
        let due = |keys: &Keys| keys.again.is_some_and(|at| at <= Instant::now());
        let handles = self.keys.iter().filter(|(_, keys)| due(keys));
        for handle in handles.map(|(handle, _)| *handle).collect::<Vec<_>>() {
            self.type_keys(handle);
        }
    }

    /// Sends the keys in their order, until the host has no room.
    fn type_keys(&mut self, handle: u64) {
        while let Some(keys) = self.keys.get_mut(&handle)
            && let Some(Batch { text, size }) = keys.waiting.front().cloned()
        {
            keys.unsure = true;
            let bytes = text.len();
            let request = PairedTerminalRequest::Input { text, size };
            let answer = self.call(Action::PairedTerminal { handle, request });
            // After an error `call` told the pane already.
            let Some(keys) = self.keys.get_mut(&handle) else {
                return;
            };
            keys.unsure = false;
            match answer {
                Ok(Reply::Ok) => {
                    keys.waiting.pop_front();
                    keys.partly = !keys.waiting.is_empty();
                    keys.again = None;
                    let mut shared = self.shared();
                    if let Some(lease) = shared.leases.get_mut(&handle) {
                        lease.unsent -= bytes.min(lease.unsent);
                        lease.typed = Some(Instant::now());
                        lease.wanted = true;
                    }
                }
                Ok(Reply::DeviceReadPending) => {
                    keys.again = Some(Instant::now() + FULL);
                    return;
                }
                answer => return self.lose(handle, answer),
            }
        }
        self.keys.remove(&handle);
    }

    fn follow(&mut self) {
        let now = Instant::now();
        let mut due = Vec::new();
        for (handle, lease) in &mut lock(&self.shared).leases {
            let next = lease.next(self.looked.get(handle).copied(), now);
            if next.is_some_and(|at| at <= now) {
                lease.wanted = false;
                due.push(*handle);
            }
        }
        for handle in due {
            self.looked.insert(handle, Instant::now());
            // Opening, repainting and focus changes must be safe even on
            // an older local host that would relay a size right away.
            let request = PairedTerminalRequest::Follow { size: None };
            match self.call(Action::PairedTerminal { handle, request }) {
                Ok(Reply::DeviceReadPending) => {}
                Ok(view @ Reply::PairedTerminal(_)) => self.shared().news(handle, Ok(view)),
                Ok(answer) => self.lose(handle, Ok(answer)),
                // `call` told every pane.
                Err(_) => return,
            }
        }
    }

    fn collect(&mut self) {
        let now = Instant::now();
        for mut one in std::mem::take(&mut self.running) {
            if one.next > now {
                self.running.push(one);
                continue;
            }
            match self.call(Action::DeviceRead { ticket: one.theirs }) {
                Ok(Reply::DeviceReadPending) => {
                    let early = one.began.elapsed() < LIVELY;
                    one.next = Instant::now() + if early { SOON } else { LATER };
                    self.running.push(one);
                }
                answer => self.answer(one.ticket, answer),
            }
        }
    }
}

fn lost() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "The paired terminal disconnected.",
    )
}

#[cfg(test)]
mod tests;
