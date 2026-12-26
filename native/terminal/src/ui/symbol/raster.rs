//! Draws a symbol into a bitmap, with the same grays as an svg in a browser.

use super::fill::{Cover, fill};
use super::hairline::trace;
use super::path::{Part, Run, parse};
use super::shapes::{Shape, Symbol};
use super::stroke::{Edge, Outline, Pen};
use egui::{Rect, Vec2, vec2};
use std::f32::consts::FRAC_1_SQRT_2;

/// The box of an svg, the way its lines are drawn and the angle in degrees that it is turned by.
struct Look {
    grid: f32,
    pen: Pen,
    opacity: f32,
    turn: f32,
}

impl Symbol {
    fn look(self) -> Look {
        let icon = Look {
            grid: 24.,
            pen: Pen {
                width: 1.8,
                round: true,
            },
            opacity: 1.,
            turn: 0.,
        };
        let ring = |width: f32| Look {
            grid: 20.,
            pen: Pen { width, round: true },
            ..icon
        };
        match self {
            Self::WindowMinimize
            | Self::WindowMaximize
            | Self::WindowRestore
            | Self::WindowClose => Look {
                grid: 12.,
                pen: Pen {
                    width: 1.,
                    round: false,
                },
                ..icon
            },
            // A browser draws it into its own lists of choices.
            Self::SelectArrow => Look {
                grid: 8.,
                pen: Pen {
                    width: 2.,
                    round: false,
                },
                ..icon
            },
            Self::Waiting => Look { grid: 16., ..icon },
            Self::WorkingDots => Look {
                opacity: 0.38,
                ..ring(2.2)
            },
            Self::WorkingArc => ring(2.4),
            Self::ReadyRing => Look {
                opacity: 0.25,
                ..ring(2.15)
            },
            Self::ReadyArc => Look {
                turn: -8.,
                ..ring(2.15)
            },
            _ => icon,
        }
    }
}

/// White with the alpha of the symbol. `origin` is the place of the first pixel, measured from the corner of the box.
pub(super) struct Bitmap {
    pub origin: [i32; 2],
    pub size: [usize; 2],
    pub alpha: Vec<u8>,
}

/// Draws `symbol` in a box of `side` pixels, turned clockwise by `turn`.
pub(super) fn raster(symbol: Symbol, side: f32, stroke: Option<f32>, turn: f32) -> Bitmap {
    let Look {
        grid,
        mut pen,
        opacity,
        turn: tilt,
    } = symbol.look();
    if let Some(stroke) = stroke {
        pen.width = stroke;
    }
    let scale = side / grid;
    let middle = Vec2::splat(grid / 2.);
    let turn = turn + tilt.to_radians();
    let (sin, cos) = turn.sin_cos();
    let place = |point: Vec2| {
        if turn == 0. {
            return point * scale;
        }
        let point = point - middle;
        (vec2(cos * point.x - sin * point.y, sin * point.x + cos * point.y) + middle) * scale
    };
    draw(elements(symbol.shapes(), pen, scale), place, opacity)
}

/// What to paint for an element of an svg.
pub(super) enum Ink {
    Fill(Outline),
    /// Lines that are at most a pixel wide: their width in pixels, and whether the ends are round.
    Trace(Vec<Run>, f32, bool),
}

/// The elements one after the other, in the units of the svg.
pub(super) fn elements(shapes: &[Shape], pen: Pen, scale: f32) -> Vec<Ink> {
    let mut elements = Vec::new();
    for shape in shapes {
        let (runs, pen) = match *shape {
            Shape::Path(data) => (parse(data), pen),
            Shape::Thick(width, data) => (parse(data), Pen { width, ..pen }),
            Shape::Area(data) => {
                let mut outline = Outline::default();
                parse(data).iter().for_each(|run| outline.inside(run));
                elements.push(Ink::Fill(outline));
                continue;
            }
            Shape::Rect(x, y, width, height, radius) => {
                (vec![rounded(vec2(x, y), vec2(width, height), radius)], pen)
            }
            Shape::Circle(x, y, radius) => (vec![circle(vec2(x, y), radius)], pen),
            Shape::Disc(x, y, radius) => {
                let edges = quarters(vec2(x, y), radius)
                    .map(|points| Edge::Conic(points, FRAC_1_SQRT_2))
                    .into();
                elements.push(Ink::Fill(Outline { edges, points: 9 }));
                (vec![circle(vec2(x, y), radius)], pen)
            }
            Shape::Dashes(x, y, radius, dash, gap) => {
                (dashes(vec2(x, y), radius, [dash, gap], scale), pen)
            }
        };
        elements.push(if pen.width * scale <= 1. {
            Ink::Trace(runs, pen.width * scale, pen.round)
        } else {
            let mut outline = Outline::default();
            for run in &runs {
                outline.stroke(run, pen, scale);
            }
            Ink::Fill(outline)
        });
    }
    elements
}

/// Paints the elements. `place` gives the pixel of a point.
pub(super) fn draw(mut elements: Vec<Ink>, place: impl Fn(Vec2) -> Vec2, opacity: f32) -> Bitmap {
    let mut bounds = Rect::NOTHING;
    for ink in &mut elements {
        ink.move_points(|point| {
            let point = place(point);
            bounds.extend_with(point.to_pos2());
            point
        });
    }
    // A thin line reaches less than a pixel past its points.
    let bounds = Rect::from_min_max(bounds.min.floor(), bounds.max.ceil()).expand(1.);
    let size = [bounds.width() as usize, bounds.height() as usize];
    let mut cover = Cover::new(size[0], size[1]);
    for ink in &mut elements {
        ink.move_points(|point| point - bounds.min.to_vec2());
        match ink {
            Ink::Fill(outline) => fill(outline, &mut cover),
            Ink::Trace(runs, width, round) => {
                let alpha = ((255 * (*width * 256.) as i32) >> 8) as f32 / 255.;
                runs.iter()
                    .for_each(|run| trace(run, *round, alpha, &mut cover));
            }
        }
    }
    let alpha = cover
        .pixels
        .iter()
        .map(|cover| (cover * opacity * 255.).round() as u8)
        .collect();
    Bitmap {
        origin: [bounds.min.x as i32, bounds.min.y as i32],
        size,
        alpha,
    }
}

impl Ink {
    fn move_points(&mut self, mut to: impl FnMut(Vec2) -> Vec2) {
        let mut each =
            |points: &mut [Vec2]| points.iter_mut().for_each(|point| *point = to(*point));
        match self {
            Self::Fill(outline) => outline
                .edges
                .iter_mut()
                .for_each(|edge| each(edge.points_mut())),
            Self::Trace(runs, ..) => {
                runs.iter_mut()
                    .flat_map(|run| &mut run.parts)
                    .for_each(|part| each(part.points_mut()));
            }
        }
    }
}

/// The quarters of a circle, clockwise from the right.
fn quarters(center: Vec2, radius: f32) -> [[Vec2; 3]; 4] {
    let corners = [
        vec2(1., 0.),
        vec2(0., 1.),
        vec2(-1., 0.),
        vec2(0., -1.),
        vec2(1., 0.),
    ];
    std::array::from_fn(|index| {
        let (from, to) = (corners[index], corners[index + 1]);
        [from, from + to, to].map(|point| center + point * radius)
    })
}

fn circle(center: Vec2, radius: f32) -> Run {
    Run {
        parts: quarters(center, radius)
            .map(|points| Part::Conic(points, FRAC_1_SQRT_2))
            .into(),
        closed: true,
    }
}

/// The dashes of a circle, clockwise from the right. A browser measures the way along straight lines that stay within
/// half a pixel of the circle, so the dashes get a little longer when the circle is small.
fn dashes(center: Vec2, radius: f32, [dash, gap]: [f32; 2], scale: f32) -> Vec<Run> {
    let circle = circle(center, radius);
    // The length up to each point that was measured: the quarter, the place in it and the length.
    let mut marks = vec![(0, 0., 0.)];
    for (index, quarter) in circle.parts.iter().enumerate() {
        measure(quarter, index, [0., 1.], 0.5 / scale, &mut marks);
    }
    let find = |length: f32| {
        let next = marks
            .partition_point(|mark| mark.2 < length)
            .clamp(1, marks.len() - 1);
        let ((before, from, start), (quarter, to, end)) = (marks[next - 1], marks[next]);
        let from = if before == quarter { from } else { 0. };
        (
            quarter,
            from + (to - from) * (length - start) / (end - start),
        )
    };
    let length = marks[marks.len() - 1].2;
    let mut runs = Vec::new();
    let mut start = 0.;
    while start < length {
        let ((first, from), (last, to)) = (find(start), find((start + dash).min(length)));
        let parts = (first..=last).map(|index| {
            let from = if index == first { from } else { 0. };
            circle.parts[index].cut(from, if index == last { to } else { 1. })
        });
        runs.push(Run {
            parts: parts.collect(),
            closed: false,
        });
        start += dash + gap;
    }
    runs
}

/// Adds the length of a part of the circle between two places.
fn measure(
    part: &Part,
    index: usize,
    [from, to]: [f32; 2],
    near: f32,
    marks: &mut Vec<(usize, f32, f32)>,
) {
    let middle = (from + to) / 2.;
    let [start, half, end] = [from, middle, to].map(|t| part.at(t).0);
    if (half - (start + end) / 2.).abs().max_elem() > near {
        measure(part, index, [from, middle], near, marks);
        measure(part, index, [middle, to], near, marks);
    } else {
        let length = marks[marks.len() - 1].2;
        marks.push((index, to, length + (end - start).length()));
    }
}

fn rounded(corner: Vec2, size: Vec2, radius: f32) -> Run {
    let end = corner + size;
    let mut parts = Vec::new();
    let corners = [vec2(end.x, corner.y), end, vec2(corner.x, end.y), corner];
    let along = [
        vec2(radius, 0.),
        vec2(0., radius),
        vec2(-radius, 0.),
        vec2(0., -radius),
    ];
    let mut at = corner + along[0];
    for index in 0..4 {
        let (before, after) = (
            corners[index] - along[index],
            corners[index] + along[(index + 1) % 4],
        );
        if at != before {
            parts.push(Part::Line([at, before]));
        }
        parts.push(Part::Conic([before, corners[index], after], FRAC_1_SQRT_2));
        at = after;
    }
    Run {
        parts,
        closed: true,
    }
}
