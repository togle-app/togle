//! Only a user-selected, verified image is written to this profile-independent local cache.
#[cfg(feature = "reach-setup")]
use super::PairedReply;
use super::{Archive, Draft, Journal};
use crate::codex::{dev_home, images};
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use togle_session::ImageAttachment;
impl Journal {
    pub fn attach_image(&self, source: &Path, version: u64) -> Result<Draft> {
        let mut state = self.state.lock().unwrap();
        ensure!(!self.port.ended(), "This terminal session ended");
        ensure!(
            state.archive.draft.version == version,
            "The draft changed in another window"
        );
        let mut next = state.archive.clone();
        ensure!(
            next.draft.images.len() < 4,
            "Attach up to four images per message"
        );
        next.draft.version = version.checked_add(1).context("Draft version overflow")?;
        let (name, path) = images::copy(source)?;
        let result = (|| {
            let asset = path
                .file_name()
                .and_then(|name| name.to_str())
                .context("Invalid attachment filename")?;
            #[cfg(feature = "reach-setup")]
            images::read_shared(&path)?;
            let image = next.add_image(name, asset.to_owned())?;
            next.draft.images.push(image);
            state.replace(next)?;
            Ok(state.archive.draft.clone())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(path);
        }
        result
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn accepts_image(&self) -> bool {
        self.chat().queue.accepts
    }

    /// Sends now, or fails without typing anything.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn send_image(&self, text: String, name: String, bytes: &[u8]) -> Result<()> {
        self.with_asset(name, bytes, |asset| {
            self.send_from(text, None, None, None, Some(asset))
        })
    }

    /// A picture from another device. True if it waits for the agent.
    #[cfg(feature = "reach-setup")]
    pub(crate) fn reply_image(
        &self,
        text: String,
        quote: Option<togle_session::Quote>,
        origin: PairedReply,
        name: String,
        bytes: &[u8],
    ) -> Result<bool> {
        self.with_asset(name, bytes, |asset| {
            self.reply(text, quote, origin, Some(asset))
        })
    }

    #[cfg(feature = "reach-setup")]
    fn with_asset<T>(
        &self,
        name: String,
        bytes: &[u8],
        send: impl FnOnce((String, String)) -> Result<T>,
    ) -> Result<T> {
        images::validated_type(bytes)?;
        let asset = images::stage(&dev_home()?.join("attachments"), bytes)?;
        let filename = asset
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .context("Invalid attachment filename")?
            .to_owned();
        let (_, path) = asset.keep()?;
        let result = send((name, filename));
        if result.is_err() {
            // If committing a rollback failed, that record still owns the asset.
            let state = self.state.lock().unwrap();
            if !state
                .archive
                .native_images
                .values()
                .any(|name| path.ends_with(name))
            {
                let _ = std::fs::remove_file(path);
            }
        }
        result
    }

    #[cfg(feature = "reach-setup")]
    pub(crate) fn shared_picture_asset(&self, message: &str, image: u64) -> Option<PathBuf> {
        let state = self.state.lock().unwrap();
        let archive = &state.archive;
        archive.messages.iter().find(|row| {
            row.id == message
                && row.user
                && row
                    .images
                    .iter()
                    .any(|item| item.id == image && !item.copied)
        })?;
        archive.asset(image).ok()
    }
}

impl Archive {
    fn add_image_id(&self) -> Result<u64> {
        self.native_images
            .keys()
            .chain(self.imported_images.keys())
            .max()
            .copied()
            .unwrap_or_default()
            .checked_add(1)
            .context("Too many image attachments")
    }

    pub(super) fn add_image(&mut self, name: String, asset: String) -> Result<ImageAttachment> {
        let id = self.add_image_id()?;
        self.native_images.insert(id, asset);
        Ok(ImageAttachment {
            id,
            name,
            copied: false,
        })
    }

    pub(super) fn asset(&self, image: u64) -> Result<PathBuf> {
        let name = self
            .native_images
            .get(&image)
            .context("The image file is missing")?;
        ensure!(
            name.starts_with("image-")
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)),
            "Invalid attachment filename"
        );
        Ok(dev_home()?.join("attachments").join(name))
    }
}
