//! Files that the host keeps, written beside the work that changed them.
//!
//! A flush to a busy disk can take many seconds. A request of the host runs in
//! a [`Scope`]: its change counts at once, another thread writes the file, and
//! the request answers after `wait`, when the file is safe. So nobody who holds
//! the session table waits for a disk. Without a scope a save returns when the
//! file is written.
//!
//! A file is always the old one or the new one, never a part of it. A new file
//! gets its name when its content is safe, so a power loss leaves none that is
//! broken. Ask [`exists`] and [`waiting`] about a file of a request that still
//! runs.
use anyhow::{Context, Result, anyhow};
use std::{
    cell::RefCell,
    collections::HashMap,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Versions of all files count on, so a number never means two things.
static VERSION: AtomicU64 = AtomicU64::new(1);

type Make = Arc<dyn Fn() -> Result<Vec<u8>> + Send + Sync>;

#[derive(Clone)]
enum Work {
    /// The whole new content.
    File(Make),
    /// Writes everything that waits for this file by itself.
    Own(Arc<dyn Fn() -> Result<()> + Send + Sync>),
}

/// One version of one file.
type Ticket = (PathBuf, u64);

/// Another program can have the file open for a moment.
const TAKEN: Duration = Duration::from_millis(600);
/// Ends the name of a file that Togle can't read.
pub(crate) const DAMAGED: &str = ".damaged";
const AGAIN: Duration = Duration::from_secs(1);

struct File {
    /// The version that was asked for last, and the last one on the disk.
    last: u64,
    safe: u64,
    next: Option<Next>,
    /// What a reader has to see until it is on the disk.
    latest: Option<Make>,
    failed: Option<(u64, String)>,
    writing: bool,
    waiters: usize,
}

impl File {
    /// Everything before `version` is on the disk.
    fn new(version: u64) -> Self {
        Self {
            last: version,
            safe: version - 1,
            next: None,
            latest: None,
            failed: None,
            writing: false,
            waiters: 0,
        }
    }
}

struct Next {
    version: u64,
    work: Work,
    /// Files that have to be safe before this one counts.
    after: Vec<Ticket>,
    /// Someone waits for this one version. It is not tried again.
    once: bool,
}

#[derive(Default)]
struct Files {
    files: Mutex<HashMap<PathBuf, File>>,
    changed: Condvar,
}

static FILES: LazyLock<Files> = LazyLock::new(Files::default);

#[derive(Default)]
struct Open {
    tickets: Vec<Ticket>,
    first: Vec<Ticket>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

/// The saves of one request. Open it before the lock of the host and wait
/// after that lock is free again.
pub(crate) struct Scope(std::marker::PhantomData<*const ()>);

impl Scope {
    pub fn open() -> Self {
        OPEN.with(|open| *open.borrow_mut() = Some(Open::default()));
        Self(std::marker::PhantomData)
    }

    /// Returns when everything that this thread changed is on the disk.
    pub fn wait(self) -> Result<()> {
        self.later().wait()
    }

    /// For a thread that has more to do than to wait.
    pub fn later(self) -> Saves {
        let open = OPEN.with(|open| open.borrow_mut().take());
        Saves(open.unwrap_or_default().tickets)
    }
}

/// What one request saves.
#[derive(Default)]
pub(crate) struct Saves(Vec<Ticket>);

impl Saves {
    pub fn wait(self) -> Result<()> {
        let mut result = Ok(());
        for (path, version) in self.0 {
            result = result.and(FILES.wait(&path, version));
        }
        result
    }

    /// Whether `wait` returns at once.
    #[cfg(feature = "reach-setup")]
    pub fn ready(&self) -> bool {
        self.0
            .iter()
            .all(|(path, version)| FILES.over(path, *version))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        OPEN.with(|open| *open.borrow_mut() = None);
    }
}

/// Saves of this work return when they are on the disk, also with a lock. For
/// a record that has to be there before something that nobody can take back.
pub(crate) fn now<T>(work: impl FnOnce() -> T) -> T {
    let open = OPEN.with(|open| open.borrow_mut().take());
    let result = work();
    OPEN.with(|now| *now.borrow_mut() = open);
    result
}

/// Saves bytes that are ready.
pub(crate) fn bytes(path: &Path, bytes: Vec<u8>) -> Result<()> {
    file(path, move || Ok(bytes.clone()))
}

/// Saves what `make` returns. It runs on the thread that writes.
pub(crate) fn file(
    path: &Path,
    make: impl Fn() -> Result<Vec<u8>> + Send + Sync + 'static,
) -> Result<()> {
    FILES.save(path, Work::File(Arc::new(make)), false)
}

/// For a file that grows. `write` puts everything on the disk that is due by
/// then, so one flush can serve several requests.
pub(crate) fn own(
    path: &Path,
    write: impl Fn() -> Result<()> + Send + Sync + 'static,
) -> Result<()> {
    FILES.save(path, Work::Own(Arc::new(write)), false)
}

/// The same for a record that the later ones of this request refer to. They
/// reach the disk after it.
pub(crate) fn first(path: &Path, bytes: Vec<u8>) -> Result<()> {
    let make = Arc::new(move || Ok(bytes.clone()));
    FILES.save(path, Work::File(make), true)
}

/// Whether the file is there, or will be once the disk has it.
pub(crate) fn exists(path: &Path) -> std::io::Result<bool> {
    let files = FILES.files.lock().unwrap();
    let waits = files.get(path).is_some_and(|file| file.latest.is_some());
    drop(files);
    // What no longer waits is on the disk by now.
    Ok(waits || path.try_exists()?)
}

/// The content of a file that is not on the disk yet.
pub(crate) fn waiting(path: &Path) -> Option<Result<Vec<u8>>> {
    let make = FILES.files.lock().unwrap().get(path)?.latest.clone()?;
    Some(make())
}

/// What this file waits for now. Another thread can wait for that before it
/// writes something that refers to it.
pub(crate) fn so_far(path: &Path) -> Saves {
    let files = FILES.files.lock().unwrap();
    let last = files.get(path).map(|file| (path.to_owned(), file.last));
    Saves(last.into_iter().collect())
}

/// Runs work with files of its own beside the request.
pub(crate) fn beside(work: impl FnOnce() + Send + 'static) {
    if OPEN.with(|open| open.borrow().is_none()) {
        return work();
    }
    let task = Arc::new(Mutex::new(Some(work)));
    let run = {
        let task = task.clone();
        move || {
            let work = task.lock().unwrap().take();
            if let Some(work) = work {
                work();
            }
        }
    };
    let started = std::thread::Builder::new().name("togle-save".into());
    if started.spawn(run.clone()).is_err() {
        run();
    }
}

/// Before the host ends. A disk that never answers does not keep it open.
pub(crate) fn finish(limit: Duration) {
    let until = Instant::now() + limit;
    let mut files = FILES.files.lock().unwrap();
    while files.values().any(|file| file.writing) {
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return;
        };
        files = FILES.changed.wait_timeout(files, left).unwrap().0;
    }
}

/// Copies a damaged file to a free name beside it before a new one takes its
/// place, such as `tasks.json.damaged`. Nothing when the file is gone.
pub(crate) fn keep_damaged(path: &Path) -> Result<Option<PathBuf>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let kept = damaged(path)?;
    put(&kept, &bytes, || Ok(()))?;
    Ok(Some(kept))
}

/// Gives a damaged file such a name when no new one follows.
pub(crate) fn set_aside(path: &Path) -> Result<PathBuf> {
    let kept = damaged(path)?;
    let since = Instant::now();
    loop {
        match std::fs::rename(path, &kept) {
            Err(error)
                if error.kind() == ErrorKind::PermissionDenied && since.elapsed() < TAKEN =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            done => return Ok(done.map(|()| kept)?),
        }
    }
}

/// A free name for a damaged file.
fn damaged(path: &Path) -> Result<PathBuf> {
    let name = path.file_name().context("Missing the name of this file")?;
    for number in 1_u32.. {
        let mut name = name.to_owned();
        name.push(DAMAGED);
        if number > 1 {
            name.push(format!("-{number}"));
        }
        let free = path.with_file_name(name);
        if std::fs::symlink_metadata(&free).is_err() {
            return Ok(free);
        }
    }
    anyhow::bail!("There is no free name for this damaged file")
}

/// Puts the whole file in its place. `check` has the last word before that.
pub(crate) fn put(path: &Path, bytes: &[u8], check: impl FnOnce() -> Result<()>) -> Result<()> {
    let folder = path.parent().context("Missing the folder of this file")?;
    let mut next = tempfile::NamedTempFile::new_in(folder)?;
    next.write_all(bytes)?;
    next.as_file().sync_all()?;
    check()?;
    let since = Instant::now();
    loop {
        match next.persist(path) {
            Ok(_) => {
                // Not every file system lets a folder be flushed.
                #[cfg(unix)]
                if let Ok(folder) = std::fs::File::open(folder) {
                    let _ = folder.sync_all();
                }
                return Ok(());
            }
            Err(problem)
                if problem.error.kind() == ErrorKind::PermissionDenied
                    && cfg!(windows)
                    && since.elapsed() < TAKEN =>
            {
                next = problem.file;
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(problem) => return Err(problem.error.into()),
        }
    }
}

impl Files {
    fn save(&'static self, path: &Path, work: Work, first: bool) -> Result<()> {
        let after = OPEN.with(|open| open.borrow().as_ref().map(|open| open.first.clone()));
        let once = after.is_none();
        let mut files = self.files.lock().unwrap();
        let version = VERSION.fetch_add(1, Ordering::Relaxed);
        let file = files.entry(path.to_owned());
        let file = file.or_insert_with(|| File::new(version));
        file.last = version;
        file.latest = match &work {
            Work::File(make) => Some(make.clone()),
            Work::Own(_) => None,
        };
        file.next = Some(Next {
            version,
            work,
            after: after.unwrap_or_default(),
            once,
        });
        let writes = !std::mem::replace(&mut file.writing, true);
        self.changed.notify_all();
        drop(files);
        if once {
            if writes {
                self.write(path);
            }
            return self.wait(path, version);
        }
        let ticket = (path.to_owned(), version);
        OPEN.with(|open| {
            if let Some(open) = open.borrow_mut().as_mut() {
                if first {
                    open.first.push(ticket.clone());
                }
                open.tickets.push(ticket);
            }
        });
        if writes {
            let own = path.to_owned();
            let thread = std::thread::Builder::new().name("togle-save".into());
            if thread.spawn(move || self.write(&own)).is_err() {
                self.write(path);
            }
        }
        Ok(())
    }

    /// Writes the newest version until there is no newer one.
    fn write(&self, path: &Path) {
        loop {
            let mut files = self.files.lock().unwrap();
            let Some(file) = files.get_mut(path) else {
                return;
            };
            let Some(next) = file.next.take() else {
                file.writing = false;
                if file.waiters == 0 && file.failed.is_none() {
                    files.remove(path);
                }
                self.changed.notify_all();
                return;
            };
            drop(files);
            let mut result = Ok(());
            for (path, version) in &next.after {
                result = result.and(self.wait(path, *version));
            }
            let result = result.and_then(|()| match &next.work {
                Work::File(make) => put(path, &make()?, || Ok(())),
                Work::Own(write) => write(),
            });
            let mut files = self.files.lock().unwrap();
            let Some(file) = files.get_mut(path) else {
                return;
            };
            match result {
                Ok(()) => {
                    file.safe = next.version;
                    file.failed = None;
                    if file.last == next.version {
                        file.latest = None;
                    }
                    self.changed.notify_all();
                }
                Err(error) => {
                    file.failed = Some((next.version, format!("{error:#}")));
                    self.changed.notify_all();
                    let gone = path.parent().is_none_or(|folder| !folder.is_dir());
                    if file.next.is_some() {
                        continue;
                    }
                    if next.once || gone {
                        file.latest = None;
                        continue;
                    }
                    // The host already goes on with this version. Try again
                    // until it is saved or a newer one takes its place.
                    let waits = |files: &mut HashMap<PathBuf, File>| {
                        files.get(path).is_some_and(|file| file.next.is_none())
                    };
                    let (mut files, _) = self
                        .changed
                        .wait_timeout_while(files, AGAIN, waits)
                        .unwrap();
                    if let Some(file) = files.get_mut(path)
                        && file.next.is_none()
                    {
                        file.next = Some(next);
                    }
                }
            }
        }
    }

    /// Whether this version is on the disk or failed.
    #[cfg(feature = "reach-setup")]
    fn over(&self, path: &Path, version: u64) -> bool {
        let files = self.files.lock().unwrap();
        files.get(path).is_none_or(|file| {
            let failed = file.failed.as_ref();
            file.safe >= version || failed.is_some_and(|(failed, _)| *failed >= version)
        })
    }

    fn wait(&self, path: &Path, version: u64) -> Result<()> {
        let mut files = self.files.lock().unwrap();
        // A file that nobody writes any more is gone from the list.
        let Some(file) = files.get_mut(path) else {
            return Ok(());
        };
        file.waiters += 1;
        loop {
            let file = files.get_mut(path).expect("a file that someone waits for");
            let failed = file
                .failed
                .as_ref()
                .filter(|(failed, _)| *failed >= version)
                .map(|(_, error)| error.clone());
            if file.safe >= version || failed.is_some() {
                file.waiters -= 1;
                if file.waiters == 0 && !file.writing {
                    files.remove(path);
                }
                return match failed {
                    Some(error) => Err(anyhow!("This change is not saved yet: {error}")),
                    None => Ok(()),
                };
            }
            files = self.changed.wait(files).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::AtomicBool,
        mpsc::{channel, sync_channel},
    };

    /// A file whose content comes when the test says so, like a busy disk.
    fn slow(path: &Path, text: &'static str) -> std::sync::mpsc::Sender<()> {
        let (go, wait) = channel::<()>();
        let wait = Mutex::new(wait);
        file(path, move || {
            let _ = wait.lock().unwrap().recv();
            Ok(text.into())
        })
        .unwrap();
        go
    }

    #[test]
    fn a_save_without_a_scope_is_on_the_disk_when_it_returns() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("tasks.json");
        bytes(&path, b"one".to_vec())?;
        assert_eq!(std::fs::read(&path)?, b"one");
        assert!(waiting(&path).is_none());
        // Its caller keeps the old state after an error.
        let missing = root.path().join("no folder/tasks.json");
        assert!(bytes(&missing, b"two".to_vec()).is_err());
        assert!(waiting(&missing).is_none());
        Ok(())
    }

    #[test]
    fn a_request_goes_on_during_a_slow_flush_and_answers_after_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("tasks.json");
        bytes(&path, b"old".to_vec())?;
        let (answered, answer) = sync_channel(1);
        let (sent, go) = channel();
        let own = path.clone();
        let request = std::thread::spawn(move || {
            let scope = Scope::open();
            let _ = sent.send(slow(&own, "new"));
            let result = scope.wait();
            let _ = answered.send(());
            result
        });
        let go = go.recv()?;
        // The disk has the old file. A reader in the host sees the new one.
        assert_eq!(std::fs::read(&path)?, b"old");
        assert!(answer.recv_timeout(Duration::from_millis(80)).is_err());
        drop(go);
        answer.recv_timeout(Duration::from_secs(5))?;
        request.join().unwrap()?;
        assert_eq!(std::fs::read(&path)?, b"new");
        assert!(waiting(&path).is_none());
        Ok(())
    }

    #[test]
    fn the_newest_version_stays_and_the_ones_between_are_left_out() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("draft.json");
        bytes(&path, b"0".to_vec())?;
        let scope = Scope::open();
        let go = slow(&path, "1");
        for text in ["2", "3", "4"] {
            bytes(&path, text.into())?;
            assert_eq!(waiting(&path).unwrap()?, text.as_bytes());
        }
        drop(go);
        scope.wait()?;
        assert_eq!(std::fs::read(&path)?, b"4");
        Ok(())
    }

    #[test]
    fn a_new_file_counts_at_once_and_has_its_name_only_when_it_is_safe() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("7.json");
        assert!(!exists(&path)?);
        let busy = Arc::new(AtomicBool::new(true));
        let disk = busy.clone();
        let _scope = Scope::open();
        file(&path, move || {
            anyhow::ensure!(!disk.load(Ordering::Relaxed), "The disk is busy");
            Ok(b"seven".to_vec())
        })?;
        assert!(exists(&path)? && !path.exists());
        busy.store(false, Ordering::Relaxed);
        let since = Instant::now();
        while !path.exists() {
            anyhow::ensure!(since.elapsed() < Duration::from_secs(5), "It never came");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read(&path)?, b"seven");
        assert!(exists(&path)?);
        Ok(())
    }

    #[test]
    fn a_record_that_others_refer_to_reaches_the_disk_before_them() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (number, chat) = (root.path().join("number"), root.path().join("chat"));
        for path in [&number, &chat] {
            bytes(path, b"0".to_vec())?;
        }
        let (go, wait) = channel::<()>();
        let wait = Mutex::new(wait);
        let scope = Scope::open();
        FILES.save(
            &number,
            Work::File(Arc::new(move || {
                let _ = wait.lock().unwrap().recv();
                Ok(b"1".to_vec())
            })),
            true,
        )?;
        bytes(&chat, b"of 1".to_vec())?;
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(std::fs::read(&chat)?, b"0");
        drop(go);
        scope.wait()?;
        assert_eq!(std::fs::read(&number)?, b"1");
        assert_eq!(std::fs::read(&chat)?, b"of 1");
        Ok(())
    }

    #[test]
    fn a_failed_save_is_told_and_tried_again() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("tasks.json");
        bytes(&path, b"old".to_vec())?;
        let fails = Arc::new(AtomicBool::new(true));
        let scope = Scope::open();
        let broken = fails.clone();
        file(&path, move || {
            anyhow::ensure!(!broken.load(Ordering::Relaxed), "The disk is full");
            Ok(b"new".to_vec())
        })?;
        let error = scope.wait().unwrap_err().to_string();
        assert!(error.contains("The disk is full"), "{error}");
        fails.store(false, Ordering::Relaxed);
        let since = Instant::now();
        while std::fs::read(&path)? != b"new" {
            anyhow::ensure!(
                since.elapsed() < Duration::from_secs(5),
                "It never tried again"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}
