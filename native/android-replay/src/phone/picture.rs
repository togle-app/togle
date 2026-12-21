use anyhow::{Result, ensure};
use eframe::egui;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use togle_native_reach::{DevicePicture, PictureFormat};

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
    pub request: Request,
    name: String,
    state: State,
    started: bool,
}

impl Viewer {
    pub fn new(host: String, task: String, name: String, picture: String) -> Self {
        Self {
            request: Request {
                host,
                task,
                picture,
                canceled: Arc::default(),
                generation: crate::foreground::generation(),
            },
            name,
            state: State::Loading,
            started: false,
        }
    }

    pub fn start(&mut self) -> Option<Request> {
        if std::mem::replace(&mut self.started, true) {
            return None;
        }
        Some(self.request.clone())
    }

    #[cfg(target_os = "android")]
    pub fn draft(
        ctx: &egui::Context,
        host: String,
        task: String,
        name: String,
        image: egui::ColorImage,
    ) -> Self {
        let mut viewer = Self::new(host, task, name, String::new());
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
