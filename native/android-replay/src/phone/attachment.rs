use super::{
    ChatDraft,
    chat_draft::{Scope, same_group},
    services,
    vault::Record,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    io::Cursor,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use zeroize::Zeroizing;

#[cfg(target_os = "android")]
#[path = "attachment/android.rs"]
mod platform;
#[cfg(target_os = "ios")]
#[path = "attachment/ios.rs"]
mod platform;
pub(super) use platform::Picker as PlatformPicker;

const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENCODED_BYTES: usize = (MAX_IMAGE_BYTES * 4).div_ceil(3);
const MAX_DRAFTS: usize = 8;

type PickResult = Result<Option<(String, Zeroizing<Vec<u8>>)>>;

pub(super) struct Picker {
    pub host: String,
    pub task: String,
    pub scope: Scope,
    platform: PlatformPicker,
}

impl Picker {
    pub fn new(host: String, task: String, scope: Scope, platform: PlatformPicker) -> Self {
        Self {
            host,
            task,
            scope,
            platform,
        }
    }

    pub fn take(&self) -> Option<PickResult> {
        self.platform.take()
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Pending {
    pub id: String,
    #[serde(flatten)]
    pub draft: ChatDraft,
    pub acknowledged: bool,
}

#[derive(Clone)]
pub(super) struct Attempt {
    pub host: String,
    pub task: String,
    pub conversation: Option<String>,
    pub key: String,
    pub id: String,
    committing: Arc<AtomicBool>,
    canceled: Arc<AtomicBool>,
    generation: u32,
}

impl Attempt {
    pub fn new(host: String, chat: &togle_native_reach::DeviceChat, id: String) -> Self {
        Self {
            host,
            task: chat.task.clone(),
            conversation: chat.conversation.clone(),
            key: chat.draft_key(),
            id,
            committing: Arc::default(),
            canceled: Arc::default(),
            generation: crate::foreground::generation(),
        }
    }

    pub fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire) || self.generation != crate::foreground::generation()
    }

    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Release);
    }

    pub fn mark_committing(&self) {
        self.committing.store(true, Ordering::Release);
    }

    /// Its computer may have it already.
    pub fn is_committing(&self) -> bool {
        self.committing.load(Ordering::Acquire)
    }
}

pub(super) struct Submission {
    pub attempt: Attempt,
    pub draft: ChatDraft,
    pub name: String,
    pub bytes: Zeroizing<Vec<u8>>,
}

pub(super) enum Compose {
    Pick,
    Preview,
    Remove,
    Cancel,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Attachment {
    pub host: String,
    pub task: String,
    pub name: String,
    data: String,
    // Each picked file has a distinct in-memory identity, even when the
    // user picks a different photo under exactly the same display name.
    #[serde(skip)]
    pub instance: Arc<()>,
    pub pending: Option<Pending>,
}

impl Attachment {
    pub fn new(host: String, task: String, name: &str, data: &[u8]) -> Result<Self> {
        let format = image::guess_format(data)?;
        let extension = match format {
            image::ImageFormat::Png => ".png",
            image::ImageFormat::Jpeg => ".jpg",
            _ => anyhow::bail!("Choose a PNG or JPEG image"),
        };
        let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        let (width, height) = reader.into_dimensions()?;
        ensure!(
            width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 16 * 1024 * 1024,
            "Choose an image with up to 16 megapixels"
        );
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let mut stem: String = stem.chars().take(80).map(|ch| {
            if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                '_'
            } else { ch }
        }).collect();
        stem.truncate(stem.floor_char_boundary(80 - extension.len()));
        let stem = stem.trim_matches([' ', '.']);
        let name = format!(
            "{}{extension}",
            if stem.is_empty() { "Image" } else { stem }
        );
        Ok(Self {
            host,
            task,
            name,
            data: URL_SAFE_NO_PAD.encode(data),
            instance: Arc::new(()),
            pending: None,
        })
    }

    pub fn bytes(&self) -> Result<Zeroizing<Vec<u8>>> {
        let bytes = Zeroizing::new(URL_SAFE_NO_PAD.decode(&self.data)?);
        ensure!(
            (1..=MAX_IMAGE_BYTES).contains(&bytes.len()),
            "This image draft is unavailable"
        );
        Ok(bytes)
    }

    pub fn preview(&self) -> Result<egui::ColorImage> {
        let format = if self.name.ends_with(".png") {
            togle_native_reach::PictureFormat::Png
        } else {
            togle_native_reach::PictureFormat::Jpeg
        };
        let mut bytes = self.bytes()?;
        super::picture::whole(&togle_native_reach::DevicePicture {
            format,
            bytes: std::mem::take(&mut *bytes),
        })
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.data.zeroize();
    }
}

#[derive(Deserialize, Serialize)]
pub(super) struct Drafts {
    scope: Scope,
    images: Vec<Attachment>,
}

impl Drafts {
    pub fn restore(root: &Path, scope: &Scope) -> Result<Self> {
        let stored = services::vault(root)?
            .read(Record::PictureDrafts)?
            .map(|data| serde_json::from_str::<Self>(&data))
            .transpose()?;
        if let Some(mut saved) = stored.filter(|saved| same_group(&saved.scope, scope)) {
            saved.check_limits()?;
            if &saved.scope != scope {
                // Its computer says nothing to a new key about what the old
                // one sent, so that stays unconfirmed.
                let sent = saved.images.iter_mut().filter_map(|it| it.pending.as_mut());
                sent.for_each(|pending| pending.acknowledged = false);
                saved.scope.clone_from(scope);
            }
            return Ok(saved);
        }
        Ok(Self {
            scope: scope.clone(),
            images: Vec::new(),
        })
    }

    pub fn get(&self, host: &str, task: &str) -> Option<&Attachment> {
        self.index(host, task).map(|index| &self.images[index])
    }

    pub fn bind_legacy(&mut self, root: &Path, host: &str, task: &str, key: &str) -> Result<()> {
        if task != key
            && self.index(host, key).is_none()
            && let Some(index) = self.index(host, task)
        {
            self.images[index].task = key.to_owned();
            if let Err(error) = self.save(root) {
                self.images[index].task = task.to_owned();
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn set(&mut self, root: &Path, attachment: Attachment) -> Result<()> {
        ensure!(
            self.get(&attachment.host, &attachment.task)
                .is_none_or(|image| image.pending.is_none()),
            "Check delivery before replacing the image draft"
        );
        let previous = self
            .index(&attachment.host, &attachment.task)
            .map(|index| self.images.remove(index));
        self.images.push(attachment);
        if let Err(error) = self.save(root) {
            self.images.pop();
            self.images.extend(previous);
            return Err(error);
        }
        Ok(())
    }

    pub fn remove(&mut self, root: &Path, host: &str, task: &str) -> Result<()> {
        if let Some(index) = self.index(host, task) {
            let previous = self.images.remove(index);
            if let Err(error) = self.save(root) {
                self.images.insert(index, previous);
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn pending(
        &mut self,
        root: &Path,
        host: &str,
        task: &str,
        pending: Option<Pending>,
    ) -> Result<()> {
        let index = self.index(host, task).context("The image draft changed")?;
        let previous = std::mem::replace(&mut self.images[index].pending, pending);
        if let Err(error) = self.save(root) {
            self.images[index].pending = previous;
            return Err(error);
        }
        Ok(())
    }

    fn index(&self, host: &str, task: &str) -> Option<usize> {
        self.images
            .iter()
            .position(|image| image.host == host && image.task == task)
    }

    fn check_limits(&self) -> Result<()> {
        ensure!(
            self.images.len() <= MAX_DRAFTS
                && self
                    .images
                    .iter()
                    .map(|image| image.data.len())
                    .sum::<usize>()
                    <= MAX_ENCODED_BYTES,
            "Remove an image draft before adding more than 8 MB of images"
        );
        Ok(())
    }

    fn save(&self, root: &Path) -> Result<()> {
        self.check_limits()?;
        let data = Zeroizing::new(serde_json::to_string(self)?);
        services::vault(root)?.save(Record::PictureDrafts, &data)
    }
}
