//! Local transcript pictures. Resolve a single visible attachment at a time.
//! No file paths or raw transcript data are needed by the window.
use super::{FileAction, FileTag, ImageAttachment, Pressed, file_tags, save};
use eframe::egui::{
    self, Align, ColorImage, Context, Id, Layout, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, vec2,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use togle_native_host::Client;
use togle_native_terminal::{
    theme::palette,
    ui::thread::{Loaded, PictureView, picture_page},
};

#[cfg(test)]
mod tests;

// Each small texture is at most 416 × 272 px. Keep just one enlarged view.
const SMALL: usize = 24;
/// The width of a small picture where nothing limits it, and the room between
/// two of them.
const WIDE: f32 = 192.;
const GAP: f32 = 8.;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    message: String,
    image: u64,
    large: bool,
}

#[derive(Default)]
pub(in crate::chat) struct Pictures {
    endpoint: PathBuf,
    generation: u64,
    session: u64,
    cache: VecDeque<(Key, Option<TextureHandle>)>,
    pending: Option<(Key, Receiver<Option<ColorImage>>)>,
    wanted: Option<Key>,
    open: Option<(Key, String)>,
    found_open: bool,
    visible: usize,
}

impl Pictures {
    pub(in crate::chat) fn begin(
        &mut self,
        ctx: &Context,
        endpoint: &Path,
        generation: u64,
        session: u64,
    ) {
        if self.endpoint != endpoint || self.generation != generation || self.session != session {
            // Drop the receiver as well as earlier textures, even if the
            // next conversation happens to reuse an image or message ID.
            *self = Self {
                endpoint: endpoint.into(),
                generation,
                session,
                ..Self::default()
            };
        }
        self.wanted = None;
        self.found_open = false;
        self.visible = 0;
        if let Some((key, receiver)) = self.pending.take() {
            match receiver.try_recv() {
                Ok(image) => self.remember(ctx, key, image),
                Err(TryRecvError::Empty) => self.pending = Some((key, receiver)),
                Err(TryRecvError::Disconnected) => self.remember(ctx, key, None),
            }
        }
    }

    fn remember(&mut self, ctx: &Context, key: Key, image: Option<ColorImage>) {
        if key.large {
            if self.open.as_ref().is_none_or(|(open, _)| open != &key) {
                return;
            }
            self.cache.retain(|(other, _)| !other.large);
        }
        let texture =
            image.map(|data| ctx.load_texture("Chat image", data, TextureOptions::LINEAR));
        self.cache.push_back((key, texture));
        let limit = SMALL + usize::from(self.cache.iter().any(|(item, _)| item.large));
        if self.cache.len() > limit {
            self.cache.pop_front();
        }
    }

    fn lookup(&mut self, key: &Key) -> PictureView {
        if let Some(index) = self.cache.iter().position(|(other, _)| other == key) {
            let entry = self.cache.remove(index).unwrap();
            let view = match &entry.1 {
                Some(texture) => PictureView::Ready(Loaded {
                    texture: texture.id(),
                    size: texture.size(),
                }),
                None => PictureView::Unavailable,
            };
            self.cache.push_back(entry);
            return view;
        }
        if self.pending.is_none() && self.wanted.is_none() {
            self.wanted = Some(key.clone());
        }
        PictureView::Loading
    }

    /// How wide the pictures of a message are side by side.
    pub(in crate::chat) fn width(images: &[ImageAttachment]) -> f32 {
        let count = images.len() as f32;
        (count * WIDE + (count - 1.) * GAP).max(0.)
    }

    pub(in crate::chat) fn show(
        &mut self,
        ui: &mut Ui,
        message: &str,
        images: &[ImageAttachment],
        pressed: &mut Pressed,
    ) {
        if images.is_empty() {
            return;
        }
        if let Some((key, _)) = &self.open
            && key.message == message
            && images.iter().any(|file| file.id == key.image)
        {
            self.found_open = true;
        }
        let width = ui.available_width().clamp(1., WIDE);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
            for image in images {
                // Reserve the same rectangle before, during and after loading.
                let size = vec2(width, 116. + if image.copied { 32. } else { 0. });
                let (place, response) = ui.allocate_exact_size(size, Sense::hover());
                if !ui.is_rect_visible(place) || ui.is_sizing_pass() {
                    continue;
                }
                self.visible += 1;
                let key = Key {
                    message: message.into(),
                    image: image.id,
                    large: false,
                };
                let view = if self.visible <= SMALL {
                    self.lookup(&key)
                } else {
                    // Extremely large viewports must not evict and re-request
                    // the same visible thumbnails forever.
                    PictureView::Unavailable
                };
                let rect = Rect::from_min_size(place.min, vec2(width, 116.));
                let id = response.id.with("image");
                if preview(ui, rect, id, image, view) {
                    self.open = Some((Key { large: true, ..key }, image.name.clone()));
                    self.found_open = true;
                }
                if image.copied || view == PictureView::Unavailable {
                    let mut tag = place;
                    tag.min.y += if image.copied { 120. } else { 44. };
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .max_rect(tag)
                            .id_salt(id)
                            .layout(Layout::left_to_right(Align::Min)),
                    );
                    let file = FileTag {
                        name: &image.name,
                        copy: image.copied,
                    };
                    let pressed_here = file_tags(&mut child, false, [file]);
                    if let Some((_, FileAction::Save)) = pressed_here {
                        save(image, self.session, pressed);
                    }
                }
            }
        });
    }

    pub(in crate::chat) fn finish(&mut self, ctx: &Context, id: Id) {
        if !self.found_open && self.open.is_some() {
            self.open = None;
            self.cache.retain(|(key, _)| !key.large);
        }
        if let Some((key, name)) = self.open.take() {
            // A click takes precedence over other thumbnails in the background.
            self.wanted = None;
            let view = self.lookup(&key);
            if picture_page(ctx, id.with("picture"), &name, view) {
                self.wanted = None;
                self.cache.retain(|(key, _)| !key.large);
                ctx.request_repaint();
            } else {
                self.open = Some((key, name));
            }
        }
        if let Some(key) = self.wanted.take() {
            self.fetch(ctx, key);
        }
    }

    fn fetch(&mut self, ctx: &Context, key: Key) {
        let (sender, receiver) = mpsc::channel();
        self.pending = Some((key.clone(), receiver));
        let (endpoint, session) = (self.endpoint.clone(), self.session);
        let wake = ctx.clone();
        let result = std::thread::Builder::new()
            .name("togle-picture".into())
            .spawn(move || {
                let pixels = Client::connect(&endpoint)
                    .and_then(|mut client| {
                        client.chat_picture(session, key.message, key.image, key.large)
                    })
                    .ok()
                    .map(|(size, bytes)| ColorImage::from_rgba_unmultiplied(size, &bytes));
                if sender.send(pixels).is_ok() {
                    wake.request_repaint();
                }
            });
        if result.is_err() {
            // The disconnected receiver supplies the ordinary file fallback.
            ctx.request_repaint();
        }
    }
}

fn preview(ui: &Ui, rect: Rect, id: Id, image: &ImageAttachment, view: PictureView) -> bool {
    let colors = palette(ui.visuals());
    ui.painter().rect_filled(rect, 8, colors.surface);
    let mut edge = colors.line;
    let mut clicked = false;
    match view {
        PictureView::Ready(loaded) => {
            let source = vec2(loaded.size[0] as f32, loaded.size[1] as f32);
            let scale = (rect.shrink(2.).size() / source).min_elem().clamp(0., 1.);
            let fit = Rect::from_center_size(rect.center(), source * scale);
            egui::Image::new((loaded.texture, fit.size()))
                .corner_radius(6)
                .paint_at(ui, fit);
            let response = ui.interact(rect, id, Sense::click());
            let label = format!("View {}", image.name);
            response
                .widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &label));
            if response.hovered() || response.has_focus() {
                edge = colors.accent;
            }
            clicked = response
                .on_hover_text(label)
                .on_hover_cursor(egui::CursorIcon::ZoomIn)
                .clicked();
        }
        PictureView::Loading => {
            let spot = Rect::from_center_size(rect.center(), Vec2::splat(20.));
            egui::Spinner::new().color(colors.accent).paint_at(ui, spot);
        }
        PictureView::Unavailable if image.copied => {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Preview unavailable",
                egui::FontId::proportional(12.),
                colors.muted,
            );
        }
        PictureView::Unavailable => {}
    }
    ui.painter()
        .rect_stroke(rect, 8, Stroke::new(1_f32, edge), StrokeKind::Inside);
    clicked
}
