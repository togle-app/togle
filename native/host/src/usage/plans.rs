//! What is left of a Claude subscription. Claude Code writes that nowhere, so
//! the installed program is asked. The request starts no turn. Hooks, MCP
//! servers and tools stay off, and Togle keeps only the figures of the
//! answer, in memory.
use super::accounts;
use crate::local;
use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use togle_session::{LimitWindow, Provider};

/// An account is asked again after this time, and later when it did not
/// answer.
const AGAIN: Duration = Duration::from_secs(5 * 60);
const LATER: Duration = Duration::from_secs(15 * 60);
/// The last figures stay this long while the program does not answer.
const LASTS: Duration = Duration::from_secs(60 * 60);
const STATUS: Duration = Duration::from_secs(6);
const ANSWER: Duration = Duration::from_secs(20);
const MOST: usize = 2 * 1024 * 1024;
const MOST_ACCOUNTS: usize = 16;

/// The profile and what its program said.
type Answer = (String, Result<Limits>);

/// Nothing without a subscription.
#[derive(Default)]
struct Limits {
    windows: Vec<LimitWindow>,
    /// The mark of the account that has these limits.
    account: Option<String>,
}

#[derive(Default)]
pub(super) struct Plans {
    accounts: BTreeMap<String, Plan>,
    worker: Option<Receiver<Answer>>,
    /// When all accounts were asked the last time.
    round: Option<Instant>,
    #[cfg(test)]
    scripted: Option<(PathBuf, Vec<(String, PathBuf)>)>,
}

struct Plan {
    /// Nobody asks this account before.
    next: Instant,
    /// When these figures came. Nothing after an answer without any.
    read: Option<Instant>,
    failed: bool,
    limits: Limits,
}

impl Plans {
    /// Asks for the figures that are old, of one account or of all. Returns
    /// whether answers are still to come.
    pub fn ask(&mut self, only: Option<&str>) -> bool {
        self.take_in();
        let now = Instant::now();
        let due = match only {
            Some(id) => self.accounts.get(id).is_none_or(|plan| plan.next <= now),
            None => self.round.is_none_or(|at| now - at >= AGAIN),
        };
        if due && self.worker.is_none() {
            self.start(only, now);
        }
        self.worker.is_some()
    }

    /// What the account said last, without the limits that started again.
    pub fn windows(&self, id: &str, now: u64) -> Vec<LimitWindow> {
        let old = |plan: &Plan| plan.failed && plan.read.is_none_or(|at| at.elapsed() >= LASTS);
        let Some(plan) = self.accounts.get(id).filter(|plan| !old(plan)) else {
            return Vec::new();
        };
        let current = |window: &&LimitWindow| window.resets_at.is_none_or(|at| at > now);
        plan.limits
            .windows
            .iter()
            .filter(current)
            .cloned()
            .collect()
    }

    /// The mark of the account behind these limits.
    pub fn account(&self, id: &str) -> Option<String> {
        self.accounts.get(id)?.limits.account.clone()
    }

    fn take_in(&mut self) {
        while let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok((id, answer)) => self.keep(id, answer, Instant::now()),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.worker = None,
            }
        }
    }

    fn keep(&mut self, id: String, answer: Result<Limits>, now: Instant) {
        let plan = self.accounts.entry(id).or_insert_with(|| Plan::new(now));
        plan.failed = answer.is_err();
        if let Ok(limits) = answer {
            plan.read = Some(now);
            plan.limits = limits;
        }
        plan.next = now + if plan.failed { LATER } else { AGAIN };
    }

    fn start(&mut self, only: Option<&str>, now: Instant) {
        // Also the time to the next try when no answer comes at all.
        let mut later = BTreeSet::new();
        if let Some(id) = only {
            let plan = self.accounts.entry(id.into());
            plan.or_insert_with(|| Plan::new(now)).next = now + LATER;
        } else {
            self.round = Some(now);
            let waits = self.accounts.iter().filter(|(_, plan)| plan.next > now);
            later.extend(waits.map(|(id, _)| id.clone()));
        }
        let only = only.map(str::to_owned);
        let homes = move || homes(only, &later);
        #[cfg(test)]
        let (program, homes) = {
            let _ = homes;
            let (program, known) = self.scripted.clone().unwrap_or_default();
            (move || program.is_file().then_some(program), move || known)
        };
        // A host that leaves this person's agents alone does not start them.
        #[cfg(not(test))]
        let program = || {
            local::accounts::enabled()
                .then(|| local::executable(Provider::Claude))
                .flatten()
        };
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("togle-claude-limits".into())
            .spawn(move || {
                // One program at a time. Each takes a second or two.
                let Some(program) = program() else { return };
                for (id, home) in homes() {
                    if tx.send((id, limits(&program, &home))).is_err() {
                        return;
                    }
                }
            });
        self.worker = worker.is_ok().then_some(rx);
    }
}

impl Plan {
    fn new(now: Instant) -> Self {
        Self {
            next: now,
            read: None,
            failed: false,
            limits: Limits::default(),
        }
    }
}

/// The accounts to ask, with their folders.
fn homes(only: Option<String>, later: &BTreeSet<String>) -> Vec<(String, PathBuf)> {
    let all = || local::read_profiles(Provider::Claude).unwrap_or_default();
    let ids = only.map_or_else(
        || all().into_iter().map(|profile| profile.id).collect(),
        |id| vec![id],
    );
    ids.into_iter()
        .filter(|id| !later.contains(id))
        .filter_map(|id| Some((id.clone(), local::home(Provider::Claude, &id).ok()?)))
        .take(MOST_ACCOUNTS)
        .collect()
}

/// The limits of the subscription in this folder. Nothing for an account that
/// is signed out or pays by use.
fn limits(program: &Path, home: &Path) -> Result<Limits> {
    let status = output(program, home, &["auth", "status", "--json"], "", STATUS)?;
    let status: Value = serde_json::from_slice(&status).context("Unknown account status")?;
    if status["loggedIn"] != true || status["authMethod"] != "claude.ai" {
        return Ok(Limits::default());
    }
    let account = accounts::claude(&status);
    let id = session_id()?;
    let args = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--session-id",
        &id,
        "--no-session-persistence",
        "--strict-mcp-config",
        "--tools",
        "",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ];
    let request = json!({"type": "control_request", "request_id": "usage",
        "request": {"subtype": "get_usage", "skip_behaviors": true}});
    let text = output(program, home, &args, &format!("{request}\n"), ANSWER)?;
    let rows = text.split(|&byte| byte == b'\n');
    let windows = rows
        .filter_map(|row| serde_json::from_slice::<Value>(row).ok())
        .filter(|row| row["type"] == "control_response")
        .map(|row| row["response"].clone())
        .find(|reply| reply["request_id"] == "usage" && reply["subtype"] == "success")
        .map(|reply| windows(&reply["response"]["rate_limits"]))
        .unwrap_or_default();
    // A subscription always has limits, so it could not read them now.
    ensure!(!windows.is_empty(), "Claude Code did not say its limits");
    Ok(Limits { windows, account })
}

fn windows(limits: &Value) -> Vec<LimitWindow> {
    [("five_hour", 5 * 60), ("seven_day", 7 * 24 * 60)]
        .into_iter()
        .filter_map(|(name, minutes)| {
            let used = limits[name]["utilization"].as_f64()?;
            Some(LimitWindow {
                used_percent: used.clamp(0., 100.).round() as u16,
                duration_mins: Some(minutes),
                resets_at: moment(&limits[name]["resets_at"]),
            })
        })
        .collect()
}

/// In seconds. The program can write it as a date or as a number.
fn moment(at: &Value) -> Option<u64> {
    if let Some(at) = at.as_f64() {
        let seconds = if at < 1e11 { at } else { at / 1000. };
        return (seconds >= 1.).then_some(seconds as u64);
    }
    let date = DateTime::parse_from_rfc3339(at.as_str()?).ok()?;
    date.timestamp().try_into().ok()
}

/// A random UUID, version 4.
fn session_id() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).context("Could not create a session ID")?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let id = format!("{:032x}", u128::from_be_bytes(bytes));
    let parts = [&id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]];
    Ok(parts.join("-"))
}

/// What the program prints for this account. It works out of sight, and it
/// ends with everything it started when the time is over.
fn output(
    program: &Path,
    home: &Path,
    args: &[&str],
    input: &str,
    patience: Duration,
) -> Result<Vec<u8>> {
    let until = Instant::now() + patience;
    let mut command = Command::new(program);
    // Nobody else can leave settings in the account's own folder.
    command.args(args).current_dir(home);
    command.stdin(Stdio::piped());
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    for (name, value) in local::environment(Some((Provider::Claude, home)))? {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().context("Could not start Claude Code")?;
    let input = input.to_owned();
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let mut running = Running::new(child)?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("togle-claude-answer".into())
        .spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(input.as_bytes());
            }
            let mut text = Vec::new();
            let stdout = stdout.map(|stdout| stdout.take(MOST as u64 + 1));
            let read = stdout.map(|mut stdout| stdout.read_to_end(&mut text));
            let _ = tx.send(read.is_some_and(|read| read.is_ok()).then_some(text));
        })?;
    let text = rx.recv_timeout(patience).ok().flatten();
    let text = text.context("Claude Code did not answer in time")?;
    ensure!(text.len() <= MOST, "Claude Code answered too much");
    // It may still save its own state.
    while !running.ended() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(25));
    }
    Ok(text)
}

/// Ends the program and what it started.
pub(crate) struct Running {
    child: Child,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}

impl Running {
    #[cfg(windows)]
    pub(crate) fn new(mut child: Child) -> Result<Self> {
        use std::os::windows::io::AsRawHandle;
        match crate::process::process_job(child.as_raw_handle(), Some(Provider::Claude)) {
            Ok(_job) => Ok(Self { child, _job }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    #[cfg(unix)]
    pub(crate) fn new(child: Child) -> Result<Self> {
        Ok(Self { child })
    }

    fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// How the program ended. Nothing when it still runs at that time.
    pub(crate) fn code(&mut self, until: Instant) -> Option<Option<i32>> {
        loop {
            if let Some(status) = self.child.try_wait().ok()? {
                return Some(status.code());
            }
            if Instant::now() >= until {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // The group has the ID of the program until somebody waits for it.
        #[cfg(unix)]
        if !self.ended()
            && let Ok(group) = i32::try_from(self.child.id())
        {
            // SAFETY: the program leads this group and is not waited for yet.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests;
