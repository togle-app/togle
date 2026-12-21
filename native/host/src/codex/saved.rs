use super::{AccountBinding, dev_home, legacy::LegacyResume};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::ErrorKind;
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
pub(super) struct DeliveredImages {
    pub message: String,
    pub images: Vec<togle_session::ImageAttachment>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Checkpoint {
    format: u16,
    pub session: Session,
    pub program: PathBuf,
    pub thread: Option<String>,
    pub account: Option<AccountBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy: Option<LegacyResume>,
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
        self.thread.is_some()
            && self
                .account
                .as_ref()
                .map_or(self.legacy.is_some(), AccountBinding::can_resume)
    }

    pub fn save(&self) -> Result<()> {
        self.write(false)
    }

    pub(super) fn create(&self) -> Result<()> {
        self.write(true)
    }

    fn write(&self, create: bool) -> Result<()> {
        let folder = directory(self.session.id)?;
        fs::create_dir_all(&folder)?;
        let file = tempfile::NamedTempFile::new_in(&folder)?;
        serde_json::to_writer(file.as_file(), self)?;
        file.as_file().sync_all()?;
        let path = folder.join(format!("{}.json", self.session.id));
        if create {
            file.persist_noclobber(path)?;
        } else {
            file.persist(path)?;
        }
        Ok(())
    }

    pub fn read(id: u64) -> Result<Self> {
        let folder = directory(id)?;
        Self::open(&folder.join(format!("{id}.json")), id)
    }

    fn open(path: &Path, id: u64) -> Result<Self> {
        let checkpoint: Self = serde_json::from_reader(File::open(path)?)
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

pub fn sessions() -> Result<(u64, Vec<Session>)> {
    let native = ids(NATIVE_DIRECTORY)?;
    let migrated = ids(MIGRATED_DIRECTORY)?;
    let latest = native.last().copied().unwrap_or_default();
    let mut sessions = Vec::new();
    for id in native
        .into_iter()
        .rev()
        .take(MAX_SAVED)
        .chain(migrated.into_iter().rev())
    {
        let checkpoint = Checkpoint::read(id)?;
        let can_resume = checkpoint.resume_available();
        let mut session = checkpoint.session;
        if session.background_job.is_none()
            && let Some(id) = &session.codex_profile
            && let Ok(profile) = crate::local::profile(togle_session::Provider::Codex, id)
        {
            session.label = Some(super::profile_label(&session, &profile.name));
        }
        session.ended = true;
        session.pid = 0;
        session.waiting = 0;
        session.working = false;
        session.can_resume = can_resume;
        sessions.push(session);
    }
    Ok((latest, sessions))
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
            && (id >= crate::acp::IMPORTED_SESSION_BASE) == (directory == MIGRATED_DIRECTORY)
        {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    Ok(ids)
}

fn directory(id: u64) -> Result<PathBuf> {
    Ok(dev_home()?.join(if id < crate::acp::IMPORTED_SESSION_BASE {
        NATIVE_DIRECTORY
    } else {
        MIGRATED_DIRECTORY
    }))
}
