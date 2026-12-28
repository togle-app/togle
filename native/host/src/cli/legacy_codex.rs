//! Convert an explicit, identity-checked Codex checkpoint into one PTY
//! journal. The original checkpoint and imported archive stay read-only.
use super::{
    Archive, Delivery, Journal, Process, Provider, Ready, ResumeRecord, Session, history,
    profile::Binding,
};
use crate::codex::{images, terminal::Verified};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

pub(crate) const CONTINUED_DIRECTORY: &str = "codex-terminal-resumes";

pub(super) fn path(root: &Path, id: u64) -> PathBuf {
    root.join(CONTINUED_DIRECTORY).join(format!("{id}.json"))
}

pub(crate) fn has_continued_codex(root: &Path, id: u64) -> Result<bool> {
    crate::save::exists(&path(root, id)).context("Could not check the Codex terminal record")
}

pub(crate) fn continued_codex(root: &Path, id: u64) -> Result<Option<Session>> {
    if !has_continued_codex(root, id)? {
        return Ok(None);
    }
    let record = history::archive(root, id)?;
    ensure!(
        record.session.agent_item()
            && record
                .session
                .cli
                .as_ref()
                .is_some_and(|profile| profile.provider == Provider::Codex)
            && record
                .resume
                .as_ref()
                .is_some_and(|resume| resume.original_header.is_some()),
        "The saved terminal record does not belong to this Codex conversation"
    );
    Ok(Some(record.session))
}

pub(crate) struct SavedCodex {
    archive: Archive,
    staged: Vec<tempfile::TempPath>,
}

impl SavedCodex {
    pub(crate) fn prepare(
        root: &Path,
        account: &crate::local::Account,
        saved: &Session,
        checked: Verified,
        binding: Binding,
    ) -> Result<Self> {
        let home = account.home.as_path();
        let (record, installed) = checked.into_terminal(root, account)?;
        let id = saved.id;
        ensure!(
            record.session.id == id
                && record.session.folder == saved.folder
                && record.session.imported == saved.imported
                && record.session.agent_item()
                && saved.codex_profile.as_deref() == Some(&binding.id)
                && binding.provider == Provider::Codex,
            "The saved Codex conversation changed"
        );
        let thread = record.thread.context("Missing Codex thread ID")?;
        let folder = saved.folder.canonicalize()?;
        let rollout = super::resume::unique_rollout(home, &thread, false)?;
        let original = super::resume::within(home, &rollout)?;
        ensure!(
            installed
                .as_ref()
                .is_none_or(|(file, _)| original.canonicalize().ok().as_ref() == Some(file)),
            "The installed Codex session changed"
        );
        let header = header(&original, &thread, &folder)?;
        let source = ResumeRecord {
            rollout: Some(rollout),
            original_header: Some(header.digest),
            ..ResumeRecord::new(thread, folder, binding)
        };
        let (messages, imported_images) = if saved.imported.is_some() {
            let archive = history::base_archive(root, id)?;
            ensure!(
                archive.session.imported == saved.imported
                    && archive.session.folder == saved.folder,
                "The imported conversation changed"
            );
            (archive.messages, archive.imported_images)
        } else {
            (Vec::new(), BTreeMap::new())
        };
        let mut archive = Archive {
            session: saved.clone(),
            binding: None,
            draft: record.draft,
            copied_messages: messages.len(),
            messages,
            progress: Default::default(),
            queue: record.unsent,
            delivered_replies: record.delivered_replies,
            context_usage: None,
            next: record.next_message,
            next_review: 0,
            resume: Some(source),
            empty_start: None,
            imported_images,
            native_images: BTreeMap::new(),
            legacy_loaded: true,
        };
        for pending in &mut archive.queue {
            pending.state = Delivery::Unconfirmed;
            archive.next = archive.next.max(pending.id);
        }
        let mut staged = Vec::new();
        for (key, original) in record.assets {
            ensure!(
                original.parent() == Some(root.join("attachments").as_path())
                    && original.symlink_metadata()?.is_file(),
                "The saved Codex attachment changed"
            );
            let image =
                images::stage(&root.join("attachments"), File::open(original)?)?.into_temp_path();
            let name = image
                .file_name()
                .and_then(|name| name.to_str())
                .context("Invalid image filename")?;
            archive.native_images.insert(key, name.into());
            staged.push(image);
        }
        for image in archive
            .draft
            .images
            .iter_mut()
            .chain(archive.queue.iter_mut().flat_map(|row| &mut row.images))
        {
            ensure!(
                archive.native_images.contains_key(&image.id),
                "Missing saved Codex attachment"
            );
            image.copied = false;
        }
        archive.load_codex_history(
            &original,
            installed.map_or(header.len, |(_, len)| len),
            header.paginated,
            record.delivered_images,
        )?;
        Ok(Self { archive, staged })
    }

    pub(crate) fn start(
        self,
        root: &Path,
        check: impl FnOnce(&Path, &togle_session::AgentProfile, &str) -> Result<()>,
    ) -> Result<(Process, Journal)> {
        let id = self.archive.session.id;
        ensure!(
            !has_continued_codex(root, id)?,
            "This conversation is already open"
        );
        let result = Ready::check(root, id, self.archive, check)?.start(root)?;
        for mut file in self.staged {
            file.disable_cleanup(true);
        }
        Ok(result)
    }
}

pub(super) struct Header {
    pub digest: String,
    len: u64,
    paginated: bool,
}

// Older desktop rollouts have a different source from a fresh CLI. Match
// their exact original header on every resume. Never widen fresh discovery.
pub(super) fn header(file: &Path, thread: &str, folder: &Path) -> Result<Header> {
    let input = File::open(file)?;
    let mut line = Vec::new();
    BufReader::new(input.take(1024 * 1024)).read_until(b'\n', &mut line)?;
    ensure!(
        line.last() == Some(&b'\n'),
        "Incomplete Codex session header"
    );
    let value: Value = serde_json::from_slice(&line)?;
    let meta = &value["payload"];
    ensure!(
        value["type"] == "session_meta"
            && meta["id"] == thread
            && (meta["session_id"].is_null() || meta["session_id"] == thread)
            && meta["forked_from_id"].is_null()
            && (meta["thread_source"].is_null() || meta["thread_source"] == "user")
            && matches!(meta["source"].as_str(), Some("cli" | "vscode" | "mcp"))
            && meta["cwd"]
                .as_str()
                .map(Path::new)
                .filter(|p| p.is_absolute())
                .and_then(|p| p.canonicalize().ok())
                .as_deref()
                == Some(folder),
        "This Codex rollout belongs to another project or thread"
    );
    Ok(Header {
        digest: format!("{:x}", Sha256::digest(&line)),
        len: line.len() as u64,
        paginated: meta["history_mode"] == "paginated",
    })
}
