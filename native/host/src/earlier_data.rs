//! One copy of the data that an earlier version left, made before this version
//! changes any of it. It lies beside the data under the same names, so an
//! earlier version can go on from it.
//!
//! A mark says that this version has the data now. Without room for a copy
//! there is no mark, and the data stays as it is.
//!
//! A damaged mark says nothing. The data can be the one of an earlier version
//! or have changes of this one already. It gets a copy under another name, so
//! nobody takes that one for the earlier data.
//!
//! A copy can be the only way back, so nothing here deletes one. The only
//! exception is the copy of a host that an update still checked. Its name says
//! that no start took the data after it, and the next start makes a new one.
use crate::save;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use togle_session::{DamagedFile, Provider};

/// It goes up when a version keeps its data in another way than the one
/// before it.
const VERSION: u32 = 2;
const MARK: &str = "data-version.json";
const COPY: &str = "data-before-update";
/// A copy from a start that could not read the mark.
const UNSURE: &str = "data-copy";
/// A copy that is not complete yet.
const PARTIAL: &str = "data-before-update.partial";
/// Ends the name of a copy until this version may change the data.
const STAGED: &str = ".staged";
/// These folders are not in the copy. Their files can be made again, or no
/// version changes them or deletes them on its own: programs, the pictures of
/// messages and recordings. Pasted pictures go after a week, so the copy has
/// them.
const LEFT_OUT: [&str; 6] = [
    "agent-programs",
    "attachments",
    "hooks",
    "imported-chat-images",
    "meeting-audio",
    "tools",
];
/// So much stays free beside the copy, because the host goes on writing.
const SPARE: u64 = 64 * 1024 * 1024;
/// A virus scanner looks at each file that opens, so many of them wait there
/// at the same time.
const WORKERS: usize = 32;
/// The disk takes many files at once in one go.
const FLUSHERS: usize = 64;
/// Another program can have the mark open for a moment.
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5_000 });

#[derive(Default, Serialize, Deserialize)]
struct Mark {
    version: u32,
    /// The folder with the copy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy: Option<String>,
    /// The mark before this one was damaged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unread: Option<Unread>,
}

/// What a start with a damaged mark kept.
#[derive(Serialize, Deserialize)]
struct Unread {
    /// The damaged mark under its other name.
    mark: String,
    /// The folder with the copy of all data from then.
    copy: String,
}

/// One file of the data and its name below the folder.
struct Record {
    name: PathBuf,
    size: u64,
}

/// Copies the data of an earlier version once. `staged` is a host that may
/// not change anything yet. The next start looks at its copy again.
pub(crate) fn keep(root: &Path, staged: bool) -> Result<()> {
    let day = today();
    if damaged(root)? {
        return keep_unsure(root, staged, &day, free_space);
    }
    if let Some(copy) = keep_with(root, staged, &day, free_space)?
        && !staged
    {
        say(&copy);
    }
    Ok(())
}

fn today() -> String {
    let now = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now());
    now.format("%Y-%m-%d").to_string()
}

fn say(copy: &Path) {
    eprintln!(
        "Togle copied your data from the earlier version to {}.",
        copy.display()
    );
}

/// Whether a host copies this data now. It answers nobody until then.
pub(crate) fn copying(root: &Path) -> bool {
    root.join(PARTIAL).is_dir()
}

/// The same for the data that this program uses.
pub fn copies_data() -> bool {
    crate::codex::dev_home().is_ok_and(|root| copying(&root))
}

/// Where the copy is, as long as it is there.
pub(crate) fn copy_of(root: &Path) -> Option<PathBuf> {
    let copy = root.join(read_mark(root).ok()??.copy?);
    copy.is_dir().then_some(copy)
}

/// A host that an update checked has the data from now on.
///
/// This comes before the first change, also before the recovery of the
/// workspace. A recovery can stop halfway. With the mark after it, the next
/// start would take the data that is changed in part for the data of the
/// earlier version, and would delete the staged copy as an old one. When the
/// recovery fails, the mark names a copy that is complete, and the next start
/// tries the recovery again.
pub(crate) fn settle(root: &Path) -> Result<()> {
    if damaged(root)? {
        // The start made the copy already, and this one finds it.
        return keep_unsure(root, false, &today(), free_space);
    }
    if taken(root)? {
        return Ok(());
    }
    let Copies { finished, staged } = copies(root)?;
    match staged.last() {
        Some(copy) => {
            let copy = finish(copy)?;
            write_mark(root, Some(&copy))?;
            say(&copy);
        }
        None => write_mark(root, finished.last().map(PathBuf::as_path))?,
    }
    clear(&staged);
    Ok(())
}

/// What the last start with a damaged mark kept, for the person.
pub(crate) fn unread(root: &Path) -> Vec<DamagedFile> {
    let mark = read_mark(root).ok().flatten();
    let Some(Unread { mark, copy }) = mark.and_then(|mark| mark.unread) else {
        return Vec::new();
    };
    let file = |what: &str, name: String| DamagedFile {
        what: what.into(),
        kept: root.join(name),
    };
    let all = [
        file("Version of your data", mark),
        file("Copy that Togle made of your data", copy),
    ];
    all.into_iter().filter(|file| file.kept.exists()).collect()
}

/// Copies the data before anything changes it, and begins a new mark.
fn keep_unsure(
    root: &Path,
    staged: bool,
    day: &str,
    free: impl FnOnce(&Path) -> std::io::Result<u64>,
) -> Result<()> {
    let records = records(root)?;
    let _ = remove(&root.join(PARTIAL));
    // An update that checked this version made one, or a start that ended
    // before the new mark.
    let mut made = None;
    let mut before = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(UNSURE) || !entry.file_type()?.is_dir() {
            continue;
        }
        let waits = name.ends_with(STAGED);
        if made.is_none() && same(root, &entry.path(), &records)? {
            made = Some((entry.path(), waits));
        } else if waits {
            before.push(entry.path());
        }
    }
    let copy = match made {
        Some((copy, true)) if !staged => finish(&copy)?,
        Some((copy, _)) => copy,
        None => make(root, &records, free, || {
            let copy = unused(root, UNSURE, day);
            if staged {
                with_end(&copy, STAGED)
            } else {
                copy
            }
        })?,
    };
    clear(&before);
    if staged {
        return Ok(());
    }
    let mark = save::keep_damaged(&root.join(MARK))?.context("The mark is gone")?;
    save_mark(
        root,
        &Mark {
            version: VERSION,
            // Nobody knows which copy is the one from before this version.
            copy: None,
            unread: Some(Unread {
                mark: name_of(&mark).context("Missing the name of the mark")?,
                copy: name_of(&copy).context("Missing the name of the copy")?,
            }),
        },
    )?;
    eprintln!(
        "Togle could not read {}. It copied your data to {} before it changed anything.",
        root.join(MARK).display(),
        copy.display()
    );
    Ok(())
}

/// Returns the copy that it made or that this version now goes on from.
fn keep_with(
    root: &Path,
    staged: bool,
    day: &str,
    free: impl FnOnce(&Path) -> std::io::Result<u64>,
) -> Result<Option<PathBuf>> {
    if taken(root)? {
        return Ok(None);
    }
    let records = records(root)?;
    if records.is_empty() {
        if !staged {
            write_mark(root, None)?;
        }
        return Ok(None);
    }
    // `make` says when it stays.
    let _ = remove(&root.join(PARTIAL));
    let before = copies(root)?;
    for copy in &before.finished {
        if same(root, copy, &records)? {
            if !staged {
                write_mark(root, Some(copy))?;
                clear(&before.staged);
            }
            return Ok(None);
        }
    }
    for copy in &before.staged {
        if same(root, copy, &records)? {
            if staged {
                return Ok(None);
            }
            let copy = finish(copy)?;
            write_mark(root, Some(&copy))?;
            clear(&before.staged);
            return Ok(Some(copy));
        }
    }
    let copy = make(root, &records, free, || {
        let copy = unused(root, COPY, day);
        if staged {
            with_end(&copy, STAGED)
        } else {
            copy
        }
    })?;
    if !staged {
        write_mark(root, Some(&copy))?;
    }
    // The earlier version went on with the data after these.
    clear(&before.staged);
    Ok(Some(copy))
}

/// Makes a complete copy. The error says what the person can do.
fn make(
    root: &Path,
    records: &[Record],
    free: impl FnOnce(&Path) -> std::io::Result<u64>,
    name: impl FnOnce() -> PathBuf,
) -> Result<PathBuf> {
    let partial = root.join(PARTIAL);
    let size: u64 = records.iter().map(|record| record.size).sum();
    let needed = size.saturating_add(SPARE);
    let copied = (|| {
        remove(&partial)?;
        let room = free(root)?;
        if room < needed {
            return Err(NoRoom(needed - room).into());
        }
        copy_all(root, &partial, records)?;
        let copy = name();
        rename(&partial, &copy)?;
        Ok(copy)
    })();
    copied.map_err(|error: anyhow::Error| {
        let _ = remove(&partial);
        let full = |error: &std::io::Error| error.kind() == ErrorKind::StorageFull;
        let missing = match error.downcast_ref::<NoRoom>() {
            Some(NoRoom(missing)) => Some(*missing),
            // Something else filled the disk meanwhile.
            None if error.downcast_ref().is_some_and(full) => Some(needed),
            None => None,
        };
        match missing {
            Some(missing) => anyhow::anyhow!(
                "Free {} MB on the disk with {}, then start Togle again. This version copies your data before it changes it. Your data is unchanged.",
                missing.div_ceil(1024 * 1024),
                root.display()
            ),
            None => anyhow::anyhow!(
                "Togle could not copy your data before this update. Your data in {} is unchanged. {error:#}",
                root.display()
            ),
        }
    })
}

/// So many bytes are missing.
#[derive(Debug)]
struct NoRoom(u64);

impl std::fmt::Display for NoRoom {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(to, "{} bytes are missing", self.0)
    }
}

impl std::error::Error for NoRoom {}

/// Whether this version or a later one has the data already. A mark that is
/// there and can't be read is an error, because it could say so.
fn taken(root: &Path) -> Result<bool> {
    Ok(read_mark(root)?.is_some_and(|mark| mark.version >= VERSION))
}

/// Whether the mark is there and says nothing. One that nobody may read is an
/// error, and the data stays as it is.
fn damaged(root: &Path) -> Result<bool> {
    let since = Instant::now();
    loop {
        match taken(root) {
            Ok(_) => return Ok(false),
            Err(error) if !error.is::<std::io::Error>() => return Ok(true),
            Err(_) if since.elapsed() < WAIT => std::thread::sleep(Duration::from_millis(50)),
            Err(error) => {
                return Err(error.context(format!(
                    "Togle could not open {}. Close the program that uses it, then start Togle again. Your data is unchanged.",
                    root.join(MARK).display()
                )));
            }
        }
    }
}

fn read_mark(root: &Path) -> Result<Option<Mark>> {
    match fs::read(root.join(MARK)) {
        Ok(mark) => Ok(Some(serde_json::from_slice(&mark)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn write_mark(root: &Path, copy: Option<&Path>) -> Result<()> {
    let mark = Mark {
        version: VERSION,
        copy: copy.and_then(name_of),
        unread: None,
    };
    save_mark(root, &mark)
}

fn name_of(path: &Path) -> Option<String> {
    path.file_name().and_then(OsStr::to_str).map(str::to_owned)
}

fn save_mark(root: &Path, mark: &Mark) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    file.write_all(&serde_json::to_vec(mark)?)?;
    file.as_file().sync_all()?;
    file.persist(root.join(MARK))?;
    Ok(())
}

/// The complete copies, the oldest first.
#[derive(Default)]
struct Copies {
    /// This version may have changed the data after these.
    finished: Vec<PathBuf>,
    /// The data was still the data of the earlier version after these.
    staged: Vec<PathBuf>,
}

fn copies(root: &Path) -> Result<Copies> {
    let mut all = Copies::default();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(COPY) || name == PARTIAL || !entry.file_type()?.is_dir() {
            continue;
        }
        match name.ends_with(STAGED) {
            true => all.staged.push(entry.path()),
            false => all.finished.push(entry.path()),
        }
    }
    // The tenth copy of a day comes after the second.
    let age = |copy: &PathBuf| {
        let name = copy.file_name().unwrap_or_default().to_string_lossy();
        let mut parts = name[COPY.len()..].trim_end_matches(STAGED).split('-');
        let day: Vec<_> = parts.by_ref().take(4).map(str::to_owned).collect();
        (
            day,
            parts.next().and_then(|count| count.parse::<u32>().ok()),
        )
    };
    all.finished.sort_by_cached_key(age);
    all.staged.sort_by_cached_key(age);
    Ok(all)
}

/// Gives a staged copy the name that it keeps.
fn finish(staged: &Path) -> Result<PathBuf> {
    // The name has the ending, and only that is taken off.
    let copy = staged.with_extension("");
    ensure!(
        fs::symlink_metadata(&copy).is_err(),
        "{} is there already",
        copy.display()
    );
    rename(staged, &copy)?;
    Ok(copy)
}

/// Deletes staged copies that no longer show the data of the earlier version.
/// One that another program holds open stays, and nobody takes it for the
/// earlier data.
fn clear(staged: &[PathBuf]) {
    for copy in staged {
        let _ = remove(copy);
    }
}

fn with_end(copy: &Path, end: &str) -> PathBuf {
    let mut name = copy.as_os_str().to_owned();
    name.push(end);
    name.into()
}

fn unused(root: &Path, begin: &str, day: &str) -> PathBuf {
    let first = root.join(format!("{begin}-{day}"));
    let more = (2..).map(|count| root.join(format!("{begin}-{day}-{count}")));
    let mut names = std::iter::once(first).chain(more);
    let free = |name: &Path| fs::symlink_metadata(name).is_err();
    names
        .find(|name| free(name) && free(&with_end(name, STAGED)))
        .expect("there is always another number")
}

/// On Windows a folder keeps its name while a virus scanner still reads one
/// of the new files in it.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied && tries < 20 => tries += 1,
            done => return done,
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn remove(folder: &Path) -> Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// What an earlier version wrote down.
fn records(root: &Path) -> Result<Vec<Record>> {
    let mut all = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let known = name.to_string_lossy();
        if !is_folder(&entry)? {
            add(&mut all, root, PathBuf::from(name))?;
        } else if Provider::ALL.iter().any(|one| one.key() == known) {
            account_notes(&mut all, root, Path::new(&name))?;
        } else if !LEFT_OUT.contains(&&*known)
            && ![COPY, UNSURE].iter().any(|copy| known.starts_with(copy))
        {
            below(&mut all, root, PathBuf::from(name))?;
        }
    }
    all.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(all)
}

/// A link to a folder counts as one. Someone may have moved it to another disk.
fn is_folder(entry: &fs::DirEntry) -> Result<bool> {
    let kind = entry.file_type()?;
    if !kind.is_symlink() {
        return Ok(kind.is_dir());
    }
    match fs::metadata(entry.path()) {
        Ok(goal) => Ok(goal.is_dir()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn below(all: &mut Vec<Record>, root: &Path, folder: PathBuf) -> Result<()> {
    let whole = root.canonicalize()?;
    let mut linked = BTreeSet::new();
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        let path = root.join(&folder);
        // A link can lead back to a folder above it.
        if fs::symlink_metadata(&path)?.is_symlink() {
            let goal = path.canonicalize()?;
            if whole.starts_with(&goal) || !linked.insert(goal) {
                continue;
            }
        }
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let name = folder.join(entry.file_name());
            match is_folder(&entry)? {
                true => folders.push(name),
                false => add(all, root, name)?,
            }
        }
    }
    Ok(())
}

/// The sign-in, the settings and the conversations of an account belong to its
/// agent. Only Togle's own notes about it are in the copy.
fn account_notes(all: &mut Vec<Record>, root: &Path, provider: &Path) -> Result<()> {
    for entry in fs::read_dir(root.join(provider))? {
        let entry = entry?;
        let name = provider.join(entry.file_name());
        if !is_folder(&entry)? {
            add(all, root, name)?;
            continue;
        }
        for note in fs::read_dir(entry.path())? {
            let note = note?;
            let own = note.file_name().to_string_lossy().starts_with("togle-");
            if own && note.file_type()?.is_file() {
                add(all, root, name.join(note.file_name()))?;
            }
        }
    }
    Ok(())
}

fn add(all: &mut Vec<Record>, root: &Path, name: PathBuf) -> Result<()> {
    let ending = name.extension().and_then(OsStr::to_str);
    let short = name.file_name().and_then(OsStr::to_str).unwrap_or_default();
    // Another program holds a lock or a socket, and a file under a temporary
    // name is not finished.
    if matches!(ending, Some("lock" | "sock" | "pid" | "log")) || short.starts_with(".tmp") {
        return Ok(());
    }
    match fs::metadata(root.join(&name)) {
        Ok(data) if data.is_file() => all.push(Record {
            name,
            size: data.len(),
        }),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

/// Copies every file, reads each copy back and compares it. Everything is on the disk when
/// this returns.
fn copy_all(root: &Path, goal: &Path, records: &[Record]) -> Result<()> {
    folder(goal)?;
    for record in records {
        if let Some(parent) = record.name.parent() {
            folder(&goal.join(parent))?;
        }
    }
    each(records, WORKERS, |record| {
        let from = root.join(&record.name);
        let to = goal.join(&record.name);
        let done = copy_one(&from, &to, record.size);
        done.with_context(|| format!("Could not copy {}", record.name.display()))
    })?;
    each(records, FLUSHERS, |record| {
        let copy = goal.join(&record.name);
        match OpenOptions::new().write(true).open(copy) {
            // The window took this one away before it was copied.
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            copy => Ok(copy?.sync_all()?),
        }
    })?;
    sync_folders(goal)
}

/// Keeps the names of the copied files. Windows writes them with each file.
fn sync_folders(goal: &Path) -> Result<()> {
    if cfg!(unix) {
        let mut folders = vec![goal.to_owned()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    folders.push(entry.path());
                }
            }
            File::open(folder)?.sync_all()?;
        }
    }
    Ok(())
}

fn copy_one(from: &Path, to: &Path, size: u64) -> Result<()> {
    let mut source = match File::open(from) {
        // The window can take away a file of its own at any time.
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        source => source?,
    };
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut target = options.open(to)?;
    let mut part = buffer(size);
    let mut copied = part.clone();
    let mut at = 0;
    loop {
        let count = fill(&mut source, &mut part)?;
        if count == 0 {
            break;
        }
        target.write_all(&part[..count])?;
        target.seek(SeekFrom::Start(at))?;
        target.read_exact(&mut copied[..count])?;
        ensure!(part[..count] == copied[..count], "The copy is different");
        at += count as u64;
    }
    ensure!(target.metadata()?.len() == at, "The copy is different");
    Ok(())
}

/// Room for a small file as a whole or for a part of a large one.
fn buffer(size: u64) -> Vec<u8> {
    const MOST: u64 = 1024 * 1024;
    vec![0; size.clamp(1, MOST) as usize]
}

/// Reads until the part is full or the file ends.
fn fill(file: &mut File, part: &mut [u8]) -> std::io::Result<usize> {
    let mut count = 0;
    while count < part.len() {
        match file.read(&mut part[count..]) {
            Ok(0) => break,
            Ok(more) => count += more,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(count)
}

fn equal(one: &Path, other: &Path, size: u64) -> std::io::Result<bool> {
    let (mut one, mut other) = (File::open(one)?, File::open(other)?);
    let (mut part, mut its) = (buffer(size), buffer(size));
    loop {
        let count = fill(&mut one, &mut part)?;
        if fill(&mut other, &mut its)? != count || part[..count] != its[..count] {
            return Ok(false);
        }
        if count == 0 {
            return Ok(true);
        }
    }
}

/// Whether this copy has what the data has now.
fn same(root: &Path, copy: &Path, records: &[Record]) -> Result<bool> {
    let mut known = Vec::new();
    below(&mut known, copy, PathBuf::new())?;
    known.sort_by(|one, other| one.name.cmp(&other.name));
    let shape = |all: &[Record]| -> Vec<(PathBuf, u64)> {
        let all = all.iter();
        all.map(|one| (one.name.clone(), one.size)).collect()
    };
    if shape(&known) != shape(records) {
        return Ok(false);
    }
    let differs = AtomicBool::new(false);
    each(records, WORKERS, |record| {
        let (one, other) = (root.join(&record.name), copy.join(&record.name));
        if !equal(&one, &other, record.size)? {
            differs.store(true, Ordering::Relaxed);
        }
        Ok(())
    })?;
    Ok(!differs.into_inner())
}

/// Many small files take less time side by side.
fn each(
    records: &[Record],
    workers: usize,
    work: impl Fn(&Record) -> Result<()> + Sync,
) -> Result<()> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..workers.min(records.len()) {
            scope.spawn(|| {
                while let Some(record) = records.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Err(error) = work(record) {
                        next.store(records.len(), Ordering::Relaxed);
                        let mut failed = failed.lock().unwrap_or_else(PoisonError::into_inner);
                        failed.get_or_insert(error);
                        return;
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
    failed.map_or(Ok(()), Err)
}

fn folder(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

#[cfg(windows)]
pub(crate) fn free_space(folder: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: The name ends with a zero, and `free` outlives the call.
    let read = unsafe {
        GetDiskFreeSpaceExW(
            folder.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    match read {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(free),
    }
}

#[cfg(unix)]
// The fields have other sizes on macOS.
#[allow(clippy::unnecessary_cast)]
pub(crate) fn free_space(folder: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let folder = std::ffi::CString::new(folder.as_os_str().as_bytes())?;
    // SAFETY: All zeros are a valid value, and the call fills it in.
    let mut disk: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: The name ends with a zero, and `disk` outlives the call.
    match unsafe { libc::statvfs(folder.as_ptr(), &raw mut disk) } {
        0 => Ok((disk.f_bavail as u64).saturating_mul(disk.f_frsize as u64)),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(test)]
#[path = "earlier_data/tests.rs"]
mod tests;
