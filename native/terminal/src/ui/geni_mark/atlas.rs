//! Each rotating layer starts as a 192px transparent PNG. Prefilter once near
//! its displayed size. Sampling the originals directly misses most of the thin
//! edges as they move across the pixel grid.
use egui::{Color32, ColorImage, Context, Id, Rect, TextureHandle, TextureOptions, pos2};
use image::{GrayImage, RgbaImage, imageops};
use std::sync::{Arc, OnceLock};

macro_rules! png {
    ($name:literal) => {
        include_bytes!(concat!("../../../../assets/icons/", $name, ".png"))
    };
}

const LAYERS: [&[u8]; 5] = [
    png!("geniBase"),
    png!("geniOrbit"),
    png!("geniInner"),
    png!("geniOuter"),
    png!("geniSpark"),
];

pub(super) const SPARK: usize = LAYERS.len() - 1;

/// The place of the light in the atlas, after the layers.
pub(super) const LIGHT: usize = LAYERS.len();

const CELLS: usize = LAYERS.len() + 1;

/// How soft the light around the orb is. It doesn't grow with the orb.
const BLUR: f32 = 5.;

/// How far the light reaches past the layers.
pub(super) const REACH: f32 = 3. * BLUR;

/// `#5861fc36`, already multiplied.
const TINT: [f32; 4] = [18.6, 20.5, 53.4, 54.];

fn source(index: usize) -> &'static RgbaImage {
    static ORIGINALS: [OnceLock<RgbaImage>; LAYERS.len()] =
        [const { OnceLock::new() }; LAYERS.len()];
    ORIGINALS[index].get_or_init(|| {
        let mut image = image::load_from_memory_with_format(LAYERS[index], image::ImageFormat::Png)
            .expect("embedded Geni layer")
            .into_rgba8();
        // Filter coverage and premultiplied color together, just as the GPU
        // interpolates egui textures. Transparent pixels contribute no color.
        for pixel in image.pixels_mut() {
            let [r, g, b, a] = pixel.0;
            pixel.0 = if index == SPARK {
                [a; 4]
            } else {
                Color32::from_rgba_unmultiplied(r, g, b, a).to_array()
            };
        }
        image
    })
}

pub(super) struct Atlas {
    pub texture: TextureHandle,
    pub uv: [Rect; CELLS],
}

/// The shape of the whole mark, blurred. `side` is its size on the screen,
/// and the square covers the reach around it too.
fn light(size: usize, side: f32) -> GrayImage {
    let cell = size as u32;
    let scale = size as f32 / (side + 2. * REACH);
    let gap = (REACH * scale).round() as u32;
    let inner = cell.saturating_sub(2 * gap).max(1);
    let mut shape = GrayImage::new(cell, cell);
    for index in 0..LAYERS.len() {
        let filter = imageops::FilterType::Triangle;
        let layer = imageops::resize(source(index), inner, inner, filter);
        for (x, y, pixel) in layer.enumerate_pixels() {
            let above = u16::from(pixel.0[3]);
            let below = &mut shape.get_pixel_mut(x + gap, y + gap).0[0];
            *below = (above + u16::from(*below) * (255 - above) / 255).min(255) as u8;
        }
    }
    imageops::blur(&shape, BLUR * scale)
}

// Keep a little headroom for bilinear sampling at an angle. Four-pixel steps
// prevent fractional DPI changes from generating an unbounded texture cache.
fn resolution(side: f32) -> usize {
    ((side * 1.125 / 4.).round() * 4.).clamp(16., 192.) as usize
}

fn filtered(size: usize, side: f32, online: bool) -> (ColorImage, [Rect; CELLS]) {
    let first = if online { 0 } else { SPARK };
    let cells = if online { CELLS } else { 1 };
    let stride = size + 2;
    let width = stride * cells;
    let mut sheet = ColorImage::filled([width, stride], Color32::TRANSPARENT);
    let mut uv = [Rect::NOTHING; CELLS];
    let point = |x: usize, y: usize| pos2(x as f32 / width as f32, y as f32 / stride as f32);
    if online {
        let x = LIGHT * stride + 1;
        uv[LIGHT] = Rect::from_min_max(point(x, 1), point(x + size, size + 1));
        for (col, row, pixel) in light(size, side).enumerate_pixels() {
            let part = f32::from(pixel.0[0]) / 255.;
            let [r, g, b, a] = TINT.map(|full| (full * part).round() as u8);
            sheet[(x + col as usize, 1 + row as usize)] =
                Color32::from_rgba_premultiplied(r, g, b, a);
        }
    }
    for (index, rect) in uv.iter_mut().enumerate().take(LIGHT).skip(first) {
        let layer = imageops::resize(
            source(index),
            size as u32,
            size as u32,
            imageops::FilterType::CatmullRom,
        );
        // Leave a transparent texel on all sides so neighboring layers can
        // never bleed into one another at a rotated edge.
        let x = (index - first) * stride + 1;
        *rect = Rect::from_min_max(point(x, 1), point(x + size, size + 1));
        for (col, row, pixel) in layer.enumerate_pixels() {
            let [r, g, b, a] = pixel.0;
            sheet[(x + col as usize, 1 + row as usize)] =
                Color32::from_rgba_premultiplied(r.min(a), g.min(a), b.min(a), a);
        }
    }
    (sheet, uv)
}

/// The layers for a mark whose box has this side on a screen of this scale.
pub(super) fn get(ctx: &Context, side: f32, scale: f32, online: bool) -> Arc<Atlas> {
    let size = resolution(side * scale);
    let key = Id::new(("geni-layers", size, side.round() as u32, online));
    if let Some(atlas) = ctx.data(|data| data.get_temp::<Arc<Atlas>>(key)) {
        return atlas;
    }
    let (image, uv) = filtered(size, side, online);
    let atlas = Arc::new(Atlas {
        texture: ctx.load_texture("geni-layers", image, TextureOptions::LINEAR),
        uv,
    });
    ctx.data_mut(|data| data.insert_temp(key, atlas.clone()));
    atlas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_downsampled_edges_keep_coverage_without_colored_transparent_fringes() {
        let side = 36;
        let (image, uv) = filtered(side, 32., true);
        let stride = side + 2;
        for (i, rect) in uv.iter().enumerate().take(LIGHT) {
            let mut sum = 0.;
            let mut partial = 0;
            for x in 0..stride {
                for y in 0..stride {
                    let [r, g, b, a] = image[(i * stride + x, y)].to_array();
                    assert!(r <= a && g <= a && b <= a);
                    if x == 0 || y == 0 || x == stride - 1 || y == stride - 1 {
                        assert_eq!(a, 0);
                    } else {
                        sum += f32::from(a);
                        partial += usize::from(a > 0 && a < 255);
                    }
                }
            }
            assert!(partial > 10 && rect.is_positive());
            let input = source(i);
            let original = input.pixels().map(|p| f32::from(p.0[3])).sum::<f32>()
                / (input.width() * input.height()) as f32;
            assert!((sum / (side * side) as f32 - original).abs() < 1.);
        }
    }

    #[test]
    fn the_light_is_soft_and_fades_out_before_its_edge() {
        let size = 32;
        let light = light(size, 28.);
        let at = |x: usize| light.get_pixel(x as u32, 16).0[0];
        assert!(at(16) > 150, "it is brightest behind the orb");
        assert!(at(0) < 4 && at(size - 1) < 4);
        for x in 1..=16 {
            assert!(at(x) >= at(x - 1) && at(x) - at(x - 1) < 45);
        }
    }
}
