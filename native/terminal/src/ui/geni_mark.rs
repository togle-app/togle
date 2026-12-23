//! Geni's mark on both clients. `scripts/render-geni.cjs` renders these layers
//! from the desktop styles. Each ring turns at its own speed.
use super::{activity::clock, icon::decode};
use crate::theme::palette;
use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, Ui, emath::Rot2, pos2, vec2};
use std::f32::consts::TAU;

/// The layers leave room for the outer ring and shadow around a 21-unit orb.
const SPREAD: f32 = 32. / 21.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeniMark {
    /// Turns while its view is open. Elsewhere it rests, so an idle window
    /// does not keep redrawing.
    Online {
        turning: bool,
    },
    Paused,
    Offline,
}

macro_rules! layer {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../../../mobile/assets/icons/", $name, ".png")) as &[u8],
        )
    };
}

impl GeniMark {
    /// `size` is the diameter of the orb. The rings extend past it.
    pub fn paint(self, ui: &Ui, center: Pos2, size: f32) {
        let side = size * SPREAD;
        let rect = Rect::from_center_size(center, vec2(side, side));
        if !ui.is_rect_visible(rect) {
            return;
        }
        let draw = |(name, png): (&'static str, &[u8]), keep: bool, turn: f32, scale, tint| {
            let mut mesh = Mesh::with_texture(decode(ui.ctx(), name, png, keep).id());
            mesh.add_rect_with_uv(
                Rect::from_center_size(center, vec2(side, side) * scale),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                tint,
            );
            mesh.rotate(Rot2::from_angle(turn * TAU), center);
            ui.painter().add(Shape::mesh(mesh));
        };
        let Self::Online { turning } = self else {
            return self.rest(ui, center, size, |tint| {
                draw(layer!("geniSpark"), false, 0., 1., tint)
            });
        };
        let time = turning.then(|| clock(ui, rect)).flatten();
        let phase = |seconds: f64| time.map_or(0., |t| (t / seconds).rem_euclid(1.) as f32);
        draw(layer!("geniBase"), true, 0., 1., Color32::WHITE);
        for (ring, seconds) in [
            (layer!("geniOrbit"), 4.5),
            (layer!("geniInner"), -7.2),
            (layer!("geniOuter"), 9.),
        ] {
            draw(ring, true, phase(seconds), 1., Color32::WHITE);
        }
        let dim = (1. - (phase(3.) * TAU).cos()) / 2.;
        draw(
            layer!("geniSpark"),
            false,
            0.,
            1. - 0.14 * dim,
            Color32::WHITE.gamma_multiply(1. - 0.15 * dim),
        );
    }

    fn rest(self, ui: &Ui, center: Pos2, size: f32, spark: impl FnOnce(Color32)) {
        let colors = palette(ui.visuals());
        let ink = if self == Self::Paused {
            colors.muted.gamma_multiply(0.68)
        } else {
            colors.muted
        };
        let painter = ui.painter();
        painter.circle_filled(center, size / 2., colors.raised);
        let edge: Vec<_> = (0..=48)
            .map(|step| {
                let angle = TAU * step as f32 / 48.;
                center + vec2(angle.cos(), angle.sin()) * (size / 2. - 0.75)
            })
            .collect();
        let dash = size * 0.13;
        painter.extend(Shape::dashed_line(
            &edge,
            Stroke::new((size / 14.).clamp(1., 1.5), ink),
            dash,
            dash,
        ));
        spark(ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(mark: GeniMark, time: f64) -> egui::FullOutput {
        let ctx = egui::Context::default();
        crate::theme::register_fonts(&ctx);
        let draw = || {
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    focused: true,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        mark.paint(ui, pos2(60., 60.), 21.);
                    });
                },
            )
        };
        // A new window always redraws its first frames.
        for _ in 0..3 {
            draw();
        }
        draw()
    }

    fn meshes(output: &egui::FullOutput) -> Vec<Vec<Pos2>> {
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Mesh(mesh) => Some(mesh.vertices.iter().map(|v| v.pos).collect()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_an_open_view_turns_the_rings_and_keeps_redrawing() {
        let repaints = |mark| {
            frame(mark, 1.).viewport_output[&egui::ViewportId::ROOT].repaint_delay
                < std::time::Duration::from_secs(1)
        };
        assert!(repaints(GeniMark::Online { turning: true }));
        for idle in [
            GeniMark::Online { turning: false },
            GeniMark::Paused,
            GeniMark::Offline,
        ] {
            assert!(!repaints(idle), "{idle:?}");
        }
        let rest = meshes(&frame(GeniMark::Online { turning: false }, 1.));
        let turned = meshes(&frame(GeniMark::Online { turning: true }, 1.));
        assert_eq!(rest.len(), 5);
        assert_eq!(rest[0], turned[0], "the orb itself stays still");
        for ring in 1..4 {
            assert_ne!(rest[ring], turned[ring]);
        }
        assert_eq!(meshes(&frame(GeniMark::Offline, 1.)).len(), 1);
    }
}
