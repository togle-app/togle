//! Togle: what a window needs to go on after its graphics fail or their device is gone. A driver
//! that restarts, an update of it or a computer that wakes up can take the device away at any time.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use ahash::{HashMap, HashSet};
use egui::{ColorImage, ImageData, TextureId, TextureOptions, TexturesDelta, ViewportId, epaint};
use egui_wgpu::{RenderState, WgpuConfiguration, wgpu};

/// A driver that restarts isn't ready at once.
const PAUSE: Duration = Duration::from_millis(500);

/// So long the window waits for it.
const PATIENCE: Duration = Duration::from_secs(30);

/// When nobody tried for so long, the computer slept or the window had no turn.
const ASLEEP: Duration = Duration::from_secs(10);

/// An attempt can also take so long. So the patience begins anew only this often.
const SLEEPS: u32 = 3;

/// After so many failed pictures of a window in a row the device counts as lost.
const FAILED: u32 = 10;

/// A panic says more than an error.
const PANIC: u32 = FAILED / 2;

/// So many new devices are enough within [`SPAN`].
const DEVICES: usize = 3;
const SPAN: Duration = Duration::from_secs(60);

/// A device gets more time after each one that didn't help.
const REST: Duration = Duration::from_secs(2);

/// Hears of each error that nothing else caught.
pub type OnError = Arc<dyn Fn(&wgpu::Error) + Send + Sync>;

#[derive(Default)]
pub struct Graphics {
    /// What wgpu says about the device. Each device has its own, so late news of an old one don't
    /// count for the new one.
    device: Arc<Device>,

    /// What the surfaces of the windows said during the last picture.
    surfaces: Arc<Surfaces>,

    on_error: Option<OnError>,

    /// The device before was a graphics card, not the processor.
    card: bool,

    /// egui hands out each image only once, so they stay here for the next device.
    images: HashMap<TextureId, (Arc<ColorImage>, TextureOptions)>,

    /// What the device doesn't have for sure.
    unsent: TexturesDelta,

    /// The window whose picture is being made. It stays after a panic.
    painting: Option<ViewportId>,

    /// The window whose picture came last, if it was good.
    drawn: Option<ViewportId>,

    /// The failed pictures of each window since its last good one.
    failed: HashMap<ViewportId, u32>,

    /// A picture failed, and nobody asked for the next one yet.
    again: bool,

    /// The window that failed too often on this device. `None` when wgpu itself lost it.
    gave_up: Option<ViewportId>,

    /// Windows inside the main one that a new device didn't help. They get no picture any more.
    without: HashSet<ViewportId>,

    /// While no device can be made.
    outage: Option<Outage>,

    /// When the last devices were made, and which window gave up the one before.
    renewed: Vec<(Instant, Option<ViewportId>)>,
}

#[derive(Default)]
struct Device {
    lost: AtomicBool,
    /// wgpu said so.
    reported: AtomicBool,
    errors: AtomicU32,
}

#[derive(Default)]
struct Surfaces {
    skipped: AtomicBool,
    failed: AtomicBool,
}

/// Whether a lost device can be replaced.
#[derive(Debug, PartialEq, Eq)]
pub enum Renewal {
    Now,
    At(Instant),
    /// The main window fails on every new one.
    Never,
}

impl Graphics {
    /// The surfaces of the windows tell here when they have no picture to draw on.
    pub fn new(options: &mut WgpuConfiguration, on_error: Option<OnError>) -> Self {
        let graphics = Self {
            on_error,
            ..Default::default()
        };
        let surfaces = Arc::clone(&graphics.surfaces);
        let answer = Arc::clone(&options.on_surface_error);
        options.on_surface_error = Arc::new(move |error| {
            use wgpu::SurfaceError::{Outdated, Timeout};
            let failed = !matches!(error, Timeout | Outdated);
            surfaces.failed.fetch_or(failed, Ordering::Relaxed);
            surfaces.skipped.store(true, Ordering::Relaxed);
            answer(error)
        });
        graphics
    }

    /// Takes note when this device is lost, and of its errors. Without this, wgpu ends the program
    /// with the first error.
    pub fn watch(&mut self, state: &RenderState) {
        self.device = Arc::default();
        self.card = !on_processor(state);
        self.failed.clear();
        let device = Arc::clone(&self.device);
        state.device.set_device_lost_callback(move |_, _| {
            device.reported.store(true, Ordering::Release);
            device.lost.store(true, Ordering::Release);
        });
        let device = Arc::clone(&self.device);
        let on_error = self.on_error.clone();
        state
            .device
            .on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
                // A lost device refuses everything, and that says nothing new.
                if device.lost.load(Ordering::Acquire) {
                    return;
                }
                device.errors.fetch_add(1, Ordering::AcqRel);
                match &on_error {
                    Some(on_error) => on_error(&error),
                    None => log::error!("wgpu error: {error}"),
                }
            }));
    }

    pub fn is_lost(&self) -> bool {
        self.device.lost.load(Ordering::Acquire)
    }

    /// This window can't use the device any more, whatever wgpu says. A window inside the main one
    /// costs only a single device. If that doesn't help, it goes on without a picture.
    pub fn give_up(&mut self, id: ViewportId) {
        self.again = true;
        let is_new = |(at, _): &&(Instant, _)| at.elapsed() < SPAN;
        let recent: Vec<_> = self.renewed.iter().filter(is_new).collect();
        let helped = recent.iter().all(|(_, cause)| *cause != Some(id));
        if id != ViewportId::ROOT && (!helped || recent.len() >= DEVICES) {
            self.without.insert(id);
            return;
        }
        self.gave_up = Some(id);
        self.device.lost.store(true, Ordering::Release);
    }

    /// Whether this window can get a picture now.
    pub fn draws(&self, id: ViewportId) -> bool {
        !self.is_lost() && !self.without.contains(&id)
    }

    /// A window that is gone can come back as a new one.
    pub fn forget_closed(&mut self, is_open: impl Fn(&ViewportId) -> bool) {
        self.without.retain(&is_open);
        self.failed.retain(|id, _| is_open(id));
    }

    /// Whether the last frame needs another one, because a picture failed.
    pub fn take_again(&mut self) -> bool {
        std::mem::take(&mut self.again) || self.is_lost()
    }

    /// Whether the last frame came to a good picture of this window.
    pub fn take_drawn(&mut self, id: ViewportId) -> bool {
        self.drawn.take() == Some(id)
    }

    /// The same, for a look at it in between.
    pub fn has_drawn(&self, id: ViewportId) -> bool {
        self.drawn == Some(id)
    }

    /// Whether the device has to hear of a texture with the next picture.
    pub fn has_news(&self) -> bool {
        !self.unsent.is_empty()
    }

    /// Runs what can only panic because of the graphics.
    pub fn guard<T>(&mut self, id: ViewportId, work: impl FnOnce(&TexturesDelta) -> T) -> T {
        self.painting = Some(id);
        let result = work(&self.unsent);
        self.painting = None;
        result
    }

    /// Makes a picture of a window. The textures stay here until a device has them for sure.
    /// `paint` says `None` when there is nothing to draw on.
    pub fn paint<T: Default>(
        &mut self,
        id: ViewportId,
        paint: impl FnOnce(&TexturesDelta) -> Option<T>,
    ) -> T {
        self.drawn = None;
        if !self.draws(id) {
            // A new device gets all images. Otherwise they wait for the main window.
            return T::default();
        }
        self.surfaces.skipped.store(false, Ordering::Relaxed);
        self.surfaces.failed.store(false, Ordering::Relaxed);
        let result = self.guard(id, paint);
        let errors = self.device.errors.swap(0, Ordering::AcqRel);
        if self.is_lost() {
            // The kept images have it all.
        } else if errors > 0 || self.surfaces.failed.load(Ordering::Relaxed) {
            self.picture_failed(id, 1);
        } else if result.is_none() {
            // Nobody took the images.
        } else if self.surfaces.skipped.load(Ordering::Relaxed) {
            // The images are there, but freeing one waits for a picture.
            self.unsent.set.clear();
        } else {
            self.unsent.clear();
            self.failed.remove(&id);
            self.drawn = Some(id);
        }
        result.unwrap_or_default()
    }

    fn picture_failed(&mut self, id: ViewportId, times: u32) {
        self.drop_freed();
        self.again = true;
        let failed = self.failed.entry(id).or_default();
        *failed += times;
        if *failed >= FAILED {
            self.failed.remove(&id);
            self.give_up(id);
        }
    }

    /// The next frame can't use a texture that is already free, and maybe the device has it no
    /// longer.
    fn drop_freed(&mut self) {
        let TexturesDelta { set, free } = &mut self.unsent;
        set.retain(|(id, _)| !free.contains(id));
    }

    /// A frame panicked. Tells whether it did so while it made a picture.
    pub fn panicked(&mut self, textures: TexturesDelta) -> bool {
        self.hand_out(textures);
        self.drop_freed();
        self.drawn = None;
        let Some(id) = self.painting.take() else {
            return false;
        };
        if !self.is_lost() {
            self.picture_failed(id, PANIC);
        }
        true
    }

    /// Whether and when a new device may replace the lost one.
    pub fn may_renew(&mut self, now: Instant) -> Renewal {
        self.renewed
            .retain(|(at, _)| now.duration_since(*at) < SPAN);
        // An old device also says that it is lost when it goes for the next one.
        if self.outage.is_none() && self.device.reported.load(Ordering::Acquire) {
            self.gave_up = None;
        }
        let made = self.renewed.len();
        if made >= DEVICES {
            // A driver can restart several times after the computer wakes up. That ends some time,
            // but the errors of a window that no device helps do not.
            let is_same = |(_, cause): &(Instant, Option<ViewportId>)| {
                cause.is_some() && *cause == self.gave_up
            };
            return match self.renewed.iter().all(is_same) {
                true => Renewal::Never,
                false => Renewal::At(self.renewed[0].0 + SPAN),
            };
        }
        let rested = self.renewed.last().map(|(at, _)| *at + REST * made as u32);
        if let Some(rested) = rested.filter(|rested| now < *rested) {
            return Renewal::At(rested);
        }
        self.outage(now).wait(now).map_or(Renewal::Now, Renewal::At)
    }

    /// The processor draws now, and a graphics card did before. The card may only need a moment.
    pub fn is_poorer(&self, state: &RenderState) -> bool {
        self.card && on_processor(state)
    }

    pub fn outage(&mut self, now: Instant) -> &mut Outage {
        self.outage.get_or_insert_with(|| Outage::new(now))
    }

    /// Takes what egui changed about the textures. The next picture sends it to the device. A new
    /// device gets everything anyway.
    pub fn hand_out(&mut self, delta: TexturesDelta) {
        self.keep(&delta);
        if !self.is_lost() {
            self.unsent.append(delta);
        }
    }

    /// Remembers what the app's textures look like after this change. egui keeps the letters
    /// itself.
    fn keep(&mut self, delta: &TexturesDelta) {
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

    /// There is a new device. The next picture sends it the letters and every image.
    pub fn renew(&mut self, ctx: &egui::Context, state: &RenderState, now: Instant) {
        self.watch(state);
        self.outage = None;
        let cause = self.gave_up.take();
        if cause.is_none() {
            self.without.clear();
        }
        self.renewed.push((now, cause));
        // The very same atlas, because the app can hold texts that are already laid out.
        let letters = (ctx.cumulative_pass_nr() > 0).then(|| {
            let options = epaint::TextureAtlas::texture_options();
            let image = Arc::new(ctx.fonts(|fonts| fonts.image()));
            (TextureId::default(), (image, options))
        });
        let images = self.images.iter().map(|(id, image)| (*id, image.clone()));
        let most = state.device.limits().max_texture_dimension_2d as usize;
        self.unsent.clear();
        for (id, (image, options)) in letters.into_iter().chain(images) {
            // egui makes a smaller atlas for a device with a lower limit.
            if image.width().max(image.height()) <= most {
                let whole = epaint::ImageDelta::full(image, options);
                self.unsent.set.push((id, whole));
            }
        }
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
    slept: u32,
}

impl Outage {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            next: now,
            slept: 0,
        }
    }

    /// The time of the next attempt while it is too early for one. Otherwise an attempt begins.
    pub fn wait(&mut self, now: Instant) -> Option<Instant> {
        if now < self.next {
            return Some(self.next);
        }
        if now.duration_since(self.next) > ASLEEP && self.slept < SLEEPS {
            self.since = now;
            self.slept += 1;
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

    const ROOT: ViewportId = ViewportId::ROOT;

    fn textures(ids: &[u64], free: &[u64]) -> TexturesDelta {
        let image = |id: &u64| {
            let image = ColorImage::filled([1, 1], Color32::RED);
            let whole = epaint::ImageDelta::full(image, TextureOptions::NEAREST);
            (TextureId::Managed(*id), whole)
        };
        TexturesDelta {
            set: ids.iter().map(image).collect(),
            free: free.iter().map(|id| TextureId::Managed(*id)).collect(),
        }
    }

    /// What a picture sends to the device. `spoils` is what goes wrong meanwhile.
    fn paint(graphics: &mut Graphics, id: ViewportId, spoils: impl Fn(&Graphics)) -> Vec<u64> {
        let (device, surfaces) = (graphics.device.clone(), graphics.surfaces.clone());
        graphics.paint(id, |textures| {
            let said = Graphics {
                device,
                surfaces,
                ..Default::default()
            };
            spoils(&said);
            let id = |(id, _): &(TextureId, _)| match id {
                TextureId::Managed(id) | TextureId::User(id) => *id,
            };
            Some(textures.set.iter().map(id).collect())
        })
    }

    fn error(graphics: &Graphics) {
        graphics.device.errors.fetch_add(1, Ordering::AcqRel);
    }

    #[test]
    fn textures_of_a_failed_picture_come_again_with_the_next_one() {
        let mut graphics = Graphics::default();
        graphics.hand_out(textures(&[1, 2], &[2]));
        assert_eq!(paint(&mut graphics, ROOT, error), [1, 2]);
        assert!(!graphics.take_drawn(ROOT) && graphics.take_again());
        // Nobody can use the second one now, and the device may have it no longer.
        graphics.hand_out(textures(&[3], &[]));
        assert_eq!(paint(&mut graphics, ROOT, |_| {}), [1, 3]);
        assert!(graphics.take_drawn(ROOT) && !graphics.take_again());
        // A frame that comes to no picture is not a good one.
        assert!(!graphics.take_drawn(ROOT));
        assert_eq!(paint(&mut graphics, ROOT, |_| {}), [0; 0]);

        // A surface without a picture isn't an error. The free texture waits for one.
        graphics.hand_out(textures(&[], &[1]));
        paint(&mut graphics, ROOT, |said| {
            said.surfaces.skipped.store(true, Ordering::Relaxed);
        });
        assert!(!graphics.take_drawn(ROOT) && !graphics.take_again());
        assert_eq!(graphics.unsent.free, [TextureId::Managed(1)]);

        // Without a surface nobody took the images either.
        graphics.hand_out(textures(&[5], &[]));
        graphics.paint(ROOT, |_| None::<()>);
        assert!(!graphics.take_drawn(ROOT) && !graphics.take_again());
        assert_eq!(paint(&mut graphics, ROOT, |_| {}), [5]);

        // While there is no device, nothing piles up for it.
        graphics.give_up(ROOT);
        graphics.hand_out(textures(&[6], &[]));
        assert!(graphics.unsent.set.is_empty());
        assert!(graphics.images.contains_key(&TextureId::Managed(6)));
    }

    #[test]
    fn a_frame_without_a_new_picture_hears_of_late_errors_too() {
        let mut graphics = Graphics::default();
        graphics.hand_out(textures(&[1], &[]));
        assert!(graphics.has_news());
        paint(&mut graphics, ROOT, |_| {});
        assert!(!graphics.has_news() && graphics.has_drawn(ROOT));
        // The window shows the same picture still, and that counts as a good one.
        graphics.paint(ROOT, |_| Some(()));
        assert!(graphics.has_drawn(ROOT) && !graphics.has_drawn(ViewportId::from_hash_of("other")));
        assert!(graphics.take_drawn(ROOT) && !graphics.take_again());
        error(&graphics);
        graphics.paint(ROOT, |_| Some(()));
        assert!(!graphics.has_drawn(ROOT) && graphics.take_again());
        graphics.give_up(ROOT);
        graphics.paint(ROOT, |_| Some(()));
        assert!(!graphics.has_drawn(ROOT));
    }

    #[test]
    fn a_device_counts_as_lost_when_one_window_fails_too_often_in_a_row() {
        let other = ViewportId::from_hash_of("other");
        let mut graphics = Graphics::default();
        for _ in 0..FAILED - 1 {
            paint(&mut graphics, ROOT, error);
            // A good picture of another window doesn't help this one.
            paint(&mut graphics, other, |_| {});
        }
        assert!(!graphics.is_lost());
        paint(&mut graphics, ROOT, error);
        assert!(graphics.is_lost());

        let mut graphics = Graphics::default();
        for _ in 0..FAILED * 3 {
            paint(&mut graphics, ROOT, error);
            paint(&mut graphics, ROOT, |_| {});
        }
        assert!(!graphics.is_lost());
        // The errors of a window inside the main one cost one device and then its picture.
        for lost in [true, false] {
            for _ in 0..FAILED {
                assert!(graphics.draws(other));
                paint(&mut graphics, other, error);
            }
            assert_eq!((graphics.is_lost(), graphics.draws(other)), (lost, false));
            if lost {
                graphics.device = Arc::default();
                let cause = graphics.gave_up.take();
                graphics.renewed.push((Instant::now(), cause));
            }
        }
        // What it needs goes to the device with the main window.
        graphics.hand_out(textures(&[4], &[]));
        assert_eq!(paint(&mut graphics, other, |_| {}), [0; 0]);
        assert_eq!(paint(&mut graphics, ROOT, |_| {}), [4]);
        graphics.forget_closed(|id| *id == ROOT);
        assert!(graphics.draws(other));
        // A panic of the app says nothing about the device. One during a picture does.
        assert!(!graphics.panicked(TexturesDelta::default()) && !graphics.is_lost());
        for lost in [false, true] {
            graphics.painting = Some(ROOT);
            assert!(graphics.panicked(TexturesDelta::default()));
            assert_eq!(graphics.is_lost(), lost);
        }
    }

    #[test]
    fn devices_that_do_not_help_come_later_and_then_no_more() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let made = |graphics: &mut Graphics, cause: Option<ViewportId>, now, next: Option<u64>| {
            graphics.gave_up = cause;
            let answer = graphics.may_renew(now);
            let expected = next.map_or(Renewal::Now, |next| Renewal::At(at(next)));
            assert_eq!(answer, expected);
            if next.is_none() {
                graphics.outage = None;
                graphics.renewed.push((now, graphics.gave_up.take()));
            }
        };
        let thrice = |cause| {
            let mut graphics = Graphics::default();
            made(&mut graphics, cause, at(0), None);
            made(&mut graphics, cause, at(1), Some(2));
            made(&mut graphics, cause, at(2), None);
            made(&mut graphics, cause, at(5), Some(6));
            made(&mut graphics, cause, at(6), None);
            graphics
        };
        // The main window fails on every device.
        let mut graphics = thrice(Some(ROOT));
        graphics.gave_up = Some(ROOT);
        assert_eq!(graphics.may_renew(at(20)), Renewal::Never);
        // A single failure later is a new one.
        made(&mut graphics, Some(ROOT), at(66), None);

        // The driver took them away. The next one waits until the first is a minute old.
        let mut graphics = thrice(None);
        made(&mut graphics, None, at(7), Some(60));
        made(&mut graphics, None, at(60), None);
        // Errors after that say nothing yet either.
        made(&mut graphics, Some(ROOT), at(61), Some(62));
        // wgpu can say that a device is lost after a window gave it up.
        let mut graphics = thrice(Some(ROOT));
        graphics.device.reported.store(true, Ordering::Release);
        made(&mut graphics, Some(ROOT), at(20), Some(60));
    }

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
        // The computer slept, and nobody tried meanwhile.
        assert_eq!(outage.wait(at(3_600_000)), None);
        assert!(!outage.is_too_long(at(3_600_000)));
        assert!(outage.is_too_long(at(3_630_000)));
        // Attempts that take long use up the patience in the end.
        let mut outage = Outage::new(start);
        let mut attempts = (0..20).map(|nth| at(nth * 12_000));
        let last = attempts.find(|now| outage.wait(*now).is_none() && outage.is_too_long(*now));
        assert_eq!(last, Some(at(72_000)));
    }
}
