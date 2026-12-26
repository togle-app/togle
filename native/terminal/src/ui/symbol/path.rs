//! Reads the path data of an svg into lines and curves.

use egui::{Vec2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

/// A line or a curve. A conic has two ends, the point where their tangents meet and the weight of that point: 1 for a
/// quadratic curve and less for a part of an ellipse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    Line([Vec2; 2]),
    Conic([Vec2; 3], f32),
    Cubic([Vec2; 4]),
}

/// Parts that follow each other. In a closed run a line joins the end and the start.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Run {
    pub parts: Vec<Part>,
    pub closed: bool,
}

/// Reads the commands that the design uses: move, line, curve, arc and close, relative and absolute.
pub(super) fn parse(data: &str) -> Vec<Run> {
    let mut reader = Reader(data.as_bytes());
    let mut runs: Vec<Run> = Vec::new();
    let (mut start, mut at) = (Vec2::ZERO, Vec2::ZERO);
    while let Some(letter) = reader.letter() {
        let command = letter.to_ascii_uppercase();
        if command == b'Z' {
            runs.last_mut().expect("a path starts with a move").closed = true;
            at = start;
            continue;
        }
        let mut first = true;
        while first || reader.number_follows() {
            let origin = if letter.is_ascii_lowercase() {
                at
            } else {
                Vec2::ZERO
            };
            if command == b'M' && first {
                at = origin + reader.point();
                start = at;
                runs.push(Run::default());
                first = false;
                continue;
            }
            if runs.last().is_none_or(|run| run.closed) {
                runs.push(Run::default());
            }
            let parts = &mut runs.last_mut().expect("a run is open").parts;
            let end = match command {
                b'M' | b'L' => origin + reader.point(),
                b'H' => vec2(origin.x + reader.number(), at.y),
                b'V' => vec2(at.x, origin.y + reader.number()),
                b'Q' => {
                    let (middle, end) = (origin + reader.point(), origin + reader.point());
                    parts.push(Part::Conic([at, middle, end], 1.));
                    end
                }
                b'C' => {
                    let points = [
                        at,
                        origin + reader.point(),
                        origin + reader.point(),
                        origin + reader.point(),
                    ];
                    parts.push(Part::Cubic(points));
                    points[3]
                }
                b'A' => {
                    let (radii, turn) = (reader.point(), reader.number());
                    let (large, clockwise) = (reader.flag(), reader.flag());
                    let end = origin + reader.point();
                    arc(at, radii, turn, large, clockwise, end, parts);
                    end
                }
                _ => panic!("unknown command {} in {data}", letter as char),
            };
            if matches!(command, b'M' | b'L' | b'H' | b'V') {
                parts.push(Part::Line([at, end]));
            }
            at = end;
            first = false;
        }
    }
    runs
}

/// An arc of an ellipse in pieces of at most a third of a turn. Radii that are too small grow, by the svg rules.
fn arc(
    from: Vec2,
    radii: Vec2,
    turn: f32,
    large: bool,
    clockwise: bool,
    to: Vec2,
    parts: &mut Vec<Part>,
) {
    if radii.x == 0. || radii.y == 0. || from == to {
        parts.push(Part::Line([from, to]));
        return;
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    let upright = |point: Vec2| vec2(cos * point.x + sin * point.y, cos * point.y - sin * point.x);
    let mut radii = radii.abs();
    let short = (upright((from - to) * 0.5) / radii).length_sq();
    if short > 1. {
        radii *= short.sqrt();
    }
    // In these units the ellipse is a circle with the radius 1.
    let shrink = Vec2::splat(1.) / radii;
    let (a, b) = (upright(from) * shrink, upright(to) * shrink);
    let across = b - a;
    let mut away = (1_f32 / across.length_sq() - 0.25).max(0.).sqrt();
    if large == clockwise {
        away = -away;
    }
    let across = across * away;
    let center = (a + b) * 0.5 + vec2(-across.y, across.x);
    let begin = (a - center).angle();
    let mut sweep = (b - center).angle() - begin;
    if clockwise && sweep < 0. {
        sweep += TAU;
    } else if !clockwise && sweep > 0. {
        sweep -= TAU;
    }
    let count = (sweep / (TAU / 3.)).abs().ceil();
    let step = sweep / count;
    let (reach, weight) = ((step * 0.5).tan(), (0.5_f32 + step.cos() * 0.5).sqrt());
    // The quarters of a circle on whole numbers stay on whole numbers.
    let whole = |number: f32| number.fract() == 0.;
    let round = (FRAC_PI_2 - step.abs()).abs() < NEAR
        && [radii.x, radii.y, to.x, to.y].into_iter().all(whole);
    let place = |unit: Vec2| {
        let point = unit * radii;
        let point = vec2(cos * point.x - sin * point.y, sin * point.x + cos * point.y);
        if round { point.round() } else { point }
    };
    let (mut last, mut turn) = (from, begin);
    for index in 1..=count as usize {
        turn += step;
        let there = Vec2::angled(turn);
        let there = vec2(near_zero(there.x), near_zero(there.y));
        let unit = there + center;
        let corner = place(unit + vec2(reach * there.y, -reach * there.x));
        let end = if index == count as usize {
            to
        } else {
            place(unit)
        };
        parts.push(Part::Conic([last, corner, end], weight));
        last = end;
    }
}

const NEAR: f32 = 1. / 4096.;

fn near_zero(number: f32) -> f32 {
    if number.abs() <= NEAR { 0. } else { number }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn skip(&mut self) {
        let blank = self
            .0
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b',' | b'\n'))
            .count();
        self.0 = &self.0[blank..];
    }

    fn letter(&mut self) -> Option<u8> {
        self.skip();
        let (letter, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*letter)
    }

    fn number_follows(&mut self) -> bool {
        self.skip();
        self.0
            .first()
            .is_some_and(|byte| !byte.is_ascii_alphabetic())
    }

    /// A number ends where the next one starts, so `1-.5.5` holds three.
    fn number(&mut self) -> f32 {
        self.skip();
        let mut dots = 0;
        let length = self
            .0
            .iter()
            .enumerate()
            .take_while(|(index, byte)| match byte {
                b'0'..=b'9' => true,
                b'-' | b'+' => *index == 0,
                b'.' => {
                    dots += 1;
                    dots == 1
                }
                _ => false,
            })
            .count();
        let (number, rest) = self.0.split_at(length);
        self.0 = rest;
        std::str::from_utf8(number)
            .ok()
            .and_then(|number| number.parse().ok())
            .expect("a number")
    }

    fn point(&mut self) -> Vec2 {
        vec2(self.number(), self.number())
    }

    /// The flags of an arc are single digits that can stand without a space.
    fn flag(&mut self) -> bool {
        match self.letter() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => panic!("a flag is 0 or 1"),
        }
    }
}
