//! A pre-checkpoint Codex task can have sent cards and no thread. A folder,
//! title, date or task text alone never identifies a conversation. Require
//! independent evidence from the original mailbox and the provider's log.
use super::*;

use chrono::{DateTime, TimeDelta};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{BufRead, BufReader, Read},
};
use togle_session::{AgentGroups, ChatDelivery, collab};

const LIMIT: u64 = 64 * 1024 * 1024;
const WINDOW: u64 = 2_000;

/// One shared allowance across all tasks at startup, or one explicit click.
/// Hitting a limit discards the entire scan, including earlier proposals:
/// an unexamined journal could be a competing owner.
#[derive(Default)]
pub(crate) struct Scan {
    tasks: usize,
    entries: usize,
    bytes: u64,
}

impl Scan {
    pub(crate) fn exhausted(&self) -> bool {
        self.tasks > 16 || self.entries > 1024 || self.bytes > LIMIT
    }
}

/// A proposal, never a second saved identity. Reconstruct and compare it on
/// the click. Only the normal successful resume writes the new checkpoint.
#[derive(PartialEq, Eq)]
pub(crate) struct Proof {
    source: ResumeRecord,
    task: u64,
    original: [u8; 32],
    log: [u8; 32],
    index: Option<[u8; 32]>,
    pub(crate) alias: u64,
}

impl Proof {
    pub(crate) fn thread(&self) -> found::Thread {
        found::Thread {
            provider: Provider::Codex,
            profile: self.source.binding.id.clone(),
            thread: self.source.thread.clone(),
        }
    }
}

fn eligible(old: &Archive) -> bool {
    let row = &old.session;
    let Some(first) = old.messages.first() else {
        return false;
    };
    row.cli
        .as_ref()
        .is_some_and(|profile| profile.provider == Provider::Codex)
        && row.agent_item()
        && !row.account_agent
        && !row.legacy_chat
        && row.parent.is_none()
        && row.program.is_none()
        && row.outside.is_none()
        && row.background_job.is_none()
        && row.imported.is_none()
        && row.codex_profile.is_none()
        && row.id < found::BASE
        && row.updated_at > 0
        && (row.pid == 0 || found::alive(row.pid).is_none())
        && old
            .binding
            .as_deref()
            .is_some_and(legacy_claude::valid_thread)
        && old.resume.is_none()
        && old.empty_start.as_ref().is_none_or(|start| start.pending)
        && old.queue.is_empty()
        && !old.legacy_loaded
        && old.imported_images.is_empty()
        && old.progress.unattached(&old.messages)
        && old.messages.len() >= 2
        && first.text.trim().chars().count() >= 64
        && first
            .meta
            .at
            .is_some_and(|at| at >= row.updated_at && at - row.updated_at <= 120_000)
        && old.messages.iter().all(|card| {
            card.user
                && card.images.is_empty()
                && card.meta.delivery == Some(ChatDelivery::Sent)
                && card.sender.as_ref().is_some_and(|sender| sender.valid())
                && card.id.starts_with("terminal-")
        })
        && old
            .messages
            .windows(2)
            .all(|pair| pair[0].meta.at < pair[1].meta.at)
}

/// Only IDs in received entries of paired check_messages results count.
/// Never consider input, prose, quoted messages, sent receipts or tool logs
/// from another call. Nothing from a tool is copied into the journal.
#[derive(Default)]
struct Pickups {
    calls: BTreeSet<String>,
    received: BTreeSet<String>,
}

impl Pickups {
    fn observe(&mut self, payload: &Value) {
        let Some(id) = payload["call_id"].as_str().filter(|s| !s.is_empty()) else {
            return;
        };
        if payload["type"] == "custom_tool_call"
            && payload["name"] == "exec"
            && payload["input"]
                .as_str()
                .is_some_and(|s| s.contains("togle__check_messages"))
        {
            self.calls.insert(id.to_owned());
        }
        if payload["type"] != "custom_tool_call_output" || !self.calls.remove(id) {
            return;
        }
        for item in payload["output"].as_array().into_iter().flatten() {
            if item["type"] != "input_text" {
                continue;
            }
            let Ok(parts) =
                serde_json::from_str::<Vec<Value>>(item["text"].as_str().unwrap_or_default())
            else {
                continue;
            };
            for part in parts {
                if part["type"] != "text" {
                    continue;
                }
                let Ok(result) =
                    serde_json::from_str::<Value>(part["text"].as_str().unwrap_or_default())
                else {
                    continue;
                };
                if !result["sent"].is_array() || !result["cursor"].is_u64() {
                    continue;
                }
                for got in result["received"].as_array().into_iter().flatten() {
                    if let Some(key) = got["message"].as_str().filter(|s| collab::message_id(s))
                        && got["new"].is_boolean()
                        && got["unconfirmed"] != true
                    {
                        self.received.insert(key.to_owned());
                    }
                }
            }
        }
    }
}

fn evidence(path: &Path, thread: &str, old: &Archive, scan: &mut Scan) -> Result<Option<[u8; 32]>> {
    let file = fs::File::open(path)?;
    let size = file.metadata()?.len();
    scan.bytes = scan.bytes.saturating_add(size);
    ensure!(!scan.exhausted(), "Too much Codex history to verify");
    let mut lines = BufReader::new(file.take(size));
    let mut line = String::new();
    let mut hash = Sha256::new();
    let mut cards = old.messages.iter();
    let mut pickups = Pickups::default();
    let mut seen = 0;
    let mut paginated = false;
    let mut header = false;
    while lines.read_line(&mut line)? != 0 {
        ensure!(line.ends_with('\n'));
        hash.update(line.as_bytes());
        let row: Value = serde_json::from_str(&line)?;
        line.clear();
        let p = &row["payload"];
        if !p["thread_id"].is_null() && p["thread_id"] != thread {
            continue;
        }
        if row["type"] == "session_meta" {
            ensure!(!header && p["id"] == thread);
            header = true;
            paginated = p["history_mode"] == "paginated";
        }
        if row["type"] == "response_item" {
            pickups.observe(p);
        }
        if (p["type"] == "item_completed") == paginated
            && let Some(text) = transcript::codex_request(&row)
        {
            let Some(card) = cards.next() else {
                return Ok(None);
            };
            let time = row["timestamp"].as_str().context("Missing time")?;
            let at = u64::try_from(DateTime::parse_from_rfc3339(time)?.timestamp_millis())?;
            let sent = card.meta.at.context("Missing send time")?;
            if !time.contains('.')
                || text != card.text
                || at < sent
                || at - sent > WINDOW
                || at <= seen
            {
                return Ok(None);
            }
            seen = at;
        }
    }
    let replies = &old.delivered_replies;
    let mut distinct = BTreeSet::new();
    if !header
        || cards.next().is_some()
        || replies.len() < 2
        || !replies.iter().all(|entry| {
            let origin = &entry.origin;
            origin.device == collab::SENDER
                && origin.membership == 0
                && distinct.insert(&origin.request)
                && pickups.received.contains(&origin.request)
        })
    {
        return Ok(None);
    }
    Ok(Some(hash.finalize().into()))
}

/// Only the original profile, adjacent local dates and the short interval
/// from launch through the first accepted submission. The bounds limit work;
/// recency does not select a winner.
fn identify(old: &Archive, scan: &mut Scan) -> Result<(ResumeRecord, [u8; 32])> {
    let session = &old.session;
    let cli = session.cli.as_ref().context("Missing original agent")?;
    let started = session.updated_at;
    let first = old.messages[0].meta.at.context("Missing first send")?;
    let binding = profile::Binding::existing_codex(&cli.id, started)?;
    binding.check()?;
    if let Some(start) = &old.empty_start {
        // A pending welcome screen is never itself permission to start.
        // Require the same thread evidence and the recorded setup as well.
        ensure!(start.binding == binding && start.folder == session.folder.canonicalize()?);
    }
    let home = binding.home();
    let folder = session.folder.canonicalize()?;
    let day = DateTime::from_timestamp_millis(started.try_into()?).context("Invalid start")?;
    scan.tasks += 1;
    ensure!(!scan.exhausted());
    let mut found = None;
    for offset in -1..=1 {
        let date = day
            .checked_add_signed(TimeDelta::days(offset))
            .context("Invalid date")?;
        let dir = PathBuf::from(date.format("sessions/%Y/%m/%d").to_string());
        if !home.join(&dir).try_exists()? {
            continue;
        }
        for entry in fs::read_dir(home.join(&dir))? {
            scan.entries += 1;
            ensure!(!scan.exhausted(), "Too many Codex sessions to verify");
            let entry = entry?;
            let name = entry.file_name();
            let Some(stem) = name
                .to_str()
                .and_then(|name| name.strip_prefix("rollout-"))
                .and_then(|name| name.strip_suffix(".jsonl"))
            else {
                continue;
            };
            let Some(id) = stem
                .get(stem.len().saturating_sub(36)..)
                .filter(|id| legacy_claude::valid_thread(id))
            else {
                continue;
            };
            let relative = dir.join(&name);
            let path = resume::within(home, &relative)?;
            let meta = resume::read_rollout_meta(&path)?;
            if meta["source"] != "cli"
                || meta["session_id"] != id
                || meta["thread_source"] != "user"
            {
                continue;
            }
            let Ok(at) = resume::check_rollout_meta(&meta, id, &folder, resume::CodexRoot::Cli)
            else {
                continue;
            };
            if at.saturating_add(WINDOW) < started || at > first.saturating_add(WINDOW) {
                continue;
            }
            if let Some(digest) = evidence(&path, id, old, scan)? {
                ensure!(
                    found.is_none(),
                    "Several Codex threads match the saved task"
                );
                found = Some((id.to_owned(), relative, digest));
            }
        }
    }
    let (thread, relative, digest) =
        found.context("Cannot verify the original Codex conversation")?;
    ensure!(resume::unique_rollout(home, &thread, false)? == relative);
    resume::ensure_writer_free(home, &thread)?;
    let source = ResumeRecord {
        flags: if old.empty_start.as_ref().is_some_and(|s| s.asks) {
            asking(Provider::Codex)
                .iter()
                .map(|arg| (*arg).to_owned())
                .collect()
        } else {
            Vec::new()
        },
        rollout: Some(relative),
        ..ResumeRecord::new(thread, folder, binding)
    };
    source.verify(session)?;
    Ok((source, digest))
}

/// A persisted finder entry can outlive its original window. It is only an
/// index if archived, unclaimed, and still backed by this exact transcript.
fn passive(
    root: &Path,
    alias: u64,
    source: &ResumeRecord,
    old: &Archive,
    groups: &AgentGroups,
) -> Result<[u8; 32]> {
    ensure!(
        groups.archived.contains(&alias)
            && !groups.titles.contains_key(&alias)
            && !groups.placed.contains_key(&alias)
    );
    let copy = base_archive(root, alias)?;
    let expected = ResumeRecord {
        found: true,
        flags: Vec::new(),
        ..source.clone()
    };
    ensure!(
        copy.binding.is_none()
            && copy.resume.as_ref() == Some(&expected)
            && copy.session.imported.is_none()
            && !copy.session.account_agent
            && copy.empty_start.is_none()
            && copy.session.background_job.is_none()
            && copy.native_images.is_empty()
            && copy.imported_images.is_empty()
            && copy.queue.is_empty()
            && copy.delivered_replies.is_empty()
            && copy.draft.text.is_empty()
            && copy.draft.quote.is_none()
            && copy.draft.images.is_empty()
            && copy
                .messages
                .iter()
                .all(|card| card.sender.is_none() && !card.id.starts_with("terminal-"))
            && (copy.session.pid == 0 || found::alive(copy.session.pid).is_none())
    );
    expected.verify(&copy.session)?;
    copy.check_index(source)?;
    // A saved index is passive only if every public card still comes
    // from the same provider record. Do not absorb independent answers.
    let mut history = Archive::blank(&expected);
    history.follow_found(&mut None)?;
    ensure!(history.messages.len() == copy.messages.len());
    let mut sent = old.messages.iter();
    for (known, indexed) in history.messages.iter().zip(&copy.messages) {
        ensure!(known.user == indexed.user && known.meta.at == indexed.meta.at);
        ensure!(known.images.is_empty() && indexed.images.is_empty());
        if known.user {
            let card = sent.next().context("Unexpected indexed request")?;
            // The finder uses display text, which trims whitespace. The
            // original send was compared with the untrimmed event above.
            let at = known.meta.at.context("Missing indexed time")?;
            let original = card.meta.at.context("Missing send time")?;
            ensure!(at >= original && at - original <= WINDOW);
        }
        ensure!(known.text == indexed.text);
    }
    ensure!(sent.next().is_none());
    Ok(Sha256::digest(serde_json::to_vec(&copy)?).into())
}

pub(crate) fn find(
    root: &Path,
    id: u64,
    groups: &AgentGroups,
    threads: &BTreeMap<u64, found::Thread>,
    scan: &mut Scan,
    linked: impl Fn(u64) -> Option<u64>,
) -> Result<Proof> {
    let task = linked(id).context("Missing original task")?;
    ensure!(history::path(root, id) == root.join(DIRECTORY).join(format!("{id}.json")));
    let old = base_archive(root, id)?;
    ensure!(eligible(&old));
    let (source, log) = identify(&old, scan)?;
    let alias = found::number(Provider::Codex, &source.binding.id, &source.thread);
    for (&owner, known) in threads {
        if known.provider == Provider::Codex && known.thread == source.thread {
            ensure!(
                owner == alias && known.profile == source.binding.id,
                "Another session owns this thread"
            );
        }
    }
    ensure!(linked(alias).is_none());
    let index = if crate::save::exists(&history::path(root, alias))? {
        Some(passive(root, alias, &source, &old, groups)?)
    } else {
        ensure!(!threads.contains_key(&alias));
        None
    };
    let original = Sha256::digest(serde_json::to_vec(&old)?).into();
    Ok(Proof {
        task,
        source,
        original,
        log,
        index,
        alias,
    })
}

impl Proof {
    /// Use only the ordinary thread resume path. No prompt, task or draft
    /// becomes an argument. Reconcile the sent cards before opening the CLI.
    fn record(&self, root: &Path, id: u64) -> Result<Archive> {
        let mut old = base_archive(root, id)?;
        ensure!(<[u8; 32]>::from(Sha256::digest(serde_json::to_vec(&old)?)) == self.original);
        self.source.verify(&old.session)?;
        old.empty_start = None;
        old.resume = Some(self.source.clone());
        old.session.ended = true;
        old.session.can_resume = true;
        old.session.pid = 0;
        let file = self.source.file()?;
        let cards: Vec<_> = old.messages.iter().map(|m| m.id.clone()).collect();
        old.load_codex_history(&file, 0, false, Vec::new())?;
        ensure!(
            old.messages
                .iter()
                .filter(|m| m.user)
                .map(|m| &m.id)
                .eq(cards.iter())
                && old.messages.iter().all(|m| m.meta.delivered()),
            "Incomplete original Codex conversation"
        );
        let mut hash = Sha256::new();
        std::io::copy(&mut fs::File::open(file)?.take(LIMIT + 1), &mut hash)?;
        ensure!(
            <[u8; 32]>::from(hash.finalize()) == self.log,
            "The original Codex thread changed"
        );
        Ok(old)
    }

    pub(crate) fn start(
        &self,
        root: &Path,
        id: u64,
        check_home: impl FnOnce(&Path, &AgentProfile, &str) -> Result<()>,
    ) -> Result<(Process, Journal)> {
        let ready = Ready::check(root, id, self.record(root, id)?, check_home)?;
        ready.ordinary()?;
        ready.start(root)
    }
}

#[cfg(test)]
impl Proof {
    pub(crate) fn checkpoint_for_test(&self, root: &Path, id: u64) -> Result<()> {
        let record = self.record(root, id)?;
        let ready = Ready {
            id,
            profile: record.session.cli.clone().unwrap(),
            account: crate::local::account(Provider::Codex, &self.source.binding.id)?,
            thread: self.source.thread.clone(),
            program: root.join("unused"),
            record,
            copy: None,
            view: None,
        };
        let mut args = vec!["--no-daemon", "resume", &self.source.thread];
        if !self.source.flags.is_empty() {
            args.extend(asking(Provider::Codex));
        }
        assert_eq!(ready.arguments(None), args);
        assert!(ready.record.empty_start.is_none());
        persist(&history::path(root, id), &ready.record)
    }
}

#[cfg(test)]
pub(crate) fn index_for_test(root: &Path, id: u64, source: serde_json::Value) -> Result<()> {
    let source: ResumeRecord = serde_json::from_value(source)?;
    let mut record = Archive::blank(&source);
    record.session.id = id;
    record.session.cli = Some(crate::local::profile(Provider::Codex, &source.binding.id)?);
    record.follow_found(&mut None)?;
    assert_eq!(record.messages.len(), 6);
    fs::write(history::path(root, id), serde_json::to_vec(&record)?)?;
    Ok(())
}
