//! Icons drawn as strokes on a grid of 24 units.
use egui::{Color32, Painter, Rect, Shape, Stroke, StrokeKind, vec2};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Glyph {
    Close,
    /// A microphone.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Mic,
    Stop,
    Up,
}

/// Points on a circle. The angles are degrees from the right, clockwise on the screen.
fn arc(center: (f32, f32), radius: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    (0..=12)
        .map(|step| {
            let angle = (from + (to - from) * step as f32 / 12.).to_radians();
            (
                center.0 + radius * angle.cos(),
                center.1 + radius * angle.sin(),
            )
        })
        .collect()
}

impl Glyph {
    pub(crate) fn paint(self, painter: &Painter, rect: Rect, ink: Color32) {
        let scale = rect.width() / 24.;
        let point = |(x, y): (f32, f32)| rect.min + vec2(x, y) * scale;
        let stroke = Stroke::new(2. * scale, ink);
        let line = |points: &[(f32, f32)]| {
            let points = points.iter().copied().map(point).collect();
            painter.add(Shape::line(points, stroke));
        };
        match self {
            Self::Close => {
                line(&[(18., 6.), (6., 18.)]);
                line(&[(6., 6.), (18., 18.)]);
            }
            Self::Mic => {
                let body = Rect::from_two_pos(point((9., 2.)), point((15., 14.)));
                painter.rect_stroke(body, 3. * scale, stroke, StrokeKind::Middle);
                let mut holder = vec![(5., 10.)];
                holder.extend(arc((12., 12.), 7., 180., 0.));
                holder.push((19., 10.));
                line(&holder);
                line(&[(12., 19.), (12., 22.)]);
                line(&[(8., 22.), (16., 22.)]);
            }
            Self::Up => {
                line(&[(12., 20.), (12., 4.)]);
                line(&[(5., 11.), (12., 4.), (19., 11.)]);
            }
            Self::Stop => {
                let square = Rect::from_two_pos(point((6., 6.)), point((18., 18.)));
                painter.rect_stroke(square, 2. * scale, stroke, StrokeKind::Middle);
            }
        }
    }
}
