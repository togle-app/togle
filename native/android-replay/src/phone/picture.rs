use anyhow::{Result, ensure};
use eframe::egui;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use togle_native_reach::{DeviceChat, DevicePicture, PictureFormat};

#[derive(Clone)]
pub(super) struct Request {
    pub host: String,
    pub task: String,
    pub picture: String,
    canceled: Arc<AtomicBool>,
    generation: u32,
}

impl Request {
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
            request: Request {
                host,
                task: chat.task.clone(),
                picture,
                canceled: Arc::default(),
                generation: crate::foreground::generation(),
            },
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

    pub fn load(
        &mut self,
        ctx: &egui::Context,
        request: &Request,
        image: Option<egui::ColorImage>,
    ) {
        if Arc::ptr_eq(&self.request.canceled, &request.canceled) && !request.canceled() {
            self.state = match image {
                Some(image) => {
                    let texture = ctx.load_texture("paired-chat-image", image, Default::default());
                    log::info!("Paired Chat image loaded");
                    State::Ready(texture)
                }
                None => State::Unavailable,
            };
        }
    }

    /// The request for this picture did not get through.
    pub fn failed(&mut self) {
        if self.started && matches!(self.state, State::Loading) {
            self.state = State::Unavailable;
        }
    }

    pub fn show(&self, ctx: &egui::Context) -> bool {
        let bounds = ctx.content_rect().size();
        let modal = egui::Modal::new(egui::Id::new("paired-chat-image-viewer")).show(ctx, |ui| {
            let width = (bounds.x - 40.0).clamp(100.0, 560.0);
            ui.set_width(width);
            let row_size = egui::vec2(width, ui.spacing().interact_size.y);
            let closed = ui
                .allocate_ui_with_layout(
                    row_size,
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        let closed = ui.button("Close image").clicked();
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(egui::RichText::new(&self.name).strong())
                                    .truncate(),
                            );
                        });
                        closed
                    },
                )
                .inner;
            ui.separator();
            match &self.state {
                State::Loading => {
                    ui.spinner();
                }
                State::Unavailable => {
                    ui.label("This image is unavailable.");
                }
                State::Ready(texture) => {
                    let original = texture.size_vec2();
                    let scale = (width / original.x).min((bounds.y * 0.72) / original.y);
                    ui.vertical_centered(|ui| {
                        ui.add(
                            egui::Image::from_texture(texture)
                                .fit_to_exact_size(original * scale)
                                .alt_text(&self.name),
                        );
                    });
                }
            }
            closed
        });
        modal.inner || modal.should_close()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.request.canceled.store(true, Ordering::Release);
    }
}

pub(super) fn decode(picture: DevicePicture) -> Result<egui::ColorImage> {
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
    let pixels = if width > 2048 || height > 2048 {
        image.thumbnail(2048, 2048).into_rgba8()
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
