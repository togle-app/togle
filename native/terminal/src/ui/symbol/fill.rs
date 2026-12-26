//! Fills an outline with the steps of a browser's rasterizer, so that the edges get the same grays: corners sit on
//! quarters of a pixel row, a curve is a few straight lines, and a row is filled between the places where its lines
//! enter and leave it.

use super::stroke::{Edge, Outline};
use egui::{Rect, Vec2};

/// How much of each pixel is covered, from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cover {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<f32>,
}

impl Cover {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0.; width * height],
        }
    }

    pub fn pixel(&mut self, x: i32, y: i32) -> Option<&mut f32> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < self.width).then(|| self.pixels.get_mut(y * self.width + x))?
    }
}

/// Lines that go down one after the other. `y` counts quarters of a pixel.
struct Chain {
    points: Vec<(f32, i32)>,
    winding: i32,
    at: usize,
    x: f32,
}

impl Chain {
    fn top(&self) -> i32 {
        self.points[0].1
    }

    /// The end of the current line.
    fn bottom(&self) -> i32 {
        self.points[self.at + 1].1
    }

    /// The way to the right in a quarter row.
    fn step(&self) -> f32 {
        let (from, to) = (self.points[self.at], self.points[self.at + 1]);
        (to.0 - from.0) / (to.1 - from.1) as f32
    }
}

fn quarter(y: f32) -> i32 {
    (y * 4. + 0.5 + 1e-4).floor() as i32
}

/// Fills `outline`, whose points are in pixels, on top of `cover`.
pub(super) fn fill(outline: &Outline, cover: &mut Cover) {
    let mut chains: Vec<Chain> = Vec::new();
    let mut bounds = Rect::NOTHING;
    let mut quads = Vec::new();
    for edge in &outline.edges {
        match *edge {
            Edge::Line([a, b]) => {
                bounds.extend_with(a.to_pos2());
                bounds.extend_with(b.to_pos2());
                chain(vec![(a.x, quarter(a.y)), (b.x, quarter(b.y))], &mut chains);
            }
            Edge::Quad(points) => quads.push(points),
            Edge::Conic(points, weight) => conic(points, weight, &mut quads),
        }
    }
    for points in quads {
        for point in points {
            bounds.extend_with(point.to_pos2());
        }
        quad(points, &mut chains);
    }
    if chains.is_empty() {
        return;
    }
    chains.sort_by(|a, b| {
        a.top()
            .cmp(&b.top())
            .then(a.x.total_cmp(&b.x))
            .then(a.step().total_cmp(&b.step()))
    });
    let mut mask = Cover::new(cover.width, cover.height);
    let rows = bounds.max.y.ceil() as i32 - bounds.min.y.floor() as i32;
    walk(chains, outline.points as i32 > rows * 2, &mut mask);
    for (cover, more) in cover.pixels.iter_mut().zip(mask.pixels) {
        *cover = 1. - (1. - *cover) * (1. - more.min(1.));
    }
}

/// Adds a line that goes down, whatever direction it has.
fn chain(mut points: Vec<(f32, i32)>, chains: &mut Vec<Chain>) {
    let mut winding = 1;
    if points[0].1 > points[points.len() - 1].1 {
        points.reverse();
        winding = -1;
    }
    points.dedup_by(|next, last| next.1 == last.1);
    if points.len() > 1 {
        chains.push(Chain {
            x: points[0].0,
            points,
            winding,
            at: 0,
        });
    }
}

/// Replaces a conic with quadratic curves that stay within a quarter of a pixel.
pub(super) fn conic([a, b, c]: [Vec2; 3], weight: f32, quads: &mut Vec<[Vec2; 3]>) {
    let less = weight - 1.;
    let mut far = (less / (4. * (2. + less)) * (a - 2. * b + c)).length();
    let mut halves = vec![([a, b, c], weight)];
    while far > 0.25 {
        far /= 4.;
        halves = halves
            .into_iter()
            .flat_map(|(points, weight)| halve(points, weight))
            .collect();
    }
    quads.extend(halves.into_iter().map(|(points, _)| points));
}

fn halve([a, b, c]: [Vec2; 3], weight: f32) -> [([Vec2; 3], f32); 2] {
    let over = 1. / (1. + weight);
    let (first, second) = ((a + b * weight) * over, (b * weight + c) * over);
    let middle = (first + second) / 2.;
    let weight = ((1. + weight) / 2.).sqrt();
    [([a, first, middle], weight), ([middle, second, c], weight)]
}

/// Splits a quadratic curve at its highest or lowest point and draws each half as a few lines.
fn quad([a, b, c]: [Vec2; 3], chains: &mut Vec<Chain>) {
    if (a.y - b.y) * (b.y - c.y) < 0. {
        let t = (a.y - b.y) / (a.y - 2. * b.y + c.y);
        if t > 0. && t < 1. {
            let (mut first, mut second) = (a + (b - a) * t, b + (c - b) * t);
            let middle = first + (second - first) * t;
            first.y = middle.y;
            second.y = middle.y;
            half([a, first, middle], chains);
            half([middle, second, c], chains);
            return;
        }
    }
    half([a, b, c], chains);
}

fn half(points: [Vec2; 3], chains: &mut Vec<Chain>) {
    let [a, b, c] = if points[0].y > points[2].y {
        [points[2], points[1], points[0]]
    } else {
        points
    };
    let bend = ((2. * b - a - c) / 4.).abs();
    let bend = bend.max_elem() + bend.min_elem() / 2.;
    let doubled = ((bend * 8. + 0.5) as u32)
        .checked_ilog2()
        .map_or(0, |log| log.div_ceil(2))
        .max(1);
    let count = 1 << doubled;
    let mut line = vec![(a.x, quarter(a.y))];
    // The points between the ends move as far as the first one did.
    let moved = quarter(a.y) as f32 / 4. - a.y;
    let end = quarter(c.y);
    let mut last = a.y;
    for index in 1..=count {
        let t = index as f32 / count as f32;
        let next = a * (1. - t) * (1. - t) + 2. * t * (1. - t) * b + c * t * t;
        let from = line[line.len() - 1];
        let y = next.y + moved;
        let to = if index == count {
            (c.x, end)
        } else if next.y - last >= 2. {
            // A long line ends on a whole row.
            let row = (y.round() * 4.).min(end as f32);
            let slope = (next.x - from.0) / (y - from.1 as f32 / 4.);
            (next.x - slope * (y - row / 4.), row as i32)
        } else {
            (next.x, quarter(y).min(end))
        };
        if to.1 > from.1 {
            line.push(to);
        }
        last = next.y;
    }
    if line.len() > 1 {
        let winding = if points[0].y > points[2].y { -1 } else { 1 };
        chains.push(Chain {
            x: line[0].0,
            points: line,
            winding,
            at: 0,
        });
    }
}

/// Goes down from row to row. A row is cut into quarters only where a line starts, ends or is about to cross another,
/// and with `quick` not even for a crossing.
fn walk(chains: Vec<Chain>, quick: bool, mask: &mut Cover) {
    let mut waiting = chains.into_iter().peekable();
    let mut y = waiting.peek().map_or(0, Chain::top);
    let mut next_stop = i32::MAX;
    let mut active: Vec<Chain> = Vec::new();
    let stop_at = |stop: i32, y: i32, next: &mut i32| {
        if stop > y {
            *next = stop.min(*next);
        }
    };
    let crosses =
        |chain: &Chain, before: &Chain| before.x + before.step() * 4. > chain.x + chain.step() * 4.;
    loop {
        // Lines that start here.
        while let Some(chain) = waiting.next_if(|chain| chain.top() <= y) {
            stop_at(chain.bottom(), y, &mut next_stop);
            let place = active
                .iter()
                .rposition(|other| other.x <= chain.x)
                .map_or(0, |index| index + 1);
            if place > 0 && crosses(&chain, &active[place - 1]) {
                next_stop = next_stop.min(y + 1);
            }
            active.insert(place, chain);
        }
        if let Some(chain) = waiting.peek() {
            stop_at(chain.top(), y, &mut next_stop);
        }
        if active.is_empty() {
            match waiting.peek() {
                Some(chain) => {
                    y = chain.top();
                    next_stop = i32::MAX;
                    continue;
                }
                None => return,
            }
        }
        let end = next_stop.min((y.div_euclid(4) + 1) * 4);
        let tall = match end - y {
            1 | 3 => 1,
            tall => tall,
        };
        let end = y + tall;
        next_stop = i32::MAX;
        let mut winding = 0;
        let mut enter = (0., 0.);
        let mut kept: Vec<Chain> = Vec::with_capacity(active.len());
        let mut furthest = f32::MIN;
        for mut chain in active.drain(..) {
            let from = chain.x;
            chain.x += chain.step() * tall as f32;
            let to = chain.x;
            let inside = winding != 0;
            winding += chain.winding;
            if !inside && winding != 0 {
                enter = (from, to);
            } else if inside && winding == 0 {
                between(enter, (from, to), y.div_euclid(4), tall as f32 / 4., mask);
            }
            while chain.bottom() <= end && chain.at + 2 < chain.points.len() {
                chain.at += 1;
                chain.x = chain.points[chain.at].0;
            }
            if chain.bottom() <= end {
                continue;
            }
            stop_at(chain.bottom(), end, &mut next_stop);
            let place = if chain.x < furthest {
                kept.iter()
                    .rposition(|other| other.x <= chain.x)
                    .map_or(0, |index| index + 1)
            } else {
                furthest = chain.x;
                kept.len()
            };
            if !quick && place > 0 && crosses(&chain, &kept[place - 1]) {
                next_stop = next_stop.min(end + 1);
            }
            kept.insert(place, chain);
        }
        active = kept;
        y = end;
    }
}

/// Fills a part of a row between two lines, each given by its `x` at the top and at the bottom.
fn between(mut left: (f32, f32), mut right: (f32, f32), row: i32, tall: f32, mask: &mut Cover) {
    if left.0 > right.0 || row < 0 || row as usize >= mask.height {
        return;
    }
    if left.1 > right.1 {
        // They cross. Both go to the place where they meet.
        let (up, down) = (right.0 - left.0, left.1 - right.1);
        let meet = left.0 + (left.1 - left.0) * up / (up + down);
        left.1 = meet;
        right.1 = meet;
    }
    let first = left.0.min(left.1).floor().max(0.) as usize;
    let last = (right.0.max(right.1).ceil().max(0.) as usize).min(mask.width);
    let line = &mut mask.pixels[row as usize * mask.width..][..mask.width];
    for (x, pixel) in line.iter_mut().enumerate().take(last).skip(first) {
        let x = x as f32;
        let covered =
            (behind(left, x + 1.) - behind(left, x)) - (behind(right, x + 1.) - behind(right, x));
        *pixel += covered.clamp(0., 1.) * tall;
    }
}

/// The area to the left of `x` and to the right of a line that crosses a row.
fn behind((from, to): (f32, f32), x: f32) -> f32 {
    let (from, to) = (from.min(to), from.max(to));
    if x <= from {
        0.
    } else if x >= to {
        x - (from + to) / 2.
    } else {
        (x - from) * (x - from) / (2. * (to - from))
    }
}
