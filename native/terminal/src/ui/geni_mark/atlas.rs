//! Each rotating layer starts as a 192px transparent PNG. Prefilter once near
//! its displayed size. Sampling the originals directly misses most of the thin
//! edges as they move across the pixel grid.
use egui::{Color32, ColorImage, Context, Id, Rect, TextureHandle, TextureOptions, pos2};
use image::{RgbaImage, imageops};
use std::sync::{Arc, OnceLock};

macro_rules! png {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../mobile/assets/icons/",
            $name,
            ".png"
        ))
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
    pub uv: [Rect; LAYERS.len()],
}

// Keep a little headroom for bilinear sampling at an angle. Four-pixel steps
// prevent fractional DPI changes from generating an unbounded texture cache.
fn resolution(side: f32) -> usize {
    ((side * 1.125 / 4.).round() * 4.).clamp(16., 192.) as usize
}

fn filtered(size: usize, online: bool) -> (ColorImage, [Rect; LAYERS.len()]) {
    let first = if online { 0 } else { SPARK };
    let stride = size + 2;
    let width = stride * (LAYERS.len() - first);
    let mut sheet = ColorImage::filled([width, stride], Color32::TRANSPARENT);
    let mut uv = [Rect::NOTHING; LAYERS.len()];
    let point = |x: usize, y: usize| pos2(x as f32 / width as f32, y as f32 / stride as f32);
    for (index, rect) in uv.iter_mut().enumerate().skip(first) {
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

pub(super) fn get(ctx: &Context, physical_side: f32, online: bool) -> Arc<Atlas> {
    let size = resolution(physical_side);
    let key = Id::new(("geni-layers", size, online));
    if let Some(atlas) = ctx.data(|data| data.get_temp::<Arc<Atlas>>(key)) {
        return atlas;
    }
    let (image, uv) = filtered(size, online);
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
        let (image, uv) = filtered(side, true);
        let stride = side + 2;
        for (i, rect) in uv.iter().enumerate() {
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
}
