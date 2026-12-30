//! Whether an agent program has a conversation open right now. The agents say
//! so themselves: Claude Code keeps a note per running program, Codex holds a
//! lock file. Nothing here takes a lock or changes a note.
use crate::cli::{evidence::Said, legacy_claude::valid_thread};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use togle_session::{AgentStatus, Outside, Provider};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Open {
    pub how: Outside,
    /// The program, when its agent names it.
    pub pid: u32,
    pub working: bool,
    pub waiting: bool,
    /// More precise display evidence. Opening and taking over a session
    /// continue to depend on the actual writer and program above.
    pub reported: Option<AgentStatus>,
    /// The turn is over, and a command that it started still runs.
    #[cfg(feature = "reach-setup")]
    pub commands: bool,
    /// Claude Code runs it in the background, and knows it by this name.
    pub job: Option<String>,
}

impl Open {
    pub fn status(&self) -> AgentStatus {
        if self.waiting {
            AgentStatus::Waiting
        } else if let Some(reported) = self.reported {
            reported
        } else if self.working {
            AgentStatus::Working
        } else {
            AgentStatus::Idle
        }
    }

    /// What a Claude Code says now. The last look can be a few seconds old.
    pub fn again(
        &self,
        home: &Path,
        thread: &str,
        result: Option<(u64, AgentStatus)>,
    ) -> Option<Self> {
        alive(self.pid)?;
        match read(&note(home, self.pid)) {
            Some(row) if row["sessionId"] == thread => {
                let mut fresh = note_state(&row, self.pid);
                if row["status"] == "idle"
                    && let Some((at, status)) = result
                    && row["startedAt"]
                        .as_u64()
                        .is_some_and(|since| since > 0 && since <= at)
                {
                    fresh.reported = Some(status);
                }
                Some(fresh)
            }
            // It went on with another conversation.
            Some(_) => None,
            // It is writing its note right now.
            None => Some(self.clone()),
        }
    }

    /// What a Grok Build process says now. The last look can be a few seconds old.
    pub fn grok_again(&self, home: &Path, thread: &str) -> Option<Self> {
        alive(self.pid)?;
        grok(home).remove(thread)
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
            let row = read(&path)?;
            let thread = row["sessionId"].as_str().filter(|id| valid_thread(id))?;
            let noted = row["startedAt"].as_u64().unwrap_or(u64::MAX);
            running(pid, noted).then(|| (thread.to_owned(), note_state(&row, pid)))
        })
        .collect()
}

fn read(note: &Path) -> Option<Value> {
    let mut text = String::new();
    let file = File::open(note).ok()?;
    file.take(64 * 1024).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// What a Claude Code says about itself that Togle started at `since`. The
/// note of an earlier program with the same number does not count.
pub(in crate::cli) fn said(home: &Path, pid: u32, since: u64) -> Option<Said> {
    let row = read(&note(home, pid))?;
    let began = row["startedAt"].as_u64()?;
    Said::note(&row).filter(|_| began.saturating_add(2_000) >= since)
}

/// The Claude Code that has this conversation open.
pub(in crate::cli) fn program(home: &Path, thread: &str) -> Option<u32> {
    claude(home).remove(thread).map(|open| open.pid)
}

fn note(home: &Path, pid: u32) -> PathBuf {
    home.join("sessions").join(format!("{pid}.json"))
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
        reported: (row["status"] == "shell").then_some(AgentStatus::Watching),
        #[cfg(feature = "reach-setup")]
        commands: row["status"] == "shell",
        job: job.map(str::to_owned),
    }
}

/// The conversations that a Codex program writes to.
pub(super) fn codex(home: &Path) -> HashSet<String> {
    let files = std::fs::read_dir(locks(home));
    #[cfg(target_os = "linux")]
    let held = held_files();
    files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            let thread = path.file_name()?.to_str()?.strip_suffix(".lock")?;
            #[cfg(target_os = "linux")]
            let locked = locked(&path, &held);
            #[cfg(not(target_os = "linux"))]
            let locked = locked(&path);
            (valid_thread(thread) && locked).then(|| thread.to_owned())
        })
        .collect()
}

/// Whether a Codex program writes to this conversation.
pub(super) fn codex_writes(home: &Path, thread: &str) -> bool {
    let path = locks(home).join(format!("{thread}.lock"));
    #[cfg(target_os = "linux")]
    return locked(&path, &held_files());
    #[cfg(not(target_os = "linux"))]
    locked(&path)
}

fn locks(home: &Path) -> PathBuf {
    home.join("thread-writer-locks")
}

#[cfg(target_os = "linux")]
fn locked(path: &Path, held: &HashSet<u64>) -> bool {
    use std::os::unix::fs::MetadataExt;
    path.metadata().is_ok_and(|data| held.contains(&data.ino()))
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

/// The running Grok Build conversations listed in `active_sessions.json`.
pub(super) fn grok(home: &Path) -> HashMap<String, Open> {
    let mut text = String::new();
    let Ok(file) = File::open(home.join("active_sessions.json")) else {
        return HashMap::new();
    };
    if file.take(256 * 1024).read_to_string(&mut text).is_err() {
        return HashMap::new();
    }
    let Ok(rows) = serde_json::from_str::<Vec<Value>>(&text) else {
        return HashMap::new();
    };
    rows.into_iter()
        .take(NOTES)
        .filter_map(|row| {
            let thread = row["session_id"].as_str().filter(|id| valid_thread(id))?;
            let pid = u32::try_from(row["pid"].as_u64()?)
                .ok()
                .filter(|&p| p > 0)?;
            let started_ms = row["pid_start"].as_u64().unwrap_or(0) / 1000;
            let live = if started_ms > 0 {
                running(pid, started_ms)
            } else {
                alive(pid).is_some()
            };
            live.then(|| {
                (
                    thread.to_owned(),
                    Open {
                        how: Outside::Terminal,
                        pid,
                        working: false,
                        waiting: false,
                        reported: None,
                        #[cfg(feature = "reach-setup")]
                        commands: false,
                        job: None,
                    },
                )
            })
        })
        .collect()
}

/// Whether an Antigravity CLI conversation is active right now. AGY leaves
/// 0-byte `.lock` files behind on disk after exiting, so existence alone is
/// never treated as open.
pub(super) fn agy(
    home: &Path,
    thread: &str,
    status: &str,
    not_fully_idle: bool,
    has_waiting_steps: bool,
    updated_ms: u64,
) -> Option<Open> {
    let lock_path = home.join("presence").join(format!("{thread}.lock"));
    #[cfg(target_os = "linux")]
    let is_locked = locked(&lock_path, &held_files());
    #[cfg(windows)]
    let is_locked = locked(&lock_path);
    #[cfg(not(any(target_os = "linux", windows)))]
    let is_locked = {
        let _ = lock_path;
        false
    };
    let working = status == "CASCADE_RUN_STATUS_RUNNING" || not_fully_idle;
    let now = super::millis(std::time::SystemTime::now());
    let recent = working
        && updated_ms > 0
        && updated_ms <= now.saturating_add(2_000)
        && now.saturating_sub(updated_ms) < 5 * 60_000;
    (is_locked || has_waiting_steps || recent).then_some(Open {
        how: Outside::Terminal,
        pid: 0,
        working,
        waiting: has_waiting_steps,
        reported: None,
        #[cfg(feature = "reach-setup")]
        commands: false,
        job: None,
    })
}

fn agy_now(home: &Path, thread: &str) -> Option<Open> {
    let db_path = home.join("conversation_summaries.db");
    let (status, not_fully_idle, has_waiting_steps, updated_ms) = if db_path.is_file()
        && let Ok(db) = crate::cli::transcript::database(&db_path)
    {
        db.query_row(
            "SELECT coalesce(status,''), coalesce(not_fully_idle,0),
                    coalesce(has_waiting_steps,0), coalesce(last_modified_time,'')
             FROM conversation_summaries WHERE conversation_id=?1",
            [thread],
            |row| {
                let status: String = row.get(0)?;
                let busy: i64 = row.get(1)?;
                let waiting: i64 = row.get(2)?;
                let modified: String = row.get(3)?;
                Ok((
                    status,
                    busy != 0,
                    waiting != 0,
                    super::agy::parse_time(&modified),
                ))
            },
        )
        .unwrap_or_default()
    } else {
        Default::default()
    };
    agy(
        home,
        thread,
        &status,
        not_fully_idle,
        has_waiting_steps,
        updated_ms,
    )
}

/// Hermes leaves no lock. One that wrote a moment ago still runs.
pub(super) fn hermes(updated: u64, ended: bool) -> Option<Open> {
    let now = super::millis(std::time::SystemTime::now());
    (!ended && updated <= now.saturating_add(2_000) && now.saturating_sub(updated) < 60_000)
        .then_some(Open {
            how: Outside::Terminal,
            pid: 0,
            working: true,
            waiting: false,
            reported: None,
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
            reported: None,
            #[cfg(feature = "reach-setup")]
            commands: false,
            job: None,
        }),
        Provider::Grok => grok(home).remove(thread),
        Provider::Antigravity => agy_now(home, thread),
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
pub(crate) fn alive(pid: u32) -> Option<u64> {
    began(pid).map(|steps| steps.saturating_sub(116_444_736_000_000_000) / 10_000)
}

/// The same as Windows counts it, in steps of 100 nanoseconds since 1601. Two
/// programs with the same number never have the same one.
#[cfg(windows)]
pub(in crate::cli) fn began(pid: u32) -> Option<u64> {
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
    runs.then(|| u64::from(began.dwHighDateTime) << 32 | u64::from(began.dwLowDateTime))
}

#[cfg(target_os = "linux")]
pub(crate) fn alive(pid: u32) -> Option<u64> {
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

#[cfg(target_os = "macos")]
pub(crate) fn alive(pid: u32) -> Option<u64> {
    crate::commands::started_millis(pid)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(crate) fn alive(pid: u32) -> Option<u64> {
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
        // Togle started this one itself, so its number is enough.
        let own = |since| said(home.path(), 12, since);
        assert_eq!(own(5_000), None, "no note");
        let row = |status: &str| json!({"status": status, "startedAt": 9_000}).to_string();
        for (status, expected) in [("busy", Said::Works), ("idle", Said::Rests)] {
            std::fs::write(notes.join("12.json"), row(status))?;
            assert_eq!(own(5_000), Some(expected));
            assert_eq!(own(60_000), None, "an earlier program wrote it");
        }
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

    #[test]
    fn grok_active_sessions_only_counts_live_pids() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let live_id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let dead_id = "01234567-89ab-cdef-0123-456789abcdef";
        let now_us = super::super::millis(std::time::SystemTime::now()) * 1000;
        let rows = json!([
            {
                "session_id": live_id,
                "pid": std::process::id(),
                "pid_start": now_us,
            },
            {
                "session_id": dead_id,
                "pid": 4_294_967_294u32,
                "pid_start": now_us,
            }
        ]);
        std::fs::write(home.path().join("active_sessions.json"), rows.to_string())?;
        let open = grok(home.path());
        assert_eq!(open.keys().collect::<Vec<_>>(), [live_id]);
        Ok(())
    }

    #[test]
    fn agy_ignores_stale_lock_files_and_tracks_recent_or_waiting_state() -> anyhow::Result<()> {
        let home = tempfile::tempdir()?;
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        std::fs::create_dir_all(home.path().join("presence"))?;
        std::fs::write(home.path().join("presence").join(format!("{id}.lock")), b"")?;
        let now = super::super::millis(std::time::SystemTime::now());
        // Mere presence of a 0-byte lock file while idle does not mark open.
        assert!(
            agy(
                home.path(),
                id,
                "CASCADE_RUN_STATUS_IDLE",
                false,
                false,
                now
            )
            .is_none()
        );
        // Stale running row older than 5 minutes does not mark open.
        assert!(
            agy(
                home.path(),
                id,
                "CASCADE_RUN_STATUS_RUNNING",
                true,
                false,
                now - 6 * 60_000,
            )
            .is_none()
        );
        // Recent running row or waiting steps marks open.
        let running = agy(
            home.path(),
            id,
            "CASCADE_RUN_STATUS_RUNNING",
            true,
            false,
            now,
        )
        .unwrap();
        assert!(running.working && !running.waiting);
        let waiting = agy(
            home.path(),
            id,
            "CASCADE_RUN_STATUS_IDLE",
            false,
            true,
            now - 600_000,
        )
        .unwrap();
        assert!(waiting.waiting);
        Ok(())
    }
}
