//! Lines that are not wider than a pixel. A browser gives them no outline: it draws lines of one pixel and makes them
//! lighter.

use super::fill::{Cover, conic};
use super::path::{Part, Run};
use egui::{Vec2, vec2};
use std::f32::consts::PI;

/// Draws a run whose points are in pixels on top of `cover`.
pub(super) fn trace(run: &Run, round: bool, alpha: f32, cover: &mut Cover) {
    let mut parts = run.parts.clone();
    let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
        return;
    };
    if run.closed {
        parts.push(Part::Line([last.ends()[1], first.ends()[0]]));
    } else if round {
        let last = parts.len() - 1;
        extend(parts[0].points_mut().iter_mut());
        extend(parts[last].points_mut().iter_mut().rev());
    }
    for part in &parts {
        for ends in lines(part).windows(2) {
            line(ends[0], ends[1], alpha, cover);
        }
    }
}

/// Moves the first point away from the others. A round end becomes a straight one with the same area.
fn extend<'a>(points: impl Iterator<Item = &'a mut Vec2>) {
    let mut points: Vec<&mut Vec2> = points.collect();
    let first = *points[0];
    let away = points.iter().map(|point| first - **point);
    let away = away.into_iter().find(|away| *away != Vec2::ZERO);
    let away = away.unwrap_or(vec2(1., 0.)).normalized() * (PI / 8.);
    // A point of a curve that is at the same place moves too.
    for point in points.iter_mut().take_while(|point| ***point == first) {
        **point += away;
    }
}

/// The points between which a part is drawn as straight lines.
fn lines(part: &Part) -> Vec<Vec2> {
    match *part {
        Part::Line(points) => points.into(),
        Part::Conic(points, weight) => {
            let mut quads = Vec::new();
            conic(points, weight, &mut quads);
            let mut points = vec![points[0]];
            for [a, b, c] in quads {
                let bend = ((a + c) / 2. - b).abs().ceil();
                let bend = bend.max_elem() as u32 + bend.min_elem() as u32 / 2;
                let count = 1 << ((33 - bend.leading_zeros()) / 2).min(5);
                points.extend((1..=count).map(|index| {
                    let t = index as f32 / count as f32;
                    ((a - 2. * b + c) * t + 2. * (b - a)) * t + a
                }));
            }
            points
        }
        Part::Cubic([a, b, c, d]) => {
            let bend = |point: Vec2, near: Vec2, far: Vec2| {
                (point - (2. * near + far) / 3.).abs().max_elem()
            };
            let bend = bend(b, a, d).max(bend(c, d, a));
            let mut count = 1;
            let mut limit = 0.125;
            while bend >= limit && count < 512 {
                count *= 2;
                limit *= 4.;
            }
            let place = |t: f32| {
                let first = d + 3. * (b - c) - a;
                ((first * t + 3. * (c - 2. * b + a)) * t + 3. * (b - a)) * t + a
            };
            let inner = (1..count).map(|index| place(index as f32 / count as f32));
            std::iter::once(a)
                .chain(inner)
                .chain(std::iter::once(d))
                .collect()
        }
    }
}

/// Draws a straight line one pixel wide. It steps along its longer direction and shares each step between two pixels.
/// Like a browser it counts in 1/64 of a pixel along the line and in 1/65536 across.
fn line(from: Vec2, to: Vec2, alpha: f32, cover: &mut Cover) {
    let sixty_fourths = |point: Vec2| [(point.x * 64.) as i32, (point.y * 64.) as i32];
    let (mut from, mut to) = (sixty_fourths(from), sixty_fourths(to));
    // The direction in which it steps.
    let along = usize::from((to[0] - from[0]).abs() <= (to[1] - from[1]).abs());
    let across = 1 - along;
    if from[along] > to[along] {
        std::mem::swap(&mut from, &mut to);
    }
    if from == to {
        return;
    }
    let slope = ((to[across] - from[across]) << 16) / (to[along] - from[along]);
    let (first, last) = (from[along] >> 6, (to[along] + 63) >> 6);
    let mut place =
        (from[across] << 10) + ((slope * (32 - (from[along] & 63)) + 32) >> 6) + (1 << 15);
    for step in first..last {
        // How much of the first and the last step the line covers.
        let part = (to[along].min((step + 1) << 6)) - from[along].max(step << 6);
        let (pixel, share) = (place >> 16, (place >> 8) & 255);
        for (pixel, share) in [(pixel - 1, 255 - share), (pixel, share)] {
            let share = ((share * part) >> 6) as f32 / 255. * alpha;
            let [x, y] = if along == 0 {
                [step, pixel]
            } else {
                [pixel, step]
            };
            if let Some(pixel) = cover.pixel(x, y) {
                *pixel = 1. - (1. - *pixel) * (1. - share);
            }
        }
        place += slope;
    }
}
