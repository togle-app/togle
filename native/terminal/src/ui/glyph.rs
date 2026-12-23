//! Icons drawn as strokes on the 24-unit grid of `src/renderer/src/Icon.tsx`.
use egui::{Color32, Painter, Rect, Shape, Stroke, StrokeKind, epaint::QuadraticBezierShape, vec2};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Glyph {
    /// To the item after this one.
    After,
    /// To the item before this one.
    Before,
    Branch,
    Close,
    Copy,
    File,
    /// A phone to pair.
    Handset,
    /// The computer that works on a task.
    Monitor,
    Pencil,
    /// This phone.
    Phone,
    Quote,
    Stop,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Terminal,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Todo,
    Up,
}

/// The curves of the design's handset as short lines.
#[rustfmt::skip]
const HANDSET: [(f32, f32); 43] = [
    (22.00, 16.92), (22.00, 19.92), (21.83, 20.73), (21.35, 21.40), (20.64, 21.82), (19.82, 21.92),
    (16.80, 21.35), (13.89, 20.32), (11.19, 18.85), (8.90, 17.15), (6.89, 15.14), (5.19, 12.85),
    (3.72, 10.13), (2.69, 7.22), (2.12, 4.18), (2.22, 3.36), (2.63, 2.65), (3.30, 2.17),
    (4.11, 2.00), (7.11, 2.00), (7.82, 2.12), (8.43, 2.48), (8.88, 3.04), (9.11, 3.72),
    (9.38, 5.14), (9.81, 6.53), (9.94, 7.27), (9.78, 8.01), (9.36, 8.64), (8.09, 9.91),
    (9.27, 11.70), (10.69, 13.31), (12.30, 14.73), (14.09, 15.91), (15.36, 14.64), (15.99, 14.22),
    (16.73, 14.06), (17.47, 14.19), (18.86, 14.62), (20.28, 14.89), (20.97, 15.12), (21.53, 15.58),
    (21.89, 16.21),
];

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
            Self::After => {
                line(&[(9., 6.), (15., 12.), (9., 18.)]);
            }
            Self::Before => {
                line(&[(15., 6.), (9., 12.), (15., 18.)]);
            }
            Self::Branch => {
                for center in [(7., 6.), (7., 18.), (17., 6.)] {
                    painter.circle_stroke(point(center), 3. * scale, stroke);
                }
                line(&[(7., 9.), (7., 15.)]);
                line(&[(17., 9.), (17., 11.)]);
                painter.add(QuadraticBezierShape::from_points_stroke(
                    [point((17., 11.)), point((17., 17.)), point((10., 17.))],
                    false,
                    Color32::TRANSPARENT,
                    stroke,
                ));
            }
            Self::Close => {
                line(&[(18., 6.), (6., 18.)]);
                line(&[(6., 6.), (18., 18.)]);
            }
            Self::Copy => {
                let front = Rect::from_two_pos(point((9., 9.)), point((21., 21.)));
                painter.rect_stroke(front, 2. * scale, stroke, StrokeKind::Middle);
                line(&[
                    (5., 15.),
                    (4., 15.),
                    (2.6, 14.4),
                    (2., 13.),
                    (2., 4.),
                    (2.6, 2.6),
                    (4., 2.),
                    (13., 2.),
                    (14.4, 2.6),
                    (15., 4.),
                    (15., 5.),
                ]);
            }
            Self::File => {
                line(&[
                    (14., 3.),
                    (7., 3.),
                    (5.6, 3.6),
                    (5., 5.),
                    (5., 19.),
                    (5.6, 20.4),
                    (7., 21.),
                    (17., 21.),
                    (18.4, 20.4),
                    (19., 19.),
                    (19., 8.),
                    (14., 3.),
                    (14., 8.),
                    (19., 8.),
                ]);
            }
            Self::Handset => {
                let points = HANDSET.map(&point).to_vec();
                painter.add(Shape::closed_line(points, stroke));
            }
            Self::Monitor => {
                let screen = Rect::from_two_pos(point((2., 3.)), point((22., 17.)));
                painter.rect_stroke(screen, 2. * scale, stroke, StrokeKind::Middle);
                line(&[(8., 21.), (16., 21.)]);
                line(&[(12., 17.), (12., 21.)]);
            }
            Self::Pencil => {
                line(&[(12., 20.), (21., 20.)]);
                let outline = [
                    (16.5, 3.5),
                    (17.2, 3.03),
                    (18., 2.88),
                    (18.8, 3.03),
                    (19.5, 3.5),
                    (19.97, 4.2),
                    (20.12, 5.),
                    (19.97, 5.8),
                    (19.5, 6.5),
                    (7., 19.),
                    (3., 20.),
                    (4., 16.),
                ];
                let points = outline.map(&point).to_vec();
                painter.add(Shape::closed_line(points, stroke));
            }
            Self::Terminal => {
                line(&[(5., 17.), (11., 12.), (5., 7.)]);
                line(&[(13., 18.), (20., 18.)]);
            }
            Self::Todo => {
                line(&[(3., 6.4), (5.1, 8.5), (9., 4.5)]);
                line(&[(13., 6.5), (21., 6.5)]);
                line(&[(13., 17.), (19., 17.)]);
                painter.circle_stroke(point((6., 17.)), 3. * scale, stroke);
            }
            Self::Phone => {
                let body = Rect::from_two_pos(point((6., 2.)), point((18., 22.)));
                painter.rect_stroke(body, 2.4 * scale, stroke, StrokeKind::Middle);
                line(&[(10.5, 18.), (13.5, 18.)]);
            }
            Self::Quote => {
                line(&[(4., 7.), (10., 7.), (10., 13.), (6., 18.)]);
                line(&[(14., 7.), (20., 7.), (20., 13.), (16., 18.)]);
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
