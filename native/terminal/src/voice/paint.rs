//! Draws egui's shapes into memory. The small windows above other apps change
//! seldom, and Windows blends them itself, so none of them needs a graphics
//! device of its own.
use egui::{
    ClippedPrimitive, Color32, ImageData, Rect, TextureFilter, TextureId, TexturesDelta,
    epaint::{Mesh, Primitive, Vertex},
    pos2, vec2,
};
use std::collections::HashMap;

/// Pixels as Windows wants them: blue, green, red and alpha, with the colors
/// already multiplied by the alpha.
pub struct Canvas<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a mut [u32],
}

impl Canvas<'_> {
    /// Makes a part clear again.
    pub fn clear(&mut self, part: Part) {
        for y in part.top..part.bottom.min(self.height) {
            let row = y * self.width;
            let end = part.right.min(self.width);
            self.pixels[row + part.left.min(end)..row + end].fill(0);
        }
    }

    /// Puts a part of a picture of the same size there.
    pub fn copy(&mut self, picture: &[u32], part: Part) {
        for y in part.top..part.bottom.min(self.height) {
            let row = y * self.width;
            let end = part.right.min(self.width);
            let place = row + part.left.min(end)..row + end;
            self.pixels[place.clone()].copy_from_slice(&picture[place]);
        }
    }

    pub fn whole(&self) -> Part {
        Part {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        }
    }
}

/// A box of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

impl Part {
    pub fn is_empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn intersect(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    /// The pixels of a place in points.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn of(rect: Rect, scale: f32) -> Self {
        let number = |value: f32| (value * scale).round().max(0.) as usize;
        Self {
            left: number(rect.left()),
            top: number(rect.top()),
            right: number(rect.right()),
            bottom: number(rect.bottom()),
        }
    }

    /// The pixels whose centers a shape can cover.
    fn around(rect: Rect) -> Self {
        let number = |value: f32| value.max(0.) as usize;
        Self {
            left: number(rect.left().floor()),
            top: number(rect.top().floor()),
            right: number(rect.right().ceil()),
            bottom: number(rect.bottom().ceil()),
        }
    }
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<Color32>,
    smooth: bool,
}

impl Texture {
    fn at(&self, x: isize, y: isize) -> [f32; 4] {
        let x = x.clamp(0, self.width as isize - 1) as usize;
        let y = y.clamp(0, self.height as isize - 1) as usize;
        self.pixels[y * self.width + x].to_array().map(f32::from)
    }

    /// The color at a place from 0 to 1, as a graphics card reads it.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (x, y) = (u * self.width as f32, v * self.height as f32);
        if !self.smooth {
            return self.at(x.floor() as isize, y.floor() as isize);
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (right_share, low_share) = (x - left, y - top);
        let (left, top) = (left as isize, top as isize);
        // Letters lie on whole pixels: one color is all there is to read.
        if right_share < 0.004 && low_share < 0.004 {
            return self.at(left, top);
        }
        let (a, b) = (self.at(left, top), self.at(left + 1, top));
        let (c, d) = (self.at(left, top + 1), self.at(left + 1, top + 1));
        std::array::from_fn(|part| {
            let high = a[part] + (b[part] - a[part]) * right_share;
            let low = c[part] + (d[part] - c[part]) * right_share;
            high + (low - high) * low_share
        })
    }
}

#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, Texture>,
}

impl Painter {
    /// Before the shapes that use them are painted.
    pub fn load(&mut self, delta: &TexturesDelta) {
        for (id, change) in &delta.set {
            let ImageData::Color(image) = &change.image;
            let [width, height] = image.size;
            let texture = self.textures.entry(*id).or_insert_with(|| Texture {
                width: 0,
                height: 0,
                pixels: Vec::new(),
                smooth: true,
            });
            texture.smooth = change.options.magnification == TextureFilter::Linear;
            match change.pos {
                None => {
                    texture.width = width;
                    texture.height = height;
                    texture.pixels.clone_from(&image.pixels);
                }
                Some([x, y]) => {
                    for (row, pixels) in image.pixels.chunks_exact(width.max(1)).enumerate() {
                        let start = (y + row) * texture.width + x;
                        if let Some(place) = texture.pixels.get_mut(start..start + width) {
                            place.copy_from_slice(pixels);
                        }
                    }
                }
            }
        }
    }

    /// After the last shapes that use them were painted.
    pub fn unload(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Draws one part on top of what is there.
    pub fn paint(
        &self,
        canvas: &mut Canvas<'_>,
        shapes: &[ClippedPrimitive],
        scale: f32,
        part: Part,
    ) {
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in shapes
        {
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            let clip = Rect::from_min_max(
                (clip_rect.min.to_vec2() * scale).round().to_pos2(),
                (clip_rect.max.to_vec2() * scale).round().to_pos2(),
            );
            let clip = Part::around(clip).intersect(canvas.whole()).intersect(part);
            if clip.is_empty() {
                continue;
            }
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            for corners in triangles(mesh) {
                triangle(canvas, texture, corners, clip, scale);
            }
        }
    }
}

fn triangles(mesh: &Mesh) -> impl DoubleEndedIterator<Item = [Vertex; 3]> + ExactSizeIterator {
    let (triangles, _) = mesh.indices.as_chunks::<3>();
    triangles
        .iter()
        .map(|corners| corners.map(|corner| mesh.vertices[corner as usize]))
}

/// The pixels that differ between two pictures: a small change in a large
/// surface costs little to paint and to hand to Windows.
pub fn difference(before: &[ClippedPrimitive], now: &[ClippedPrimitive], scale: f32) -> Part {
    let covers = |corners: [Vertex; 3]| {
        let bounds = Rect::from_points(&corners.map(|corner| corner.pos));
        Part::around(Rect::from_min_max(
            (bounds.min.to_vec2() * scale).to_pos2(),
            (bounds.max.to_vec2() * scale).to_pos2(),
        ))
    };
    let whole = |shape: Option<&ClippedPrimitive>| match shape.map(|shape| &shape.primitive) {
        Some(Primitive::Mesh(mesh)) => triangles(mesh)
            .map(covers)
            .fold(Part::default(), Part::union),
        _ => Part::default(),
    };
    let mut part = Part::default();
    for at in 0..before.len().max(now.len()) {
        let (old, new) = (before.get(at), now.get(at));
        if let (Some(old), Some(new)) = (old, new)
            && old.clip_rect == new.clip_rect
            && let (Primitive::Mesh(old), Primitive::Mesh(new)) = (&old.primitive, &new.primitive)
            && old.texture_id == new.texture_id
        {
            // What a change adds or moves lies in one stretch of the list.
            let same = triangles(old)
                .zip(triangles(new))
                .take_while(|(old, new)| old == new)
                .count();
            let shorter = triangles(old).len().min(triangles(new).len());
            let same_at_end = triangles(old)
                .rev()
                .zip(triangles(new).rev())
                .take(shorter - same)
                .take_while(|(old, new)| old == new)
                .count();
            for mesh in [old, new] {
                let count = triangles(mesh).len() - same - same_at_end;
                part = triangles(mesh)
                    .skip(same)
                    .take(count)
                    .map(covers)
                    .fold(part, Part::union);
            }
        } else {
            part = part.union(whole(old)).union(whole(new));
        }
    }
    part
}

/// Parts of a pixel, as graphics cards count them.
const STEPS: f32 = 256.;

/// Fills the pixels whose centers lie inside. A center on an edge belongs to
/// the triangle at one side only, so two that share the edge never paint a
/// clear color twice.
fn triangle(
    canvas: &mut Canvas<'_>,
    texture: &Texture,
    corners: [Vertex; 3],
    clip: Part,
    scale: f32,
) {
    let fixed = |vertex: &Vertex| {
        let place = vertex.pos.to_vec2() * scale * STEPS;
        (place.x.round() as i64, place.y.round() as i64)
    };
    let [a, mut b, mut c] = corners;
    let cross = |a: (i64, i64), b: (i64, i64), p: (i64, i64)| {
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    let mut area = cross(fixed(&a), fixed(&b), fixed(&c));
    if area == 0 {
        return;
    }
    if area < 0 {
        std::mem::swap(&mut b, &mut c);
        area = -area;
    }
    let points = [fixed(&a), fixed(&b), fixed(&c)];
    let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]);
    let part = Part::around(Rect::from_min_max(
        pos2(bounds.left(), bounds.top()) * scale,
        pos2(bounds.right(), bounds.bottom()) * scale,
    ))
    .intersect(clip);
    if part.is_empty() {
        return;
    }
    // Each edge lies across from the corner whose share it gives.
    let edges = [
        (points[1], points[2]),
        (points[2], points[0]),
        (points[0], points[1]),
    ];
    let owned = edges.map(|(from, to)| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        if dy < 0 || dy == 0 && dx > 0 { 0 } else { -1 }
    });
    let colors = [a, b, c].map(|vertex| vertex.color.to_array().map(f32::from));
    let one_color = a.color == b.color && b.color == c.color;
    let one_texel = a.uv == b.uv && b.uv == c.uv;
    let flat = (one_color && one_texel).then(|| {
        let texel = texture.sample(a.uv.x, a.uv.y);
        pack(std::array::from_fn(|part| {
            colors[0][part] * texel[part] / 255.
        }))
    });
    if flat == Some(0) {
        return;
    }
    let whole = area as f32;
    for y in part.top..part.bottom {
        let middle = (y as i64) * STEPS as i64 + STEPS as i64 / 2;
        let left = (part.left as i64) * STEPS as i64 + STEPS as i64 / 2;
        let mut shares = edges.map(|(from, to)| cross(from, to, (left, middle)));
        let step = edges.map(|(from, to)| -(to.1 - from.1) * STEPS as i64);
        // The pixels of this row that lie inside all three edges. A long thin
        // line covers few of the pixels around it.
        let (mut from, mut to) = (0, (part.right - part.left) as i64);
        for at in 0..3 {
            let share = shares[at] + owned[at];
            if step[at] > 0 {
                from = from.max(-share.div_euclid(step[at]));
            } else if step[at] < 0 {
                to = to.min(share.div_euclid(-step[at]) + 1);
            } else if share < 0 {
                to = 0;
            }
        }
        if from >= to {
            continue;
        }
        for at in 0..3 {
            shares[at] += step[at] * from;
        }
        let row = y * canvas.width + part.left;
        for pixel in &mut canvas.pixels[row + from as usize..row + to as usize] {
            let source = flat.unwrap_or_else(|| {
                let share = shares.map(|share| share as f32 / whole);
                let mix = |values: [f32; 3]| {
                    values[0] * share[0] + values[1] * share[1] + values[2] * share[2]
                };
                let texel = if one_texel {
                    texture.sample(a.uv.x, a.uv.y)
                } else {
                    texture.sample(mix([a.uv.x, b.uv.x, c.uv.x]), mix([a.uv.y, b.uv.y, c.uv.y]))
                };
                pack(std::array::from_fn(|part| {
                    let color = if one_color {
                        colors[0][part]
                    } else {
                        mix([colors[0][part], colors[1][part], colors[2][part]])
                    };
                    color * texel[part] / 255.
                }))
            });
            *pixel = over(source, *pixel);
            for at in 0..3 {
                shares[at] += step[at];
            }
        }
    }
}

/// Red, green, blue and alpha from 0 to 255 as one pixel.
fn pack(color: [f32; 4]) -> u32 {
    let [red, green, blue, alpha] = color.map(|part| (part + 0.5).clamp(0., 255.) as u32);
    alpha << 24 | red << 16 | green << 8 | blue
}

/// `source` in front of `behind`.
fn over(source: u32, behind: u32) -> u32 {
    let left = 255 - (source >> 24);
    if left == 0 || behind == 0 {
        return source;
    }
    if source == 0 {
        return behind;
    }
    let mut mixed = 0;
    for shift in [0, 8, 16, 24] {
        let part = (source >> shift & 0xff) + ((behind >> shift & 0xff) * left + 127) / 255;
        mixed |= part.min(255) << shift;
    }
    mixed
}

/// A picture as egui keeps it, for tests and for the file on disk.
#[cfg(test)]
pub fn image(width: usize, pixels: &[u32]) -> egui::ColorImage {
    let colors = pixels.iter().map(|pixel| {
        let [blue, green, red, alpha] = pixel.to_le_bytes();
        Color32::from_rgba_premultiplied(red, green, blue, alpha)
    });
    egui::ColorImage::new([width, pixels.len() / width], colors.collect())
}

/// How many pixels a size in points takes.
pub fn pixels(size: egui::Vec2, scale: f32) -> (usize, usize) {
    let size = (size * scale).ceil().max(vec2(1., 1.));
    (size.x as usize, size.y as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, FontId, Pos2, RawInput, Stroke};

    fn draw(scale: f32, size: egui::Vec2, add: impl Fn(&egui::Painter)) -> Vec<u32> {
        let ctx = Context::default();
        togle_native_terminal::theme::apply_desktop_style(&ctx);
        ctx.set_pixels_per_point(scale);
        let mut painter = Painter::default();
        let (width, height) = pixels(size, scale);
        let mut memory = vec![0; width * height];
        let mut canvas = Canvas {
            width,
            height,
            pixels: &mut memory,
        };
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..RawInput::default()
            };
            let output = ctx.run(input, |ctx| {
                add(&ctx.layer_painter(egui::LayerId::background()));
            });
            painter.load(&output.textures_delta);
            let shapes = ctx.tessellate(output.shapes, scale);
            let whole = canvas.whole();
            canvas.clear(whole);
            painter.paint(&mut canvas, &shapes, scale, whole);
            painter.unload(&output.textures_delta);
        }
        memory
    }

    #[test]
    fn a_clear_color_is_painted_once_where_two_triangles_meet() {
        let glass = Color32::from_black_alpha(100);
        for scale in [1., 1.25, 1.5, 2.] {
            let canvas = draw(scale, vec2(60., 40.), |painter| {
                let place = Rect::from_min_size(pos2(8., 8.), vec2(40., 24.));
                painter.rect_filled(place, 0, glass);
            });
            let inner = canvas
                .iter()
                .filter(|pixel| **pixel >> 24 > 0)
                .collect::<Vec<_>>();
            let strongest = inner.iter().map(|pixel| **pixel >> 24).max().unwrap();
            assert_eq!(strongest, 100, "at {scale}");
            let area = 40. * 24. * scale * scale;
            assert!((inner.len() as f32) >= area * 0.98, "at {scale}");
        }
    }

    #[test]
    fn colors_words_and_the_edge_of_a_clip_come_out_right() {
        let canvas = draw(1., vec2(80., 40.), |painter| {
            let place = Rect::from_min_size(pos2(0., 0.), vec2(40., 40.));
            painter.rect_filled(place, 0, Color32::from_rgb(10, 20, 30));
            let clip = Rect::from_min_size(pos2(40., 0.), vec2(20., 40.));
            let half = painter.with_clip_rect(clip);
            half.rect_filled(clip.expand(40.), 0, Color32::WHITE);
        });
        let picture = image(80, &canvas);
        assert_eq!(picture[(5, 5)], Color32::from_rgb(10, 20, 30));
        assert_eq!(picture[(41, 20)], Color32::WHITE);
        assert_eq!(picture[(59, 20)], Color32::WHITE);
        assert_eq!(picture[(60, 20)], Color32::TRANSPARENT);

        let words = draw(1.5, vec2(80., 30.), |painter| {
            painter.text(
                pos2(4., 4.),
                egui::Align2::LEFT_TOP,
                "Listening",
                FontId::proportional(12.),
                Color32::WHITE,
            );
            painter.hline(4.0..=60., 26., Stroke::new(1_f32, Color32::RED));
        });
        let ink = words.iter().filter(|pixel| **pixel >> 24 > 200);
        assert!(ink.count() > 100);
        // No color is brighter than its alpha: Windows would show it wrong.
        for pixel in &words {
            let [blue, green, red, alpha] = pixel.to_le_bytes();
            assert!(blue <= alpha && green <= alpha && red <= alpha);
        }
    }

    #[test]
    fn a_row_ends_where_the_last_center_lies_inside() {
        // Every pixel is asked on its own, and the rows must agree.
        let texture = Texture {
            width: 1,
            height: 1,
            pixels: vec![Color32::WHITE],
            smooth: true,
        };
        let corner = |x: f32, y: f32| Vertex {
            pos: pos2(x, y),
            uv: pos2(0.5, 0.5),
            color: Color32::WHITE,
        };
        let mut seed = 7_u32;
        let mut number = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536. * 34. - 5.
        };
        for _ in 0..300 {
            let corners = std::array::from_fn(|_| corner(number(), number()));
            let mut memory = vec![0; 24 * 24];
            let mut canvas = Canvas {
                width: 24,
                height: 24,
                pixels: &mut memory,
            };
            let whole = canvas.whole();
            triangle(&mut canvas, &texture, corners, whole, 1.);
            for at in 0..24 * 24 {
                let part = Part {
                    left: at % 24,
                    top: at / 24,
                    right: at % 24 + 1,
                    bottom: at / 24 + 1,
                };
                let mut one = vec![0; 24 * 24];
                let mut canvas = Canvas {
                    width: 24,
                    height: 24,
                    pixels: &mut one,
                };
                triangle(&mut canvas, &texture, corners, part, 1.);
                assert_eq!(one[at], memory[at], "{corners:?} at {at}");
            }
        }
    }

    #[test]
    fn a_part_can_be_drawn_again_without_the_rest() {
        let part = Part {
            left: 2,
            top: 1,
            right: 5,
            bottom: 3,
        };
        let mut memory = vec![0xff00_00ff_u32; 24];
        let picture = vec![7_u32; 24];
        let mut canvas = Canvas {
            width: 6,
            height: 4,
            pixels: &mut memory,
        };
        canvas.clear(part);
        let count = |canvas: &Canvas<'_>, color| {
            canvas
                .pixels
                .iter()
                .filter(|pixel| **pixel == color)
                .count()
        };
        assert_eq!(count(&canvas, 0), 6);
        canvas.copy(&picture, part);
        assert_eq!((count(&canvas, 0), count(&canvas, 7)), (0, 6));
        assert_eq!(Part::default().union(part), part);
        assert!(part.intersect(Part::default()).is_empty());
        assert_eq!(over(0x8040_4040, 0xffff_ffff), 0xffbf_bfbf);
    }

    #[test]
    fn a_small_change_in_a_large_picture_paints_only_its_own_pixels() {
        let shapes = |left: f32| {
            let ctx = Context::default();
            let output = ctx.run(RawInput::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                let square = |left: f32, top: f32| {
                    let place = Rect::from_min_size(pos2(left, top), vec2(20., 20.));
                    painter.rect_filled(place, 0, Color32::RED);
                };
                square(0., 0.);
                square(left, 100.);
                square(900., 700.);
            });
            ctx.tessellate(output.shapes, 1.)
        };
        assert!(difference(&shapes(50.), &shapes(50.), 1.).is_empty());
        let part = difference(&shapes(50.), &shapes(60.), 1.);
        // Soft edges reach a pixel further.
        assert!((48..=50).contains(&part.left) && (80..=82).contains(&part.right));
        assert!((98..=100).contains(&part.top) && (120..=122).contains(&part.bottom));
        let all = difference(&[], &shapes(50.), 1.);
        assert!(all.right >= 920 && all.bottom >= 720);
    }
}
