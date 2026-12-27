//! Togle: what a window shows, so a frame that changes nothing sends no second picture of it. egui
//! makes two more frames after each key, and the new letter waited behind their pictures.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use egui::{
    Shape, TextureId,
    epaint::{ClippedShape, TessellationOptions, TextShape},
};

/// The system can lose a picture without a word, for example with a driver that restarts. An older
/// one goes to the screen again with the next frame.
const LONGEST: Duration = Duration::from_secs(1);

/// Who can see a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    Seen,
    /// It gets a picture for the moment when it comes. The system may drop that one.
    Hidden,
    /// It gets no picture.
    Unseen,
}

/// What happens to the picture of a frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The window shows the same one already.
    Skip,
    /// `lasts` says that the window shows it from now on for sure.
    Draw { lasts: bool },
}

/// All that makes a picture, except for its images. Each change of them goes to the device.
pub struct Picture {
    pub shapes: Vec<ClippedShape>,
    pub pixels_per_point: f32,
    pub options: TessellationOptions,
    pub clear_color: [f32; 4],
    pub size: [u32; 2],
    pub made: Instant,
}

impl Picture {
    /// `shown` is what the window shows, if that is certain. `needed` says that this picture has to
    /// go out in any case, and `kept` that the system never loses one without a new size.
    pub fn step(&self, shown: Option<&Self>, sight: Sight, needed: bool, kept: bool) -> Step {
        let lasts = kept && sight == Sight::Seen;
        if lasts && !needed && shown.is_some_and(|shown| self.is_same(shown)) {
            Step::Skip
        } else {
            Step::Draw { lasts }
        }
    }

    fn is_same(&self, shown: &Self) -> bool {
        self.made.saturating_duration_since(shown.made) < LONGEST
            && self.size == shown.size
            && self.pixels_per_point == shown.pixels_per_point
            && self.clear_color == shown.clear_color
            && self.options == shown.options
            && self.shapes.len() == shown.shapes.len()
            && self
                .shapes
                .iter()
                .zip(&shown.shapes)
                .all(|(a, b)| a.clip_rect == b.clip_rect && same(&a.shape, &b.shape))
    }
}

fn same(a: &Shape, b: &Shape) -> bool {
    match (a, b) {
        (Shape::Text(a), Shape::Text(b)) => {
            let TextShape {
                pos,
                galley,
                underline,
                fallback_color,
                override_text_color,
                opacity_factor,
                angle,
            } = a;
            *pos == b.pos
                && *underline == b.underline
                && *fallback_color == b.fallback_color
                && *override_text_color == b.override_text_color
                && *opacity_factor == b.opacity_factor
                && *angle == b.angle
                // Nearly every text is the very same one, and then its letters are too.
                && (Arc::ptr_eq(galley, &b.galley) || *galley == b.galley)
        }
        (Shape::Vec(a), Shape::Vec(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Shape::Mesh(a), Shape::Mesh(b)) => is_ours(a.texture_id) && (Arc::ptr_eq(a, b) || a == b),
        (Shape::Rect(a), Shape::Rect(b)) => {
            a == b
                && a.brush
                    .as_ref()
                    .is_none_or(|brush| is_ours(brush.fill_texture_id))
        }
        // It can draw something else each time.
        (Shape::Callback(_), _) => false,
        _ => a == b,
    }
}

/// The app can change its own textures without egui.
fn is_ours(texture: TextureId) -> bool {
    matches!(texture, TextureId::Managed(_))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{
        Color32, Context, FontId, Mesh, PaintCallback, Rect, Stroke,
        epaint::{Brush, RectShape},
        pos2, vec2,
    };
    use std::sync::LazyLock;

    static START: LazyLock<Instant> = LazyLock::new(Instant::now);

    const AREA: Rect = Rect::from_min_max(pos2(0., 0.), pos2(100., 50.));

    fn picture(shapes: Vec<Shape>) -> Picture {
        Picture {
            shapes: shapes
                .into_iter()
                .map(|shape| ClippedShape {
                    clip_rect: AREA,
                    shape,
                })
                .collect(),
            pixels_per_point: 1.5,
            options: TessellationOptions::default(),
            clear_color: [0.; 4],
            size: [150, 75],
            made: *START,
        }
    }

    fn text(ctx: &Context, words: &str) -> Shape {
        let galley = ctx.fonts_mut(|fonts| {
            fonts.layout_no_wrap(words.into(), FontId::monospace(12.), Color32::WHITE)
        });
        Shape::galley(pos2(1., 2.), galley, Color32::WHITE)
    }

    fn page(ctx: &Context, words: &str) -> Vec<Shape> {
        vec![
            Shape::rect_filled(AREA, 2., Color32::BLACK),
            Shape::Vec(vec![
                text(ctx, words),
                Shape::line(
                    vec![pos2(0., 0.), pos2(9., 9.), pos2(9., 0.)],
                    Stroke::new(1.0_f32, Color32::RED),
                ),
            ]),
            Shape::image(TextureId::Managed(3), AREA, AREA, Color32::WHITE),
        ]
    }

    fn context() -> Context {
        let ctx = Context::default();
        // The first frame loads the letters.
        let _ = ctx.run(egui::RawInput::default(), |_| {});
        ctx
    }

    #[test]
    fn a_frame_without_a_change_needs_no_second_picture() {
        let ctx = context();
        let shown = picture(page(&ctx, "one"));
        let next = picture(page(&ctx, "one"));
        assert!(next.is_same(&shown));
        // The same letters, laid out anew.
        let other = picture(page(&context(), "one"));
        assert!(other.is_same(&shown));
        assert!(picture(vec![]).is_same(&picture(vec![])));
    }

    #[test]
    fn each_change_comes_to_the_screen() {
        let ctx = context();
        let shown = picture(page(&ctx, "one"));
        let next = || picture(page(&ctx, "one"));
        let mut changed = vec![picture(page(&ctx, "two"))];
        for change in [
            |next: &mut Picture| next.size[0] += 1,
            |next: &mut Picture| next.pixels_per_point = 1.,
            |next: &mut Picture| next.clear_color[3] = 1.,
            |next: &mut Picture| next.options.feathering = false,
            |next: &mut Picture| next.made += LONGEST,
            |next: &mut Picture| next.shapes[1].clip_rect.max.x -= 1.,
            |next: &mut Picture| next.shapes.swap(0, 2),
            |next: &mut Picture| drop(next.shapes.pop()),
            |next: &mut Picture| next.shapes.push(next.shapes[0].clone()),
            |next: &mut Picture| next.shapes[1].shape.translate(vec2(0., 1.)),
            |next: &mut Picture| {
                let Shape::Vec(parts) = &mut next.shapes[1].shape else {
                    unreachable!()
                };
                let Shape::Text(text) = &mut parts[0] else {
                    unreachable!()
                };
                text.override_text_color = Some(Color32::GREEN);
            },
        ] {
            let mut next = next();
            change(&mut next);
            changed.push(next);
        }
        for (at, next) in changed.iter().enumerate() {
            assert!(!next.is_same(&shown), "change {at}");
        }
    }

    #[test]
    fn only_a_window_that_someone_sees_keeps_its_picture() {
        let draw = |lasts| Step::Draw { lasts };
        let ctx = context();
        let next = picture(page(&ctx, "one"));
        let same = Some(&next);
        assert_eq!(next.step(same, Sight::Seen, false, true), Step::Skip);
        // A new surface shows nothing yet.
        assert_eq!(next.step(None, Sight::Seen, false, true), draw(true));
        // Someone waits for a screenshot.
        assert_eq!(next.step(same, Sight::Seen, true, true), draw(true));
        // A box that draws before it is there gets its picture again when it comes.
        for sight in [Sight::Hidden, Sight::Unseen] {
            assert_eq!(next.step(None, sight, false, true), draw(false));
            assert_eq!(next.step(same, sight, false, true), draw(false));
        }
        // This system asks for lost pictures, and nobody here would know.
        assert_eq!(next.step(same, Sight::Seen, false, false), draw(false));
        let other = picture(page(&ctx, "two"));
        assert_eq!(other.step(same, Sight::Seen, false, true), draw(true));
    }

    #[test]
    fn what_changes_without_egui_is_drawn_each_time() {
        let own = TextureId::User(1);
        let mut mesh = Mesh::with_texture(own);
        mesh.add_rect_with_uv(AREA, AREA, Color32::WHITE);
        let mut filled = RectShape::filled(AREA, 0., Color32::WHITE);
        filled.brush = Some(Arc::new(Brush {
            fill_texture_id: own,
            uv: AREA,
        }));
        let callback = PaintCallback {
            rect: AREA,
            callback: Arc::new(()),
        };
        for shape in [
            Shape::mesh(mesh),
            Shape::Rect(filled),
            Shape::Callback(callback),
        ] {
            let shown = picture(vec![Shape::Vec(vec![shape.clone()])]);
            let next = picture(vec![Shape::Vec(vec![shape])]);
            assert!(!next.is_same(&shown));
        }
    }
}
