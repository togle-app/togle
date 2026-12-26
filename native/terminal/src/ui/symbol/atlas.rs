//! One texture for the symbols of a context. A new page starts when the last one is full.

use super::Symbol;
use super::raster::{Bitmap, raster};
use egui::mutex::Mutex;
use egui::{
    Color32, ColorImage, Context, Id, Rect, TextureHandle, TextureId, TextureOptions, pos2,
};
use std::collections::HashMap;
use std::sync::Arc;

const PAGE: usize = 512;

/// All that a bitmap depends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    symbol: Symbol,
    /// The side of the box in 1/64 of a pixel.
    side: u32,
    stroke: Option<u32>,
    /// Whole degrees.
    turn: u16,
}

/// Where a bitmap is and how far it starts from the corner of the box, in pixels.
#[derive(Clone, Copy)]
pub(super) struct Place {
    pub texture: TextureId,
    pub uv: Rect,
    pub origin: [i32; 2],
    pub size: [usize; 2],
}

#[derive(Default)]
pub(super) struct Atlas {
    places: HashMap<Key, Place>,
    pages: Vec<Page>,
}

/// Bitmaps stand beside each other in rows.
struct Page {
    texture: TextureHandle,
    size: [usize; 2],
    next: [usize; 2],
    row: usize,
}

/// The bitmap of a symbol whose box is `side` pixels wide, turned clockwise by `angle`.
pub(super) fn place(
    ctx: &Context,
    symbol: Symbol,
    side: f32,
    stroke: Option<f32>,
    angle: f32,
) -> Place {
    let key = Key {
        symbol,
        side: (side * 64.).round() as u32,
        stroke: stroke.map(f32::to_bits),
        turn: angle.to_degrees().rem_euclid(360.).round() as u16 % 360,
    };
    let atlas = atlas(ctx);
    let mut atlas = atlas.lock();
    if let Some(place) = atlas.places.get(&key) {
        return *place;
    }
    let bitmap = raster(
        symbol,
        key.side as f32 / 64.,
        stroke,
        f32::from(key.turn).to_radians(),
    );
    let place = atlas.add(ctx, bitmap);
    atlas.places.insert(key, place);
    place
}

fn atlas(ctx: &Context) -> Arc<Mutex<Atlas>> {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Arc<Mutex<Atlas>>>(Id::NULL)
            .clone()
    })
}

impl Atlas {
    fn add(
        &mut self,
        ctx: &Context,
        Bitmap {
            origin,
            size,
            alpha,
        }: Bitmap,
    ) -> Place {
        let at = self.pages.last_mut().and_then(|page| page.room(size));
        let [x, y] = at.unwrap_or_else(|| {
            let mut page = Page::new(ctx, size);
            let at = page.room(size).expect("a new page has room");
            self.pages.push(page);
            at
        });
        let page = self.pages.last_mut().expect("a page was added");
        let pixels = alpha.into_iter().map(Color32::from_white_alpha).collect();
        page.texture.set_partial(
            [x, y],
            ColorImage::new(size, pixels),
            TextureOptions::NEAREST,
        );
        let part = |x: usize, y: usize| {
            pos2(
                x as f32 / page.size[0] as f32,
                y as f32 / page.size[1] as f32,
            )
        };
        let uv = Rect::from_min_max(part(x, y), part(x + size[0], y + size[1]));
        Place {
            texture: page.texture.id(),
            uv,
            origin,
            size,
        }
    }
}

impl Page {
    fn new(ctx: &Context, least: [usize; 2]) -> Self {
        let size = least.map(|side| side.max(PAGE));
        let empty = ColorImage::filled(size, Color32::TRANSPARENT);
        let texture = ctx.load_texture("symbols", empty, TextureOptions::NEAREST);
        Self {
            texture,
            size,
            next: [0, 0],
            row: 0,
        }
    }

    fn room(&mut self, size: [usize; 2]) -> Option<[usize; 2]> {
        if self.next[0] + size[0] > self.size[0] {
            self.next = [0, self.next[1] + self.row];
            self.row = 0;
        }
        if self.next[1] + size[1] > self.size[1] {
            return None;
        }
        let at = self.next;
        self.next[0] += size[0];
        self.row = self.row.max(size[1]);
        Some(at)
    }
}

#[cfg(test)]
impl Atlas {
    pub fn count(ctx: &Context) -> [usize; 2] {
        let atlas = atlas(ctx);
        let atlas = atlas.lock();
        [atlas.places.len(), atlas.pages.len()]
    }
}
