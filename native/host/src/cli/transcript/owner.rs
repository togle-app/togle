//! Match Codex's exclusive writer lock to this one child process. A new
//! file, a matching prompt or a shared working directory is never enough.
use super::super::legacy_claude::valid_thread;
#[cfg(any(windows, target_os = "linux"))]
use std::fs;
use std::path::Path;

pub(in crate::cli) fn thread(home: &Path, pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let locks = home.join("thread-writer-locks");
    if !locks.symlink_metadata().ok()?.is_dir()
        || locks.canonicalize().ok()?.parent()? != home.canonicalize().ok()?
    {
        return None;
    }
    let mut matches = owners(&locks, pid)?;
    matches.sort_unstable();
    matches.dedup();
    (matches.len() == 1).then(|| matches.remove(0))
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

#[cfg(windows)]
fn owners(locks: &Path, pid: u32) -> Option<Vec<String>> {
    other_owners(locks, pid, |_| false)
}

#[cfg(windows)]
fn other_owners(locks: &Path, pid: u32, skip: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let mut held = Vec::new();
    let mut queries = 0;
    for file in fs::read_dir(locks).ok()? {
        let file = file.ok()?;
        let path = file.path();
        let Some(id) = name(&path) else { continue };
        if skip(id) || !file.file_type().ok()?.is_file() {
            continue;
        }
        // Codex may allow shared opens while locking the entire range of
        // this empty file. Probe one byte and drop our handle before asking
        // Windows who holds it. Never acquire a conflicting lock ourselves.
        use std::io::Read;
        if let Err(error) = fs::File::open(&path).and_then(|mut file| file.read(&mut [0])) {
            if !matches!(error.raw_os_error(), Some(32 | 33)) {
                continue;
            }
            queries += 1;
            if queries > 16 {
                return None;
            }
            if lock_owner(&path)?.is_some_and(|(owner, _)| owner == pid) {
                held.push(id.to_owned());
            }
        }
    }
    Some(held)
}

#[cfg(windows)]
pub(in crate::cli) fn writer(
    home: &Path,
    id: &str,
    children: &std::collections::HashSet<String>,
) -> Option<(u32, u64)> {
    use std::io::Read;
    if !valid_thread(id) {
        return None;
    }
    let locks = home.join("thread-writer-locks");
    let path = locks.join(format!("{id}.lock"));
    if !locks.symlink_metadata().ok()?.is_dir()
        || locks.canonicalize().ok()?.parent()? != home.canonicalize().ok()?
        || !path.symlink_metadata().ok()?.is_file()
        || !fs::File::open(&path)
            .and_then(|mut file| file.read(&mut [0]))
            .is_err_and(|error| matches!(error.raw_os_error(), Some(32 | 33)))
    {
        return None;
    }
    let (pid, created) = lock_owner(&path)??;
    // One interactive root can have worker locks on its own PID. No other
    // independent or unrecognized thread may share the same terminal.
    other_owners(&locks, pid, |thread| {
        thread == id || children.contains(thread)
    })?
    .is_empty()
    .then_some((pid, created))
}

#[cfg(windows)]
fn lock_owner(path: &Path) -> Option<Option<(u32, u64)>> {
    use std::{os::windows::ffi::OsStrExt, ptr::null};
    use windows_sys::Win32::System::RestartManager::{
        CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources,
        RmStartSession,
    };
    struct Query(u32);
    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: Query owns a successfully created Restart Manager session.
            unsafe {
                RmEndSession(self.0);
            }
        }
    }
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let mut session = 0;
    // SAFETY: The fixed-size key buffer and session handle are writable.
    if unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) } != 0 {
        return None;
    }
    let query = Query(session);
    let file: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let files = [file.as_ptr()];
    // SAFETY: We register one NUL-terminated filename, no apps or services.
    if unsafe { RmRegisterResources(query.0, 1, files.as_ptr(), 0, null(), 0, null()) } != 0 {
        return None;
    }
    let mut users = [RM_PROCESS_INFO::default(); 4];
    let mut count = users.len() as u32;
    let (mut needed, mut reasons) = (0, 0);
    // SAFETY: count is the actual capacity, and the three out parameters
    // remain valid for the call. No process is stopped or restarted.
    if unsafe {
        RmGetList(
            query.0,
            &mut needed,
            &mut count,
            users.as_mut_ptr(),
            &mut reasons,
        )
    } != 0
    {
        return None;
    }
    let process = users[0].Process;
    let started = process.ProcessStartTime;
    let ticks = (u64::from(started.dwHighDateTime) << 32) | u64::from(started.dwLowDateTime);
    Some((count == 1).then_some((process.dwProcessId, ticks)))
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
