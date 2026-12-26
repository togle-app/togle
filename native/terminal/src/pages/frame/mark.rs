//! The mark of the product, from the shapes of `build/icon.svg`.
use egui::{Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions, pos2};

/// The drawing has this many units on each side.
const GRID: f32 = 1024.;
/// How many points across a pixel decide about its color.
const FINE: usize = 8;

/// Whether a point lies in a box with round corners.
fn within(x: f32, y: f32, [left, top, width, height]: [f32; 4], round: f32) -> bool {
    let away = |at: f32, from: f32, size: f32| (from + round - at).max(at - (from + size - round));
    let (x, y) = (away(x, left, width), away(y, top, height));
    if x > 0. && y > 0. {
        return x * x + y * y <= round * round;
    }
    x <= round && y <= round
}

/// What is on top at a point of the drawing.
fn color(x: f32, y: f32) -> Option<[f32; 3]> {
    if (x - 724.).powi(2) + (y - 328.).powi(2) <= 94. * 94. {
        return Some([145., 238., 208.]);
    }
    let bars = [[434., 352., 156., 414.], [232., 250., 560., 156.]];
    if bars.into_iter().any(|bar| within(x, y, bar, 78.)) {
        return Some([248., 250., 255.]);
    }
    if !within(x, y, [48., 48., 928., 928.], 220.) {
        return None;
    }
    let (along, down) = (850. - 180., 980. - 80.);
    let part = ((x - 180.) * along + (y - 80.) * down) / (along * along + down * down);
    let part = part.clamp(0., 1.);
    let mix = |from: f32, to: f32| from + (to - from) * part;
    Some([mix(104., 65.), mix(120., 77.), mix(255., 208.)])
}

fn image(side: usize) -> ColorImage {
    let step = GRID / (side * FINE) as f32;
    let pixels = (0..side * side).map(|index| {
        let (left, top) = (index % side * FINE, index / side * FINE);
        let mut sum = [0.; 4];
        for fine in 0..FINE * FINE {
            let x = (left + fine % FINE) as f32 + 0.5;
            let y = (top + fine / FINE) as f32 + 0.5;
            if let Some([r, g, b]) = color(x * step, y * step) {
                for (sum, value) in sum.iter_mut().zip([r, g, b, 255.]) {
                    *sum += value;
                }
            }
        }
        let [r, g, b, a] = sum.map(|sum| (sum / (FINE * FINE) as f32).round() as u8);
        Color32::from_rgba_premultiplied(r, g, b, a)
    });
    ColorImage::new([side, side], pixels.collect())
}

/// Paints it into a square.
pub(super) fn paint(painter: &Painter, rect: Rect) {
    let side = (rect.width() * painter.pixels_per_point()).round() as usize;
    if side == 0 || !painter.clip_rect().intersects(rect) {
        return;
    }
    let ctx = painter.ctx();
    let id = Id::new(("product-mark", side));
    let known = ctx.data(|data| data.get_temp::<TextureHandle>(id));
    let texture = known.unwrap_or_else(|| {
        let made = ctx.load_texture("product-mark", image(side), TextureOptions::LINEAR);
        ctx.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    let all = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
    painter.image(texture.id(), rect, all, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_has_its_tile_its_letter_and_its_dot() {
        let image = image(64);
        let at = |x: usize, y: usize| image.pixels[y * 64 + x].to_array();
        assert_eq!(at(0, 0), [0; 4], "the corners are round");
        assert_eq!(at(45, 20), [145, 238, 208, 255]);
        assert_eq!(at(32, 40), [248, 250, 255, 255]);
        let tile = at(10, 45);
        assert!(tile[2] > 200 && tile[0] < 110 && tile[3] == 255, "{tile:?}");
    }
}
