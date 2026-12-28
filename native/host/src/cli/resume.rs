//! A fresh Codex TUI chooses its own thread. Verify its writer lock or
//! normal exit instructions against the original profile and CLI rollout.
//! Never guess from the most recent file or another running session.
use super::{Provider, ResumeRecord, legacy_claude, profile};
use anyhow::{Context, Result, ensure};
use chrono::DateTime;
use serde_json::Value;
use std::{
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
}

impl Launch {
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
        super::transcript::codex_thread(&home, self.process?, locks, |thread| {
            read(self.bind(thread, super::transcript::now())?)
        })
    }

    pub fn resolve(&self, tail: &[u8], ended: u64) -> Option<ResumeRecord> {
        self.bind(exit_thread(tail)?, ended)
    }

    fn bind(&self, thread: String, ended: u64) -> Option<ResumeRecord> {
        let binding = self.binding.codex_at_exit().ok()?;
        let home = crate::local::home(Provider::Codex, &self.binding.id).ok()?;
        let (rollout, created) = find_rollout(&home, &thread, self.started, &self.folder).ok()?;
        if created.saturating_add(2_000) < self.started || created > ended.saturating_add(2_000) {
            return None;
        }
        Some(ResumeRecord {
            rollout: Some(rollout),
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

/// `account` also takes the conversation that a check of an account started
/// with `codex exec`. Every other one has to come from the Codex terminal.
fn check_rollout(path: &Path, thread: &str, folder: &Path, account: bool) -> Result<u64> {
    ensure!(
        legacy_claude::valid_thread(thread),
        "Invalid Codex session ID"
    );
    let mut line = String::new();
    BufReader::new(File::open(path)?.take(META_LIMIT)).read_line(&mut line)?;
    ensure!(line.ends_with('\n'), "Missing Codex session header");
    let row: Value = serde_json::from_str(&line)?;
    let meta = &row["payload"];
    let terminal = meta["source"] == "cli";
    let check = account && meta["source"] == "exec" && meta["originator"] == "codex_exec";
    ensure!(
        row["type"] == "session_meta"
            && (terminal || check)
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

fn find_rollout(home: &Path, thread: &str, started: u64, folder: &Path) -> Result<(PathBuf, u64)> {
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
            let created = check_rollout(&within(home, &relative)?, thread, folder, false)?;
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
            Provider::Grok | Provider::Antigravity => {
                anyhow::bail!("Only sessions started here can be resumed")
            }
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
                    let account = self.account && session.account_agent;
                    check_rollout(&path, &self.thread, &self.folder, account)?;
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
                find_rollout(&root, id, start, &root).is_ok(),
                source == "cli"
            );
            assert!(find_rollout(&root, id, start, &root.join("other")).is_err());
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
        assert!(check_rollout(&path, id, &root, true).is_ok());
        assert!(check_rollout(&path, id, &root, false).is_err());
        // Another folder or conversation stays refused for the account too.
        assert!(check_rollout(&path, id, &elsewhere, true).is_err());
        let another = "fedcba98-7654-3210-fedc-ba9876543210";
        assert!(check_rollout(&path, another, &root, true).is_err());
        for (source, originator) in [("exec", "other"), ("vscode", "codex_exec")] {
            write(source, originator)?;
            assert!(check_rollout(&path, id, &root, true).is_err(), "{source}");
        }
        write("cli", "codex_cli_rs")?;
        assert!(check_rollout(&path, id, &root, true).is_ok());
        Ok(())
    }
}
