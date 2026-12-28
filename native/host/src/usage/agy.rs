//! Account quota limits for Antigravity CLI, read from `agy usage` off the
//! request thread and cached in memory.
use super::Running;
use crate::local;
use anyhow::{Context, Result, ensure};
use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use togle_session::{LimitWindow, Provider};

const AGAIN: Duration = Duration::from_secs(5 * 60);
const LATER: Duration = Duration::from_secs(15 * 60);
const LASTS: Duration = Duration::from_secs(60 * 60);
const ANSWER: Duration = Duration::from_secs(20);
const MOST: usize = 256 * 1024;
const MOST_ACCOUNTS: usize = 16;

type Answer = (String, Result<Vec<LimitWindow>>);

#[derive(Default)]
pub(super) struct Quotas {
    accounts: BTreeMap<String, AccountQuota>,
    worker: Option<Receiver<Answer>>,
    round: Option<Instant>,
}

struct AccountQuota {
    next: Instant,
    read: Option<Instant>,
    failed: bool,
    windows: Vec<LimitWindow>,
}

impl AccountQuota {
    fn new(now: Instant) -> Self {
        Self {
            next: now,
            read: None,
            failed: false,
            windows: Vec::new(),
        }
    }
}

impl Quotas {
    pub fn ask(&mut self, only: Option<&str>) -> bool {
        self.take_in();
        let now = Instant::now();
        let due = match only {
            Some(id) => self.accounts.get(id).is_none_or(|entry| entry.next <= now),
            None => self.round.is_none_or(|at| now - at >= AGAIN),
        };
        if due && self.worker.is_none() {
            self.start(only, now);
        }
        self.worker.is_some()
    }

    pub fn windows(&self, id: &str, now: u64) -> Vec<LimitWindow> {
        let old = |entry: &AccountQuota| {
            entry.failed && entry.read.is_none_or(|at| at.elapsed() >= LASTS)
        };
        let Some(entry) = self.accounts.get(id).filter(|entry| !old(entry)) else {
            return Vec::new();
        };
        let current = |window: &&LimitWindow| window.resets_at.is_none_or(|at| at > now);
        entry.windows.iter().filter(current).cloned().collect()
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

    fn keep(&mut self, id: String, answer: Result<Vec<LimitWindow>>, now: Instant) {
        let entry = self
            .accounts
            .entry(id)
            .or_insert_with(|| AccountQuota::new(now));
        entry.failed = answer.is_err();
        if let Ok(windows) = answer {
            entry.read = Some(now);
            entry.windows = windows;
        }
        entry.next = now + if entry.failed { LATER } else { AGAIN };
    }

    fn start(&mut self, only: Option<&str>, now: Instant) {
        let mut later = BTreeSet::new();
        if let Some(id) = only {
            let entry = self.accounts.entry(id.into());
            entry.or_insert_with(|| AccountQuota::new(now)).next = now + LATER;
        } else {
            self.round = Some(now);
            let waits = self.accounts.iter().filter(|(_, entry)| entry.next > now);
            later.extend(waits.map(|(id, _)| id.clone()));
        }
        let only = only.map(str::to_owned);
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("togle-agy-limits".into())
            .spawn(move || {
                let Some(program) = local::accounts::enabled()
                    .then(|| local::executable(Provider::Antigravity))
                    .flatten()
                else {
                    return;
                };
                for (id, home) in homes(only, &later) {
                    if tx.send((id, limits(&program, &home))).is_err() {
                        return;
                    }
                }
            });
        self.worker = worker.is_ok().then_some(rx);
    }
}

fn homes(only: Option<String>, later: &BTreeSet<String>) -> Vec<(String, PathBuf)> {
    let all = || local::read_profiles(Provider::Antigravity).unwrap_or_default();
    let ids = only.map_or_else(
        || all().into_iter().map(|profile| profile.id).collect(),
        |id| vec![id],
    );
    ids.into_iter()
        .filter(|id| !later.contains(id))
        .filter_map(|id| Some((id.clone(), local::home(Provider::Antigravity, &id).ok()?)))
        .take(MOST_ACCOUNTS)
        .collect()
}

fn limits(program: &Path, home: &Path) -> Result<Vec<LimitWindow>> {
    let mut command = Command::new(program);
    command
        .arg("usage")
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (name, value) in local::environment(Some((Provider::Antigravity, home)))? {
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
    let mut child = command.spawn().context("Could not start Antigravity CLI")?;
    let stdout = child.stdout.take();
    let _running = Running::new(child)?;
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("togle-agy-usage-answer".into())
        .spawn(move || {
            let mut text = Vec::new();
            let stdout = stdout.map(|stdout| stdout.take(MOST as u64 + 1));
            let read = stdout.map(|mut stdout| stdout.read_to_end(&mut text));
            let _ = tx.send(read.is_some_and(|read| read.is_ok()).then_some(text));
        })?;
    let text = rx
        .recv_timeout(ANSWER)
        .ok()
        .flatten()
        .context("Antigravity CLI did not report usage in time")?;
    ensure!(text.len() <= MOST, "Antigravity CLI answered too much");
    let windows = parse(&String::from_utf8_lossy(&text));
    ensure!(!windows.is_empty(), "Antigravity CLI did not report quota");
    Ok(windows)
}

/// Parses `agy usage` output into `(five_hour, weekly)` windows, preferring
/// the Gemini Models group when present.
pub(super) fn parse(output: &str) -> Vec<LimitWindow> {
    let mut gemini_five = None;
    let mut gemini_week = None;
    let mut first_five = None;
    let mut first_week = None;
    for raw in output.lines() {
        let line = raw.rsplit('\r').next().unwrap_or(raw).trim();
        let (is_week, label) = if let Some(pos) = line.find("Weekly Limit Remaining") {
            (true, pos)
        } else if let Some(pos) = line.find("Five Hour Limit Remaining") {
            (false, pos)
        } else {
            continue;
        };
        let group = line[..label].trim();
        let rest = line[label..]
            .strip_prefix(if is_week {
                "Weekly Limit Remaining"
            } else {
                "Five Hour Limit Remaining"
            })
            .unwrap_or("")
            .trim();
        let mut parts = rest.split_whitespace();
        let Some(percent_token) = parts.next() else {
            continue;
        };
        let Some(remaining) = percent_token
            .strip_suffix('%')
            .and_then(|n| n.parse::<f64>().ok())
        else {
            continue;
        };
        let reset_text = parts.collect::<Vec<_>>().join(" ");
        let window = LimitWindow {
            used_percent: (100. - remaining.clamp(0., 100.)).round() as u16,
            duration_mins: Some(if is_week { 7 * 24 * 60 } else { 5 * 60 }),
            resets_at: (!reset_text.is_empty())
                .then(|| parse_reset(&reset_text))
                .flatten(),
        };
        let is_gemini = group.to_ascii_lowercase().starts_with("gemini");
        if is_week {
            if is_gemini {
                gemini_week = Some(window);
            } else {
                first_week.get_or_insert(window);
            }
        } else if is_gemini {
            gemini_five = Some(window);
        } else {
            first_five.get_or_insert(window);
        }
    }
    [gemini_five.or(first_five), gemini_week.or(first_week)]
        .into_iter()
        .flatten()
        .collect()
}

fn tz_offset(name: &str) -> Option<FixedOffset> {
    let seconds = match name {
        "UTC" | "GMT" => 0,
        "PST" => -8 * 3600,
        "PDT" => -7 * 3600,
        "MST" => -7 * 3600,
        "MDT" => -6 * 3600,
        "CST" => -6 * 3600,
        "CDT" => -5 * 3600,
        "EST" => -5 * 3600,
        "EDT" => -4 * 3600,
        "CET" => 3600,
        "CEST" => 2 * 3600,
        "BST" => 3600,
        "IST" => 5 * 3600 + 1800,
        "JST" => 9 * 3600,
        "KST" => 9 * 3600,
        "AEST" => 10 * 3600,
        "AEDT" => 11 * 3600,
        _ => return None,
    };
    FixedOffset::east_opt(seconds)
}

fn parse_reset(text: &str) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let date = parts.next()?;
    let time = parts.next()?;
    let zone = parts.next()?;
    let offset = tz_offset(zone)?;
    let naive = NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M").ok()?;
    let dt = offset.from_local_datetime(&naive).single()?;
    dt.timestamp().try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_usage_output_with_remaining_and_reset_time() {
        let sample = "\r\x1b[2K⠋ Fetching usage...\rQuota:\n\
Gemini Models          Weekly Limit Remaining     97%   2027-01-03 08:15 PST\n\
Gemini Models          Five Hour Limit Remaining  94%   2026-12-28 12:55 PST\n\
Claude and GPT models  Weekly Limit Remaining     100%\n\
Claude and GPT models  Five Hour Limit Remaining  100%\n";
        let windows = parse(sample);
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].duration_mins, Some(300));
        assert_eq!(windows[0].used_percent, 6);
        assert!(windows[0].resets_at.is_some());
        assert_eq!(windows[1].duration_mins, Some(10_080));
        assert_eq!(windows[1].used_percent, 3);
        assert!(windows[1].resets_at.is_some());
        assert!(parse("no quota here").is_empty());
    }
}
