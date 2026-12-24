use super::{AccountBinding, dev_home, legacy::LegacyResume};
use crate::cli::found::Thread;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use togle_session::{DeliveredReply, Draft, QueuedMessage, Session};

const FORMAT: u16 = 1;
const MAX_SAVED: usize = 240;
const NATIVE_DIRECTORY: &str = "codex-sessions";
const MIGRATED_DIRECTORY: &str = "codex-legacy-resumes";

pub(crate) fn has_imported_checkpoint(root: &Path, id: u64) -> Result<bool> {
    root.join(MIGRATED_DIRECTORY)
        .join(format!("{id}.json"))
        .try_exists()
        .context("Could not check the Native resume record")
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct DeliveredImages {
    pub message: String,
    pub images: Vec<togle_session::ImageAttachment>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    format: u16,
    pub session: Session,
    pub program: PathBuf,
    pub thread: Option<String>,
    pub(super) account: Option<AccountBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) legacy: Option<LegacyResume>,
    pub draft: Draft,
    pub unsent: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delivered_replies: Vec<DeliveredReply>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delivered_images: Vec<DeliveredImages>,
    pub assets: BTreeMap<u64, PathBuf>,
    pub next_message: u64,
    pub next_image: u64,
}

impl Checkpoint {
    pub fn new(session: Session, program: PathBuf) -> Self {
        Self {
            format: FORMAT,
            session,
            program,
            thread: None,
            account: None,
            legacy: None,
            draft: Draft::default(),
            unsent: Vec::new(),
            delivered_replies: Vec::new(),
            delivered_images: Vec::new(),
            assets: BTreeMap::new(),
            next_message: 0,
            next_image: 0,
        }
    }

    pub fn resume_available(&self) -> bool {
        self.session.agent_item()
            && self.thread.is_some()
            && self
                .account
                .as_ref()
                .map_or(self.legacy.is_some(), AccountBinding::can_resume)
    }

    pub(super) fn create(&self) -> Result<()> {
        let folder = directory(self.session.id)?;
        fs::create_dir_all(&folder)?;
        let file = tempfile::NamedTempFile::new_in(&folder)?;
        serde_json::to_writer(file.as_file(), self)?;
        file.as_file().sync_all()?;
        let path = folder.join(format!("{}.json", self.session.id));
        file.persist_noclobber(path)?;
        Ok(())
    }

    pub fn read(id: u64) -> Result<Self> {
        let folder = directory(id)?;
        Self::open(&folder.join(format!("{id}.json")), id)
    }

    fn open(path: &Path, id: u64) -> Result<Self> {
        let checkpoint: Self = serde_json::from_reader(BufReader::new(File::open(path)?))
            .context("Could not read the saved Codex session")?;
        ensure!(
            checkpoint.format == FORMAT
                && checkpoint.session.id == id
                && checkpoint.session.codex_profile.is_some()
                && checkpoint.session.parent.is_none(),
            "The saved Codex session is incompatible with this host"
        );
        let attachments = dev_home()?.join("attachments");
        ensure!(
            checkpoint
                .assets
                .values()
                .all(|file| file.parent() == Some(attachments.as_path())),
            "A saved attachment is outside Native Dev storage"
        );
        Ok(checkpoint)
    }
}

pub(crate) fn last_change(id: u64) -> Option<std::time::SystemTime> {
    let path = directory(id).ok()?.join(format!("{id}.json"));
    fs::metadata(path).ok()?.modified().ok()
}

/// A saved session, and its conversation as Codex names it.
type Saved = (Session, Option<Thread>);

pub fn sessions() -> Result<(u64, Vec<Saved>)> {
    let native = ids(NATIVE_DIRECTORY)?;
    let migrated = ids(MIGRATED_DIRECTORY)?;
    let terminals = ids(crate::cli::CONTINUED_DIRECTORY)?;
    let (latest, selected) = selected_ids(native, migrated, terminals);
    let mut sessions = Vec::new();
    for id in selected.into_iter().rev() {
        if let Some(promoted) = crate::cli::continued_codex(&dev_home()?, id)? {
            let thread = promoted.imported.as_ref().map(Thread::imported);
            sessions.push((promoted, thread));
            continue;
        }
        let checkpoint = Checkpoint::read(id)?;
        let can_resume = checkpoint.resume_available();
        let mut session = checkpoint.session;
        if session.background_job.is_none()
            && let Some(id) = &session.codex_profile
            && let Ok(profile) = crate::local::profile(togle_session::Provider::Codex, id)
        {
            session.label = Some(super::profile_label(&session, &profile.name));
        }
        session.updated_at = last_change(session.id)
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            .unwrap_or_default();
        session.ended = true;
        session.pid = 0;
        session.waiting = 0;
        session.working = false;
        session.can_resume = can_resume;
        let profile = session.codex_profile.clone();
        let thread = checkpoint
            .thread
            .zip(profile)
            .map(|(thread, profile)| Thread {
                provider: togle_session::Provider::Codex,
                profile,
                thread,
            });
        sessions.push((session, thread));
    }
    Ok((latest, sessions))
}

// Converted conversations are terminal sessions. They stay in Agents even
// after newer background checkpoints fill the old Codex history window.
fn selected_ids(
    native: Vec<u64>,
    migrated: Vec<u64>,
    continued: Vec<u64>,
) -> (u64, std::collections::BTreeSet<u64>) {
    let latest = native
        .iter()
        .chain(&continued)
        .copied()
        .filter(|id| *id < crate::cli::IMPORTED_SESSION_BASE)
        .max()
        .unwrap_or_default();
    let ids = native
        .into_iter()
        .rev()
        .take(MAX_SAVED)
        .chain(migrated)
        .chain(continued)
        .collect();
    (latest, ids)
}

fn ids(directory: &str) -> Result<Vec<u64>> {
    let entries = match fs::read_dir(dev_home()?.join(directory)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_suffix(".json"))
            .and_then(|id| id.parse::<u64>().ok())
            && (directory == crate::cli::CONTINUED_DIRECTORY
                || (id >= crate::cli::IMPORTED_SESSION_BASE) == (directory == MIGRATED_DIRECTORY))
        {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

fn directory(id: u64) -> Result<PathBuf> {
    Ok(dev_home()?.join(if id < crate::cli::IMPORTED_SESSION_BASE {
        NATIVE_DIRECTORY
    } else {
        MIGRATED_DIRECTORY
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converted_ids_are_unique_and_survive_the_earlier_checkpoint_limit() {
        let old = crate::cli::IMPORTED_SESSION_BASE + 8;
        let high = MAX_SAVED as u64 + 7;
        let (latest, list) = selected_ids(
            (1..=high).collect(),
            vec![old],
            vec![old, 1, high, high + 1],
        );
        assert!(list.contains(&1) && !list.contains(&2) && list.contains(&old));
        assert_eq!(list.len(), MAX_SAVED + 3);
        assert_eq!(latest, high + 1);
    }
}
