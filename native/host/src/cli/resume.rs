//! A fresh Codex TUI chooses its own thread. Verify its writer lock or
//! normal exit instructions against the original profile and CLI rollout.
//! Never guess from the most recent file or another running session.
use super::{Provider, ResumeRecord, legacy_claude, profile};
use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
};

const META_LIMIT: u64 = 512 * 1024;
const SEARCH_LIMIT: usize = 2048;

#[derive(Clone)]
pub(super) struct Launch {
    binding: profile::Binding,
    folder: PathBuf,
    started: u64,
    process: Option<super::transcript::Program>,
    private_server: bool,
}

impl Launch {
    pub(super) fn empty_start(&self, asks: bool) -> super::EmptyStart {
        super::EmptyStart {
            folder: self.folder.clone(),
            binding: self.binding.clone(),
            asks,
            pending: false,
        }
    }

    pub(super) fn matches(&self, start: &super::EmptyStart) -> bool {
        self.folder == start.folder && self.binding == start.binding
    }

    pub fn record(account: &crate::local::Account, folder: &Path) -> Result<Self> {
        crate::local::profile(account.provider, &account.id)?;
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis()
            .try_into()?;
        Ok(Self {
            binding: profile::Binding::record(account)?,
            folder: folder.canonicalize()?,
            started,
            process: None,
            private_server: false,
        })
    }

    /// Notes which program came from this start. A later one with the same
    /// number is not this one. Windows can fail to say when it began, so this
    /// is tried before each look until it does.
    pub(super) fn runs_in(&mut self, port: &crate::process::AgentPort, pid: u32) {
        if self.process.is_none() {
            let running = || super::transcript::Program::running(pid);
            self.process = port.while_held(running).flatten();
        }
    }

    /// With a private Codex app-server, the server owns the writer lock.
    #[cfg(feature = "geni-api")]
    pub(super) fn use_writer(&mut self, pid: u32) -> Result<()> {
        self.private_server = true;
        self.process =
            Some(super::transcript::Program::running(pid).context("Codex server ended")?);
        Ok(())
    }

    #[cfg(all(test, any(windows, target_os = "linux")))]
    pub(super) fn known(&self) -> bool {
        self.process.is_some()
    }

    #[cfg(feature = "geni-api")]
    pub(super) fn goal_folder(&self) -> Result<&PathBuf> {
        if self.binding.provider == Provider::Codex {
            self.binding.codex_at_exit()?;
        } else {
            self.binding.check()?;
        }
        Ok(&self.folder)
    }

    pub(super) fn active<T>(
        &self,
        locks: &mut Vec<String>,
        read: impl FnOnce(ResumeRecord) -> Option<T>,
    ) -> Option<T> {
        let home = crate::local::home(self.binding.provider, &self.binding.id).ok()?;
        if self.binding.provider == Provider::Antigravity {
            return super::transcript::agy_thread(&home, self.process?, locks, |thread| {
                read(ResumeRecord::new(
                    thread,
                    self.folder.clone(),
                    self.binding.clone(),
                ))
            });
        }
        super::transcript::codex_threads(&home, self.process?, locks, |owned| {
            let record = self.bind_locks(owned, super::transcript::now())?;
            let root = record.thread.clone();
            read(record).map(|value| (root, value))
        })
    }

    pub fn resolve(&self, tail: &[u8], ended: u64) -> Option<ResumeRecord> {
        if self.binding.provider == Provider::Antigravity {
            // A short conversation can release its presence lock before the
            // first poll. Require AGY's final handoff and a new trajectory in
            // this profile and workspace, never the last-used conversation.
            let thread = agy_exit_thread(tail)?;
            self.binding.check().ok()?;
            let file =
                super::transcript::agy_file(self.binding.home(), &self.folder, &thread).ok()?;
            let created = file.metadata().ok()?.created().ok()?;
            let at = created
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis();
            if !(u128::from(self.started)..=u128::from(ended)).contains(&at) {
                return None;
            }
            return Some(ResumeRecord::new(
                thread,
                self.folder.clone(),
                self.binding.clone(),
            ));
        }
        self.bind(exit_thread(tail)?, ended)
    }

    fn bind(&self, thread: String, ended: u64) -> Option<ResumeRecord> {
        self.bind_locks(&[thread], ended)
    }

    fn bind_locks(&self, locks: &[String], ended: u64) -> Option<ResumeRecord> {
        let binding = self.binding.codex_at_exit().ok()?;
        let home = crate::local::home(Provider::Codex, &self.binding.id).ok()?;
        let source = CodexRoot::terminal(self.private_server);
        let (thread, rollout) = match locks {
            [id] => {
                let (rollout, created) =
                    find_rollout(&home, id, self.started, &self.folder, source).ok()?;
                if created.saturating_add(2_000) < self.started
                    || created > ended.saturating_add(2_000)
                {
                    return None;
                }
                (id.clone(), rollout)
            }
            many => resolve_codex_locks(&home, many, self.started, ended, &self.folder, source)?,
        };
        Some(ResumeRecord {
            rollout: Some(rollout),
            private_server: self.private_server,
            ..ResumeRecord::new(thread, self.folder.clone(), binding)
        })
    }
}

/// ConPTY sometimes renders the blank line before a session summary with
/// an absolute cursor move. Preserve that boundary. Unrecognized control
/// sequences remain in the text and invalidate the corresponding field.
pub(super) fn exit_text(tail: &[u8]) -> String {
    let output = String::from_utf8_lossy(tail);
    let mut parts = output.split("\x1b[");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        // At the end an earlier ConPTY takes back its own input modes, also in
        // the middle of the summary.
        let nothing = [
            "K", "0m", "m", "?25h", "?25l", "?9001h", "?9001l", "?1004h", "?1004l",
        ];
        if let Some(rest) = nothing.iter().find_map(|code| part.strip_prefix(code)) {
            text.push_str(rest);
        } else if let Some((row, rest)) = part.split_once(";1H")
            && row.parse::<u16>().is_ok_and(|row| (1..=500).contains(&row))
        {
            text.push('\n');
            text.push_str(rest);
        } else {
            text.push_str("\x1b[");
            text.push_str(part);
        }
    }
    text
}

fn agy_exit_thread(tail: &[u8]) -> Option<String> {
    let output = exit_text(tail);
    let mut lines = output.trim_end().lines().rev();
    let thread = lines.next()?.trim().strip_prefix("agy --conversation=")?;
    (lines.next()?.trim() == "Resume with -c (or command below):"
        && legacy_claude::valid_thread(thread))
    .then(|| thread.to_owned())
}

fn exit_thread(tail: &[u8]) -> Option<String> {
    let output = exit_text(tail);
    let (_, hint) = output.rsplit_once("To continue this session, run:")?;
    let line = hint.trim_start().lines().next()?.trim();
    let thread = line.strip_prefix("codex resume ")?;
    legacy_claude::valid_thread(thread).then(|| thread.to_owned())
}

// An external CLI can own a thread even before the local history reader
// sees it. Probe the existing writer file only during explicit Continue.
// Never create, remove, overwrite, or wait on a provider lock.
pub(super) fn ensure_writer_free(home: &Path, thread: &str) -> Result<()> {
    ensure_lock_free(home, thread, "thread-writer-locks", "Codex")
}

pub(super) fn ensure_agy_free(home: &Path, thread: &str) -> Result<()> {
    ensure_lock_free(home, thread, "presence", "Antigravity")
}

fn ensure_lock_free(home: &Path, thread: &str, directory: &str, provider: &str) -> Result<()> {
    ensure!(
        legacy_claude::valid_thread(thread),
        "Invalid {provider} thread"
    );
    let dir = home.join(directory);
    let path = dir.join(format!("{thread}.lock"));
    if !path.try_exists()? {
        return Ok(());
    }
    ensure!(
        dir.symlink_metadata()?.is_dir()
            && path.symlink_metadata()?.is_file()
            && dir.canonicalize()?.parent() == Some(&home.canonicalize()?),
        "The {provider} session lock changed"
    );
    let message = format!(
        "This {provider} conversation is already open or its writer could not be verified."
    );
    let lock = File::options()
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| message.clone())?;
    lock.try_lock().map_err(|_| anyhow::anyhow!(message))?;
    Ok(())
}

pub(super) fn within(home: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = home.to_owned();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            anyhow::bail!("Invalid saved session path")
        };
        path.push(name);
        let meta = path.symlink_metadata()?;
        ensure!(!meta.is_symlink(), "The saved session path changed");
    }
    ensure!(
        path.is_file() && path.canonicalize()?.starts_with(home.canonicalize()?),
        "The saved session is outside this profile"
    );
    Ok(path)
}

pub(in crate::cli) fn is_guardian_review(meta: &Value) -> bool {
    meta["source"]["subagent"]["other"] == "guardian" && meta["thread_source"] == "guardian_review"
}

pub(super) fn read_rollout_meta(path: &Path) -> Result<Value> {
    let mut line = String::new();
    BufReader::new(File::open(path)?.take(META_LIMIT)).read_line(&mut line)?;
    ensure!(line.ends_with('\n'), "Missing Codex session header");
    let row: Value = serde_json::from_str(&line)?;
    ensure!(
        row["type"] == "session_meta",
        "Missing Codex session header"
    );
    Ok(row["payload"].clone())
}

/// Only a TUI started with our own private server may have an editor
/// header. The provenance comes from the launch, never from the header.
#[derive(Clone, Copy)]
pub(super) enum CodexRoot {
    Cli,
    Private,
    Account,
}

impl CodexRoot {
    pub(super) fn terminal(private_server: bool) -> Self {
        if private_server {
            Self::Private
        } else {
            Self::Cli
        }
    }

    pub(super) fn matches(self, meta: &Value, thread: &str) -> bool {
        match self {
            Self::Cli => meta["source"] == "cli",
            Self::Private => {
                meta["source"] == "vscode"
                    && meta["originator"] == "togle_mail"
                    && meta["cli_version"] == "0.180.0"
                    && meta["thread_source"] == "user"
                    && meta["session_id"] == thread
            }
            Self::Account => {
                meta["source"] == "cli"
                    || (meta["source"] == "exec" && meta["originator"] == "codex_exec")
            }
        }
    }
}

pub(super) fn check_rollout_meta(
    meta: &Value,
    thread: &str,
    folder: &Path,
    source: CodexRoot,
) -> Result<u64> {
    ensure!(
        legacy_claude::valid_thread(thread),
        "Invalid Codex session ID"
    );
    ensure!(
        source.matches(meta, thread)
            && meta["id"] == thread
            && meta["forked_from_id"].is_null()
            && (meta["thread_source"].is_null() || meta["thread_source"] == "user")
            && (meta["session_id"].is_null() || meta["session_id"] == thread)
            && meta["cwd"]
                .as_str()
                .and_then(|s| Path::new(s).canonicalize().ok())
                .as_deref()
                == Some(folder),
        "This Codex session belongs to a different project or thread"
    );
    let created = DateTime::parse_from_rfc3339(
        meta["timestamp"]
            .as_str()
            .context("Missing Codex session time")?,
    )?;
    Ok(created.timestamp_millis().try_into()?)
}

fn check_rollout(path: &Path, thread: &str, folder: &Path, source: CodexRoot) -> Result<u64> {
    check_rollout_meta(&read_rollout_meta(path)?, thread, folder, source)
}

// Only explicit continuation scans the profile for duplicate IDs.
pub(super) fn unique_rollout(home: &Path, thread: &str, links: bool) -> Result<PathBuf> {
    let rollout = rollout(home, thread, links)?;
    rollout.context("The original Codex session is missing from this profile")
}

/// Whether the profile holds no rollout of this conversation at all. False
/// when nobody can tell.
pub(super) fn rollout_missing(home: &Path, thread: &str) -> bool {
    match home.join("sessions").symlink_metadata() {
        // A profile without sessions holds none.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => home.is_dir(),
        _ => matches!(rollout(home, thread, false), Ok(None)),
    }
}

/// The one rollout of this conversation, or none.
fn rollout(home: &Path, thread: &str, links: bool) -> Result<Option<PathBuf>> {
    ensure!(
        legacy_claude::valid_thread(thread),
        "Invalid saved Codex thread ID"
    );
    let suffix = format!("-{thread}.jsonl");
    let mut candidate = None;
    let mut pending = vec![(PathBuf::from("sessions"), 0)];
    let mut remaining = 65_536usize;
    while let Some((dir, depth)) = pending.pop() {
        let path = home.join(&dir);
        ensure!(
            links
                || path.symlink_metadata()?.is_dir()
                    && path.canonicalize()?.starts_with(home.canonicalize()?),
            "The Codex session directory changed"
        );
        for entry in fs::read_dir(path)? {
            remaining = remaining
                .checked_sub(1)
                .context("Too many files to verify this Codex session")?;
            let entry = entry?;
            let name = entry.file_name();
            let Some(text) = name.to_str() else { continue };
            if depth < 3 {
                if text.len() == if depth == 0 { 4 } else { 2 }
                    && text.bytes().all(|c| c.is_ascii_digit())
                    && entry.file_type()?.is_dir()
                {
                    pending.push((dir.join(&name), depth + 1));
                }
            } else if text.starts_with("rollout-") && text.ends_with(&suffix) {
                ensure!(
                    entry.file_type()?.is_file() && candidate.is_none(),
                    "The Codex session ID is ambiguous"
                );
                candidate = Some(dir.join(name));
            }
        }
    }
    Ok(candidate)
}

fn find_rollout_header(
    home: &Path,
    thread: &str,
    started: u64,
    ended: u64,
) -> Result<(PathBuf, Value)> {
    ensure!(
        legacy_claude::valid_thread(thread),
        "Invalid Codex session ID"
    );
    let start =
        DateTime::from_timestamp_millis(started.try_into()?).context("Invalid launch time")?;
    let end =
        DateTime::from_timestamp_millis(ended.max(started).try_into()?).context("Invalid time")?;
    let days = (end.date_naive() - start.date_naive()).num_days();
    if days > 7 {
        let relative = unique_rollout(home, thread, false)?;
        let meta = read_rollout_meta(&within(home, &relative)?)?;
        return Ok((relative, meta));
    }
    let suffix = format!("-{thread}.jsonl");
    let home_real = home.canonicalize()?;
    let mut found = None;
    for offset in -1..=(days + 1) {
        let day = start + chrono::TimeDelta::days(offset);
        let relative = PathBuf::from("sessions").join(day.format("%Y/%m/%d").to_string());
        let directory = home.join(&relative);
        if !directory.is_dir() || !directory.canonicalize()?.starts_with(&home_real) {
            continue;
        }
        for file in fs::read_dir(&directory)?.take(SEARCH_LIMIT) {
            let file = file?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("rollout-") || !name.ends_with(&suffix) {
                continue;
            }
            ensure!(found.is_none(), "The Codex session ID is ambiguous");
            found = Some(relative.join(name.as_ref()));
        }
    }
    let relative = found.context("The original Codex session is unavailable")?;
    let meta = read_rollout_meta(&within(home, &relative)?)?;
    Ok((relative, meta))
}

/// Resolve the single interactive root when a Codex process holds its own
/// writer lock together with Guardian review or spawned subagent locks.
/// Rejects zero roots, multiple roots, wrong `session_id`, missing headers,
/// ambiguous files, or any unrecognized lock on the same process.
fn resolve_codex_locks(
    home: &Path,
    locks: &[String],
    started: u64,
    ended: u64,
    folder: &Path,
    source: CodexRoot,
) -> Option<(String, PathBuf)> {
    let mut headers = Vec::with_capacity(locks.len());
    for id in locks {
        headers.push((id, find_rollout_header(home, id, started, ended).ok()?));
    }
    let mut roots = headers.iter().filter(|(id, (_, meta))| {
        check_rollout_meta(meta, id, folder, source).is_ok_and(|created| {
            created.saturating_add(2_000) >= started && created <= ended.saturating_add(2_000)
        })
    });
    let (root_id, (root_rel, _)) = roots.next()?;
    if roots.next().is_some() {
        return None;
    }
    let mut workers = HashSet::new();
    let mut parents = HashMap::new();
    for (id, (_, meta)) in &headers {
        if *id == *root_id {
            continue;
        }
        if meta["id"] != id.as_str() || meta["session_id"] != root_id.as_str() {
            return None;
        }
        if is_guardian_review(meta) {
            workers.insert((*id).clone());
        } else {
            let parent = meta["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str()?;
            parents.insert((*id).as_str(), parent);
        }
    }
    loop {
        let before = workers.len();
        for (id, parent) in &parents {
            if *parent == root_id.as_str() || workers.contains(*parent) {
                workers.insert((*id).to_owned());
            }
        }
        if workers.len() == before {
            break;
        }
    }
    (workers.len() + 1 == locks.len()).then(|| ((*root_id).clone(), root_rel.clone()))
}

fn find_rollout(
    home: &Path,
    thread: &str,
    started: u64,
    folder: &Path,
    source: CodexRoot,
) -> Result<(PathBuf, u64)> {
    let timestamp =
        DateTime::from_timestamp_millis(started.try_into()?).context("Invalid launch time")?;
    let suffix = format!("-{thread}.jsonl");
    // Codex uses the machine's local date. Check the adjacent days around UTC.
    for shift in [0, -1, 1] {
        let day = timestamp + chrono::TimeDelta::days(shift);
        let relative = PathBuf::from("sessions").join(day.format("%Y/%m/%d").to_string());
        let directory = home.join(&relative);
        if !directory.is_dir() || !directory.canonicalize()?.starts_with(home.canonicalize()?) {
            continue;
        }
        for file in fs::read_dir(&directory)?.take(SEARCH_LIMIT) {
            let file = file?;
            let name = file.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("rollout-") || !name.ends_with(&suffix) {
                continue;
            }
            let relative = relative.join(name.as_ref());
            let created = check_rollout(&within(home, &relative)?, thread, folder, source)?;
            return Ok((relative, created));
        }
    }
    anyhow::bail!("The original Codex session is unavailable")
}

impl ResumeRecord {
    pub(super) fn file(&self) -> Result<PathBuf> {
        if self.found {
            return self.found_file(self.binding.home());
        }
        let home = crate::local::home(self.binding.provider, &self.binding.id)?;
        let relative = match self.binding.provider {
            Provider::Grok => {
                return super::transcript::grok_file(&home, &self.folder, &self.thread);
            }
            Provider::Antigravity => {
                return super::transcript::agy_file(&home, &self.folder, &self.thread);
            }
            Provider::Claude => PathBuf::from("projects")
                .join(legacy_claude::project_bucket(&self.folder)?)
                .join(format!("{}.jsonl", self.thread)),
            Provider::Codex => {
                let path = self.rollout.as_ref().context("Missing Codex session")?;
                ensure!(
                    path.starts_with("sessions")
                        && path.components().count() == 5
                        && path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.starts_with("rollout-")
                                && name.ends_with(&format!("-{}.jsonl", self.thread))),
                    "Invalid Codex session path"
                );
                path.clone()
            }
            Provider::Hermes => anyhow::bail!("Hermes manages its own session store"),
        };
        within(&home, &relative)
    }

    /// The agent's own place for a conversation from outside Togle. A person
    /// can keep that folder elsewhere and leave a link in its place.
    fn found_file(&self, home: &Path) -> Result<PathBuf> {
        let path = self
            .rollout
            .as_ref()
            .context("This agent keeps no file of its conversations")?;
        let (folder, depth, end) = match self.binding.provider {
            Provider::Grok => {
                ensure!(
                    legacy_claude::valid_thread(&self.thread)
                        && path.starts_with("sessions")
                        && path.components().count() == 4
                        && path
                            .components()
                            .all(|part| matches!(part, Component::Normal(_)))
                        && path
                            .parent()
                            .and_then(|parent| parent.file_name())
                            .and_then(|name| name.to_str())
                            == Some(self.thread.as_str())
                        && path.file_name().and_then(|name| name.to_str()) == Some("updates.jsonl"),
                    "Invalid saved session path"
                );
                let file = home.join(path);
                ensure!(
                    file.is_file(),
                    "This conversation is no longer on this computer"
                );
                return Ok(file);
            }
            Provider::Antigravity => ("conversations", 2, format!("{}.db", self.thread)),
            Provider::Claude => ("projects", 3, format!("{}.jsonl", self.thread)),
            Provider::Codex => ("sessions", 5, format!("-{}.jsonl", self.thread)),
            Provider::Hermes => anyhow::bail!("Hermes manages its own session store"),
        };
        ensure!(
            legacy_claude::valid_thread(&self.thread)
                && path.starts_with(folder)
                && path.components().count() == depth
                && path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.ends_with(&end)),
            "Invalid saved session path"
        );
        let file = home.join(path);
        ensure!(
            file.is_file(),
            "This conversation is no longer on this computer"
        );
        Ok(file)
    }

    /// Continue can open more conversations than an unattended turn may wake.
    /// Recheck a discovered terminal's original root at launch and on every
    /// probe. Discovery alone also accepts editor sessions and changed folders.
    #[cfg(feature = "geni-api")]
    pub(super) fn codex_pickup_file(&self) -> Result<PathBuf> {
        ensure!(
            self.binding.provider == Provider::Codex
                && !self.account
                && self.original_header.is_none(),
            "Not an ordinary Codex terminal"
        );
        let file = self.file()?;
        if self.found {
            let relative = self.rollout.as_deref().context("Missing Codex session")?;
            let path = within(self.binding.home(), relative)?;
            let meta = read_rollout_meta(&path)?;
            check_rollout_meta(&meta, &self.thread, &self.folder, CodexRoot::Cli)?;
            ensure!(
                meta["originator"] == "codex-tui"
                    && meta["parent_thread_id"].is_null()
                    && meta["attached_to_thread_id"].is_null(),
                "Not the original interactive Codex terminal"
            );
        }
        Ok(file)
    }

    pub(super) fn verify(&self, session: &togle_session::Session) -> Result<()> {
        self.check(session)?;
        if self.found {
            // The finder has read the start of this record. Its reader checks
            // the thread again.
            if self.binding.provider != Provider::Hermes {
                self.file()?;
            }
            return Ok(());
        }
        match self.binding.provider {
            Provider::Codex => {
                let path = self.file()?;
                if let Some(header) = &self.original_header {
                    ensure!(
                        super::legacy_codex::header(&path, &self.thread, &self.folder)?.digest
                            == *header,
                        "The original Codex session header changed"
                    );
                } else {
                    let source = if self.account && session.account_agent {
                        CodexRoot::Account
                    } else {
                        CodexRoot::terminal(self.private_server)
                    };
                    check_rollout(&path, &self.thread, &self.folder, source)?;
                }
            }
            Provider::Claude => {
                // Claude creates an empty session before the first message.
                // Require a real user record in this exact project and thread.
                let mut reader = BufReader::new(
                    File::open(self.file()?)
                        .context("The original Claude session is unavailable")?
                        .take(4 * META_LIMIT),
                );
                let mut line = String::new();
                while reader.read_line(&mut line)? > 0 {
                    if let Ok(row) = serde_json::from_str::<Value>(&line)
                        && row["type"] == "user"
                        && row["isMeta"] != true
                        && row["isSidechain"] != true
                        && row["sessionId"] == self.thread
                        && row["cwd"]
                            .as_str()
                            .and_then(|s| Path::new(s).canonicalize().ok())
                            .as_ref()
                            == Some(&self.folder)
                    {
                        return Ok(());
                    }
                    line.clear();
                }
                anyhow::bail!("Claude has not saved a message in this project")
            }
            Provider::Grok | Provider::Antigravity => {
                self.file()?;
            }
            Provider::Hermes => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn agy_needs_the_complete_final_handoff() {
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let hint = format!("Resume with -c (or command below):\r\nagy --conversation={id}");
        assert_eq!(
            agy_exit_thread(format!("{hint}\r\n").as_bytes()).as_deref(),
            Some(id)
        );
        for text in [
            format!("agy --conversation={id}"),
            format!("{hint} --other"),
            format!("{hint}\nmore output"),
            hint.replace(id, "../other"),
        ] {
            assert!(agy_exit_thread(text.as_bytes()).is_none());
        }
    }

    #[test]
    fn only_the_explicit_exit_hint_identifies_a_thread() {
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let hint = format!("To continue this session, run:\r\n  codex resume {id}");
        assert_eq!(exit_thread(hint.as_bytes()).as_deref(), Some(id));
        let conpty =
            format!("To continue this session, run:\x1b[K\r\n  codex resume {id}\x1b[K\r\n");
        assert_eq!(exit_thread(conpty.as_bytes()).as_deref(), Some(id));
        for text in [
            format!("codex resume {id}"),
            format!("{hint} --last"),
            format!("{hint}\nTo continue this session, run:\ncodex resume ../../file"),
        ] {
            assert!(exit_thread(text.as_bytes()).is_none());
        }
    }

    #[test]
    fn only_a_known_private_launch_can_resume_its_tui() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let original = serde_json::json!({
            "id":id, "session_id":id, "source":"vscode", "originator":"togle_mail",
            "cli_version":"0.180.0", "thread_source":"user", "cwd":root,
            "timestamp":"2026-12-21T17:02:27Z"
        });
        assert!(check_rollout_meta(&original, id, &root, CodexRoot::Private).is_ok());
        for other in [CodexRoot::Cli, CodexRoot::Account] {
            assert!(check_rollout_meta(&original, id, &root, other).is_err());
        }
        for (key, value) in [
            ("source", "cli"),
            ("originator", "editor"),
            ("session_id", "another"),
            ("thread_source", "subagent"),
            ("cli_version", "0.179.0"),
            ("forked_from_id", "another"),
        ] {
            let mut changed = original.clone();
            changed[key] = value.into();
            assert!(
                check_rollout_meta(&changed, id, &root, CodexRoot::Private).is_err(),
                "{key}"
            );
        }
        Ok(())
    }

    #[test]
    fn exact_rollout_rejects_another_project_or_non_cli_thread() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let start = 1_797_872_547_000;
        let path = root
            .join("sessions/2026/12/21")
            .join(format!("rollout-time-{id}.jsonl"));
        fs::create_dir_all(path.parent().unwrap())?;
        for source in ["cli", "other"] {
            let meta = serde_json::json!({"type":"session_meta","payload":{"id":id,
                "source":source,"cwd":root,"timestamp":"2026-12-21T17:02:27Z"}});
            writeln!(File::create(&path)?, "{meta}")?;
            assert_eq!(
                find_rollout(&root, id, start, &root, CodexRoot::Cli).is_ok(),
                source == "cli"
            );
            assert!(find_rollout(&root, id, start, &root.join("other"), CodexRoot::Cli).is_err());
        }
        assert_eq!(root.join(unique_rollout(&root, id, false)?), path);
        let duplicate = root
            .join("sessions/2025/01/01")
            .join(format!("rollout-other-{id}.jsonl"));
        fs::create_dir_all(duplicate.parent().unwrap())?;
        fs::copy(&path, &duplicate)?;
        assert!(
            unique_rollout(&root, id, false)
                .unwrap_err()
                .to_string()
                .contains("ambiguous")
        );
        assert!(within(&root, Path::new("../elsewhere")).is_err());
        Ok(())
    }

    #[test]
    fn the_conversation_of_a_check_opens_only_for_its_account() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let elsewhere = root.join("other");
        fs::create_dir(&elsewhere)?;
        let id = "01a2998d-f4e2-7190-b4eb-3c8bcc7ae293";
        let path = root.join(format!("rollout-time-{id}.jsonl"));
        let write = |source: &str, originator: &str| -> Result<()> {
            let meta = serde_json::json!({"type":"session_meta","payload":{"id":id,
                "source":source,"originator":originator,"thread_source":"user","cwd":root,
                "timestamp":"2026-12-21T17:02:27Z"}});
            writeln!(File::create(&path)?, "{meta}")?;
            Ok(())
        };
        write("exec", "codex_exec")?;
        assert!(check_rollout(&path, id, &root, CodexRoot::Account).is_ok());
        assert!(check_rollout(&path, id, &root, CodexRoot::Cli).is_err());
        // Another folder or conversation stays refused for the account too.
        assert!(check_rollout(&path, id, &elsewhere, CodexRoot::Account).is_err());
        let another = "fedcba98-7654-3210-fedc-ba9876543210";
        assert!(check_rollout(&path, another, &root, CodexRoot::Account).is_err());
        for (source, originator) in [("exec", "other"), ("vscode", "codex_exec")] {
            write(source, originator)?;
            assert!(
                check_rollout(&path, id, &root, CodexRoot::Account).is_err(),
                "{source}"
            );
        }
        write("cli", "codex_cli_rs")?;
        assert!(check_rollout(&path, id, &root, CodexRoot::Account).is_ok());
        Ok(())
    }

    #[test]
    fn resolves_root_when_codex_holds_guardian_or_spawned_subagent_locks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let sessions = root.join("sessions/2026/12/28");
        fs::create_dir_all(&sessions)?;
        let started = 1_798_470_129_324;
        let ended = 1_798_480_000_000;
        let main = "01a2bd2c-5f0a-72a1-91d0-f7c36cd6d463";
        let guardian = "01a2bd2c-5f9f-7a43-92d8-9c7a100ee08c";
        let worker = "01a2bd2c-6000-7000-8000-000000000001";
        let nested = "01a2bd2c-6000-7000-8000-000000000002";
        let other = "01a2bd2c-6000-7000-8000-000000000003";
        let write = |id: &str, payload: Value| -> Result<PathBuf> {
            let path = sessions.join(format!("rollout-2026-12-28T07-02-11-{id}.jsonl"));
            let row = serde_json::json!({"type": "session_meta", "payload": payload});
            writeln!(File::create(&path)?, "{row}")?;
            Ok(path)
        };
        let main_path = write(
            main,
            serde_json::json!({
                "id": main,
                "session_id": main,
                "source": "cli",
                "thread_source": "user",
                "cwd": root,
                "timestamp": "2026-12-28T15:02:11.478Z",
            }),
        )?;
        write(
            guardian,
            serde_json::json!({
                "id": guardian,
                "session_id": main,
                "source": {"subagent": {"other": "guardian"}},
                "thread_source": "guardian_review",
                "cwd": root,
                "timestamp": "2026-12-28T15:02:11.900Z",
            }),
        )?;
        write(
            worker,
            serde_json::json!({
                "id": worker,
                "session_id": main,
                "source": {"subagent": {"thread_spawn": {"parent_thread_id": main}}},
                "cwd": root,
                "timestamp": "2026-12-28T16:00:00Z",
            }),
        )?;
        write(
            nested,
            serde_json::json!({
                "id": nested,
                "session_id": main,
                "source": {"subagent": {"thread_spawn": {"parent_thread_id": worker}}},
                "cwd": root,
                "timestamp": "2026-12-28T16:05:00Z",
            }),
        )?;
        let locks = [main, guardian, worker, nested].map(str::to_owned);
        let (found, rel) =
            resolve_codex_locks(&root, &locks, started, ended, &root, CodexRoot::Cli).unwrap();
        assert_eq!(found, main);
        assert_eq!(root.join(rel), main_path);

        // Guardian belonging to a different session must be rejected.
        write(
            other,
            serde_json::json!({
                "id": other,
                "session_id": guardian,
                "source": {"subagent": {"other": "guardian"}},
                "thread_source": "guardian_review",
                "cwd": root,
                "timestamp": "2026-12-28T15:02:12Z",
            }),
        )?;
        let bad_owner = [main, other].map(str::to_owned);
        assert!(
            resolve_codex_locks(&root, &bad_owner, started, ended, &root, CodexRoot::Cli).is_none()
        );

        // Two independent CLI roots on the same process must be rejected.
        write(
            other,
            serde_json::json!({
                "id": other,
                "session_id": other,
                "source": "cli",
                "thread_source": "user",
                "cwd": root,
                "timestamp": "2026-12-28T15:02:12Z",
            }),
        )?;
        let two_roots = [main, other].map(str::to_owned);
        assert!(
            resolve_codex_locks(&root, &two_roots, started, ended, &root, CodexRoot::Cli).is_none()
        );

        // Missing or unrecognized subagent lock must be rejected.
        let missing = [main, "01a2bd2c-6000-7000-8000-000000000099"].map(str::to_owned);
        assert!(
            resolve_codex_locks(&root, &missing, started, ended, &root, CodexRoot::Cli).is_none()
        );
        write(
            other,
            serde_json::json!({
                "id": other,
                "session_id": main,
                "source": {"subagent": {"other": "unknown"}},
                "thread_source": "other",
                "cwd": root,
                "timestamp": "2026-12-28T15:02:12Z",
            }),
        )?;
        let unknown = [main, other].map(str::to_owned);
        assert!(
            resolve_codex_locks(&root, &unknown, started, ended, &root, CodexRoot::Cli).is_none()
        );
        Ok(())
    }
}
