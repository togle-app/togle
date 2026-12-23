//! Whether an agent program has a conversation open right now. The agents say
//! so themselves: Claude Code keeps a note per running program, Codex holds a
//! lock file. Nothing here takes a lock or changes a note.
use crate::cli::{legacy_claude::valid_thread, transcript::codex_ends};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use togle_session::{Outside, Provider};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Open {
    pub how: Outside,
    /// The program, when its agent names it.
    pub pid: u32,
    pub working: bool,
    pub waiting: bool,
    /// The turn is over, and a command that it started still runs.
    #[cfg(feature = "reach-setup")]
    pub commands: bool,
    /// Claude Code runs it in the background, and knows it by this name.
    pub job: Option<String>,
}

impl Open {
    /// Whether the program that the last look found still runs.
    pub fn runs(&self) -> bool {
        self.pid == 0 || alive(self.pid).is_some()
    }
}

/// Most programs that one account can have open.
const NOTES: usize = 400;

/// The running programs of an account, by conversation.
pub(super) fn claude(home: &Path) -> HashMap<String, Open> {
    let notes = std::fs::read_dir(home.join("sessions"));
    notes
        .into_iter()
        .flatten()
        .flatten()
        .take(NOTES)
        .filter_map(|note| {
            let path = note.path();
            let pid: u32 = path
                .file_name()?
                .to_str()?
                .strip_suffix(".json")?
                .parse()
                .ok()?;
            let mut text = String::new();
            File::open(&path)
                .ok()?
                .take(64 * 1024)
                .read_to_string(&mut text)
                .ok()?;
            let row: Value = serde_json::from_str(&text).ok()?;
            let thread = row["sessionId"].as_str().filter(|id| valid_thread(id))?;
            let noted = row["startedAt"].as_u64().unwrap_or(u64::MAX);
            running(pid, noted).then(|| (thread.to_owned(), note_state(&row, pid)))
        })
        .collect()
}

fn note_state(row: &Value, pid: u32) -> Open {
    let how = match (row["kind"].as_str(), row["entrypoint"].as_str()) {
        (Some("interactive") | None, Some("cli") | None) => Outside::Terminal,
        (Some("interactive") | None, _) => Outside::Window,
        _ => Outside::Background,
    };
    let job = row["jobId"].as_str().filter(|_| how == Outside::Background);
    let job = job.filter(|id| id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit()));
    Open {
        how,
        pid,
        working: row["status"] == "busy",
        waiting: row["status"] == "waiting",
        #[cfg(feature = "reach-setup")]
        commands: row["status"] == "shell",
        job: job.map(str::to_owned),
    }
}

/// The conversations that a Codex program writes to.
pub(super) fn codex(home: &Path) -> HashSet<String> {
    let folder = home.join("thread-writer-locks");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    #[cfg(target_os = "linux")]
    let held = held_files();
    files
        .filter_map(|file| {
            let path = file.path();
            let thread = path.file_name()?.to_str()?.strip_suffix(".lock")?;
            #[cfg(target_os = "linux")]
            let locked = held.contains(&{
                use std::os::unix::fs::MetadataExt;
                file.metadata().ok()?.ino()
            });
            #[cfg(not(target_os = "linux"))]
            let locked = locked(&path);
            (valid_thread(thread) && locked).then(|| thread.to_owned())
        })
        .collect()
}

/// Windows refuses a read of a file that another program holds.
#[cfg(windows)]
fn locked(path: &Path) -> bool {
    File::open(path)
        .and_then(|mut file| file.read(&mut [0]))
        .is_err_and(|error| matches!(error.raw_os_error(), Some(32 | 33)))
}

/// macOS has no list of locks. Continue checks the file itself.
#[cfg(target_os = "macos")]
fn locked(_: &Path) -> bool {
    false
}

/// Files with a lock on them, by number: `1: FLOCK ADVISORY WRITE 12 08:01:345 0 EOF`.
#[cfg(target_os = "linux")]
fn held_files() -> HashSet<u64> {
    std::fs::read_to_string("/proc/locks")
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let place = line.split_whitespace().nth(5)?;
            place.rsplit(':').next()?.parse().ok()
        })
        .collect()
}

/// The end of the record says whether a turn runs.
pub(super) fn codex_state(path: &Path, size: u64, window: bool) -> Open {
    let mut end = Vec::new();
    let length = size.min(256 * 1024);
    let _ = File::open(path).and_then(|mut file| {
        file.seek(SeekFrom::Start(size - length))?;
        file.take(length).read_to_end(&mut end)
    });
    let end = String::from_utf8_lossy(&end);
    let turn = end
        .lines()
        .rev()
        .filter(|line| line.contains("event_msg"))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|row| codex_ends(&row));
    Open {
        how: if window {
            Outside::Window
        } else {
            Outside::Terminal
        },
        pid: 0,
        working: turn == Some(false),
        waiting: false,
        #[cfg(feature = "reach-setup")]
        commands: false,
        job: None,
    }
}

/// Hermes leaves no lock. One that wrote a moment ago still runs.
pub(super) fn hermes(updated: u64, ended: bool) -> Option<Open> {
    let now = super::millis(std::time::SystemTime::now());
    (!ended && now.saturating_sub(updated) < 60_000).then_some(Open {
        how: Outside::Terminal,
        pid: 0,
        working: true,
        waiting: false,
        #[cfg(feature = "reach-setup")]
        commands: false,
        job: None,
    })
}

/// A fresh answer, for the moment before Togle opens the conversation.
pub(super) fn now(home: &Path, provider: Provider, thread: &str) -> Option<Open> {
    match provider {
        Provider::Claude => claude(home).remove(thread),
        Provider::Codex => codex(home).contains(thread).then_some(Open {
            how: Outside::Terminal,
            pid: 0,
            working: false,
            waiting: false,
            #[cfg(feature = "reach-setup")]
            commands: false,
            job: None,
        }),
        Provider::Hermes => None,
    }
}

/// Whether the program that wrote a note still runs. A crash leaves the note
/// behind, and the system gives its number to another program later. That one
/// began after the note.
fn running(pid: u32, noted: u64) -> bool {
    alive(pid).is_some_and(|began| began <= noted.saturating_add(2_000))
}

/// When a running program began, in milliseconds since 1970. Zero when the
/// system does not tell.
#[cfg(windows)]
pub(super) fn alive(pid: u32) -> Option<u64> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, WAIT_TIMEOUT},
        System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            WaitForSingleObject,
        },
    };
    let none = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut began, mut ended, mut kernel, mut user) = (none, none, none, none);
    // SAFETY: The handle is only asked, without a delay, and then closed.
    let runs = unsafe {
        let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        let handle = OpenProcess(rights, 0, pid);
        if handle.is_null() {
            return None;
        }
        let state = WaitForSingleObject(handle, 0);
        GetProcessTimes(handle, &mut began, &mut ended, &mut kernel, &mut user);
        CloseHandle(handle);
        state == WAIT_TIMEOUT
    };
    // Windows counts steps of 100 nanoseconds since 1601.
    let steps = u64::from(began.dwHighDateTime) << 32 | u64::from(began.dwLowDateTime);
    runs.then(|| steps.saturating_sub(116_444_736_000_000_000) / 10_000)
}

#[cfg(target_os = "linux")]
pub(super) fn alive(pid: u32) -> Option<u64> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name of the program can hold spaces and brackets.
    let mut rest = text.rsplit_once(')')?.1.split_whitespace();
    let ended = rest.next()? == "Z";
    let ticks: u64 = rest.nth(18).filter(|_| !ended)?.parse().ok()?;
    let system = std::fs::read_to_string("/proc/stat").ok()?;
    let boot: u64 = system
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    // SAFETY: This only reads a setting.
    let rate = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    Some(boot * 1000 + ticks * 1000 / rate.max(1))
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(super) fn alive(pid: u32) -> Option<u64> {
    // SAFETY: Signal 0 only asks whether the process is there.
    let there = i32::try_from(pid).is_ok_and(|pid| pid > 0 && unsafe { libc::kill(pid, 0) } == 0);
    there.then_some(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_note_tells_where_a_conversation_is_open_and_what_it_does() {
        let state = |kind: &str, by: &str, status: &str| {
            let row = json!({"kind": kind, "entrypoint": by, "status": status});
            let open = note_state(&row, 7);
            (open.how, open.working, open.waiting)
        };
        assert_eq!(
            state("interactive", "cli", "busy"),
            (Outside::Terminal, true, false)
        );
        assert_eq!(
            state("interactive", "claude-vscode", "waiting"),
            (Outside::Window, false, true)
        );
        assert_eq!(
            state("bg", "cli", "shell"),
            (Outside::Background, false, false)
        );
        let job = |kind: &str, id: &str| {
            let row = json!({"kind": kind, "entrypoint": "cli", "jobId": id});
            note_state(&row, 7).job
        };
        assert_eq!(job("bg", "3f9c01ab").as_deref(), Some("3f9c01ab"));
        assert_eq!(job("bg", "--help"), None);
        assert_eq!(job("interactive", "3f9c01ab"), None);
    }

    #[test]
    fn only_a_program_that_runs_holds_a_conversation() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let notes = home.path().join("sessions");
        std::fs::create_dir(&notes)?;
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let other = "01234567-89ab-cdef-0123-456789abcdef";
        let note = |thread: &str| json!({"sessionId": thread, "status": "idle"}).to_string();
        std::fs::write(notes.join(format!("{}.json", std::process::id())), note(id))?;
        // No system gives out this number.
        std::fs::write(notes.join("4294967294.json"), note(other))?;
        std::fs::write(notes.join("notes.json"), note(other))?;
        let open = claude(home.path());
        assert_eq!(open.keys().collect::<Vec<_>>(), [id]);
        Ok(())
    }

    #[test]
    #[cfg(any(windows, target_os = "linux"))]
    fn a_note_from_before_a_program_began_is_about_another_one() {
        let here = std::process::id();
        let began = alive(here).unwrap();
        let now = super::super::millis(std::time::SystemTime::now());
        assert!(began <= now + 2_000 && began + 3_600_000 > now);
        assert!(running(here, now) && running(here, began));
        assert!(!running(here, began - 60_000));
        assert!(!running(4_294_967_294, now));
    }

    #[test]
    fn hermes_counts_as_open_only_right_after_it_wrote() {
        let now = super::super::millis(std::time::SystemTime::now());
        assert!(hermes(now, false).is_some());
        assert!(hermes(now, true).is_none());
        assert!(hermes(now - 120_000, false).is_none());
    }
}
