use super::{AccountBinding, dev_home};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use togle_session::{Draft, QueuedMessage, Session};

const FORMAT: u16 = 1;
const MAX_SAVED: usize = 240;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Checkpoint {
    format: u16,
    pub session: Session,
    pub program: PathBuf,
    pub thread: Option<String>,
    pub account: Option<AccountBinding>,
    pub draft: Draft,
    pub unsent: Vec<QueuedMessage>,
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
            draft: Draft::default(),
            unsent: Vec::new(),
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
                .is_some_and(AccountBinding::can_resume)
    }

    pub fn save(&self) -> Result<()> {
        let folder = directory()?;
        fs::create_dir_all(&folder)?;
        let file = tempfile::NamedTempFile::new_in(&folder)?;
        serde_json::to_writer(file.as_file(), self)?;
        file.as_file().sync_all()?;
        file.persist(folder.join(format!("{}.json", self.session.id)))?;
        Ok(())
    }

    pub fn read(id: u64) -> Result<Self> {
        let folder = directory()?;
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
    let entries = match fs::read_dir(directory()?) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok((0, Vec::new())),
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
        {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    let latest = ids.last().copied().unwrap_or_default();
    let mut sessions = Vec::new();
    for id in ids.into_iter().rev().take(MAX_SAVED) {
        let checkpoint = Checkpoint::read(id)?;
        let can_resume = checkpoint.resume_available();
        let mut session = checkpoint.session;
        if session.background_job.is_none()
            && let Some(id) = &session.codex_profile
            && let Ok(profile) = crate::local::profile(togle_session::Provider::Codex, id)
        {
            session.label = Some(format!("Codex · {}", profile.name));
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

fn directory() -> Result<PathBuf> {
    Ok(dev_home()?.join("codex-sessions"))
}
