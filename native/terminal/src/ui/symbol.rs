//! The line icons of the product. A page of the design draws them as svg elements; these bitmaps have the same grays.
//! They are made once for each size in device pixels and share a texture.

mod atlas;
mod fill;
mod hairline;
mod path;
mod raster;
mod shapes;
mod stroke;

pub use shapes::Symbol;

use egui::{Color32, Mesh, Painter, Rect, vec2};

impl Symbol {
    /// Paints it in a square `rect` whose side is the CSS width of the svg.
    pub fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        self.draw(painter, rect, color, None, 0.);
    }

    /// With another stroke width in units of the 24 grid.
    pub fn paint_stroke(self, painter: &Painter, rect: Rect, color: Color32, stroke: f32) {
        self.draw(painter, rect, color, Some(stroke), 0.);
    }

    /// Turned clockwise around its middle by an angle in radians.
    pub fn paint_turned(self, painter: &Painter, rect: Rect, color: Color32, angle: f32) {
        self.draw(painter, rect, color, None, angle);
    }

    fn draw(self, painter: &Painter, rect: Rect, color: Color32, stroke: Option<f32>, angle: f32) {
        // Lines reach past the box when the icon is turned.
        let near = rect.expand(rect.width() / 2.);
        if !rect.is_finite() || !rect.is_positive() || !painter.clip_rect().intersects(near) {
            return;
        }
        let scale = painter.pixels_per_point();
        let place = atlas::place(painter.ctx(), self, rect.width() * scale, stroke, angle);
        // A browser moves the corner of an svg to a whole pixel and keeps its exact size.
        let corner =
            (rect.min * scale).round() + vec2(place.origin[0] as f32, place.origin[1] as f32);
        let size = vec2(place.size[0] as f32, place.size[1] as f32);
        let mut mesh = Mesh::with_texture(place.texture);
        mesh.add_rect_with_uv(
            Rect::from_min_size(corner / scale, size / scale),
            place.uv,
            color,
        );
        painter.add(mesh);
    }
}

#[cfg(test)]
mod tests;
