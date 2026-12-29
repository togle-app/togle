use super::{Archive, archive};
use crate::codex::{has_imported_checkpoint, images};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use togle_session::{
    ChatMessage, Delivery, Draft, ImageAttachment, ImportedConversation, QueuedMessage, Session,
};

const MAX_COPY: u64 = 48 * 1024 * 1024;
const MAX_CHAT: usize = 720 * 1024;
const MAX_IMAGE_BYTES: usize = 32 * 1024 * 1024;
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
    message_images: BTreeMap<String, Vec<PortableImage>>,
    #[serde(default)]
    unsent: Vec<QueuedMessage>,
    #[serde(default)]
    pending_images: BTreeMap<u64, Vec<PortableImage>>,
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
    message_images: usize,
    pending_images: usize,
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
        matches!(
            copy.format.as_str(),
            "togle-legacy-conversation-1" | "togle-legacy-conversation-2"
        ) && copy.folder.is_absolute(),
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
        copy.window_copy || (copy.draft_images.is_empty() && copy.pending_images.is_empty()),
        "Choose a window copy for draft and pending images"
    );
    ensure!(
        copy.message_images
            .keys()
            .all(|id| message_ids.contains(id))
            && copy.pending_images.keys().all(|id| unsent_ids.contains(id)),
        "A copied image belongs to a message missing from this Chat"
    );
    let images = CopyImages {
        draft: copy.draft_images.len(),
        history: copy.message_images.values().map(Vec::len).sum(),
        pending: copy.pending_images.values().map(Vec::len).sum(),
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
        draft_present: !copy.draft.is_empty() || images.draft != 0,
        draft_images: images.draft,
        message_images: images.history,
        pending_images: images.pending,
        already_imported: destination.try_exists()?,
        applied: false,
    };
    let mut saved = if report.already_imported {
        let existing = archive(root, id)?;
        ensure!(
            existing.session.imported.as_ref() == Some(&copy.source),
            "That conversation ID belongs to another import"
        );
        existing
    } else {
        new_archive(id, label, &copy)
    };
    let mut changed = !report.already_imported;
    if report.already_imported
        && (images.history != 0
            || copy.window_copy && (report.draft_present || report.unconfirmed != 0))
    {
        ensure!(
            saved.session.folder == copy.folder,
            "The copy belongs to another project directory"
        );
        if copy.window_copy && (report.draft_present || report.unconfirmed != 0) {
            changed |= fill_window(&mut saved, &mut copy)?;
        }
        if images.history != 0 {
            changed |= fill_picture_messages(&mut saved, &copy.messages, &copy.message_images)?;
        }
    }
    let added = attach_images(
        root,
        &mut saved,
        copy.draft_images,
        copy.message_images,
        copy.pending_images,
    )?;
    if changed || !added.is_empty() {
        ensure!(
            !report.already_imported
                || (!has_imported_checkpoint(root, id)?
                    && !super::legacy_claude::checkpoint(root, id).try_exists()?),
            "This Native conversation already has a resume record. Its saved state was preserved."
        );
        store(
            root,
            &destination,
            saved,
            &added,
            apply,
            report.already_imported,
        )?;
        report.applied = apply;
    }
    Ok(report)
}

struct CopyImages {
    draft: usize,
    history: usize,
    pending: usize,
}

fn new_archive(id: u64, title: &str, copy: &Copy) -> Archive {
    let source = &copy.source;
    let session = Session {
        id,
        pid: 0,
        folder: copy.folder.clone(),
        parent: None,
        ended: true,
        codex_profile: None,
        label: Some(format!(
            "{title} · {} · {}",
            source.provider.label(),
            source.profile
        )),
        sign_in: false,
        waiting: 0,
        commands_running: false,
        new_turn: None,
        agent_status: None,
        working: false,
        background_job: None,
        account_agent: false,
        queued_start: false,
        can_resume: false,
        legacy_chat: false,
        cli: None,
        updated_at: 0,
        imported: Some(source.clone()),
        outside: None,
        program: None,
    };
    let next = copy
        .unsent
        .iter()
        .map(|row| row.id)
        .max()
        .unwrap_or_default();
    Archive {
        session,
        binding: None,
        draft: Draft {
            text: copy.draft.clone(),
            ..Draft::default()
        },
        messages: copy.messages.clone(),
        progress: Default::default(),
        queue: copy.unsent.clone(),
        delivered_replies: Vec::new(),
        context_usage: None,
        next,
        resume: None,
        empty_start: None,
        next_review: 0,
        imported_images: Default::default(),
        native_images: Default::default(),
        legacy_loaded: false,
        copied_messages: copy.messages.len(),
    }
}

fn fill_window(saved: &mut Archive, copy: &mut Copy) -> Result<bool> {
    if saved.draft.text == copy.draft
        && saved
            .queue
            .iter()
            .map(receipt)
            .eq(copy.unsent.iter().map(receipt))
    {
        return Ok(false);
    }
    ensure!(
        saved.draft.text.is_empty()
            && saved.draft.quote.is_none()
            && saved.draft.images.is_empty()
            && saved.queue.is_empty(),
        "This Native conversation already has saved state. Its draft and receipts were preserved."
    );
    saved.draft.text = std::mem::take(&mut copy.draft);
    saved.queue = std::mem::take(&mut copy.unsent);
    saved.next = saved
        .queue
        .iter()
        .map(|row| row.id)
        .max()
        .unwrap_or_default();
    Ok(true)
}

fn fill_picture_messages(
    saved: &mut Archive,
    incoming: &[ChatMessage],
    pictures: &BTreeMap<String, Vec<PortableImage>>,
) -> Result<bool> {
    let existing: BTreeSet<_> = saved.messages.iter().map(|row| row.id.as_str()).collect();
    let missing = incoming
        .iter()
        .any(|row| pictures.contains_key(&row.id) && !existing.contains(row.id.as_str()));
    if !missing {
        return Ok(false);
    }
    ensure!(
        incoming
            .iter()
            .filter(|row| existing.contains(row.id.as_str()))
            .map(|row| &row.id)
            .eq(saved.messages.iter().map(|row| &row.id)),
        "The new transcript does not match the saved Chat order"
    );
    let mut old = std::mem::take(&mut saved.messages).into_iter().peekable();
    saved.messages = incoming
        .iter()
        .filter_map(|row| {
            if old.peek().is_some_and(|next| next.id == row.id) {
                old.next()
            } else if pictures.contains_key(&row.id) {
                Some(row.clone())
            } else {
                None
            }
        })
        .collect();
    Ok(true)
}

type PendingAsset = (u64, Vec<u8>);

struct ImageImport<'a> {
    root: &'a Path,
    stored: &'a BTreeMap<u64, String>,
    next: u64,
    total: usize,
    assets: Vec<PendingAsset>,
}

fn attach_images(
    root: &Path,
    saved: &mut Archive,
    draft: Vec<PortableImage>,
    mut messages: BTreeMap<String, Vec<PortableImage>>,
    mut pending: BTreeMap<u64, Vec<PortableImage>>,
) -> Result<Vec<PendingAsset>> {
    let mut import = ImageImport {
        root,
        stored: &saved.imported_images,
        next: saved
            .imported_images
            .keys()
            .copied()
            .max()
            .unwrap_or_default(),
        total: 0,
        assets: Vec::new(),
    };
    import.attach(&mut saved.draft.images, draft)?;
    for message in &mut saved.messages {
        if let Some(images) = messages.remove(&message.id) {
            import.attach(&mut message.images, images)?;
        }
    }
    for message in &mut saved.queue {
        if let Some(images) = pending.remove(&message.id) {
            import.attach(&mut message.images, images)?;
        }
    }
    ensure!(
        messages.is_empty() && pending.is_empty(),
        "A copied image belongs to a missing message"
    );
    Ok(import.assets)
}

impl ImageImport<'_> {
    fn attach(
        &mut self,
        existing: &mut Vec<ImageAttachment>,
        input: Vec<PortableImage>,
    ) -> Result<()> {
        if input.is_empty() {
            return Ok(());
        }
        ensure!(
            input.len() <= 4 && input.len() >= existing.len(),
            "The copied Chat contains too many images or conflicts with its saved images"
        );
        let mut previous = existing
            .iter()
            .map(|image| {
                let name = self
                    .stored
                    .get(&image.id)
                    .context("The copied image is missing")?;
                let mut bytes = Vec::new();
                File::open(copied_image_path(self.root, name)?)?
                    .take(images::MAX_BYTES + 1)
                    .read_to_end(&mut bytes)?;
                Ok((image, bytes))
            })
            .collect::<Result<Vec<_>>>()?;
        let before = self.assets.len();
        let mut next = Vec::with_capacity(input.len());
        for image in input {
            ensure!(
            (1..=180).contains(&image.name.chars().count())
                && !image.name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
                && !matches!(image.name.as_str(), "." | ".."),
            "The copy contains an invalid image name"
        );
            ensure!(
                image.data.len() <= (images::MAX_BYTES as usize).div_ceil(3) * 4,
                "A copied image exceeds 8 MB"
            );
            let bytes = STANDARD
                .decode(image.data)
                .context("The copied image is invalid")?;
            images::suffix(&bytes)?;
            self.total += bytes.len();
            ensure!(
                bytes.len() as u64 <= images::MAX_BYTES && self.total <= MAX_IMAGE_BYTES,
                "Copied images exceed the import limits"
            );
            if let Some(index) = previous
                .iter()
                .position(|(old, actual)| old.name == image.name && actual == &bytes)
            {
                next.push(previous.remove(index).0.clone());
            } else {
                self.next = self.next.checked_add(1).context("Too many copied images")?;
                next.push(ImageAttachment {
                    id: self.next,
                    name: image.name,
                    copied: true,
                });
                self.assets.push((self.next, bytes));
            }
        }
        ensure!(
            previous.is_empty(),
            "This Native message already has a different saved image"
        );
        if self.assets.len() != before {
            *existing = next;
        }
        Ok(())
    }
}

fn store(
    root: &Path,
    path: &Path,
    mut archive: Archive,
    images: &[PendingAsset],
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
            archive.imported_images.insert(*image, name.to_owned());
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
    fn history_and_pending_images_attach_to_their_original_messages() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("chat.json");
        let row = serde_json::json!({"id": "caption", "user": true, "text": "See the screenshot"});
        let mut copy = serde_json::json!({
            "format": "togle-legacy-conversation-1",
            "source": {"provider": "claude", "profile": "claude", "thread": "with-images"},
            "folder": root.path(), "title": "Review screenshots", "messages": [row.clone()]
        });
        fs::write(&path, serde_json::to_vec(&copy)?)?;
        let id = import_conversation(root.path(), &path, true)?.session;
        copy["format"] = "togle-legacy-conversation-2".into();
        copy["messages"] = serde_json::json!([{"id":"only-image","user":true,"text":""}, row]);
        copy["window_copy"] = true.into();
        copy["unsent"] = serde_json::json!([{"id":1,"text":"Pending","state":"sending","legacy_receipt":"agent_queue"}]);
        copy["message_images"] =
            serde_json::json!({"only-image":[{"name":"First.png","data":PNG}]});
        copy["pending_images"] = serde_json::json!({"1":[{"name":"Pending.png","data":PNG}]});
        fs::write(&path, serde_json::to_vec(&copy)?)?;
        let preview = import_conversation(root.path(), &path, false)?;
        assert!(!preview.applied && preview.message_images == 1 && preview.pending_images == 1);
        assert!(!root.path().join(IMAGE_DIRECTORY).exists());
        assert!(import_conversation(root.path(), &path, true)?.applied);
        assert!(!import_conversation(root.path(), &path, true)?.applied);
        let saved = super::super::saved_chat(root.path(), id)?;
        assert_eq!(saved.messages[0].id, "only-image");
        assert_eq!(saved.messages[0].images[0].name, "First.png");
        assert_eq!(saved.messages[1].id, "caption");
        assert!(saved.messages[1].images.is_empty());
        assert_eq!(saved.queued[0].state, Delivery::Unconfirmed);
        assert_eq!(saved.queued[0].images[0].name, "Pending.png");
        assert_ne!(saved.messages[0].images[0].id, saved.queued[0].images[0].id);
        assert!(saved.messages[0].images[0].copied && saved.queued[0].images[0].copied);
        let output = root.path().join("review.png");
        save_copied_image(root.path(), id, saved.queued[0].images[0].id, &output)?;
        assert_eq!(fs::read(output)?, STANDARD.decode(PNG)?);
        assert_eq!(fs::read_dir(root.path().join(IMAGE_DIRECTORY))?.count(), 2);

        let original_id = saved.messages[0].images[0].id;
        copy["message_images"]["only-image"] = serde_json::json!([
            {"name":"Recovered later.png","data":PNG}, {"name":"First.png","data":PNG}
        ]);
        fs::write(&path, serde_json::to_vec(&copy)?)?;
        assert!(import_conversation(root.path(), &path, true)?.applied);
        let enriched = super::super::saved_chat(root.path(), id)?;
        assert_eq!(enriched.messages[0].images[1].id, original_id);
        assert_eq!(fs::read_dir(root.path().join(IMAGE_DIRECTORY))?.count(), 3);

        copy["pending_images"] = serde_json::json!({"4":[{"name":"Foreign.png","data":PNG}]});
        fs::write(&path, serde_json::to_vec(&copy)?)?;
        assert!(import_conversation(root.path(), &path, true).is_err());
        assert_eq!(fs::read_dir(root.path().join(IMAGE_DIRECTORY))?.count(), 3);
        Ok(())
    }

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
        let listed = super::super::copied_sessions(folder.path())?;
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
    fn copied_hermes_chat_remains_available_without_an_account_binding() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("hermes.json");
        let input = serde_json::json!({
            "format": "togle-legacy-conversation-1",
            "source": {"provider": "hermes", "profile": "hermes", "thread": "terminal-origin"},
            "folder": root.path(), "title": "Hermes terminal archive", "draft": "Save this draft",
            "messages": [{"id": "earlier", "user": true, "text": "Keep this message"}],
            "unsent": [{"id": 1, "state": "sending", "text": "Check delivery"}],
        });
        fs::write(&path, serde_json::to_vec(&input)?)?;
        let imported = import_conversation(root.path(), &path, true)?;
        let chat = super::super::saved_chat(root.path(), imported.session)?;
        assert!(!chat.can_resume && !chat.ready);
        assert_eq!(
            chat.notice.as_deref(),
            Some(super::super::HERMES_ARCHIVE_NOTICE)
        );
        let result =
            super::super::Journal::resume(root.path(), imported.session, Vec::new(), |_, _, _| {
                panic!("A Hermes archive must not open an agent profile")
            });
        assert_eq!(
            result
                .err()
                .context("The Hermes archive was resumed")?
                .to_string(),
            super::super::HERMES_ARCHIVE_NOTICE
        );
        let saved = super::super::saved_chat(root.path(), imported.session)?;
        assert_eq!(saved.messages[0].id, "earlier");
        assert_eq!(saved.draft.text, "Save this draft");
        assert_eq!(saved.queued[0].state, Delivery::Unconfirmed);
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
