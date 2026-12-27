//! What went wrong in a window, and how it ended when nobody closed it.
//!
//! A window can live on after a panic or an error of the graphics. A note of
//! one never says that the window ended.
//!
//! The text of a panic can hold words of a person or a conversation. So a note
//! has the place in the code and the functions on the way there, and of the
//! text only its kind, from a list of texts that are the same for everyone.
//!
//! An open window has a mark that an ordinary end removes. A window that runs
//! out of stack, stops at once or is ended from outside runs no more code. Its
//! mark stays, and the next start writes down what became of it. When the
//! launcher `dev.ps1` still waits for the window, it adds the exit code to
//! the mark.
use chrono::{DateTime, Local};
use eframe::{Error, egui_wgpu::WgpuError};
use std::{
    backtrace::Backtrace,
    ffi::OsStr,
    fs::{self, File, TryLockError},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, ErrorKind, Write as _},
    panic::PanicHookInfo,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use togle_native_terminal::theme::save_desktop_setting;

/// The notes, in the data folder of the window.
const FILE: &str = "window-notes.txt";
/// The folder with the marks of open windows. `dev.ps1` knows this name too.
const MARKS: &str = "open-windows";
/// The file keeps this many notes.
const MOST: usize = 50;
/// How many functions a note names, and how long a name can be.
const WAY: usize = 60;
const LONGEST: usize = 160;
/// The thread that writes a note about another thread.
const WRITER: &str = "togle-crash-note";
/// A thread that panics waits this long at most until its place is safe. On a
/// busy disk the note comes later, and the end of the program waits for it.
const MOMENT: Duration = Duration::from_millis(50);
/// A program that ends waits this long at most for its last notes.
const PATIENCE: Duration = Duration::from_secs(3);
/// The same place gets no second note within this time.
const ONCE: Duration = Duration::from_secs(1);
/// Begins the last line of a note about something that came more than once.
const AGAIN_AT: &str = "\n  again, the last time: ";
/// Another window can write for a moment, or a virus scanner looks at a file.
const TURN: Duration = Duration::from_millis(2_500);
const TAKEN: Duration = Duration::from_millis(500);
const AGAIN: Duration = Duration::from_millis(10);
/// The start of a process comes from the system. Linux rounds it.
const SAME_START: u64 = 2_000;

/// How texts begin that Rust and the graphics library write themselves. The
/// values come after it. A more exact kind stands before a wider one.
const KINDS: &[&str] = &[
    "attempt to add with overflow",
    "attempt to subtract with overflow",
    "attempt to multiply with overflow",
    "attempt to divide with overflow",
    "attempt to negate with overflow",
    "attempt to shift left with overflow",
    "attempt to shift right with overflow",
    "attempt to divide by zero",
    "attempt to calculate the remainder with a divisor of zero",
    "attempt to calculate the remainder with overflow",
    "called `Option::unwrap()` on a `None` value",
    "called `Result::unwrap()` on an `Err` value: PoisonError",
    "called `Result::unwrap()` on an `Err` value",
    "called `Result::unwrap_err()` on an `Ok` value",
    "index out of bounds",
    "range start index",
    "range end index",
    "slice index starts at",
    "start byte index",
    "end byte index",
    "byte index",
    "copy_from_slice: source slice length",
    "source slice length",
    "mid > len",
    "chunk size must be non-zero",
    "removal index",
    "insertion index",
    "swap_remove index",
    "already borrowed",
    "already mutably borrowed",
    "RefCell already borrowed",
    "RefCell already mutably borrowed",
    "min > max",
    "assertion failed",
    "assertion `left == right` failed",
    "assertion `left != right` failed",
    "internal error: entered unreachable code",
    "not implemented",
    "not yet implemented",
    "explicit panic",
    "capacity overflow",
    "user-provided comparison function does not correctly implement a total order",
    "overflow when adding duration to instant",
    "overflow when adding durations",
    "overflow when subtracting duration from instant",
    "overflow when subtracting durations",
    "cannot access a Thread Local Storage value during or after destruction",
    "failed to spawn thread",
    "a scoped thread panicked",
    "panic in a function that cannot unwind",
    "panic in a destructor during cleanup",
    "wgpu error: Out of Memory",
    "wgpu error: Validation Error",
    "wgpu error",
];
const OTHER_KIND: &str = "another text, which is not kept";
/// The program stops at once after a panic of this kind.
const LAST: [&str; 2] = [
    "panic in a function that cannot unwind",
    "panic in a destructor during cleanup",
];

/// The notes of the window of this program.
static NOTES: OnceLock<Notes> = OnceLock::new();
/// How many threads write a note now.
static WRITERS: AtomicUsize = AtomicUsize::new(0);
/// A thread looks for the names of functions.
static NAMING: AtomicBool = AtomicBool::new(false);
/// What got a note within the last second.
static RECENT: Mutex<Vec<(u64, Instant)>> = Mutex::new(Vec::new());

fn kind(text: Option<&str>) -> &'static str {
    let known = |text: &str| KINDS.iter().find(|kind| text.starts_with(**kind)).copied();
    text.and_then(known).unwrap_or(OTHER_KIND)
}

/// The kind of an error that ends the window. Its text stays out.
fn reason(error: &Error) -> &'static str {
    match error {
        Error::AppCreation(_) => "the app could not start in its window",
        Error::Winit(_) => "the system refused the window",
        Error::WinitEventLoop(_) => "the event loop of the window failed",
        Error::GraphicsFailed => "the graphics failed again and again",
        Error::Wgpu(WgpuError::RequestAdapterError(_)) => "no graphics adapter",
        Error::Wgpu(WgpuError::CustomNativeAdapterSelectionError(_)) => "no CPU graphics adapter",
        Error::Wgpu(WgpuError::NoSurfaceFormatsAvailable) => "no format for the graphics surface",
        Error::Wgpu(WgpuError::RequestDeviceError(_)) => "no graphics device",
        Error::Wgpu(WgpuError::CreateSurfaceError(_)) => "no graphics surface",
        Error::Wgpu(WgpuError::HandleError(_)) => "no handle of the window for the graphics",
    }
}

/// What an exit code of the system means.
fn meaning(code: u32) -> &'static str {
    match code {
        0 => "an ordinary code, without the usual last steps",
        1 => "an error, or ended from outside",
        101 => "a panic",
        0x4001_0004 => "ended together with the Windows session",
        0xC000_0005 => "access violation",
        0xC000_00FD => "stack overflow",
        0xC000_013A => "ended together with its console",
        0xC000_0374 => "damaged memory",
        0xC000_0409 => "stopped at once (abort)",
        0xFFFF_FFFF => "ended from outside",
        _ => "no known meaning",
    }
}

/// Writes down how earlier windows ended, and from now on also how this one
/// does. Whatever fails here never keeps the window from opening.
pub(crate) fn watch() -> Option<OpenWindow> {
    let notes = Notes {
        folder: togle_native_host::dev_home().ok()?,
        build: build(),
    };
    let _ = NOTES.set(notes.clone());
    let own = notes.clone();
    // A developer who asks for the whole text of a panic gets it.
    let earlier = std::env::var_os("RUST_BACKTRACE").map(|_| std::panic::take_hook());
    std::panic::set_hook(Box::new(move |panic| {
        own.panicked(panic);
        match &earlier {
            Some(earlier) => earlier(panic),
            None => tell(panic),
        }
    }));
    let _ = notes.settle();
    let mark = notes.mark().ok();
    Some(OpenWindow { notes, mark })
}

/// The line that Rust prints for a panic, without the text. The launcher keeps
/// what the window prints in a file.
fn tell(panic: &PanicHookInfo<'_>) {
    let thread = std::thread::current();
    let thread = thread.name().unwrap_or("<unnamed>");
    if let Some(place) = panic.location() {
        let _ = writeln!(io::stderr(), "\nthread '{thread}' panicked at {place}");
    }
}

/// Writes down an error of the graphics. The window goes on, so this waits for
/// nothing. Any thread can call it, also with locks of the graphics.
pub(crate) fn graphics(kind: &'static str) {
    let Some(notes) = NOTES.get().filter(|_| !just_now(&kind)) else {
        return;
    };
    let notes = notes.clone();
    beside(move || {
        let lines = [("kind", kind), ("build", &notes.build)];
        let what = "an error of the graphics";
        let note = note(&now(), std::process::id(), what, &lines);
        let _ = notes.complete("", &note);
    });
}

/// One thread at a time looks for the names of functions.
struct Naming;

impl Naming {
    fn begin() -> Option<Self> {
        (!NAMING.swap(true, Ordering::Acquire)).then_some(Self)
    }
}

impl Drop for Naming {
    fn drop(&mut self) {
        NAMING.store(false, Ordering::Release);
    }
}

/// Runs `work` on a thread of its own. The program waits for it at its end.
fn beside(work: impl FnOnce() + Send + 'static) -> bool {
    struct Writing;
    impl Drop for Writing {
        fn drop(&mut self) {
            WRITERS.fetch_sub(1, Ordering::Release);
        }
    }
    WRITERS.fetch_add(1, Ordering::Relaxed);
    let writing = Writing;
    let writer = std::thread::Builder::new().name(WRITER.to_owned());
    let started = writer.spawn(move || {
        let _writing = writing;
        work();
    });
    started.is_ok()
}

/// Waits for the notes that are on their way.
fn finish(limit: Duration) {
    let late = Instant::now() + limit;
    while WRITERS.load(Ordering::Acquire) > 0 && Instant::now() < late {
        std::thread::sleep(AGAIN);
    }
}

/// Whether the same thing got a note within the last second. It never waits,
/// because the thread that asks can be one that panics.
fn just_now(what: &impl Hash) -> bool {
    let Ok(mut recent) = RECENT.try_lock() else {
        return false;
    };
    let mut hash = DefaultHasher::new();
    what.hash(&mut hash);
    let what = hash.finish();
    recent.retain(|(_, at)| at.elapsed() < ONCE);
    let known = recent.iter().any(|(one, _)| *one == what);
    if !known {
        recent.push((what, Instant::now()));
    }
    known
}

/// Goes when the window ends in an ordinary way.
pub(crate) struct OpenWindow {
    notes: Notes,
    mark: Option<PathBuf>,
}

impl OpenWindow {
    /// The window ends with an error, but the program still ends by itself.
    pub fn failed(&self, error: &Error) {
        let lines = [("kind", reason(error)), ("build", &self.notes.build)];
        let note = note(&now(), std::process::id(), "an error of the window", &lines);
        let _ = self.notes.complete("", &note);
    }
}

impl Drop for OpenWindow {
    fn drop(&mut self) {
        finish(PATIENCE);
        // After a panic the mark waits for the exit code.
        if !std::thread::panicking()
            && let Some(mark) = &self.mark
        {
            let _ = patient(|| fs::remove_file(mark));
        }
    }
}

#[derive(Clone)]
struct Notes {
    folder: PathBuf,
    build: String,
}

impl Notes {
    /// Runs on the thread that panics, with all the locks that this one holds.
    /// So another thread does the work, and a panic there does no harm.
    ///
    /// The window can live on after a panic. So this one waits only until the
    /// place is on the disk, and the names of the functions follow.
    fn panicked(&self, panic: &PanicHookInfo<'_>) {
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("without a name");
        let place = panic.location();
        if thread == WRITER || just_now(&place.map(|at| (at.file(), at.line(), at.column()))) {
            return;
        }
        let thread = thread.to_owned();
        let place = place.map(|at| (at.file().to_owned(), at.line(), at.column()));
        let kind = kind(panic.payload_as_str());
        // The search for the names holds a lock that the next panic would wait
        // for. That one goes without its names.
        let names = Naming::begin();
        let stack = names.as_ref().map(|_| Backtrace::force_capture());
        let notes = self.clone();
        let (safe, wait) = mpsc::sync_channel(1);
        let writes = beside(move || {
            let place = place.map_or_else(String::new, |(file, line, column)| {
                format!("{}:{line}:{column}", in_the_code(&file))
            });
            let lines = [
                ("place", place.as_str()),
                ("kind", kind),
                ("thread", &thread),
                ("build", &notes.build),
            ];
            let note = note(&now(), std::process::id(), "a panic", &lines);
            let begun = notes.begin(&note);
            let _ = safe.send(());
            if begun.is_err() {
                return;
            }
            // The hook from before prints now. The search for the names holds
            // a lock that it needs.
            let Some(stack) = stack else {
                return;
            };
            std::thread::sleep(AGAIN);
            let stack = stack.to_string();
            drop(names);
            let way = way(&stack);
            let way = if way.is_empty() {
                "this build has no names".to_owned()
            } else {
                way.join("\n       ")
            };
            let _ = notes.complete(&note, &format!("{note}\n  way: {way}"));
        });
        if writes {
            let _ = wait.recv_timeout(MOMENT);
        }
        // The program stops right after these.
        if LAST.contains(&kind) {
            finish(PATIENCE);
        }
    }

    /// Writes down what is known at once. A place that this window has a note
    /// of already is safe.
    fn begin(&self, note: &str) -> io::Result<()> {
        // A note without a turn is better than none.
        let _turn = self.turn().ok();
        let mut notes = self.read()?;
        if notes.iter().any(|one| said(one).starts_with(said(note))) {
            return Ok(());
        }
        notes.push(note.to_owned());
        self.save(&notes)
    }

    /// Puts the `whole` note in the place of the one that is `begun`. When it
    /// says the same as an earlier one of this window, that one gets the time.
    /// So a page that fails again and again does not push out other notes.
    fn complete(&self, begun: &str, whole: &str) -> io::Result<()> {
        let _turn = self.turn().ok();
        let mut notes = self.read()?;
        let same = |one: &String| {
            let first = one.split(AGAIN_AT).next().unwrap_or_default();
            said(first) == said(whole)
        };
        if let Some(one) = notes.iter_mut().rfind(|one| same(one)) {
            let first = one.split(AGAIN_AT).next().unwrap_or_default();
            *one = format!("{first}{AGAIN_AT}{}", now());
        } else if let Some(one) = notes.iter_mut().rfind(|one| *one == begun) {
            *one = whole.to_owned();
        } else {
            notes.push(whole.to_owned());
        }
        self.save(&notes)
    }

    /// Writes down the windows whose mark is still there without them.
    fn settle(&self) -> io::Result<()> {
        let folder = self.folder.join(MARKS);
        if !folder.is_dir() {
            return Ok(());
        }
        let _turn = self.turn()?;
        let mut left: Vec<_> = fs::read_dir(folder)?
            .filter_map(|entry| Mark::read(entry.ok()?.path()))
            .filter(|mark| !mark.is_open())
            .collect();
        if left.is_empty() {
            return Ok(());
        }
        left.sort_by_key(|mark| mark.began);
        let mut notes = self.read()?;
        for mark in &left {
            // An earlier start could have written it without removing the mark.
            let which = mark.which();
            if !notes.iter().any(|note| note.ends_with(&which)) {
                notes.push(mark.note(&which));
            }
        }
        self.save(&notes)?;
        for mark in left {
            let _ = patient(|| fs::remove_file(&mark.path));
        }
        Ok(())
    }

    /// This window is open from now on.
    fn mark(&self) -> io::Result<PathBuf> {
        let own = std::process::id();
        let began = togle_native_host::program_began(own).unwrap_or(0);
        let mark = self.folder.join(MARKS).join(format!("{own}-{began}"));
        save_desktop_setting(&mark, &self.build)?;
        Ok(mark)
    }

    /// One window at a time changes the notes.
    fn turn(&self) -> io::Result<Turn> {
        let folder = self.folder.join(MARKS);
        fs::create_dir_all(&folder)?;
        let mut turn = File::options();
        let turn = turn.create(true).truncate(false).write(true);
        let turn = turn.open(folder.join("turn"))?;
        let late = Instant::now() + TURN;
        loop {
            match turn.try_lock() {
                Ok(()) => return Ok(Turn(turn)),
                Err(TryLockError::WouldBlock) if Instant::now() < late => {
                    std::thread::sleep(AGAIN);
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The notes in the file. An empty line is between two.
    fn read(&self) -> io::Result<Vec<String>> {
        let bytes = match patient(|| fs::read(self.folder.join(FILE))) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            bytes => bytes?,
        };
        let text = String::from_utf8_lossy(&bytes);
        let notes = text.split("\n\n").map(str::trim);
        let notes = notes.filter(|note| !note.is_empty());
        Ok(notes.map(str::to_owned).collect())
    }

    /// Saves the last ones as a whole file.
    fn save(&self, notes: &[String]) -> io::Result<()> {
        let last = notes[notes.len().saturating_sub(MOST)..].join("\n\n");
        let path = self.folder.join(FILE);
        patient(|| save_desktop_setting(&path, &last))
    }
}

struct Turn(File);

impl Drop for Turn {
    fn drop(&mut self) {
        // Windows frees the lock of a closed file at some later time.
        let _ = self.0.unlock();
    }
}

/// What an open window leaves when it can't say goodbye.
struct Mark {
    path: PathBuf,
    pid: u32,
    /// In milliseconds since 1970. Zero when the system did not tell.
    began: u64,
    build: String,
    /// When it ended and its exit code, from the launcher.
    ended: Option<(u64, u32)>,
}

impl Mark {
    fn read(path: PathBuf) -> Option<Self> {
        let (pid, began) = path.file_name()?.to_str()?.split_once('-')?;
        let (pid, began) = (pid.parse().ok()?, began.parse().ok()?);
        let text = fs::read_to_string(&path).unwrap_or_default();
        let mut lines = text.lines();
        let build = one_line(lines.next().unwrap_or_default());
        let ended = lines.find_map(|line| {
            let (at, code) = line.strip_prefix("ended ")?.split_once(' ')?;
            // PowerShell writes a large code as a negative number.
            Some((at.parse().ok()?, code.trim().parse::<i64>().ok()? as u32))
        });
        Some(Self {
            path,
            pid,
            began,
            build,
            ended,
        })
    }

    /// The system gives the number of a process to another one later. That one
    /// began at another time.
    fn is_open(&self) -> bool {
        togle_native_host::program_began(self.pid).is_some_and(|began| {
            began == 0 || self.began == 0 || began.abs_diff(self.began) <= SAME_START
        })
    }

    fn which(&self) -> String {
        format!("  open since: {}, process {}", time(self.began), self.pid)
    }

    fn note(&self, which: &str) -> String {
        let (at, code) = match self.ended {
            Some((at, code)) => {
                // The codes of Windows are known in this form.
                let number = if code < 0x1_0000 {
                    code.to_string()
                } else {
                    format!("{code:#X}")
                };
                (time(at), number + ", " + meaning(code))
            }
            None => (
                now(),
                "not known. The time is the one of the next start. A sign-out or a shutdown of the computer also looks like this"
                    .to_owned(),
            ),
        };
        let lines = [("exit code", code.as_str()), ("build", &self.build)];
        note(&at, self.pid, "ended without closing", &lines) + "\n" + which
    }
}

/// A first line, and below it what is known.
fn note(at: &str, pid: u32, what: &str, lines: &[(&str, &str)]) -> String {
    let mut note = format!("{at}, window {pid}: {what}");
    for (name, value) in lines.iter().filter(|(_, value)| !value.is_empty()) {
        note = note + "\n  " + name + ": " + &one_line(value);
    }
    note
}

/// A note without its time.
fn said(note: &str) -> &str {
    note.split_once(", ").map_or(note, |(_, said)| said)
}

fn one_line(text: &str) -> String {
    let text = text.chars().filter(|letter| !letter.is_control());
    text.take(LONGEST).collect()
}

fn now() -> String {
    written(Local::now())
}

fn time(since_1970: u64) -> String {
    let at = i64::try_from(since_1970).ok();
    let at = at.and_then(DateTime::from_timestamp_millis);
    at.map_or_else(String::new, |at| written(at.with_timezone(&Local)))
}

fn written(at: DateTime<Local>) -> String {
    at.format("%Y-%m-%d %H:%M:%S %:z").to_string()
}

/// What tells this build from others. The launcher keeps each program in a
/// folder with the SHA-256 of the program as its name.
fn build() -> String {
    let program = std::env::current_exe().ok();
    let folder = program.as_deref().and_then(Path::parent);
    let folder = folder.and_then(Path::file_name).and_then(OsStr::to_str);
    let hash = |name: &&str| name.len() == 64 && name.bytes().all(|byte| byte.is_ascii_hexdigit());
    let program = folder
        .filter(hash)
        .map_or_else(String::new, |name| format!("{}, ", &name[..12]));
    let checks = if cfg!(debug_assertions) { "on" } else { "off" };
    let level = env!("TOGLE_OPT_LEVEL");
    format!("{program}debug assertions {checks}, optimization level {level}")
}

/// A place in the code without the folders of the computer that built it.
fn in_the_code(file: &str) -> String {
    let file = file.replace('\\', "/");
    let after = |mark: &str| file.split_once(mark).map(|(_, rest)| rest);
    let below = |rest: &str| rest.split_once('/').map(|(_, rest)| rest.to_owned());
    after("/registry/src/")
        .or_else(|| file.strip_prefix("/rustc/"))
        .and_then(below)
        .or_else(|| after("/git/checkouts/").map(str::to_owned))
        .unwrap_or(file)
}

/// The names of the functions in a printed stack, from the one that panicked.
fn way(stack: &str) -> Vec<String> {
    let names = stack.lines().map(str::trim).filter_map(|line| {
        let name = match line.split_once(": ") {
            Some((number, name)) if number.bytes().all(|byte| byte.is_ascii_digit()) => name,
            // The file of the function above it.
            _ if line.starts_with("at ") => return None,
            _ => line,
        };
        let hash = |hash: &str| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        let name = match name.rsplit_once("::h") {
            Some((name, end)) if hash(end) => name,
            _ => name,
        };
        (!name.is_empty() && name != "<unknown>").then(|| one_line(name))
    });
    let mut names: Vec<_> = names.collect();
    // The panic itself comes first.
    let of_the_panic = |name: &String| {
        name.contains("panicking::") && !name.contains("catch_unwind") && !name.contains("::try")
    };
    let first = &names[..names.len().min(24)];
    if let Some(last) = first.iter().rposition(of_the_panic) {
        names.drain(..=last);
    }
    names.truncate(WAY);
    names
}

/// Tries again while another program has the file open for a moment.
fn patient<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let late = Instant::now() + TAKEN;
    loop {
        match work() {
            Err(error) if error.kind() == ErrorKind::PermissionDenied && Instant::now() < late => {
                std::thread::sleep(AGAIN);
            }
            done => return done,
        }
    }
}

#[cfg(test)]
mod tests;
