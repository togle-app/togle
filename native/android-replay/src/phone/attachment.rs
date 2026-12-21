use super::vault::{Record, Vault};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use eframe::egui;
use jni::{
    JNIEnv, JavaVM,
    objects::{JByteArray, JClass, JObject, JString, JValue},
    sys::{jboolean, jlong},
};
use serde::{Deserialize, Serialize};
use std::{
    io::Cursor,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
};
use winit::platform::android::activity::AndroidApp;
use zeroize::Zeroizing;

const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ENCODED_BYTES: usize = (MAX_IMAGE_BYTES * 4).div_ceil(3);
const MAX_DRAFTS: usize = 8;

static NEXT_TICKET: AtomicI64 = AtomicI64::new(1);
static PICK: Mutex<Option<Pick>> = Mutex::new(None);

struct Pick {
    ticket: i64,
    result: Option<PickResult>,
}

type PickResult = Result<Option<(String, Zeroizing<Vec<u8>>)>>;

pub(super) struct Picker {
    pub host: String,
    pub task: String,
    ticket: i64,
}

impl Picker {
    pub fn open(android: &AndroidApp, host: String, task: String) -> Result<Self> {
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        *PICK.lock().unwrap() = Some(Pick {
            ticket,
            result: None,
        });
        let picker = Self { host, task, ticket };
        // AndroidApp owns the Activity global reference and process VM for the app lifetime.
        let vm = unsafe { JavaVM::from_raw(android.vm_as_ptr().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { JObject::from_raw(android.activity_as_ptr().cast()) };
        let opened = env.call_method(activity, "chooseChatImage", "(J)V", &[JValue::Long(ticket)]);
        if env.exception_check()? {
            env.exception_clear()?;
            anyhow::bail!("Could not open Android’s image picker");
        }
        opened?;
        Ok(picker)
    }

    pub fn take(&self) -> Option<PickResult> {
        let mut state = PICK.lock().unwrap();
        let picked = state.as_mut().filter(|entry| entry.ticket == self.ticket)?;
        picked.result.take()
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        let mut state = PICK.lock().unwrap();
        if state
            .as_ref()
            .is_some_and(|entry| entry.ticket == self.ticket)
        {
            *state = None;
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_togle_devhost_TogleActivity_pickedChatImage(
    mut env: JNIEnv<'_>,
    _: JClass<'_>,
    ticket: jlong,
    name: JString<'_>,
    bytes: JByteArray<'_>,
    failed: jboolean,
) {
    let mut state = PICK.lock().unwrap();
    let Some(entry) = state.as_mut().filter(|entry| entry.ticket == ticket) else {
        return;
    };
    entry.result = Some((|| {
        ensure!(failed == 0, "Choose a PNG or JPEG image up to 8 MB");
        if bytes.is_null() {
            return Ok(None);
        }
        let len = env.get_array_length(&bytes)? as usize;
        ensure!(
            (1..=MAX_IMAGE_BYTES).contains(&len),
            "Choose an image up to 8 MB"
        );
        let bytes = Zeroizing::new(env.convert_byte_array(bytes)?);
        let name = if name.is_null() {
            "Image".into()
        } else {
            env.get_string(&name)?.into()
        };
        Ok(Some((name, bytes)))
    })());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Pending {
    pub id: String,
    pub text: String,
    pub acknowledged: bool,
}

#[derive(Clone)]
pub(super) struct Attempt {
    pub host: String,
    pub task: String,
    pub id: String,
    pub committing: Arc<AtomicBool>,
    canceled: Arc<AtomicBool>,
    generation: u32,
}

impl Attempt {
    pub fn new(host: String, task: String, id: String) -> Self {
        Self {
            host,
            task,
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
}

pub(super) struct Submission {
    pub attempt: Attempt,
    pub text: String,
    pub name: String,
    pub bytes: Zeroizing<Vec<u8>>,
}

pub(super) enum Compose {
    Pick,
    Preview,
    Remove,
    Cancel,
    Send(String),
}

#[derive(Deserialize, Serialize)]
pub(super) struct Attachment {
    pub host: String,
    pub task: String,
    pub name: String,
    data: String,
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
        super::picture::decode(togle_native_reach::DevicePicture {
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
    scope: [String; 3],
    images: Vec<Attachment>,
}

impl Drafts {
    pub fn restore(root: &Path, scope: &[String; 3]) -> Result<Self> {
        let stored = Vault::new(root.into())
            .read(Record::PictureDrafts)?
            .map(|data| serde_json::from_str::<Self>(&data))
            .transpose()?;
        if let Some(saved) = stored.filter(|saved| &saved.scope == scope) {
            saved.check_limits()?;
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
        Vault::new(root.into()).save(Record::PictureDrafts, &data)
    }
}
