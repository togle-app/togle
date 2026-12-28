//! Who holds the locks of one Codex home. All sessions share the answers, so
//! ten sessions that look for their conversation ask as often as one.
use super::{
    Program,
    ask::{self, Holder},
    name, taken,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// How long an answer counts while its program runs and nobody saw the lock
/// free. A lock passes from one running program to another only when a person
/// opens the conversation of one terminal in another. Such a change may take
/// this long to be found. With seven terminals the questions then take about
/// one percent of one processor. An answer from before never names anything:
/// `proven` and `writer` ask again about every lock that counts.
const KNOWN: Duration = Duration::from_secs(30);
/// The same when several programs had the file open. One of them may only
/// have read it, such as a virus scanner.
const UNCLEAR: Duration = Duration::from_secs(5);
/// Nobody waits longer than this for the answer to a question of somebody
/// else. Without it no conversation of this home can be named, since the lock
/// can belong to any program. On a busy computer one takes up to 1.5 seconds.
const PATIENCE: Duration = Duration::from_secs(5);
/// More locks than this name nobody. So many questions would take seconds.
const MOST: usize = 16;

/// A file that has been locked at every look since the first one.
#[derive(Default)]
struct Lock {
    /// Since when somebody asks about it.
    asking: Option<Instant>,
    /// When somebody asked last, and what Windows said.
    answer: Option<(Instant, Holder)>,
}

impl Lock {
    /// Whether the answer is from after `start` or at most `age` older.
    fn known(&self, start: Instant, age: Duration) -> bool {
        self.answer.as_ref().is_some_and(|(asked, holder)| {
            let old = start.saturating_duration_since(*asked);
            old <= age
                && match holder {
                    Holder::One(program) => program.runs(),
                    Holder::Unclear(_) | Holder::Unknown => old <= UNCLEAR,
                }
        })
    }
}

#[derive(Default)]
struct Locks {
    looked: Option<Instant>,
    held: BTreeMap<String, Lock>,
    #[cfg(test)]
    questions: usize,
}

#[derive(Default)]
struct Home {
    locks: Mutex<Locks>,
    answered: Condvar,
}

/// One entry for each Codex home on this computer.
static HOMES: LazyLock<Mutex<HashMap<PathBuf, Arc<Home>>>> = LazyLock::new(Mutex::default);

fn home(folder: &Path) -> Arc<Home> {
    let mut homes = HOMES.lock().unwrap();
    Arc::clone(homes.entry(folder.to_owned()).or_default())
}

/// One question. Nobody holds the locks of the home meanwhile, so whoever has
/// all answers already goes on.
struct Question<'a> {
    home: &'a Home,
    id: String,
    asked: Instant,
    answer: Option<Holder>,
}

impl Drop for Question<'_> {
    fn drop(&mut self) {
        let mut locks = self.home.locks.lock().unwrap();
        // A lock that somebody saw free meanwhile is another one by now.
        let same = |lock: &&mut Lock| lock.asking == Some(self.asked);
        if let Some(lock) = locks.held.get_mut(&self.id).filter(same) {
            match self.answer.take() {
                Some(holder) => {
                    lock.asking = None;
                    lock.answer = Some((self.asked, holder));
                }
                None => {
                    locks.held.remove(&self.id);
                }
            }
        }
        self.home.answered.notify_all();
    }
}

impl Home {
    /// Notes which files are locked now. Whoever waited here for another look
    /// takes over what that one saw.
    fn look(&self, folder: &Path, start: Instant) -> Option<MutexGuard<'_, Locks>> {
        let mut locks = self.locks.lock().unwrap();
        if locks.looked.is_some_and(|looked| looked >= start) {
            return Some(locks);
        }
        locks.looked = None;
        // Somebody else can lock a file that is free now, so its answer goes.
        let mut before = std::mem::take(&mut locks.held);
        let now = Instant::now();
        for file in fs::read_dir(folder).ok()? {
            let file = file.ok()?;
            let path = file.path();
            if let Some(id) = name(&path)
                && file.file_type().ok()?.is_file()
                && taken(&path)
            {
                let lock = before.remove(id).unwrap_or_default();
                locks.held.insert(id.to_owned(), lock);
            }
        }
        locks.looked = Some(now);
        Some(locks)
    }

    /// Looks, and asks about every lock whose answer is older than `age` at
    /// `start`. Two that need the same answer ask once.
    fn ask(
        &self,
        folder: &Path,
        start: Instant,
        age: Duration,
        skip: impl Fn(&str) -> bool,
    ) -> Option<MutexGuard<'_, Locks>> {
        let mut locks = self.look(folder, start)?;
        loop {
            let wanted = locks.held.iter_mut().filter(|(id, _)| !skip(id));
            let mut missing: Vec<_> = wanted.collect();
            if missing.len() > MOST {
                return None;
            }
            missing.retain(|(_, lock)| !lock.known(start, age));
            if missing.is_empty() {
                return Some(locks);
            }
            let next = missing.iter().position(|(_, lock)| lock.asking.is_none());
            let Some(next) = next else {
                // All of them have to come, so the oldest question decides.
                let since = missing.iter().filter_map(|(_, lock)| lock.asking).min()?;
                let left = PATIENCE.checked_sub(since.elapsed())?;
                locks = self.answered.wait_timeout(locks, left).unwrap().0;
                continue;
            };
            let (id, lock) = missing.swap_remove(next);
            let asked = Instant::now();
            lock.asking = Some(asked);
            let mut question = Question {
                home: self,
                id: id.clone(),
                asked,
                answer: None,
            };
            #[cfg(test)]
            {
                locks.questions += 1;
            }
            drop(locks);
            question.answer = ask::holder(&folder.join(format!("{}.lock", question.id)));
            drop(question);
            locks = self.locks.lock().unwrap();
        }
    }
}

impl Locks {
    /// The locks that this program holds. `None` when it may have another one.
    fn of(&self, program: Program, skip: impl Fn(&str) -> bool) -> Option<Vec<&str>> {
        let mut own = Vec::new();
        for (id, lock) in self.held.iter().filter(|(id, _)| !skip(id)) {
            match &lock.answer.as_ref()?.1 {
                Holder::One(holder) if *holder == program => own.push(id.as_str()),
                // The number belonged to another program at one of the times.
                Holder::One(holder) if holder.pid == program.pid => return None,
                Holder::Unclear(pids) if pids.contains(&program.pid) => return None,
                Holder::Unknown => return None,
                Holder::One(_) | Holder::Unclear(_) => {}
            }
        }
        Some(own)
    }

    /// All locks that this program holds, sorted. `None` when it may have an
    /// unknown or unclear lock.
    fn all(&self, program: Program) -> Option<Vec<String>> {
        let mut own: Vec<String> = self
            .of(program, |_| false)?
            .into_iter()
            .map(str::to_owned)
            .collect();
        if own.is_empty() {
            return None;
        }
        own.sort_unstable();
        own.dedup();
        Some(own)
    }

    #[cfg(test)]
    fn only(&self, program: Program) -> Option<String> {
        let mut own = self.all(program)?;
        (own.len() == 1).then(|| own.pop().unwrap())
    }
}

/// The conversations that this program seems to have open, by what is known,
/// and which files are locked.
pub(super) fn likely_all(folder: &Path, program: Program) -> (Option<Vec<String>>, Vec<String>) {
    let home = home(folder);
    let owned = home
        .ask(folder, Instant::now(), KNOWN, |_| false)
        .and_then(|locks| locks.all(program));
    let locks = home.locks.lock().unwrap();
    (owned, locks.held.keys().cloned().collect())
}

/// The conversation that this program seems to have open, by what is known,
/// and which files are locked.
pub(super) fn likely(folder: &Path, program: Program) -> (Option<String>, Vec<String>) {
    let (owned, held) = likely_all(folder, program);
    let thread = owned.and_then(|mut own| (own.len() == 1).then(|| own.pop().unwrap()));
    (thread, held)
}

/// The conversations that this program has open right now.
pub(super) fn proven_all(folder: &Path, program: Program) -> Option<Vec<String>> {
    let home = home(folder);
    let locks = home.ask(folder, Instant::now(), Duration::ZERO, |_| false)?;
    locks.all(program)
}

/// The conversation that this program has open right now.
pub(super) fn proven(folder: &Path, program: Program) -> Option<String> {
    let mut own = proven_all(folder, program)?;
    (own.len() == 1).then(|| own.pop().unwrap())
}

/// The program that writes to this conversation now, unless it also writes to
/// one that is none of these children. Whoever types into its terminal needs
/// this, so no earlier answer counts.
pub(super) fn writer(folder: &Path, id: &str, children: &HashSet<String>) -> Option<Program> {
    // One interactive root can have worker locks on its own PID. No other
    // independent or unrecognized thread may share the same terminal.
    let skip = |thread: &str| children.contains(thread) && thread != id;
    let home = home(folder);
    let start = Instant::now();
    for _ in 0..3 {
        drop(home.ask(folder, start, Duration::ZERO, |thread| {
            thread == id || skip(thread)
        })?);
        // The others can take seconds, so the conversation itself comes last.
        let locks = home.ask(folder, Instant::now(), Duration::ZERO, |thread| {
            thread != id
        })?;
        let mut held = locks.held.iter().filter(|(id, _)| !skip(id));
        if held.any(|(_, lock)| !lock.known(start, Duration::ZERO)) {
            // Another file was locked meanwhile.
            continue;
        }
        let (_, Holder::One(program)) = locks.held.get(id)?.answer.as_ref()? else {
            return None;
        };
        return (locks.of(*program, skip)? == [id] && program.runs()).then_some(*program);
    }
    None
}

/// How often Windows was asked about a home since the last call.
#[cfg(test)]
pub(in crate::cli) fn questions(folder: &Path) -> usize {
    std::mem::take(&mut home(folder).locks.lock().unwrap().questions)
}

#[cfg(test)]
mod tests;
