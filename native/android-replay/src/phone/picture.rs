//! One picture of a conversation, or of a reply that someone writes, over the
//! whole page.
use anyhow::{Result, ensure};
use eframe::egui;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use togle_native_reach::{DeviceChat, DevicePicture, PictureFormat};
use togle_native_terminal::ui::thread::{Loaded, PictureView, picture_page};

/// A larger one only opens on a press.
const SMALL_BYTES: usize = 1024 * 1024;
/// No screen shows more of one.
const SIDES: [u32; 2] = [2048; 2];
/// The edges of a small one on the sharpest screens.
const SMALL_SIDES: [u32; 2] = [768, 448];

/// A picture that its computer sent, ready to draw.
pub(super) struct Picked {
    pub image: egui::ColorImage,
    /// All of it, when `image` is only a small one.
    pub source: Option<DevicePicture>,
}

#[derive(Clone)]
pub(super) struct Request {
    pub host: String,
    pub task: String,
    pub picture: String,
    small: bool,
    canceled: Arc<AtomicBool>,
    generation: u32,
}

impl Request {
    fn new(host: String, task: String, picture: String) -> Self {
        Self {
            host,
            task,
            picture,
            small: false,
            canceled: Arc::default(),
            generation: crate::foreground::generation(),
        }
    }

    /// One that shows with its message.
    pub fn small(host: String, task: String, picture: String) -> Self {
        Self {
            small: true,
            ..Self::new(host, task, picture)
        }
    }

    pub fn is_small(&self) -> bool {
        self.small
    }

    /// The most bytes that this phone takes for it.
    pub fn most(&self) -> Option<usize> {
        self.small.then_some(SMALL_BYTES)
    }

    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.canceled, &other.canceled)
    }

    pub fn cancel(&self) {
        self.canceled.store(true, Ordering::Release);
    }

    pub fn read(&self, picture: DevicePicture) -> Result<Picked> {
        let most = if self.small { SMALL_SIDES } else { SIDES };
        Ok(Picked {
            image: decode(&picture, most)?,
            source: self.small.then_some(picture),
        })
    }

    pub fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire) || self.generation != crate::foreground::generation()
    }
}

enum State {
    Loading,
    Ready(egui::TextureHandle),
    Unavailable,
}

pub(super) struct Viewer {
    request: Request,
    conversation: Option<String>,
    draft: Option<Arc<()>>,
    name: String,
    state: State,
    started: bool,
}

impl Viewer {
    pub fn new(host: String, chat: &DeviceChat, name: String, picture: String) -> Self {
        Self {
            conversation: chat.conversation.clone(),
            draft: None,
            request: Request::new(host, chat.task.clone(), picture),
            name,
            state: State::Loading,
            started: false,
        }
    }

    /// The same task number can refer to a different thread after a host
    /// restore. Draft previews also belong to one exact picked file.
    pub fn offered(
        &self,
        host: Option<&str>,
        chat: Option<&DeviceChat>,
        earlier: Option<&DeviceChat>,
        drafts: Option<&super::attachment::Drafts>,
    ) -> bool {
        let Some(chat) = chat else { return false };
        let request = &self.request;
        if request.canceled()
            || host != Some(request.host.as_str())
            || chat.task != request.task
            || chat.conversation != self.conversation
        {
            return false;
        }
        if let Some(original) = &self.draft {
            return drafts
                .and_then(|store| store.get(&request.host, &chat.draft_key()))
                .is_some_and(|image| Arc::ptr_eq(&image.instance, original));
        }
        !request.picture.is_empty()
            && std::iter::once(chat).chain(earlier).any(|page| {
                page.task == request.task
                    && page.conversation == self.conversation
                    && page.activity.iter().any(|row| {
                        row.attachments
                            .iter()
                            .any(|attachment| attachment.picture.as_ref() == Some(&request.picture))
                    })
            })
    }

    pub fn start(&mut self) -> Option<Request> {
        if std::mem::replace(&mut self.started, true) {
            return None;
        }
        Some(self.request.clone())
    }

    pub fn draft(
        ctx: &egui::Context,
        host: String,
        chat: &DeviceChat,
        attachment: &super::attachment::Attachment,
        image: egui::ColorImage,
    ) -> Self {
        let mut viewer = Self::new(host, chat, attachment.name.clone(), String::new());
        viewer.draft = Some(attachment.instance.clone());
        viewer.started = true;
        viewer.state =
            State::Ready(ctx.load_texture("chat-image-draft", image, Default::default()));
        viewer
    }

    pub fn load(&mut self, ctx: &egui::Context, request: &Request, picture: Option<Picked>) {
        if self.request.is(request) && !request.canceled() {
            self.show_loaded(ctx, picture.map(|picture| picture.image));
        }
    }

    fn show_loaded(&mut self, ctx: &egui::Context, image: Option<egui::ColorImage>) {
        self.state = match image {
            Some(image) => {
                let texture = ctx.load_texture("paired-chat-image", image, Default::default());
                log::info!("Paired Chat image loaded");
                State::Ready(texture)
            }
            None => State::Unavailable,
        };
    }

    /// Names the picture that it still has to read.
    pub fn wants(&self) -> Option<&str> {
        (!self.started).then_some(self.request.picture.as_str())
    }

    /// This phone has the whole picture already.
    pub fn take(&mut self, ctx: &egui::Context, picture: &DevicePicture) {
        self.started = true;
        self.show_loaded(ctx, whole(picture).ok());
    }

    /// The request for this picture did not get through.
    pub fn failed(&mut self) {
        if self.started && matches!(self.state, State::Loading) {
            self.state = State::Unavailable;
        }
    }

    pub fn show(&self, ctx: &egui::Context) -> bool {
        let view = match &self.state {
            State::Loading => PictureView::Loading,
            State::Unavailable => PictureView::Unavailable,
            State::Ready(texture) => PictureView::Ready(Loaded {
                texture: texture.id(),
                size: texture.size(),
            }),
        };
        let id = egui::Id::new("paired-chat-image-viewer");
        picture_page(ctx, id, &self.name, view)
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.request.cancel();
    }
}

pub(super) fn whole(picture: &DevicePicture) -> Result<egui::ColorImage> {
    decode(picture, SIDES)
}

fn decode(picture: &DevicePicture, most: [u32; 2]) -> Result<egui::ColorImage> {
    let format = match picture.format {
        PictureFormat::Png => ImageFormat::Png,
        PictureFormat::Jpeg => ImageFormat::Jpeg,
    };
    let mut reader = ImageReader::with_format(Cursor::new(&picture.bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    ensure!(
        width > 0 && height > 0 && u64::from(width) * u64::from(height) <= 16 * 1024 * 1024,
        "This image is too large"
    );
    let image = DynamicImage::from_decoder(decoder)?;
    let pixels = if width > most[0] || height > most[1] {
        image.thumbnail(most[0], most[1]).into_rgba8()
    } else {
        image.into_rgba8()
    };
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        &pixels,
    ))
}

#[cfg(test)]
mod tests {
    use super::super::attachment::Drafts;
    use super::*;
    use serde_json::json;

    fn chat(tag: Option<&str>, picture: Option<&str>) -> DeviceChat {
        let activity = if let Some(id) = picture {
            json!([{"kind":"you","text":"","attachments":[{"name":"Photo.png","picture":id}]}])
        } else {
            json!([])
        };
        serde_json::from_value(json!({"task":"24","conversation":tag,"activity":activity})).unwrap()
    }

    #[test]
    fn a_preview_follows_the_exact_draft_even_if_a_different_file_has_the_same_name() {
        for tag in [None, Some("same-thread")] {
            let page = chat(tag, None);
            let store = || -> Drafts {
                serde_json::from_value(json!({
                "scope":["test","user","client"],
                "images":[{"host":"computer","task":page.draft_key(),"name":"Photo.png","data":"","pending":null}]
            })).unwrap()
            };
            let drafts = store();
            let original = drafts.get("computer", &page.draft_key()).unwrap();
            let mut view = Viewer::draft(
                &egui::Context::default(),
                "computer".into(),
                &page,
                original,
                egui::ColorImage::filled([1, 1], egui::Color32::WHITE),
            );
            assert!(view.start().is_none());
            let offered = |host, page, drafts| view.offered(Some(host), page, None, drafts);
            assert!(offered("computer", Some(&page), Some(&drafts)));
            assert!(!offered("other", Some(&page), Some(&drafts)));
            assert!(!offered("computer", Some(&page), None));
            let replacement = store();
            assert!(!offered("computer", Some(&page), Some(&replacement)));
            let other = chat(Some("new-thread"), None);
            assert!(!offered("computer", Some(&other), Some(&drafts)));
        }
    }

    #[test]
    fn an_earlier_picture_requires_its_original_active_conversation() {
        let active = chat(Some("same"), None);
        let prior = chat(Some("same"), Some("picture"));
        let changed = chat(Some("new"), Some("picture"));
        let viewer = Viewer::new("computer".into(), &active, "Photo".into(), "picture".into());
        let offered = |current, page| viewer.offered(Some("computer"), current, page, None);
        assert!(offered(Some(&active), Some(&prior)));
        assert!(!offered(Some(&active), Some(&changed)));
        assert!(!offered(Some(&changed), Some(&prior)));
        assert!(!offered(None, Some(&prior)));
    }
}
