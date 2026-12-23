use super::*;
use egui::{Context, FullOutput, RawInput, ViewportId, pos2};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Visible,
    Blurred,
    Minimized,
    Clipped,
    Transparent,
    ReducedMotion,
}

const ONLINE: GeniMark = GeniMark::Online { turning: true };

fn frame(ctx: &Context, mark: GeniMark, time: f64, view: View) -> FullOutput {
    let mut input = RawInput {
        time: Some(time),
        predicted_dt: 0.008,
        focused: view != View::Blurred,
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .minimized = Some(view == View::Minimized);
    ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            match view {
                View::Clipped => ui.set_clip_rect(Rect::NOTHING),
                View::Transparent => ui.set_opacity(0.),
                View::ReducedMotion => ui.style_mut().animation_time = 0.,
                _ => {}
            }
            mark.paint(ui, pos2(60., 60.), 21.);
        });
    })
}

fn settled(mark: GeniMark, view: View) -> FullOutput {
    let ctx = Context::default();
    crate::theme::register_fonts(&ctx);
    // Egui requests an extra paint for a new window.
    for _ in 0..3 {
        frame(&ctx, mark, 1., view);
    }
    frame(&ctx, mark, 1., view)
}

fn mesh(output: &FullOutput) -> Option<&Mesh> {
    let mut meshes = output.shapes.iter().filter_map(|shape| match &shape.shape {
        Shape::Mesh(mesh) => Some(mesh.as_ref()),
        _ => None,
    });
    let first = meshes.next();
    assert!(meshes.next().is_none(), "the mark needs one mesh");
    first
}

#[test]
fn only_a_visible_focused_open_view_schedules_smooth_frames() {
    let delay = |out: &FullOutput| out.viewport_output[&ViewportId::ROOT].repaint_delay;
    let active = settled(ONLINE, View::Visible);
    assert!(delay(&active) <= FRAME);
    // The predicted 8ms frame leaves a positive delay on a fast display.
    assert!(delay(&active) > Duration::ZERO);
    let idle = GeniMark::Online { turning: false };
    for (mark, view) in [
        (idle, View::Visible),
        (GeniMark::Paused, View::Visible),
        (GeniMark::Offline, View::Visible),
        (ONLINE, View::Blurred),
        (ONLINE, View::ReducedMotion),
        (ONLINE, View::Minimized),
        (ONLINE, View::Clipped),
        (ONLINE, View::Transparent),
    ] {
        let out = settled(mark, view);
        assert!(delay(&out) >= Duration::from_secs(1));
        if matches!(view, View::Minimized | View::Clipped | View::Transparent) {
            assert!(mesh(&out).is_none());
        }
    }
    let rest = settled(idle, View::Visible);
    let reduced = settled(ONLINE, View::ReducedMotion);
    assert_eq!(
        mesh(&rest).unwrap().vertices,
        mesh(&reduced).unwrap().vertices
    );
    let offline = settled(GeniMark::Offline, View::Visible);
    assert_eq!(mesh(&offline).unwrap().vertices.len(), 4);
}

#[test]
fn one_cached_texture_turns_the_three_rings_independently_in_subpixel_steps() {
    let ctx = Context::default();
    crate::theme::register_fonts(&ctx);
    let start = frame(&ctx, ONLINE, 0., View::Visible);
    let next = frame(&ctx, ONLINE, FRAME.as_secs_f64(), View::Visible);
    let a = mesh(&start).unwrap();
    let b = mesh(&next).unwrap();
    assert_eq!(a.vertices.len(), 20);
    assert_eq!(a.texture_id, b.texture_id);
    assert!(
        next.textures_delta
            .set
            .iter()
            .all(|(id, _)| *id != a.texture_id)
    );
    assert_eq!(a.vertices[..4], b.vertices[..4], "the orb stays still");
    for (ring, direction) in [(1, 1.), (2, -1.), (3, 1.)] {
        let p = a.vertices[4 * ring].pos;
        let q = b.vertices[4 * ring].pos;
        assert!((0.1..1.).contains(&p.distance(q)));
        assert!((q.x - p.x) * direction > 0.);
    }
    assert!(
        a.vertices
            .iter()
            .zip(&b.vertices)
            .all(|(a, b)| a.uv == b.uv)
    );
    let cycle = frame(&ctx, ONLINE, 4.5, View::Visible);
    assert_eq!(a.vertices[4..8], mesh(&cycle).unwrap().vertices[4..8]);
}

#[test]
fn dpi_changes_use_separate_cached_atlases() {
    let ctx = Context::default();
    let one = atlas::get(&ctx, 32., true);
    let nearby = atlas::get(&ctx, 32.1, true);
    let two = atlas::get(&ctx, 64., true);
    assert_eq!(one.texture.id(), nearby.texture.id());
    assert_ne!(one.texture.id(), two.texture.id());
    assert!(one.texture.size()[1] < two.texture.size()[1]);
    assert!(two.texture.size()[1] < 192);
}
