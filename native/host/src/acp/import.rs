use super::{Archive, archive};
use crate::codex::{has_imported_checkpoint, images};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use togle_session::{
    ChatMessage, Delivery, Draft, ImageAttachment, ImportedConversation, QueuedMessage, Session,
};

const MAX_COPY: u64 = 24 * 1024 * 1024;
const MAX_CHAT: usize = 720 * 1024;
const MAX_DRAFT_BYTES: usize = 16 * 1024 * 1024;
const IMAGE_DIRECTORY: &str = "imported-chat-images";
pub(crate) const IMPORTED_SESSION: u64 = 1 << 52;
pub(super) const DIRECTORY: &str = "imported-conversations";

#[derive(Deserialize)]
struct Copy {
    format: String,
    source: ImportedConversation,
    title: String,
    folder: PathBuf,
    #[serde(default)]
    draft: String,
    #[serde(default)]
    draft_images: Vec<PortableImage>,
    #[serde(default)]
    window_copy: bool,
    messages: Vec<ChatMessage>,
    #[serde(default)]
    unsent: Vec<QueuedMessage>,
}

#[derive(Deserialize)]
struct PortableImage {
    name: String,
    data: String,
}

#[derive(Serialize)]
pub struct Import {
    pub(crate) session: u64,
    pub(crate) source: ImportedConversation,
    messages: usize,
    unconfirmed: usize,
    draft_present: bool,
    draft_images: usize,
    already_imported: bool,
    applied: bool,
}

pub fn import_conversation(root: &Path, path: &Path, apply: bool) -> Result<Import> {
    ensure!(
        path.is_absolute(),
        "Choose an absolute path to a copied conversation"
    );
    let file = File::open(path).context("Could not open the copied conversation")?;
    let info = file.metadata()?;
    ensure!(
        info.is_file() && info.len() <= MAX_COPY,
        "The copied conversation is too large"
    );
    let mut copy: Copy = serde_json::from_reader(file.take(MAX_COPY))
        .context("Could not read the copied conversation")?;
    ensure!(
        copy.format == "togle-legacy-conversation-1" && copy.folder.is_absolute(),
        "Choose a compatible conversation export with its original project directory"
    );
    let (provider, profile, thread) = (
        copy.source.provider,
        &copy.source.profile,
        &copy.source.thread,
    );
    ensure!(
        [profile, thread]
            .iter()
            .all(|id| (1..=128).contains(&id.len())
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))),
        "The copy contains an invalid profile or thread ID"
    );
    let label = copy.title.trim();
    ensure!(
        (1..=160).contains(&label.chars().count())
            && !label.chars().any(char::is_control)
            && copy.draft.len() <= 12_000
            && copy.unsent.len() <= 16
            && copy.messages.len() <= 500,
        "The copied conversation exceeds the import limits"
    );
    let mut message_ids = BTreeSet::new();
    ensure!(
        copy.messages
            .iter()
            .all(|message| (1..=160).contains(&message.id.len())
                && message_ids.insert(&message.id)
                && message.images.is_empty()
                && message.text.len() <= 64_000),
        "The copy contains unsupported attachments or conversation entries"
    );
    let mut unsent_ids = BTreeSet::new();
    for message in &mut copy.unsent {
        ensure!(
            message.id > 0
                && message.id < IMPORTED_SESSION
                && unsent_ids.insert(message.id)
                && message.images.is_empty()
                && message.text.len() <= 12_000,
            "The copy contains an invalid queued message"
        );
        message.state = Delivery::Unconfirmed;
    }
    ensure!(
        copy.window_copy || copy.draft_images.is_empty(),
        "Choose an image copy exported with a Dev draft"
    );
    let draft_images = decode_images(copy.draft_images)?;
    let draft = Draft {
        text: copy.draft,
        images: draft_images
            .iter()
            .map(|(image, _)| image.clone())
            .collect(),
        ..Draft::default()
    };
    let hash = Sha256::digest(format!("{}\n{profile}\n{thread}", provider.key()).as_bytes());
    let id =
        IMPORTED_SESSION | (u64::from_le_bytes(hash[..8].try_into()?) & (IMPORTED_SESSION - 1));
    let folder = root.join(DIRECTORY);
    let destination = folder.join(format!("{id}.json"));
    let mut report = Import {
        session: id,
        source: copy.source.clone(),
        messages: copy.messages.len(),
        unconfirmed: copy.unsent.len(),
        draft_present: !draft.text.is_empty() || !draft.images.is_empty(),
        draft_images: draft.images.len(),
        already_imported: destination.try_exists()?,
        applied: false,
    };
    if report.already_imported {
        let mut existing = archive(root, id)?;
        ensure!(
            existing.session.imported.as_ref() == Some(&copy.source),
            "That conversation ID belongs to another import"
        );
        if copy.window_copy && (report.draft_present || report.unconfirmed != 0) {
            ensure!(
                existing.session.folder == copy.folder,
                "The window copy belongs to another project directory"
            );
            let same_text = existing.draft.text == draft.text
                && existing
                    .queue
                    .iter()
                    .map(receipt)
                    .eq(copy.unsent.iter().map(receipt));
            if same_text && same_images(root, &existing, &draft_images)? {
                return Ok(report);
            }
            ensure!(
                (same_text || existing.draft.text.is_empty() && existing.queue.is_empty())
                    && existing.draft.images.is_empty()
                    && existing.imported_images.is_empty()
                    && !has_imported_checkpoint(root, id)?,
                "This Native conversation already has saved state. Its draft and receipts were preserved."
            );
            existing.draft = draft;
            existing.next = copy
                .unsent
                .iter()
                .map(|row| row.id)
                .max()
                .unwrap_or_default();
            existing.queue = copy.unsent;
            store(root, &destination, existing, &draft_images, apply, true)?;
            report.applied = apply;
        }
        return Ok(report);
    }
    let session = Session {
        id,
        pid: 0,
        folder: copy.folder,
        parent: None,
        ended: true,
        codex_profile: None,
        label: Some(format!("{label} · {} · {profile}", provider.label())),
        sign_in: false,
        waiting: 0,
        working: false,
        background_job: None,
        can_resume: false,
        acp: false,
        imported: Some(copy.source),
    };
    let next = copy
        .unsent
        .iter()
        .map(|row| row.id)
        .max()
        .unwrap_or_default();
    let archive = Archive {
        session,
        draft,
        messages: copy.messages,
        queue: copy.unsent,
        next,
        resume: None,
        next_review: 0,
        imported_images: Default::default(),
    };
    store(root, &destination, archive, &draft_images, apply, false)?;
    report.applied = apply;
    Ok(report)
}

type DraftImage = (ImageAttachment, Vec<u8>);

fn decode_images(input: Vec<PortableImage>) -> Result<Vec<DraftImage>> {
    ensure!(
        input.len() <= 4,
        "A copied draft can contain up to four images"
    );
    let mut total = 0;
    input.into_iter().enumerate().map(|(index, image)| {
        ensure!(
            (1..=180).contains(&image.name.chars().count())
                && !image.name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                && !matches!(image.name.as_str(), "." | ".."),
            "The copy contains an invalid image name"
        );
        ensure!(image.data.len() <= (images::MAX_BYTES as usize).div_ceil(3) * 4, "A copied image exceeds 8 MB");
        let bytes = STANDARD.decode(image.data).context("The copied image is invalid")?;
        images::suffix(&bytes)?;
        total += bytes.len();
        ensure!(bytes.len() as u64 <= images::MAX_BYTES && total <= MAX_DRAFT_BYTES, "Copied draft images exceed the import limits");
        Ok((ImageAttachment { id: index as u64 + 1, name: image.name }, bytes))
    }).collect()
}

fn same_images(root: &Path, existing: &Archive, expected: &[DraftImage]) -> Result<bool> {
    if existing.imported_images.len() != expected.len()
        || existing.draft.images.len() != expected.len()
    {
        return Ok(false);
    }
    for ((image, bytes), saved) in expected.iter().zip(&existing.draft.images) {
        if image.id != saved.id || image.name != saved.name {
            return Ok(false);
        }
        let name = existing
            .imported_images
            .get(&image.id)
            .context("The copied draft image is missing")?;
        let mut actual = Vec::new();
        File::open(copied_image_path(root, name)?)?
            .take(images::MAX_BYTES + 1)
            .read_to_end(&mut actual)?;
        if &actual != bytes {
            return Ok(false);
        }
    }
    Ok(true)
}

fn store(
    root: &Path,
    path: &Path,
    mut archive: Archive,
    images: &[DraftImage],
    apply: bool,
    replace: bool,
) -> Result<()> {
    let mut assets = Vec::new();
    if apply {
        for (image, bytes) in images {
            let file = images::stage(&root.join(IMAGE_DIRECTORY), bytes.as_slice())?;
            let name = file
                .path()
                .file_name()
                .and_then(|name| name.to_str())
                .context("The copied image path is invalid")?;
            archive.imported_images.insert(image.id, name.to_owned());
            assets.push(file.into_temp_path());
        }
    }
    let bytes = serde_json::to_vec(&archive)?;
    ensure!(
        bytes.len() <= MAX_CHAT,
        "The copied Chat would exceed the supported window"
    );
    if apply {
        let folder = path
            .parent()
            .context("The imported conversation directory is invalid")?;
        fs::create_dir_all(folder)?;
        let mut staging = tempfile::NamedTempFile::new_in(folder)?;
        std::io::Write::write_all(&mut staging, &bytes)?;
        staging.as_file().sync_all()?;
        if replace {
            staging.persist(path)?;
        } else {
            staging
                .persist_noclobber(path)
                .context("The copied conversation changed during import")?;
        }
        for mut path in assets {
            path.disable_cleanup(true);
        }
    }
    Ok(())
}

pub(super) fn copied_image_path(root: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        name.starts_with("image-")
            && (name.ends_with(".png") || name.ends_with(".jpg"))
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte)),
        "The copied draft image path is invalid"
    );
    let path = root.join(IMAGE_DIRECTORY).join(name);
    let info = path
        .symlink_metadata()
        .context("The copied draft image is missing")?;
    ensure!(
        info.is_file() && info.len() <= images::MAX_BYTES,
        "The copied draft image is invalid"
    );
    Ok(path)
}

pub(crate) fn save_copied_image(
    root: &Path,
    session: u64,
    image: u64,
    destination: &Path,
) -> Result<()> {
    let folder = destination
        .parent()
        .filter(|path| path.is_absolute())
        .context("Choose an absolute image destination")?;
    let saved = archive(root, session)?;
    let name = saved
        .imported_images
        .get(&image)
        .context("This copied draft image is unavailable")?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    let count = std::io::copy(
        &mut File::open(copied_image_path(root, name)?)?.take(images::MAX_BYTES + 1),
        &mut file,
    )?;
    ensure!(
        count <= images::MAX_BYTES,
        "The copied draft image exceeds 8 MB"
    );
    file.as_file().sync_all()?;
    file.persist_noclobber(destination)
        .context("Choose a new filename to save the image")?;
    Ok(())
}

fn receipt(row: &QueuedMessage) -> (u64, &str, Option<togle_session::LegacyReceipt>) {
    (row.id, row.text.as_str(), row.legacy_receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";

    #[test]
    fn copied_chat_imports_once_with_its_draft_and_no_active_delivery() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let copy = folder.path().join("copied-conversation.json");
        let input = serde_json::json!({
            "format": "togle-legacy-conversation-1",
            "source": {"provider": "codex", "profile": "profile-1", "thread": "fixture-id"},
            "folder": folder.path(), "title": "Imported review", "draft": "Unsent draft",
            "messages": [{"id": "acknowledged", "user": true, "text": "Delivered message"}],
            "unsent": [{"id": 17, "state": "sending", "text": "Unknown delivery"}],
        });
        fs::write(&copy, serde_json::to_vec(&input)?)?;
        let preview = import_conversation(folder.path(), &copy, false)?;
        assert!(!preview.applied && !folder.path().join(DIRECTORY).exists());
        let first = import_conversation(folder.path(), &copy, true)?;
        assert!(first.applied && !first.already_imported);
        assert_eq!(preview.session, first.session);
        let listed = super::super::saved(folder.path())?;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, first.session);
        assert!(!folder.path().join("acp-conversations").exists());
        assert!(!listed[0].can_resume && listed[0].ended);
        let chat = super::super::saved_chat(folder.path(), first.session)?;
        assert_eq!(chat.messages[0].id, "acknowledged");
        assert_eq!(chat.draft.text, "Unsent draft");
        assert_eq!(chat.queued[0].state, Delivery::Unconfirmed);
        assert!(!chat.ready && chat.pending.is_empty());
        let again = import_conversation(folder.path(), &copy, true)?;
        assert!(!again.applied && again.already_imported);
        assert_eq!(again.session, first.session);
        Ok(())
    }

    #[test]
    fn a_window_copy_can_fill_an_archive_once_without_replacing_saved_work() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("chat.json");
        let mut input = serde_json::json!({
            "format": "togle-legacy-conversation-1",
            "source": {"provider": "codex", "profile": "profile-1", "thread": "window-copy"},
            "folder": root.path(), "title": "Legacy session",
            "messages": [{"id": "earlier", "user": true, "text": "Keep the transcript"}],
        });
        fs::write(&path, serde_json::to_vec(&input)?)?;
        let first = import_conversation(root.path(), &path, true)?;

        input["window_copy"] = true.into();
        input["draft"] = "Draft from Dev".into();
        input["draft_images"] =
            serde_json::json!([{"name": "Read before sending.png", "data": PNG}]);
        input["unsent"] = serde_json::json!([
            {"id": 2, "state": "queued", "legacy_receipt": "agent_queue", "text": "In the agent queue"},
            {"id": 3, "state": "sending", "legacy_receipt": "handed_to_agent", "text": "Waiting for evidence"},
        ]);
        let supplied = serde_json::to_vec(&input)?;
        fs::write(&path, &supplied)?;
        let preview = import_conversation(root.path(), &path, false)?;
        assert!(preview.already_imported && preview.draft_present && !preview.applied);
        assert_eq!(preview.draft_images, 1);
        assert!(!root.path().join(IMAGE_DIRECTORY).exists());
        assert!(
            super::super::saved_chat(root.path(), first.session)?
                .draft
                .text
                .is_empty()
        );

        let checkpoint = root
            .path()
            .join("codex-legacy-resumes")
            .join(format!("{}.json", first.session));
        fs::create_dir(checkpoint.parent().unwrap())?;
        // A promoted conversation has its own writer and state. The importer must never update it.
        fs::write(&checkpoint, "fixture for a promoted conversation")?;
        assert!(import_conversation(root.path(), &path, true).is_err());
        fs::remove_file(checkpoint)?;
        let restored = import_conversation(root.path(), &path, true)?;
        assert!(restored.already_imported && restored.applied);
        assert_eq!(restored.session, first.session);
        let chat = super::super::saved_chat(root.path(), first.session)?;
        assert_eq!(chat.messages[0].id, "earlier");
        assert_eq!(chat.draft.text, "Draft from Dev");
        assert!(chat.can_save_copied_images);
        assert_eq!(chat.draft.images[0].name, "Read before sending.png");
        let exported = root.path().join("saved-copy.png");
        save_copied_image(
            root.path(),
            first.session,
            chat.draft.images[0].id,
            &exported,
        )?;
        assert_eq!(fs::read(&exported)?, STANDARD.decode(PNG)?);
        assert!(
            save_copied_image(
                root.path(),
                first.session,
                chat.draft.images[0].id,
                &exported
            )
            .is_err()
        );
        assert!(
            chat.queued
                .iter()
                .all(|row| row.state == Delivery::Unconfirmed)
        );
        assert_eq!(
            chat.queued[0].legacy_receipt,
            Some(togle_session::LegacyReceipt::AgentQueue)
        );
        assert_eq!(
            chat.queued[1].legacy_receipt,
            Some(togle_session::LegacyReceipt::HandedToAgent)
        );
        assert!(!import_conversation(root.path(), &path, true)?.applied);
        assert_eq!(fs::read_dir(root.path().join(IMAGE_DIRECTORY))?.count(), 1);

        input["draft"] = "Another draft".into();
        fs::write(&path, serde_json::to_vec(&input)?)?;
        assert!(import_conversation(root.path(), &path, true).is_err());
        assert_eq!(
            super::super::saved_chat(root.path(), first.session)?
                .draft
                .text,
            "Draft from Dev"
        );
        Ok(())
    }
}
