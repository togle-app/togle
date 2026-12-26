//! The outline of a stroked path. A browser replaces each side of a curve with a few quadratic curves that stay within
//! a quarter of a pixel. The same ones are needed here to get the same pixels.

use super::path::{Part, Run};
use egui::{Vec2, vec2};
use std::f32::consts::FRAC_1_SQRT_2;

/// A piece of an outline, in the direction of the outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Edge {
    Line([Vec2; 2]),
    Quad([Vec2; 3]),
    Conic([Vec2; 3], f32),
}

/// Closed contours to fill.
#[derive(Clone, Debug, Default)]
pub(super) struct Outline {
    pub edges: Vec<Edge>,
    /// How many points a browser stores for them. Its rasterizer decides with this number how careful it is.
    pub points: usize,
}

/// How a line is drawn. A line without round ends has butt ends and mitered corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pen {
    pub width: f32,
    pub round: bool,
}

pub(super) fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// `along` with another length.
fn sized(along: Vec2, length: f32) -> Vec2 {
    let scale = length as f64 / (along.x as f64).hypot(along.y as f64);
    vec2(
        (along.x as f64 * scale) as f32,
        (along.y as f64 * scale) as f32,
    )
}

/// The direction 90 degrees to the left of `along`.
fn left(along: Vec2) -> Vec2 {
    vec2(along.y, -along.x)
}

impl Part {
    pub fn points_mut(&mut self) -> &mut [Vec2] {
        match self {
            Self::Line(points) => points,
            Self::Conic(points, _) => points,
            Self::Cubic(points) => points,
        }
    }

    pub fn ends(&self) -> [Vec2; 2] {
        match self {
            Self::Line([a, b]) | Self::Conic([a, _, b], _) | Self::Cubic([a, _, _, b]) => [*a, *b],
        }
    }

    /// The place at `t` and the direction there.
    pub fn at(&self, t: f32) -> (Vec2, Vec2) {
        match self {
            Self::Line([a, b]) => (*a + (*b - *a) * t, *b - *a),
            Self::Conic([a, b, c], weight) => {
                let (heavy, bend) = (*b * *weight, 2. * (*weight - 1.));
                let place = ((*c - 2. * heavy + *a) * t + 2. * (heavy - *a)) * t + *a;
                let (across, first) = (*c - *a, (*b - *a) * *weight);
                let along =
                    ((across * *weight - across) * t + (across - first - first)) * t + first;
                (place / ((-bend * t + bend) * t + 1.), along)
            }
            Self::Cubic([a, b, c, d]) => {
                let place = ((*d + 3. * (*b - *c) - *a) * t + 3. * (*c - 2. * *b + *a)) * t
                    + 3. * (*b - *a);
                let along =
                    ((*d + 3. * (*b - *c) - *a) * t + 2. * (*c - 2. * *b + *a)) * t + (*b - *a);
                let along = match t {
                    0. if a == b => *c - *a,
                    1. if c == d => *d - *b,
                    _ => along,
                };
                (place * t + *a, along)
            }
        }
    }

    /// The piece of a conic between two places.
    pub fn cut(&self, from: f32, to: f32) -> Self {
        if [from, to] == [0., 1.] {
            return *self;
        }
        let ((start, along), (end, back)) = (self.at(from), self.at(to));
        let corner = start + along * (cross(back, start - end) / cross(along, back));
        let turn = along.normalized().dot(back.normalized());
        Self::Conic([start, corner, end], ((1. + turn) / 2.).sqrt())
    }

    /// The unit vector to the left of the part at `t`.
    fn normal(&self, t: f32) -> Vec2 {
        left(sized(self.at(t).1, 1.))
    }

    /// Where a curve starts to bend the other way.
    fn turns(&self) -> Vec<f32> {
        let Self::Cubic([a, b, c, d]) = self else {
            return Vec::new();
        };
        let (one, two, three) = (*b - *a, *c - 2. * *b + *a, *d + 3. * (*b - *c) - *a);
        roots(cross(two, three), cross(one, three), cross(one, two))
    }
}

/// The solutions of `a t² + b t + c = 0` between 0 and 1.
fn roots(a: f32, b: f32, c: f32) -> Vec<f32> {
    let inside = |t: &f32| *t > 0. && *t < 1.;
    if a == 0. {
        return [-c / b].into_iter().filter(inside).collect();
    }
    let under = b as f64 * b as f64 - 4. * a as f64 * c as f64;
    if under < 0. {
        return Vec::new();
    }
    let root = under.sqrt() as f32;
    let q = if b < 0. {
        -(b - root) / 2.
    } else {
        -(b + root) / 2.
    };
    let mut found: Vec<f32> = [q / a, c / q].into_iter().filter(inside).collect();
    found.sort_by(f32::total_cmp);
    found.dedup();
    found
}

/// The points of one side of the line, in the order in which the line is drawn.
#[derive(Default)]
struct Side {
    at: Vec2,
    edges: Vec<Edge>,
}

impl Side {
    fn line(&mut self, to: Vec2) {
        self.edges.push(Edge::Line([self.at, to]));
        self.at = to;
    }

    fn quad(&mut self, middle: Vec2, to: Vec2) {
        self.edges.push(Edge::Quad([self.at, middle, to]));
        self.at = to;
    }

    fn conic(&mut self, middle: Vec2, to: Vec2, weight: f32) {
        self.edges.push(Edge::Conic([self.at, middle, to], weight));
        self.at = to;
    }

    /// A round corner from one normal to the next, at most a quarter turn in each conic.
    fn round(&mut self, pivot: Vec2, from: Vec2, to: Vec2, radius: f32, right: bool) {
        let mut from = from;
        if from.dot(to) < 0. {
            let next = if right { -left(from) } else { left(from) };
            self.conic(
                pivot + (from + next) * radius,
                pivot + next * radius,
                FRAC_1_SQRT_2,
            );
            from = next;
        }
        let weight = ((1. + from.dot(to)) / 2.).max(0.).sqrt();
        let middle = (from + to).normalized() / weight;
        if from.dot(to) < 1. && (middle - from).length() > NEAR {
            self.conic(pivot + middle * radius, pivot + to * radius, weight);
        }
    }
}

const NEAR: f32 = 1. / 4096.;

impl Outline {
    fn add(&mut self, edges: impl IntoIterator<Item = Edge>) {
        for edge in edges {
            self.points += if matches!(edge, Edge::Line(_)) { 1 } else { 2 };
            self.edges.push(edge);
        }
    }

    /// Adds what a run of lines and arcs goes around.
    pub fn inside(&mut self, run: &Run) {
        self.points += 1;
        self.add(run.parts.iter().map(|part| match *part {
            Part::Line(points) => Edge::Line(points),
            Part::Conic(points, weight) => Edge::Conic(points, weight),
            Part::Cubic(_) => unreachable!("an area has only lines and arcs"),
        }));
        if let (Some(first), Some(last)) = (run.parts.first(), run.parts.last()) {
            let gap = [last.ends()[1], first.ends()[0]];
            if gap[0] != gap[1] {
                self.edges.push(Edge::Line(gap));
            }
        }
    }

    /// Adds the stroke of a run. `scale` is the number of pixels in a unit.
    pub fn stroke(&mut self, run: &Run, pen: Pen, scale: f32) {
        let radius = pen.width / 2.;
        let mut parts = run.parts.clone();
        if let (true, Some(first), Some(last)) = (run.closed, parts.first(), parts.last()) {
            let gap = [last.ends()[1], first.ends()[0]];
            if gap[0] != gap[1] {
                parts.push(Part::Line(gap));
            }
        }
        let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
            return;
        };
        let (start, start_normal) = (first.ends()[0], first.normal(0.));
        let mut sides = [
            Side {
                at: start + start_normal * radius,
                ..Side::default()
            },
            Side {
                at: start - start_normal * radius,
                ..Side::default()
            },
        ];
        let begin = [sides[0].at, sides[1].at];
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                let before = &parts[index - 1];
                join(
                    &mut sides,
                    pen,
                    part.ends()[0],
                    before.normal(1.),
                    part.normal(0.),
                );
            }
            if let Part::Line([_, end]) = part {
                let across = part.normal(1.) * radius;
                sides[0].line(*end + across);
                sides[1].line(*end - across);
                continue;
            }
            let turns = part.turns();
            for (from, to) in std::iter::once(0.)
                .chain(turns.iter().copied())
                .zip(turns.iter().copied().chain(std::iter::once(1.)))
            {
                for (side, radius) in sides.iter_mut().zip([radius, -radius]) {
                    follow(
                        side,
                        part,
                        from,
                        to,
                        radius,
                        0.25 / scale,
                        matches!(part, Part::Conic(..)),
                    );
                }
            }
        }
        let end = last.ends()[1];
        self.points += 1;
        if run.closed {
            join(&mut sides, pen, start, last.normal(1.), start_normal);
            self.points += 1;
            let [outer, inner] = sides;
            let gaps = [
                Edge::Line([outer.at, begin[0]]),
                Edge::Line([begin[1], inner.at]),
            ];
            self.add(outer.edges);
            self.add(inner.edges.into_iter().rev().map(Edge::reversed));
            self.edges.extend(gaps);
        } else {
            let [mut outer, inner] = sides;
            cap(&mut outer, pen, end, last.normal(1.), inner.at);
            self.add(outer.edges);
            self.add(inner.edges.into_iter().rev().map(Edge::reversed));
            let mut back = Side {
                at: begin[1],
                edges: Vec::new(),
            };
            cap(&mut back, pen, start, -start_normal, begin[0]);
            self.add(back.edges);
        }
    }
}

impl Edge {
    pub fn points_mut(&mut self) -> &mut [Vec2] {
        match self {
            Self::Line(points) => points,
            Self::Quad(points) | Self::Conic(points, _) => points,
        }
    }

    fn reversed(self) -> Self {
        match self {
            Self::Line([a, b]) => Self::Line([b, a]),
            Self::Quad([a, b, c]) => Self::Quad([c, b, a]),
            Self::Conic([a, b, c], weight) => Self::Conic([c, b, a], weight),
        }
    }
}

/// Ends the line at `end` and goes on to the other side.
fn cap(side: &mut Side, pen: Pen, end: Vec2, normal: Vec2, stop: Vec2) {
    if !pen.round {
        side.line(stop);
        return;
    }
    let (across, along) = (normal * pen.width / 2., -left(normal) * pen.width / 2.);
    side.conic(end + along + across, end + along, FRAC_1_SQRT_2);
    side.conic(end + along - across, stop, FRAC_1_SQRT_2);
}

/// Rounds the outer side of a corner, or extends it to a miter. The inner side goes through the corner itself.
fn join(sides: &mut [Side; 2], pen: Pen, pivot: Vec2, before: Vec2, after: Vec2) {
    let same = before.dot(after);
    if same >= 0. && (1. - same).abs() <= NEAR {
        return;
    }
    let right = cross(before, after) > 0.;
    let [first, second] = sides;
    let (outer, inner, sign) = if right {
        (first, second, 1.)
    } else {
        (second, first, -1.)
    };
    let radius = pen.width / 2.;
    if pen.round {
        outer.round(pivot, before * sign, after * sign, radius, right);
    } else {
        // Only right angles occur.
        let corner = pivot + (before + after) * sign * radius;
        if let Some(Edge::Line([_, end])) = outer.edges.last_mut() {
            *end = corner;
        }
        outer.at = corner;
    }
    inner.line(pivot);
    inner.line(pivot - after * sign * radius);
}

enum Meet {
    At(Vec2),
    Line { opposite: bool },
    Apart,
}

/// Where the tangents at both ends meet, if that is between them. The result is exact to the last bit where it can be:
/// a quarter circle must not look like more than a quarter.
fn meet(start: Vec2, along: Vec2, end: Vec2, back: Vec2, near: f32) -> Meet {
    let over = cross(along, back);
    if over == 0. {
        return Meet::Line {
            opposite: along.dot(back) < 0.,
        };
    }
    let between = start - end;
    let (first, second) = (cross(back, between), cross(along, between));
    if (first >= 0.) == (second >= 0.) {
        let far = to_line(start, end, end + back).max(to_line(end, start, start + along));
        return if far <= near {
            Meet::Line { opposite: false }
        } else {
            Meet::Apart
        };
    }
    Meet::At(start + along * (first / over))
}

/// The distance of a point to a line between two points.
fn to_line(point: Vec2, from: Vec2, to: Vec2) -> f32 {
    let along = to - from;
    let t = along.dot(point - from) / along.length_sq();
    let near = if (0. ..=1.).contains(&t) {
        from + along * t
    } else {
        from
    };
    (near - point).length()
}

/// Follows a part from `from` to `to` at a distance, with as few quadratic curves as the precision `near` allows.
fn follow(side: &mut Side, part: &Part, from: f32, to: f32, radius: f32, near: f32, met: bool) {
    let offset = |t: f32| {
        let (place, along) = part.at(t);
        let along = sized(along, radius.abs());
        (place, place + left(along) * radius.signum(), along)
    };
    let (middle, (_, start, along), (_, end, back)) = ((from + to) / 2., offset(from), offset(to));
    let (on_curve, target, _) = offset(middle);
    let found = meet(start, along, end, back, near);
    let mut met = met;
    match found {
        Meet::At(corner) => {
            met = true;
            if close(start, corner, end, on_curve, target, near) {
                side.quad(corner, end);
                return;
            }
        }
        Meet::Line { opposite } if met && !opposite => {
            side.line(end);
            return;
        }
        _ if !met
            && (matches!(found, Meet::Line { .. }) || (start - end).length() <= near)
            && to_line(target, start, end) < near =>
        {
            side.line(end);
            return;
        }
        _ => {}
    }
    if from < middle && middle < to {
        follow(side, part, from, middle, radius, near, met);
        follow(side, part, middle, to, radius, near, met);
    } else {
        side.line(end);
    }
}

/// Whether the quadratic curve passes the side of the part near enough. `target` is a point of that side.
fn close(start: Vec2, corner: Vec2, end: Vec2, on_curve: Vec2, target: Vec2, near: f32) -> bool {
    let (a, b) = (corner - start, corner - end);
    let (short, long) = if a.length_sq() > b.length_sq() {
        (b, a)
    } else {
        (a, b)
    };
    let blunt = sized(short, long.length_sq()).dot(long) <= 0.;
    let at = |t: f32| start * (1. - t) * (1. - t) + 2. * t * (1. - t) * corner + end * t * t;
    if (at(0.5) - target).length() <= near {
        return blunt;
    }
    let low = start.min(corner).min(end) - Vec2::splat(near);
    let high = start.max(corner).max(end) + Vec2::splat(near);
    if target.x < low.x || target.y < low.y || target.x > high.x || target.y > high.y {
        return false;
    }
    // Where the line from the part to its side crosses the quadratic curve.
    let ray = target - on_curve;
    let [a, b, c] = [start, corner, end].map(|point| cross(ray, point - on_curve));
    let found = roots(a - 2. * b + c, 2. * (b - a), a);
    let [t] = found[..] else { return false };
    (at(t) - target).length() <= near * (1. - (t - 0.5).abs() * 2.) && blunt
}
