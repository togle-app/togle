use super::Symbol;
use super::atlas::Atlas;
use super::raster::raster;
use egui::{Color32, Context, LayerId, Painter, RawInput, Rect, Shape, pos2, vec2};

/// Paints in a frame of its own and returns the shapes.
fn frame(ctx: &Context, paint: impl Fn(&Painter)) -> Vec<Shape> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(400., 400.))),
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        paint(&ctx.layer_painter(LayerId::background()));
    });
    output
        .shapes
        .into_iter()
        .map(|clipped| clipped.shape)
        .filter(|shape| matches!(shape, Shape::Mesh(_)))
        .collect()
}

fn square(x: f32, y: f32, side: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(side, side))
}

#[test]
fn every_symbol_paints_and_is_made_once() {
    let ctx = Context::default();
    let everything = |painter: &Painter| {
        for symbol in Symbol::ALL {
            symbol.paint(painter, square(10., 10., 17.), Color32::WHITE);
        }
    };
    assert_eq!(frame(&ctx, everything).len(), Symbol::ALL.len());
    assert_eq!(Atlas::count(&ctx), [Symbol::ALL.len(), 1]);
    assert_eq!(frame(&ctx, everything).len(), Symbol::ALL.len());
    assert_eq!(Atlas::count(&ctx), [Symbol::ALL.len(), 1]);
    for symbol in Symbol::ALL {
        let bitmap = raster(*symbol, 17., None, 0.);
        assert!(
            bitmap.alpha.iter().any(|alpha| *alpha > 60),
            "{symbol:?} is empty"
        );
    }
}

#[test]
fn a_symbol_outside_the_clip_makes_no_bitmap() {
    let ctx = Context::default();
    let shapes = frame(&ctx, |painter| {
        let painter = painter.with_clip_rect(square(0., 0., 50.));
        Symbol::Check.paint(&painter, square(200., 10., 17.), Color32::WHITE);
        Symbol::Check.paint(&painter, Rect::NOTHING, Color32::WHITE);
    });
    assert_eq!((shapes.len(), Atlas::count(&ctx)), (0, [0, 0]));
}

#[test]
fn a_symbol_stands_on_whole_pixels() {
    let ctx = Context::default();
    ctx.set_pixels_per_point(1.25);
    let shapes = frame(&ctx, |painter| {
        Symbol::Close.paint(painter, square(10.3, 7.7, 15.), Color32::WHITE)
    });
    let Shape::Mesh(mesh) = &shapes[0] else {
        unreachable!()
    };
    for vertex in &mesh.vertices {
        let pixel = vertex.pos * ctx.pixels_per_point();
        assert!((pixel - pixel.round()).length() < 1e-3, "{pixel:?}");
    }
}
