//! Incremental counters for Togle-managed Codex and Claude profiles.
use chrono::DateTime;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};
use togle_session::{LimitWindow, Provider};

const WEEK: i64 = 7 * 24 * 3600;
const MAX_RECORD: usize = 2 * 1024 * 1024;
const MAX_FILES: usize = 12_000;
const MAX_CALLS: usize = 100_000;

#[derive(Default)]
pub(super) struct Index {
    files: BTreeMap<PathBuf, Counter>,
    retained: usize,
}

#[derive(Default)]
struct Counter {
    limits: Option<(i64, Vec<LimitWindow>)>,
    #[cfg(feature = "geni-api")]
    subscription: bool,
    previous: u64,
    forked: Option<i64>,
    charges: BTreeMap<String, Charge>,
    offset: u64,
    incomplete: bool,
    size: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    checked: i64,
    partial: bool,
}

#[derive(Clone, Copy)]
struct Charge {
    at: i64,
    tokens: u64,
}

fn include(calls: &mut BTreeMap<String, Charge>, key: String, charge: Charge) {
    calls
        .entry(key)
        .and_modify(|old| {
            if charge.tokens > old.tokens {
                old.tokens = charge.tokens;
                old.at = old.at.min(charge.at);
            }
        })
        .or_insert(charge);
}

fn timestamp(value: &serde_json::Value) -> Option<i64> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|date| date.timestamp_millis())
}

impl Counter {
    fn record(&mut self, line: &[u8], provider: Provider, id: &str) {
        if self.charges.len() >= MAX_CALLS {
            self.partial = true;
            return;
        }
        let Ok(text) = std::str::from_utf8(line) else {
            return;
        };
        match provider {
            Provider::Codex if !text.contains("token_count") && !text.contains("session_meta") => {
                return;
            }
            Provider::Claude if !text.contains("input_tokens") => return,
            Provider::Hermes | Provider::Grok | Provider::Antigravity => return,
            _ => {}
        }
        let Ok(row) = serde_json::from_str::<serde_json::Value>(text) else {
            return;
        };
        let Some(at) = timestamp(&row["timestamp"]) else {
            return;
        };
        if provider == Provider::Claude {
            let message = &row["message"];
            if row["type"] != "assistant"
                || message["model"] == "<synthetic>"
                || row["sessionId"]
                    .as_str()
                    .is_some_and(|session| !session.is_empty() && session != id)
            {
                return;
            }
            let Some(key) = message["id"]
                .as_str()
                .filter(|key| (1..=256).contains(&key.len()))
            else {
                return;
            };
            if let Some(tokens) = claude_tokens(&message["usage"]) {
                include(&mut self.charges, key.into(), Charge { at, tokens });
            }
            return;
        }
        let event = &row["payload"];
        if row["type"] == "session_meta"
            && event["id"] == id
            && event["forked_from_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        {
            self.forked = Some(timestamp(&event["timestamp"]).unwrap_or(at));
            return;
        }
        if row["type"] != "event_msg" || event["type"] != "token_count" {
            return;
        }
        // Limit refreshes can have no token delta. Never combine a model's
        // separate quota with the account windows or the parent's old state.
        if self.forked.is_none_or(|forked| at >= forked)
            && self
                .limits
                .as_ref()
                .is_none_or(|(previous, _)| at >= *previous)
            && let Some(windows) = codex_limits(&event["rate_limits"])
        {
            #[cfg(feature = "geni-api")]
            {
                self.subscription = matches!(
                    event["rate_limits"]["plan_type"].as_str(),
                    Some("plus" | "pro" | "team" | "business" | "enterprise" | "edu")
                ) && ["primary", "secondary"]
                    .iter()
                    .filter(|key| event["rate_limits"][**key].is_object())
                    .count()
                    == windows.len();
            }
            self.limits = Some((at, windows));
        }
        let info = &event["info"];
        let Some(total) = info["total_token_usage"]["total_tokens"].as_u64() else {
            return;
        };
        let mut tokens = total.saturating_sub(self.previous);
        self.previous = total;
        if tokens == 0 || self.forked.is_some_and(|forked| at < forked) {
            return;
        }
        if self.forked.is_some()
            && let Some(last) = info["last_token_usage"]["total_tokens"].as_u64()
        {
            tokens = tokens.min(last);
        }
        include(
            &mut self.charges,
            format!("{id}/{at}/{total}"),
            Charge { at, tokens },
        );
    }

    fn update(
        &mut self,
        path: &Path,
        provider: Provider,
        id: &str,
        now: i64,
        budget: &mut u64,
    ) -> io::Result<()> {
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        let (size, modified, created) = (
            metadata.len(),
            metadata.modified().ok(),
            metadata.created().ok(),
        );
        if created != self.created
            || size < self.size
            || (!self.incomplete && size == self.size && modified != self.modified)
        {
            *self = Self::default();
        }
        self.checked = now;
        if provider != Provider::Antigravity
            && !self.incomplete
            && self.size == size
            && self.modified == modified
        {
            return Ok(());
        }
        if provider == Provider::Grok {
            self.created = created;
            self.size = size;
            self.modified = None;
            self.incomplete = true;
            self.charges.clear();
            if size > MAX_RECORD as u64 || size > *budget {
                self.partial = true;
                return Ok(());
            }
            *budget -= size;
            let mut text = String::new();
            file.take(MAX_RECORD as u64).read_to_string(&mut text)?;
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                let sid = value["sessionId"].as_str().unwrap_or(id);
                if let Some(turns) = value["turns"].as_array() {
                    for turn in turns {
                        if let (Some(at), Some(tokens)) = (
                            timestamp(&turn["endedAt"]),
                            turn["totalTokens"].as_u64(),
                        ) {
                            let n = turn["turnNumber"].as_u64().unwrap_or(0);
                            include(
                                &mut self.charges,
                                format!("grok:{sid}:{n}"),
                                Charge { at, tokens },
                            );
                        }
                    }
                }
            }
            self.incomplete = false;
            self.modified = modified;
            return Ok(());
        }
        if provider == Provider::Antigravity {
            let wal = path.with_extension("db-wal");
            let wal_active = fs::metadata(&wal).is_ok_and(|meta| meta.len() > 0);
            if !wal_active
                && !self.incomplete
                && self.size == size
                && self.modified == modified
            {
                return Ok(());
            }
            self.created = created;
            self.size = size;
            self.modified = None;
            self.incomplete = true;
            self.charges.clear();
            let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let db = rusqlite::Connection::open_with_flags(path, flags)
                .map_err(|err| io::Error::other(err.to_string()))?;
            let _ = db.busy_timeout(std::time::Duration::from_millis(50));
            let mut query = db
                .prepare(
                    "SELECT idx, metadata FROM steps
                     WHERE step_type=15 AND status=3 AND metadata IS NOT NULL
                     AND length(metadata)<=65536",
                )
                .map_err(|err| io::Error::other(err.to_string()))?;
            let rows = query
                .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?)))
                .map_err(|err| io::Error::other(err.to_string()))?;
            for row in rows.flatten() {
                if let Some((Some(at), tokens, _)) = crate::cli::agy_step_usage(&row.1) {
                    include(
                        &mut self.charges,
                        format!("agy:{id}:{}", row.0),
                        Charge { at, tokens },
                    );
                }
            }
            self.incomplete = false;
            self.modified = modified;
            return Ok(());
        }
        self.created = created;
        self.size = size;
        self.modified = None;
        self.incomplete = true;
        let mut stream = BufReader::with_capacity(64 * 1024, file);
        stream.seek(SeekFrom::Start(self.offset))?;
        let mut data = stream.take(size - self.offset);
        let mut line = Vec::new();
        let mut skipped = false;
        let mut consumed = 0;
        // Hold an unfinished record until its newline is appended. A long tool
        // output never needs to be allocated just to measure a model response.
        loop {
            let buf = data.fill_buf()?;
            if buf.is_empty() {
                break;
            }
            let newline = buf.iter().position(|b| *b == b'\n');
            let n = newline.map_or(buf.len(), |i| i + 1);
            if n as u64 > *budget {
                return Err(io::Error::other("Usage scan limit"));
            }
            *budget -= n as u64;
            consumed += n as u64;
            if !skipped && line.len() + n <= MAX_RECORD {
                line.extend_from_slice(&buf[..n]);
            } else {
                skipped = true;
            }
            data.consume(n);
            if newline.is_some() {
                if !skipped {
                    self.record(&line, provider, id);
                } else {
                    self.partial = true;
                }
                self.offset += consumed;
                consumed = 0;
                line.clear();
                skipped = false;
            }
        }
        self.incomplete = false;
        self.modified = modified;
        Ok(())
    }
}

/// What one message read and wrote.
pub(crate) fn claude_tokens(usage: &serde_json::Value) -> Option<u64> {
    let cached = |key: &str| usage[key].as_u64().unwrap_or_default();
    [
        usage["input_tokens"].as_u64()?,
        usage["output_tokens"].as_u64()?,
        cached("cache_creation_input_tokens"),
        cached("cache_read_input_tokens"),
    ]
    .into_iter()
    .try_fold(0, u64::checked_add)
}

fn codex_limits(limits: &serde_json::Value) -> Option<Vec<LimitWindow>> {
    let windows: Vec<_> = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| codex_window(limits, key))
        .collect();
    (!windows.is_empty()).then_some(windows)
}

pub(crate) fn codex_window(limits: &serde_json::Value, key: &str) -> Option<LimitWindow> {
    if !limits["limit_id"].is_null() && limits["limit_id"] != "codex" {
        return None;
    }
    let window = &limits[key];
    let used = window["used_percent"].as_f64()?;
    if !(0.0..=1000.0).contains(&used) {
        return None;
    }
    Some(LimitWindow {
        used_percent: used.round() as u16,
        duration_mins: window["window_minutes"]
            .as_u64()
            .and_then(|n| n.try_into().ok()),
        resets_at: Some(window["resets_at"].as_u64()?),
    })
}

fn is_uuid(name: &str) -> bool {
    name.len() == 36
        && name.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn linked(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.is_symlink()
}

struct Files {
    found: Vec<(PathBuf, String)>,
    partial: bool,
    entries: usize,
}

impl Files {
    fn walk(&mut self, directory: &Path, provider: Provider, depth: u8, parent: Option<&str>) {
        if self.entries >= MAX_FILES * 4 || self.found.len() >= MAX_FILES {
            self.partial = true;
            return;
        }
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.is_dir() && !linked(&metadata) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            _ => {
                self.partial = true;
                return;
            }
        };
        let Ok(files) = fs::read_dir(directory) else {
            self.partial = true;
            return;
        };
        for entry in files {
            self.entries += 1;
            if self.entries > MAX_FILES * 4 || self.found.len() >= MAX_FILES {
                self.partial = true;
                break;
            }
            let Ok(entry) = entry else {
                self.partial = true;
                continue;
            };
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                self.partial = true;
                continue;
            };
            if linked(&metadata) {
                continue;
            }
            if metadata.is_dir() {
                match provider {
                    Provider::Codex
                        if depth > 0
                            && (2..=4).contains(&name.len())
                            && name.bytes().all(|b| b.is_ascii_digit()) =>
                    {
                        self.walk(&path, provider, depth - 1, None)
                    }
                    Provider::Claude if depth == 2 => self.walk(&path, provider, 1, None),
                    Provider::Claude if depth == 1 && is_uuid(name) => {
                        self.walk(&path.join("subagents"), provider, 0, Some(name))
                    }
                    Provider::Grok if depth == 2 => self.walk(&path, provider, 1, None),
                    Provider::Grok if depth == 1 && is_uuid(name) => {
                        self.walk(&path, provider, 0, Some(name))
                    }
                    _ => {}
                }
                continue;
            }
            if !metadata.is_file() || (matches!(provider, Provider::Claude | Provider::Grok) && depth == 2) {
                continue;
            }
            if provider == Provider::Grok {
                if depth == 0
                    && name == "usage.json"
                    && let Some(id) = parent
                {
                    self.found.push((path.clone(), id.into()));
                }
                continue;
            }
            if provider == Provider::Antigravity {
                let lower = name.to_ascii_lowercase();
                if let Some(stem) = lower.strip_suffix(".db")
                    && is_uuid(stem)
                {
                    self.found.push((path.clone(), name[..36].into()));
                }
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let Some(stem) = lower.strip_suffix(".jsonl") else {
                continue;
            };
            let id = match provider {
                Provider::Claude if depth == 1 && is_uuid(stem) => name.get(..36),
                Provider::Claude
                    if depth == 0
                        && stem.strip_prefix("agent-").is_some_and(|suffix| {
                            !suffix.is_empty()
                                && suffix
                                    .bytes()
                                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                        }) =>
                {
                    parent
                }
                Provider::Codex
                    if stem.starts_with("rollout-")
                        && stem.len() > 45
                        && stem.as_bytes()[stem.len() - 37] == b'-' =>
                {
                    name.get(stem.len() - 36..stem.len())
                        .filter(|id| is_uuid(id))
                }
                _ => None,
            };
            if let Some(id) = id {
                self.found.push((path.clone(), id.into()));
            }
        }
    }
}

/// What a subscription last reported about its limits.
#[cfg(feature = "geni-api")]
pub(super) struct Latest {
    at: i64,
    windows: Vec<LimitWindow>,
    subscription: bool,
}

#[cfg(feature = "geni-api")]
impl Latest {
    /// The percentage left, and whether it is recent enough to rely on. A
    /// fresh scan of an old transcript is still an old reading. A queue also
    /// needs a reading newer than this profile's sign-in.
    pub(super) fn left(&self, now: i64, signed_in: Option<i64>) -> (Option<u16>, bool) {
        let open = |window: &LimitWindow| {
            window
                .resets_at
                .is_some_and(|reset| reset > now.max(0) as u64)
        };
        let left = self
            .windows
            .iter()
            .filter(|window| open(window))
            .map(|window| 100_u16.saturating_sub(window.used_percent))
            .min();
        let fresh = (now.saturating_sub(300).saturating_mul(1000)
            ..=now.saturating_add(1).saturating_mul(1000))
            .contains(&self.at);
        let confirmed = self.subscription
            && fresh
            && signed_in.is_some_and(|stamp| self.at >= stamp)
            && self.windows.iter().all(open);
        (left, confirmed)
    }
}

impl Index {
    /// Only accept files present during this scan of the exact profile.
    /// An older session cannot resurrect a window that has already reset.
    pub(super) fn limits(&self, home: &Path, now: i64) -> Vec<LimitWindow> {
        self.files
            .range(home.to_owned()..)
            .take_while(|(path, _)| path.starts_with(home))
            .filter(|(_, counter)| counter.checked == now && !counter.incomplete)
            .filter_map(|(_, counter)| counter.limits.as_ref())
            .filter(|(at, _)| {
                (now.saturating_sub(WEEK).saturating_mul(1000)
                    ..=now.saturating_add(1).saturating_mul(1000))
                    .contains(at)
            })
            .max_by_key(|(at, _)| *at)
            .map(|(_, windows)| {
                windows
                    .iter()
                    .filter(|window| window.resets_at.is_some_and(|at| at > now.max(0) as u64))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The newest limits that this scan found in the exact profile.
    #[cfg(feature = "geni-api")]
    pub(super) fn latest(&self, home: &Path, checked: i64) -> Option<Latest> {
        self.files
            .range(home.to_owned()..)
            .take_while(|(path, _)| path.starts_with(home))
            .filter(|(_, file)| file.checked == checked && !file.incomplete)
            .filter_map(|(_, file)| {
                let (at, windows) = file.limits.as_ref()?;
                Some((*at, windows, file.subscription))
            })
            .max_by_key(|(at, _, _)| *at)
            .map(|(at, windows, subscription)| Latest {
                at,
                windows: windows.clone(),
                subscription,
            })
    }

    pub(super) fn prune(&mut self, now: i64) {
        self.files
            .retain(|_, counter| now.saturating_sub(counter.checked) < 600);
        self.retained = self.files.values().map(|c| c.charges.len()).sum();
    }

    pub(super) fn read(
        &mut self,
        provider: Provider,
        home: &Path,
        now: i64,
        budget: &mut u64,
    ) -> (Option<u64>, bool) {
        if provider == Provider::Hermes {
            return (None, false);
        }
        if !fs::symlink_metadata(home).is_ok_and(|metadata| metadata.is_dir() && !linked(&metadata))
        {
            return (None, true);
        }
        let mut files = Files {
            found: Vec::new(),
            partial: false,
            entries: 0,
        };
        match provider {
            Provider::Codex => {
                files.walk(&home.join("sessions"), provider, 3, None);
                files.walk(&home.join("archived_sessions"), provider, 0, None);
            }
            Provider::Claude => files.walk(&home.join("projects"), provider, 2, None),
            Provider::Grok => files.walk(&home.join("sessions"), provider, 2, None),
            Provider::Antigravity => files.walk(&home.join("conversations"), provider, 0, None),
            _ => {}
        }
        let since = now.saturating_sub(WEEK);
        let mut charges = BTreeMap::new();
        let mut measured = false;
        let found = !files.found.is_empty();
        let mut scanned = false;
        for (path, id) in files.found {
            if *budget == 0 || charges.len() >= MAX_CALLS {
                files.partial = true;
                break;
            }
            let recent_wal = provider == Provider::Antigravity
                && fs::metadata(path.with_extension("db-wal"))
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .is_some_and(|d| d.as_secs() >= since.max(0) as u64);
            if !recent_wal
                && fs::metadata(&path)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .is_some_and(|d| d.as_secs() < since.max(0) as u64)
            {
                continue;
            }
            if self.files.len() >= MAX_FILES && !self.files.contains_key(&path) {
                files.partial = true;
                continue;
            }
            let counter = self.files.entry(path.clone()).or_default();
            self.retained -= counter.charges.len();
            if self.retained >= MAX_CALLS {
                self.retained += counter.charges.len();
                files.partial = true;
                continue;
            }
            let result = counter.update(&path, provider, &id, now, budget);
            self.retained += counter.charges.len();
            if result.is_err() {
                files.partial = true;
                continue;
            }
            scanned = true;
            measured |= !counter.charges.is_empty();
            files.partial |= counter.partial;
            for (key, charge) in &counter.charges {
                if (since.saturating_mul(1000)..=now.saturating_mul(1000)).contains(&charge.at) {
                    include(&mut charges, key.clone(), *charge);
                }
            }
        }
        let total = charges
            .values()
            .try_fold(0u64, |sum, charge| sum.checked_add(charge.tokens));
        (
            total.filter(|_| measured || (found && !scanned && !files.partial)),
            files.partial || total.is_none(),
        )
    }
}

#[cfg(test)]
mod tests;
