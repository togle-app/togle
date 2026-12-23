//! Icons drawn as strokes on the 24-unit grid of `src/renderer/src/Icon.tsx`.
use egui::{Color32, Painter, Rect, Shape, Stroke, StrokeKind, epaint::QuadraticBezierShape, vec2};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Glyph {
    /// To the item after this one.
    After,
    /// A question that is still open.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Ask,
    /// To the item before this one.
    Before,
    Branch,
    Close,
    Copy,
    File,
    /// A phone to pair.
    Handset,
    /// A microphone.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Mic,
    /// The computer that works on a task.
    Monitor,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Paperclip,
    Pencil,
    /// Two people.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    People,
    /// This phone.
    Phone,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Plus,
    /// Marked by a person.
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Pin,
    Quote,
    Stop,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Terminal,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Todo,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    Trash,
    Up,
}

/// A pin with its head at the top.
#[rustfmt::skip]
const PIN: [(f32, f32); 30] = [
    (9.00, 10.76), (8.70, 11.82), (7.89, 12.55), (6.11, 13.45), (5.30, 14.18), (5.00, 15.24),
    (5.00, 16.00), (5.29, 16.71), (6.00, 17.00), (18.00, 17.00), (18.71, 16.71), (19.00, 16.00),
    (19.00, 15.24), (18.70, 14.18), (17.89, 13.45), (16.11, 12.55), (15.30, 11.82), (15.00, 10.76),
    (15.00, 7.00), (15.29, 6.29), (16.00, 6.00), (17.41, 5.41), (18.00, 4.00), (17.41, 2.59),
    (16.00, 2.00), (8.00, 2.00), (6.59, 2.59), (6.00, 4.00), (6.59, 5.41), (8.00, 6.00),
];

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
            Self::Ask => {
                let mut bubble = arc((12.5, 11.5), 8.5, 0., 116.6);
                bubble.push((3., 21.));
                bubble.extend(arc((12.5, 11.5), 8.5, 153.4, 360.));
                let points = bubble.into_iter().map(point).collect();
                painter.add(Shape::closed_line(points, stroke));
                line(&[
                    (9.6, 9.2),
                    (10.3, 8.1),
                    (11.5, 7.6),
                    (12.8, 7.7),
                    (13.9, 8.6),
                    (14.4, 10.1),
                    (13.9, 11.2),
                    (12., 12.3),
                ]);
                painter.circle_filled(point((12., 15.2)), 1.1 * scale, ink);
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
            Self::Paperclip => {
                let mut clip = vec![(21.44, 11.05)];
                clip.extend(arc((8., 16.), 6., 45., 225.));
                clip.extend(arc((15.17, 6.01), 4., 225., 405.));
                clip.extend(arc((8., 16.), 2., 45., 225.));
                clip.push((15.07, 6.1));
                line(&clip);
            }
            Self::People => {
                painter.circle_stroke(point((9., 8.)), 3. * scale, stroke);
                let mut near = vec![(3., 21.)];
                near.extend(arc((9., 19.), 6., 180., 360.));
                near.push((15., 21.));
                line(&near);
                line(&arc((16., 8.), 3., -90., 90.));
                let mut far = vec![(21., 21.)];
                far.extend(arc((15., 19.), 6., 0., -70.5));
                line(&far);
            }
            Self::Pin => {
                let points = PIN.map(&point).to_vec();
                painter.add(Shape::closed_line(points, stroke));
                line(&[(12., 17.), (12., 22.)]);
            }
            Self::Trash => {
                line(&[(3., 6.), (21., 6.)]);
                line(&[(9., 6.), (9., 3.), (15., 3.), (15., 6.)]);
                line(&[(19., 6.), (18., 20.), (6., 20.), (5., 6.)]);
                line(&[(10., 10.), (10., 16.)]);
                line(&[(14., 10.), (14., 16.)]);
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
            Self::Plus => {
                line(&[(12., 5.), (12., 19.)]);
                line(&[(5., 12.), (19., 12.)]);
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
