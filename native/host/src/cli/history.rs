//! Saved terminal work, including pre-terminal migration archives. Opening
//! history never launches an agent or an unrelated project shell.
use super::{prompt::Prompt, *};
use crate::damaged::Damage;
use std::io::BufReader;

pub(super) fn path(root: &Path, id: u64) -> PathBuf {
    let name = format!("{id}.json");
    if id >= import::IMPORTED_SESSION {
        return root.join(import::DIRECTORY).join(name);
    }
    let current = root.join(DIRECTORY).join(&name);
    // Discovered conversations always use the current directory. Their
    // caller already checks for a saved copy on each session-list refresh.
    if found::is(id) || crate::save::exists(&current).unwrap_or(false) {
        return current;
    }
    root.join(LEGACY_DIRECTORY).join(name)
}

pub(super) fn base_archive(root: &Path, id: u64) -> Result<Archive> {
    read_archive(&path(root, id), id)
}

pub(crate) fn last_change(root: &Path, id: u64) -> Option<std::time::SystemTime> {
    let file = if has_continued_codex(root, id).ok()? {
        legacy_codex::path(root, id)
    } else {
        path(root, id)
    };
    match fs::metadata(&file) {
        Ok(data) => data.modified().ok(),
        // A new record changed just now. The disk gets it in a moment.
        Err(_) => crate::save::exists(&file)
            .ok()?
            .then(std::time::SystemTime::now),
    }
}

#[cfg(feature = "reach-setup")]
pub(crate) fn paired_conversation_material(
    root: &Path,
    id: u64,
    active: Option<&Journal>,
) -> Result<Vec<u8>> {
    if has_continued_codex(root, id)? {
        // Existing device drafts retain the original conversation key.
        return crate::codex::paired_conversation_material(id);
    }
    fn material(record: &Archive) -> Result<Vec<u8>> {
        if let Some(binding) = &record.binding {
            return Ok(serde_json::to_vec(&(
                "terminal",
                record.session.id,
                binding,
            ))?);
        }
        let resume = record
            .resume
            .as_ref()
            .context("This conversation has no saved identity")?;
        Ok(serde_json::to_vec(&(
            resume.binding.provider,
            &resume.binding.id,
            &resume.thread,
        ))?)
    }
    if let Some(journal) = active {
        ensure!(journal.session.id == id, "The active terminal changed");
        return material(&journal.state.lock().unwrap().archive);
    }
    if let Some(record) = found::identity(root, id)? {
        return material(&record);
    }
    material(&base_archive(root, id)?)
}

impl Archive {
    pub(super) fn snapshot(&self) -> Chat {
        self.turn_snapshot(Prompt::Unknown)
    }
    pub(super) fn turn_snapshot(&self, status: Prompt) -> Chat {
        let working = status == Prompt::Working;
        // The queue shows what the agent still has to take in.
        let queued = if matches!(status, Prompt::Working | Prompt::Waiting) {
            self.progress.queued_cards(&self.messages)
        } else {
            Vec::new()
        };
        let recent = crate::chat_history::recent_visible(&self.messages, |row| {
            !(working && self.progress.tentative(&row.id)) && !queued.contains(&row.id.as_str())
        });
        let usage = self.progress.usage();
        Chat {
            progress: None,
            ready: false,
            working: false,
            disconnected: true,
            can_resume: self.session.can_resume,
            can_save_copied_images: !self.imported_images.is_empty(),
            messages: recent.messages,
            earlier: recent.earlier || self.progress.has_older(&self.messages),
            pending: Vec::new(),
            notice: (!self.session.can_resume || self.session.imported.is_some()).then(|| {
                if is_hermes_archive(&self.session) {
                    HERMES_ARCHIVE_NOTICE
                } else if self.session.imported.is_some() {
                    "Imported conversation. Unconfirmed messages are retained for review."
                } else {
                    "This session is saved."
                }
                .into()
            }),
            draft: self.draft.clone(),
            queued: self.queue.clone(),
            delivered_replies: self.delivered_replies.clone(),
            usage: Usage {
                context: usage.context.or_else(|| self.context_usage.clone()),
                ..usage
            },
            yolo: Default::default(),
            can_interrupt: false,
            queue: Default::default(),
            asks: None,
        }
    }
}

pub fn saved_chat(root: &Path, id: u64) -> Result<Chat> {
    if let Some(chat) = found::chat(root, id) {
        return chat;
    }
    Ok(archive(root, id)?.snapshot())
}

// A status refresh can save a whole conversation while the host also serves
// terminal input. The thread that writes turns the copy into JSON.
pub(super) fn persist(path: &Path, archive: &Archive) -> Result<()> {
    let archive = archive.clone();
    crate::save::file(path, move || Ok(serde_json::to_vec(&archive)?))
}

fn read_archive(path: &Path, id: u64) -> Result<Archive> {
    let archive: Archive = match crate::save::waiting(path) {
        Some(bytes) => serde_json::from_slice(&bytes?)?,
        // Opening earlier pages can read the same archive several times. Buffer
        // the file so the JSON decoder's byte iterator doesn't issue a read per byte.
        None => serde_json::from_reader(BufReader::new(fs::File::open(path)?))?,
    };
    ensure!(
        archive.session.id == id && archive.session.has_chat(),
        "This conversation record is invalid"
    );
    Ok(archive)
}

pub(super) fn archive(root: &Path, id: u64) -> Result<Archive> {
    if let Some(archive) = found::archive(root, id)? {
        return Ok(archive);
    }
    let mut archive = if has_continued_codex(root, id)? {
        let mut record = read_archive(&legacy_codex::path(root, id), id)?;
        if record.session.imported.is_some() {
            let old = base_archive(root, id)?;
            ensure!(
                record.session.imported == old.session.imported,
                "The imported conversation changed"
            );
            record.copied_messages = old.messages.len();
        }
        record
    } else {
        base_archive(root, id)?
    };
    if archive.copied_claude() {
        let copied_messages = archive.messages.len();
        let path = legacy_claude::checkpoint(root, id);
        if crate::save::exists(&path)? {
            let latest = read_archive(&path, id)?;
            ensure!(
                latest.session.imported == archive.session.imported,
                "This checkpoint belongs to another conversation"
            );
            archive = latest;
        }
        archive.copied_messages = copied_messages;
    }
    // Use the original launch time, before replacing it with the list time.
    if archive.empty_start.is_none() && archive.resume.is_none() {
        archive.empty_start = archive.legacy_start(root);
    }
    archive.session.ended = true;
    archive.session.pid = 0;
    archive.session.waiting = 0;
    archive.session.working = false;
    archive.session.updated_at = last_change(root, id)
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|duration| u64::try_from(duration.as_millis()).ok())
        .unwrap_or(archive.session.updated_at);
    archive.session.can_resume = archive.can_resume(Some(root));
    archive.session.queued_start = archive.session.can_resume && archive.queued_start();
    if archive.copied_claude() {
        archive.session.legacy_chat |= archive.session.can_resume;
    }
    for reply in &mut archive.queue {
        // A message that only waited was never typed. It can still go in.
        if reply.state != Delivery::Queued || reply.legacy_receipt.is_some() {
            reply.state = Delivery::Unconfirmed;
        }
    }
    Ok(archive)
}

/// Every file that a session can be read from.
pub(crate) fn records(root: &Path, id: u64) -> [PathBuf; 5] {
    let record = |folder: &str| root.join(folder).join(format!("{id}.json"));
    [
        legacy_codex::path(root, id),
        legacy_claude::checkpoint(root, id),
        record(DIRECTORY),
        record(LEGACY_DIRECTORY),
        record(import::DIRECTORY),
    ]
}

/// Every saved session, with the conversation of its agent. The host goes on
/// without one that it can't read.
pub fn saved(root: &Path, damage: &mut Damage) -> Result<Vec<(Session, Option<found::Thread>)>> {
    let folders = [DIRECTORY, LEGACY_DIRECTORY, import::DIRECTORY];
    saved_in(root, &folders, |id| {
        damage.read(&records(root, id), || archive(root, id))
    })
}

pub fn can_resume(root: &Path, id: u64) -> bool {
    archive(root, id).is_ok_and(|archive| archive.session.can_resume)
}

pub fn copied_sessions(root: &Path) -> Result<Vec<Session>> {
    let copied = saved_in(root, &[import::DIRECTORY], |id| archive(root, id).map(Some))?;
    Ok(copied.into_iter().map(|(session, _)| session).collect())
}

fn saved_in(
    root: &Path,
    directories: &[&str],
    mut read: impl FnMut(u64) -> Result<Option<Archive>>,
) -> Result<Vec<(Session, Option<found::Thread>)>> {
    let mut sessions = Vec::new();
    for &directory in directories {
        let files = match fs::read_dir(root.join(directory)) {
            Ok(files) => files,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        for file in files {
            let file = file?;
            let path = file.path();
            if file.file_type()?.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                && let Some(id) = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.parse().ok())
                && (id >= import::IMPORTED_SESSION) == (directory == import::DIRECTORY)
                && let Some(archive) = read(id)?
            {
                let thread = archive.thread();
                sessions.push((archive.session, thread));
            }
        }
    }
    Ok(sessions)
}

pub fn earlier_saved_chat(root: &Path, id: u64, before: &str) -> Result<togle_session::ChatPage> {
    archive(root, id)?.page_before(before)
}

/// The part before a card, when it has to come from the agent's own record.
pub(crate) fn older_saved(root: &Path, id: u64, before: &str) -> Option<Older> {
    archive(root, id).ok()?.older(before)
}

pub(crate) struct CopiedCodex {
    pub session: Session,
    pub draft: Draft,
    pub queue: Vec<QueuedMessage>,
    pub images: BTreeMap<u64, PathBuf>,
    pub next_image: u64,
}

pub(crate) fn copied_codex(root: &Path, id: u64) -> Result<CopiedCodex> {
    let saved = archive(root, id)?;
    ensure!(
        saved
            .session
            .imported
            .as_ref()
            .is_some_and(|source| { source.provider == togle_session::Provider::Codex }),
        "Choose an imported Codex conversation"
    );
    let images = saved
        .draft
        .images
        .iter()
        .chain(saved.queue.iter().flat_map(|message| &message.images))
        .map(|image| {
            let name = saved
                .imported_images
                .get(&image.id)
                .context("A copied draft or pending image is missing")?;
            Ok((image.id, import::copied_image_path(root, name)?))
        })
        .collect::<Result<_>>()?;
    Ok(CopiedCodex {
        session: saved.session,
        draft: saved.draft,
        queue: saved.queue,
        images,
        next_image: saved
            .imported_images
            .keys()
            .copied()
            .max()
            .unwrap_or_default(),
    })
}

pub(crate) fn copied_messages(root: &Path, id: u64) -> Result<Vec<ChatMessage>> {
    Ok(archive(root, id)?.messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_sees_a_conversation_before_the_disk_has_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir_all(root.path().join(DIRECTORY))?;
        let mut record: Archive = serde_json::from_value(serde_json::json!({
            "session":{"id":18,"pid":21,"folder":"test","cli":{"provider":"codex","name":"Test","id":"test"}},
            "draft":{"text":"Still typing","version":3},
            "messages":[],"queue":[],"next":0
        }))?;
        let file = root.path().join(DIRECTORY).join("18.json");
        persist(&file, &record)?;
        let scope = crate::save::Scope::open();
        for version in 4..9 {
            record.draft.version = version;
            persist(&file, &record)?;
            assert_eq!(base_archive(root.path(), 18)?.draft.version, version);
        }
        scope.wait()?;
        assert_eq!(base_archive(root.path(), 18)?.draft.version, 8);

        // A session that just began has no file yet. Whoever asks for its
        // conversation finds it all the same.
        record.session.id = 19;
        let scope = crate::save::Scope::open();
        persist(&root.path().join(DIRECTORY).join("19.json"), &record)?;
        assert_eq!(base_archive(root.path(), 19)?.draft.version, 8);
        assert!(last_change(root.path(), 19).is_some());
        scope.wait()
    }
}
