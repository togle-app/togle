//! Togle: what a window needs to go on after its graphics device is gone. A driver that restarts,
//! an update of it or a computer that wakes up can take the device away at any time.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use ahash::HashMap;
use egui::{ColorImage, ImageData, TextureId, TextureOptions, TexturesDelta, epaint};
use egui_wgpu::{RenderState, wgpu};

/// A driver that restarts isn't ready at once.
const PAUSE: Duration = Duration::from_millis(500);

/// So long the window waits for it.
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Graphics {
    /// wgpu sets it. Each device has its own, so late news of an old one doesn't count for the
    /// new one.
    lost: Arc<AtomicBool>,

    /// The device before was a graphics card, not the processor.
    card: bool,

    /// egui hands out each image only once, so they stay here for the next device.
    images: HashMap<TextureId, (Arc<ColorImage>, TextureOptions)>,

    /// From the loss until a frame went well again.
    outage: Option<Outage>,
}

impl Graphics {
    /// Takes note when this device is lost.
    pub fn watch(&mut self, state: &RenderState) {
        self.lost = Arc::default();
        self.card = !on_processor(state);
        let lost = Arc::clone(&self.lost);
        state.device.set_device_lost_callback(move |_, _| {
            lost.store(true, Ordering::Release);
        });
    }

    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// The processor draws now, and a graphics card did before. The card may only need a moment.
    pub fn is_poorer(&self, state: &RenderState) -> bool {
        self.card && on_processor(state)
    }

    pub fn outage(&mut self) -> &mut Outage {
        self.outage
            .get_or_insert_with(|| Outage::new(Instant::now()))
    }

    /// A frame went well.
    pub fn went_well(&mut self) {
        self.outage = None;
    }

    /// Remembers what the app's textures look like after this change. egui keeps the letters
    /// itself.
    pub fn keep(&mut self, delta: &TexturesDelta) {
        for (id, change) in &delta.set {
            if *id == TextureId::default() {
                continue;
            }
            let ImageData::Color(image) = &change.image;
            if let Some(pos) = change.pos {
                if let Some((whole, options)) = self.images.get_mut(id) {
                    put(Arc::make_mut(whole), image, pos);
                    *options = change.options;
                }
            } else {
                self.images.insert(*id, (Arc::clone(image), change.options));
            }
        }
        for id in &delta.free {
            self.images.remove(id);
        }
    }

    /// Gives a new device the letters and every image that it needs.
    pub fn send_images(&self, ctx: &egui::Context, state: &RenderState) {
        // The very same atlas, because the app can hold texts that are already laid out.
        let letters = (ctx.cumulative_pass_nr() > 0).then(|| {
            let options = epaint::TextureAtlas::texture_options();
            let image = Arc::new(ctx.fonts(|fonts| fonts.image()));
            (TextureId::default(), (image, options))
        });
        let images = self.images.iter().map(|(id, image)| (*id, image.clone()));
        let most = state.device.limits().max_texture_dimension_2d as usize;
        let mut renderer = state.renderer.write();
        for (id, (image, options)) in letters.into_iter().chain(images) {
            // egui makes a smaller atlas for a device with a lower limit.
            if image.width().max(image.height()) <= most {
                let whole = epaint::ImageDelta::full(image, options);
                renderer.update_texture(&state.device, &state.queue, id, &whole);
            }
        }
        state.queue.submit([]);
    }
}

fn on_processor(state: &RenderState) -> bool {
    state.adapter.get_info().device_type == wgpu::DeviceType::Cpu
}

fn put(whole: &mut ColorImage, part: &ColorImage, [left, top]: [usize; 2]) {
    let [width, height] = part.size;
    let [wide, high] = whole.size;
    if width == 0 || left + width > wide || top + height > high {
        return;
    }
    let rows = whole.pixels.chunks_exact_mut(wide).skip(top);
    for (row, new) in rows.zip(part.pixels.chunks_exact(width)) {
        row[left..left + width].copy_from_slice(new);
    }
}

/// When to try again to get a device.
pub struct Outage {
    since: Instant,
    next: Instant,
}

impl Outage {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            next: now,
        }
    }

    /// The time of the next attempt while it is too early for one. Otherwise an attempt begins.
    pub fn wait(&mut self, now: Instant) -> Option<Instant> {
        if now < self.next {
            return Some(self.next);
        }
        self.next = now + PAUSE;
        None
    }

    pub fn next(&self) -> Instant {
        self.next
    }

    pub fn is_too_long(&self, now: Instant) -> bool {
        now.duration_since(self.since) >= PATIENCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    #[test]
    fn an_image_keeps_what_changed_in_it_until_it_is_freed() {
        let id = TextureId::Managed(7);
        let options = TextureOptions::NEAREST;
        let whole = ColorImage::filled([3, 2], Color32::RED);
        let part = ColorImage::filled([2, 1], Color32::GREEN);
        let set = |change| TexturesDelta {
            set: vec![change],
            free: Vec::new(),
        };
        let mut graphics = Graphics::default();
        graphics.keep(&set((id, epaint::ImageDelta::full(whole.clone(), options))));
        graphics.keep(&set((
            id,
            epaint::ImageDelta::partial([1, 1], part.clone(), options),
        )));
        let (red, green) = (Color32::RED, Color32::GREEN);
        let kept = &graphics.images[&id].0;
        assert_eq!(kept.pixels, [red, red, red, red, green, green]);

        // A part that lies outside changes nothing, and egui keeps the letters.
        graphics.keep(&set((
            id,
            epaint::ImageDelta::partial([2, 1], part, options),
        )));
        graphics.keep(&set((
            TextureId::default(),
            epaint::ImageDelta::full(whole, options),
        )));
        assert_eq!(graphics.images[&id].0.pixels[3..], [red, green, green]);
        assert_eq!(graphics.images.len(), 1);

        graphics.keep(&TexturesDelta {
            set: Vec::new(),
            free: vec![id],
        });
        assert!(graphics.images.is_empty());
    }

    #[test]
    fn a_device_is_asked_for_twice_a_second_and_for_half_a_minute() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut outage = Outage::new(start);
        assert_eq!(outage.wait(start), None);
        assert_eq!(outage.wait(at(1)), Some(at(500)));
        assert_eq!(outage.wait(at(499)), Some(at(500)));
        assert_eq!(outage.wait(at(620)), None);
        assert_eq!(outage.next(), at(1120));
        assert!(!outage.is_too_long(at(29_999)));
        assert!(outage.is_too_long(at(30_000)));
    }
}
