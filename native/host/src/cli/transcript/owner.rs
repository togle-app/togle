//! Match Codex's exclusive writer lock to this one child process. A new
//! file, a matching prompt or a shared working directory is never enough.
use super::super::legacy_claude::valid_thread;
#[cfg(any(windows, target_os = "linux"))]
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod ask;
#[cfg(windows)]
mod holders;
#[cfg(all(test, windows))]
pub(in crate::cli) mod pretend;
#[cfg(all(test, windows))]
pub(in crate::cli) use holders::questions;

/// A running program. The system gives the number of one that ended to another
/// one later. On Windows the time of its start tells the two apart. Elsewhere
/// a child keeps its number until this host has seen its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::cli) struct Program {
    pid: u32,
    #[cfg(windows)]
    began: u64,
}

impl Program {
    pub fn running(pid: u32) -> Option<Self> {
        (pid != 0).then_some(())?;
        Some(Self {
            pid,
            #[cfg(windows)]
            began: super::super::found::began(pid).filter(|at| *at > 0)?,
        })
    }

    fn runs(self) -> bool {
        Self::running(self.pid) == Some(self)
    }
}

fn folder(home: &Path) -> Option<PathBuf> {
    lock_folder(home, "thread-writer-locks")
}

fn lock_folder(home: &Path, name: &str) -> Option<PathBuf> {
    let locks = home.join(name);
    (locks.symlink_metadata().ok()?.is_dir()
        && locks.canonicalize().ok()?.parent()? == home.canonicalize().ok()?)
    .then_some(locks)
}

/// The conversation that this program has open, as `accept` reads it. Windows
/// needs long to tell who holds a lock. So what earlier looks learned decides
/// whether to read, and after that every lock is asked about again: only
/// these answers name a conversation. This can take seconds. `locks` becomes
/// the locks that were seen.
#[cfg(all(test, any(windows, target_os = "linux")))]
pub(in crate::cli) fn thread<T>(
    home: &Path,
    program: Program,
    locks: &mut Vec<String>,
    accept: impl FnOnce(String) -> Option<T>,
) -> Option<T> {
    owned_thread(folder(home)?, program, locks, accept)
}

/// The conversations that this Codex program has open, as `accept` picks its
/// single main root from them. Codex 0.180+ can hold writer locks for Guardian
/// reviews or spawned subagents on the same process.
pub(in crate::cli) fn threads<T>(
    home: &Path,
    program: Program,
    locks: &mut Vec<String>,
    accept: impl FnOnce(&[String]) -> Option<(String, T)>,
) -> Option<T> {
    let folder = folder(home)?;
    if !program.runs() {
        return None;
    }
    #[cfg(windows)]
    {
        let owned;
        (owned, *locks) = holders::likely_all(&folder, program);
        let owned = owned?;
        let (root, accepted) = accept(&owned)?;
        let proven = holders::proven_all(&folder, program)?;
        (proven == owned && proven.contains(&root) && program.runs()).then_some(accepted)
    }
    #[cfg(not(windows))]
    {
        *locks = owners(&folder, program.pid)?;
        locks.sort_unstable();
        locks.dedup();
        if locks.is_empty() {
            return None;
        }
        accept(locks).map(|(_, accepted)| accepted)
    }
}

/// AGY holds a presence lock in its own account for the active conversation.
pub(in crate::cli) fn agy_thread<T>(
    home: &Path,
    program: Program,
    locks: &mut Vec<String>,
    accept: impl FnOnce(String) -> Option<T>,
) -> Option<T> {
    owned_thread(lock_folder(home, "presence")?, program, locks, accept)
}

fn owned_thread<T>(
    folder: PathBuf,
    program: Program,
    locks: &mut Vec<String>,
    accept: impl FnOnce(String) -> Option<T>,
) -> Option<T> {
    if !program.runs() {
        return None;
    }
    #[cfg(windows)]
    {
        let id;
        (id, *locks) = holders::likely(&folder, program);
        let id = id?;
        let accepted = accept(id.clone())?;
        (holders::proven(&folder, program)? == id && program.runs()).then_some(accepted)
    }
    #[cfg(not(windows))]
    {
        *locks = owners(&folder, program.pid)?;
        locks.sort_unstable();
        locks.dedup();
        match &locks[..] {
            [id] => accept(id.clone()),
            _ => None,
        }
    }
}

fn name(path: &Path) -> Option<&str> {
    let id = path.file_name()?.to_str()?.strip_suffix(".lock")?;
    valid_thread(id).then_some(id)
}

#[cfg(target_os = "linux")]
fn owners(locks: &Path, pid: u32) -> Option<Vec<String>> {
    let locks = locks.canonicalize().ok()?;
    let mut held = Vec::new();
    for fd in fs::read_dir(format!("/proc/{pid}/fd")).ok()? {
        let Ok(target) = fs::read_link(fd.ok()?.path()) else {
            continue;
        };
        if target.parent() == Some(&locks)
            && let Some(id) = name(&target)
        {
            held.push(id.to_owned());
        }
    }
    Some(held)
}

#[cfg(target_os = "macos")]
fn owners(locks: &Path, pid: u32) -> Option<Vec<String>> {
    use std::os::unix::ffi::OsStrExt;
    // No shell, user-set search path, network lookup or access to other
    // processes. Older CLIs without writer locks keep the Terminal view.
    let listing = std::process::Command::new("/usr/sbin/lsof")
        .args(["-nP", "-p", &pid.to_string(), "-Fn0"])
        .env_clear()
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !listing.status.success() {
        return None;
    }
    let locks = locks.canonicalize().ok()?;
    let mut held = Vec::new();
    for value in listing.stdout.split(|b| *b == 0) {
        let Some(path) = value.strip_prefix(b"n") else {
            continue;
        };
        let target = Path::new(std::ffi::OsStr::from_bytes(path));
        if target.parent() == Some(&locks)
            && let Some(id) = name(target)
        {
            held.push(id.to_owned());
        }
    }
    Some(held)
}

/// Codex may allow shared opens while locking the entire range of this empty
/// file. Probe one byte and drop our handle before asking Windows who holds
/// it. Never acquire a conflicting lock ourselves.
#[cfg(windows)]
fn taken(path: &Path) -> bool {
    use std::io::Read;
    fs::File::open(path)
        .and_then(|mut file| file.read(&mut [0]))
        .is_err_and(|error| matches!(error.raw_os_error(), Some(32 | 33)))
}

/// The program that writes to this conversation, and when it began. Every
/// other lock that is none of a child is asked about too, which can take
/// seconds.
#[cfg(windows)]
pub(in crate::cli) fn writer(
    home: &Path,
    id: &str,
    children: &std::collections::HashSet<String>,
) -> Option<(u32, u64)> {
    valid_thread(id).then_some(())?;
    let writer = holders::writer(&folder(home)?, id, children)?;
    Some((writer.pid, writer.began))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn owners(_: &Path, _: u32) -> Option<Vec<String>> {
    None
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;

    fn thread(home: &Path, pid: u32) -> Option<String> {
        super::thread(home, Program::running(pid)?, &mut Vec::new(), Some)
    }

    #[test]
    fn only_a_single_lock_owned_by_the_expected_process_can_identify_a_thread() -> anyhow::Result<()>
    {
        let root = tempfile::tempdir()?;
        let directory = root.path().join("thread-writer-locks");
        fs::create_dir(&directory)?;
        let lock = |id: &str| {
            let mut opts = OpenOptions::new();
            opts.create_new(true).write(true);
            #[cfg(windows)]
            opts.share_mode(0);
            opts.open(directory.join(format!("{id}.lock")))
        };
        let pid = std::process::id();
        let id = "01234567-89ab-cdef-0123-456789abcdef";
        let second = "fedcba98-7654-3210-fedc-ba9876543210";
        let _ignored = lock("not-a-thread")?;
        let original = lock(id)?;
        assert_eq!(thread(root.path(), pid).as_deref(), Some(id));
        #[cfg(windows)]
        assert!(
            writer(root.path(), id, &Default::default())
                .is_some_and(|(p, time)| p == pid && time > 0)
        );
        assert!(thread(root.path(), pid.wrapping_add(1)).is_none());
        let other = lock(second)?;
        assert!(thread(root.path(), pid).is_none());
        #[cfg(windows)]
        assert!(writer(root.path(), id, &Default::default()).is_none());
        #[cfg(windows)]
        assert!(writer(root.path(), id, &[second.to_owned()].into()).is_some());
        drop(other);
        assert_eq!(thread(root.path(), pid).as_deref(), Some(id));
        drop(original);
        assert!(thread(root.path(), pid).is_none());
        #[cfg(windows)]
        assert!(writer(root.path(), id, &Default::default()).is_none());
        Ok(())
    }
}
