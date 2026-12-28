//! Togle: the triangles of a picture, in memory that the picture before used. A full terminal has
//! more than 100 000 corners. egui collects them in a list that starts empty in each frame, so it
//! grows and moves many times, and the system hands out new memory each time.

use egui::{
    Context, Mesh, Shape, ViewportId, ViewportIdMap, ViewportIdSet,
    epaint::{ClippedPrimitive, ClippedShape, Primitive, Tessellator},
};

/// Shorter lists are quick to make, and egui makes them as always.
const MANY: usize = 4_000;

/// A list may have this many times the room that it needs. Then its memory goes back.
const ROOM: usize = 4;

#[derive(Default)]
pub struct Triangles {
    /// The long lists of the last picture of each window, with nothing in them.
    kept: ViewportIdMap<Vec<Mesh>>,
}

impl Triangles {
    /// The same as [`Context::tessellate`].
    pub fn make(
        &mut self,
        ctx: &Context,
        id: ViewportId,
        shapes: Vec<ClippedShape>,
        pixels_per_point: f32,
    ) -> Vec<ClippedPrimitive> {
        let options = ctx.options(|options| options.tessellation_options);
        // The shapes of one area become one list.
        let areas = shapes.chunk_by(|a, b| a.clip_rect == b.clip_rect);
        let areas: Vec<_> = areas.map(|area| (area.len(), long(area))).collect();
        if options.debug_paint_clip_rects
            || options.debug_ignore_clip_rects
            || areas.iter().all(|(_, need)| need.is_none())
        {
            return ctx.tessellate(shapes, pixels_per_point);
        }
        // The letters can move to a larger image at any time in a frame. It has its final size now.
        let letters = ctx.fonts(|fonts| fonts.font_image_size());
        let mut tessellator = Tessellator::new(pixels_per_point, options, letters, vec![]);
        let mut kept = self.kept.remove(&id).unwrap_or_default();
        let mut made = vec![];
        let mut others = vec![];
        let mut shapes = shapes.into_iter();
        for (count, need) in areas {
            let area = shapes.by_ref().take(count);
            let Some(need) = need else {
                others.extend(area);
                continue;
            };
            if !others.is_empty() {
                made.extend(ctx.tessellate(std::mem::take(&mut others), pixels_per_point));
            }
            let fits = |mesh: &Mesh| mesh.vertices.capacity() >= need.corners;
            let place = kept.iter().position(fits).or(kept.len().checked_sub(1));
            let mut mesh = place.map(|at| kept.swap_remove(at)).unwrap_or_default();
            mesh.vertices.reserve(need.corners);
            mesh.indices.reserve(need.indices);
            let mut list = vec![];
            for ClippedShape { clip_rect, shape } in area {
                if list.is_empty() {
                    let primitive = Primitive::Mesh(std::mem::take(&mut mesh));
                    list.push(ClippedPrimitive {
                        clip_rect,
                        primitive,
                    });
                }
                tessellator.tessellate_clipped_shape(ClippedShape { clip_rect, shape }, &mut list);
            }
            list.retain(|part| match &part.primitive {
                Primitive::Mesh(mesh) => !mesh.is_empty(),
                Primitive::Callback(_) => true,
            });
            made.append(&mut list);
        }
        if !others.is_empty() {
            made.extend(ctx.tessellate(others, pixels_per_point));
        }
        made
    }

    /// The picture is on its way, and the next one can use the memory of this one.
    pub fn keep(&mut self, id: ViewportId, made: Vec<ClippedPrimitive>) {
        let kept: Vec<_> = made
            .into_iter()
            .filter_map(|part| match part.primitive {
                Primitive::Mesh(mesh) => Some(mesh),
                Primitive::Callback(_) => None,
            })
            .filter(|mesh| {
                let corners = mesh.vertices.len();
                corners >= MANY && mesh.vertices.capacity() / ROOM <= corners
            })
            .map(|mut mesh| {
                // `Mesh::clear` would give the memory back.
                mesh.vertices.clear();
                mesh.indices.clear();
                mesh.texture_id = Default::default();
                mesh
            })
            .collect();
        if kept.is_empty() {
            self.kept.remove(&id);
        } else {
            self.kept.insert(id, kept);
        }
    }

    /// Only these windows are left.
    pub fn retain(&mut self, windows: &ViewportIdSet) {
        self.kept.retain(|id, _| windows.contains(id));
    }
}

#[derive(Clone, Copy, Default)]
struct Need {
    corners: usize,
    indices: usize,
}

/// The room for the triangles of an area, if they are many.
fn long(area: &[ClippedShape]) -> Option<Need> {
    if !area.first()?.clip_rect.is_positive() {
        return None;
    }
    let mut need = Need::default();
    for part in area {
        add(&part.shape, &mut need)?;
    }
    (need.corners >= MANY).then_some(need)
}

/// Nearly all of a long list are letters, and egui knows how many corners they have. The rest is a
/// guess, and the list can still grow. Nothing comes back for a shape that only egui should draw.
fn add(shape: &Shape, need: &mut Need) -> Option<()> {
    let (corners, indices) = match shape {
        Shape::Noop => (0, 0),
        Shape::Text(text) => (text.galley.num_vertices, text.galley.num_indices),
        Shape::Mesh(mesh) => (mesh.vertices.len(), mesh.indices.len()),
        Shape::Rect(_) => (8, 30),
        Shape::LineSegment { .. } => (8, 36),
        Shape::Path(path) => (4 * path.points.len(), 18 * path.points.len()),
        Shape::Vec(shapes) => return shapes.iter().try_for_each(|shape| add(shape, need)),
        // egui draws small circles with an image of its own.
        Shape::Circle(_)
        | Shape::Ellipse(_)
        | Shape::QuadraticBezier(_)
        | Shape::CubicBezier(_)
        | Shape::Callback(_) => return None,
    };
    need.corners += corners;
    need.indices += indices;
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, FontId, Rect, Stroke, pos2, vec2};

    /// A page with a list, two terminals of this many lines and a sign on top.
    fn page(ctx: &Context, lines: usize, letters: &str, size: f32) -> Vec<ClippedShape> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1600., 900.))),
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            painter.rect_filled(ctx.content_rect(), 4., Color32::DARK_GRAY);
            painter.circle_filled(pos2(20., 20.), 3., Color32::RED);
            for left in [200., 900.] {
                let place = Rect::from_min_size(pos2(left, 10.), vec2(690., 880.));
                let painter = painter.with_clip_rect(place);
                painter.rect_filled(place, 0., Color32::BLACK);
                for line in 0..lines {
                    let at = place.min + vec2(0., 11. * line as f32);
                    let words = format!("{line} {}", letters.repeat(4));
                    let font = FontId::monospace(size);
                    painter.text(at, egui::Align2::LEFT_TOP, words, font, Color32::WHITE);
                    let below = Rect::from_min_size(at + vec2(0., 10.), vec2(80., 1.));
                    painter.rect_filled(below, 0., Color32::BLUE);
                    painter.line(
                        vec![at, at + vec2(5., 5.), at + vec2(5., 9.)],
                        Stroke::new(1.0_f32, Color32::GREEN),
                    );
                }
            }
            painter.circle_filled(pos2(40., 40.), 9., Color32::YELLOW);
        });
        output.shapes
    }

    const LETTERS: &str = "The quick brown fox jumps over it. ";

    fn same(a: &[ClippedPrimitive], b: &[ClippedPrimitive]) {
        assert_eq!(a.len(), b.len());
        for (a, b) in a.iter().zip(b) {
            assert_eq!(a.clip_rect, b.clip_rect);
            let (Primitive::Mesh(a), Primitive::Mesh(b)) = (&a.primitive, &b.primitive) else {
                unreachable!("the page has only triangles")
            };
            assert!(
                a == b,
                "{} and {} corners",
                a.vertices.len(),
                b.vertices.len()
            );
        }
    }

    fn long_lists(made: &[ClippedPrimitive]) -> Vec<*const egui::epaint::Vertex> {
        made.iter()
            .filter_map(|part| match &part.primitive {
                Primitive::Mesh(mesh) if mesh.vertices.len() >= MANY => {
                    Some(mesh.vertices.as_ptr())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_picture_in_used_memory_is_the_picture_of_egui() {
        let ctx = Context::default();
        let mut triangles = Triangles::default();
        let many: String = ('\u{a1}'..'\u{17f}').collect();
        let mut sizes = vec![];
        for (lines, letters, size) in [
            (70, LETTERS, 9.),
            (70, LETTERS, 9.),
            (40, LETTERS, 9.),
            (75, LETTERS, 9.),
            (3, LETTERS, 9.),
            (60, many.as_str(), 40.),
            (60, LETTERS, 9.),
        ] {
            let shapes = page(&ctx, lines, letters, size);
            sizes.push(ctx.fonts(|fonts| fonts.font_image_size()));
            let expected = ctx.tessellate(shapes.clone(), 1.);
            let made = triangles.make(&ctx, ViewportId::ROOT, shapes, 1.);
            same(&made, &expected);
            triangles.keep(ViewportId::ROOT, made);
        }
        assert_ne!(sizes[4], sizes[5], "new letters need a larger image");
    }

    #[test]
    fn the_next_picture_uses_the_memory_again_and_a_small_one_gives_it_back() {
        let ctx = Context::default();
        let mut triangles = Triangles::default();
        let mut draw = |lines, id| {
            let shapes = page(&ctx, lines, LETTERS, 9.);
            let made = triangles.make(&ctx, id, shapes, 1.);
            let mut lists = long_lists(&made);
            lists.sort();
            triangles.keep(id, made);
            (lists, triangles.kept.get(&id).map_or(0, Vec::len))
        };
        let (first, kept) = draw(70, ViewportId::ROOT);
        assert_eq!((first.len(), kept), (2, 2));
        // The small picture of another window changes nothing here.
        assert_eq!(draw(1, ViewportId::from_hash_of("small")).1, 0);
        assert_eq!(draw(70, ViewportId::ROOT).0, first);
        assert_eq!(draw(1, ViewportId::ROOT), (vec![], 0));
    }

    #[test]
    fn a_closed_window_leaves_nothing() {
        let ctx = Context::default();
        let mut triangles = Triangles::default();
        let id = ViewportId::from_hash_of("closed");
        let made = triangles.make(&ctx, id, page(&ctx, 70, LETTERS, 9.), 1.);
        triangles.keep(id, made);
        assert!(triangles.kept.contains_key(&id));
        triangles.retain(&std::iter::once(ViewportId::ROOT).collect());
        assert!(triangles.kept.is_empty());
    }
}
