//! Geni's mark on both clients. `scripts/render-geni.cjs` renders these layers
//! from the desktop styles. Each ring turns at its own speed.
mod atlas;

use crate::theme::palette;
use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, Ui, emath::Rot2, vec2};
use std::{f32::consts::TAU, time::Duration};

const FRAME: Duration = Duration::from_nanos(16_666_667);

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

impl GeniMark {
    /// `size` is the diameter of the orb. The rings extend past it.
    pub fn paint(self, ui: &Ui, center: Pos2, size: f32) {
        let side = size * SPREAD;
        let rect = Rect::from_center_size(center, vec2(side, side));
        if !ui.is_rect_visible(rect) || ui.opacity() <= 0. || size <= 0. {
            return;
        }
        let (minimized, focused, time) = ui.input(|input| {
            (
                input.viewport().minimized == Some(true),
                input.focused,
                input.time,
            )
        });
        if minimized {
            return;
        }
        let online = matches!(self, Self::Online { .. });
        let atlas = atlas::get(ui.ctx(), side * ui.ctx().pixels_per_point(), online);
        let mut mesh = Mesh::with_texture(atlas.texture.id());
        let layers = if online { atlas.uv.len() } else { 1 };
        mesh.reserve_vertices(4 * layers);
        mesh.reserve_triangles(2 * layers);
        if let Self::Online { turning } = self {
            let time = if turning && focused && ui.style().animation_time > 0. {
                ui.ctx().request_repaint_after(FRAME);
                time
            } else {
                0.
            };
            let angle = |seconds: f64| (time / seconds).rem_euclid(1.) as f32 * TAU;
            mesh.add_rect_with_uv(rect, atlas.uv[0], Color32::WHITE);
            // All five quads share a draw call. Only each ring's own vertices
            // turn, leaving the stationary orb and the pulsing spark upright.
            for (index, seconds) in [(1, 4.5), (2, -7.2), (3, 9.)] {
                let start = mesh.vertices.len();
                mesh.add_rect_with_uv(rect, atlas.uv[index], Color32::WHITE);
                let rotation = Rot2::from_angle(angle(seconds));
                for vertex in &mut mesh.vertices[start..] {
                    vertex.pos = center + rotation * (vertex.pos - center);
                }
            }
            let dim = (1. - angle(3.).cos()) / 2.;
            mesh.add_rect_with_uv(
                Rect::from_center_size(center, rect.size() * (1. - 0.14 * dim)),
                atlas.uv[atlas::SPARK],
                Color32::WHITE.gamma_multiply(1. - 0.15 * dim),
            );
        } else {
            let ink = self.rest(ui, center, size);
            mesh.add_rect_with_uv(rect, atlas.uv[atlas::SPARK], ink);
        }
        ui.painter().add(Shape::mesh(mesh));
    }

    fn rest(self, ui: &Ui, center: Pos2, size: f32) -> Color32 {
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
        ink
    }
}

#[cfg(test)]
mod tests;
