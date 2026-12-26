//! Fills, borders, shadows and washes of a box.
use egui::{
    Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
    epaint::{RectShape, WHITE_UV, tessellator::path::rounded_rectangle},
    pos2, vec2,
};
use std::f32::consts::FRAC_PI_2;

/// A soft shadow, by the values of CSS.
#[derive(Clone, Copy, Debug)]
pub struct Shade {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color32,
}

/// A fill that changes from one color to another.
#[derive(Clone, Copy, Debug)]
pub enum Wash {
    /// In the direction of a CSS angle. 180 goes down and 90 goes right.
    Linear {
        degrees: f32,
        from: Color32,
        to: Color32,
    },
    /// Around a point of the box. Center and radius are parts of its size.
    Radial {
        center: [f32; 2],
        radius: [f32; 2],
        from: Color32,
        to: Color32,
    },
}

/// How a box looks.
#[derive(Clone, Debug)]
pub struct Skin {
    pub fill: Color32,
    pub wash: Option<Wash>,
    /// Top, right, bottom and left.
    pub edge: [Color32; 4],
    /// The border is a row of short lines.
    pub dashed: bool,
    /// The color of the text and icons in it.
    pub ink: Option<Color32>,
    /// Top left, top right, bottom right and bottom left.
    pub radius: [f32; 4],
    pub shades: Vec<Shade>,
    /// A line inside the box: where it is moved to, its width and its color.
    pub inset: Option<([f32; 2], f32, Color32)>,
    pub opacity: f32,
}

impl Default for Skin {
    fn default() -> Self {
        Self {
            fill: Color32::TRANSPARENT,
            wash: None,
            edge: [Color32::TRANSPARENT; 4],
            dashed: false,
            ink: None,
            radius: [0.; 4],
            shades: Vec::new(),
            inset: None,
            opacity: 1.,
        }
    }
}

impl Skin {
    pub fn fill(&mut self, fill: Color32) -> &mut Self {
        self.fill = fill;
        self
    }

    pub fn ink(&mut self, ink: Color32) -> &mut Self {
        self.ink = Some(ink);
        self
    }

    pub fn edge(&mut self, edge: Color32) -> &mut Self {
        self.edge = [edge; 4];
        self
    }

    pub fn opacity(&mut self, opacity: f32) -> &mut Self {
        self.opacity = opacity;
        self
    }

    /// Whether both have the same colors.
    pub(super) fn same(&self, other: &Self) -> bool {
        self.fill == other.fill
            && self.edge == other.edge
            && self.ink == other.ink
            && self.opacity == other.opacity
    }

    pub(super) fn toned(&self, tone: &Tone) -> Self {
        let mut skin = self.clone();
        if tone.part() >= 1. {
            return skin;
        }
        skin.fill = tone.of(skin.fill);
        skin.edge = skin.edge.map(|edge| tone.of(edge));
        for shade in &mut skin.shades {
            shade.color = shade.color.gamma_multiply(tone.part());
        }
        if let Some((_, _, color)) = &mut skin.inset {
            *color = tone.of(*color);
        }
        skin.wash = skin.wash.map(|wash| match wash {
            Wash::Linear { degrees, from, to } => Wash::Linear {
                degrees,
                from: tone.of(from),
                to: tone.of(to),
            },
            Wash::Radial {
                center,
                radius,
                from,
                to,
            } => Wash::Radial {
                center,
                radius,
                from: tone.of(from),
                to: tone.of(to),
            },
        });
        skin
    }

    /// Part of the way to another look.
    pub(super) fn toward(&self, other: &Self, part: f32) -> Self {
        if part >= 1. {
            return other.clone();
        }
        let mix = |a: Color32, b: Color32| {
            // From nothing, a color comes in without passing through black.
            let [a, b] = match (a.a(), b.a()) {
                (0, _) => [clear(b), b],
                (_, 0) => [a, clear(a)],
                _ => [a, b],
            };
            a.lerp_to_gamma(b, part)
        };
        let mut skin = if part < 0.5 { self } else { other }.clone();
        skin.fill = mix(self.fill, other.fill);
        for side in 0..4 {
            skin.edge[side] = mix(self.edge[side], other.edge[side]);
        }
        skin.ink = match (self.ink, other.ink) {
            (Some(a), Some(b)) => Some(mix(a, b)),
            (_, ink) => ink,
        };
        skin.opacity = self.opacity + (other.opacity - self.opacity) * part;
        skin
    }
}

fn clear(_: Color32) -> Color32 {
    Color32::TRANSPARENT
}

/// How a faded group changes its colors. A browser paints such a group first
/// and fades the result, so its text doesn't let the box behind it through.
/// The same comes out when each color moves toward the one behind the group.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tone {
    part: f32,
    add: [f32; 3],
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            part: 1.,
            add: [0.; 3],
        }
    }
}

impl Tone {
    /// How much of the group shows.
    pub fn part(&self) -> f32 {
        self.part
    }

    pub fn fade(self, opacity: f32, back: Color32) -> Self {
        if opacity >= 1. {
            return self;
        }
        let back = [back.r(), back.g(), back.b()].map(f32::from);
        let mut add = [0.; 3];
        for (side, add) in add.iter_mut().enumerate() {
            *add = (1. - opacity) * back[side] + opacity * self.add[side];
        }
        Self {
            part: self.part * opacity,
            add,
        }
    }

    pub fn of(&self, color: Color32) -> Color32 {
        if self.part >= 1. || color.a() == 0 {
            return color;
        }
        if self.part <= 0. {
            // It can lie over a box of another color.
            return Color32::TRANSPARENT;
        }
        let alpha = f32::from(color.a()) / 255.;
        let side = |value: u8, add: f32| (f32::from(value) * self.part + add * alpha).round() as u8;
        Color32::from_rgba_premultiplied(
            side(color.r(), self.add[0]),
            side(color.g(), self.add[1]),
            side(color.b(), self.add[2]),
            color.a(),
        )
    }
}

/// A color over an opaque one.
pub(super) fn over(top: Color32, back: Color32) -> Color32 {
    let rest = 1. - f32::from(top.a()) / 255.;
    let side = |top: u8, back: u8| (f32::from(top) + f32::from(back) * rest).round() as u8;
    Color32::from_rgb(
        side(top.r(), back.r()),
        side(top.g(), back.g()),
        side(top.b(), back.b()),
    )
}

/// A mix of two colors, as `color-mix(in srgb, a part, b)`.
pub fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    b.lerp_to_gamma(a, part)
}

/// The box on whole device pixels, as a browser paints it.
pub fn snap(rect: Rect, ppp: f32) -> Rect {
    let snap = |value: f32| (value * ppp + 0.5).floor() / ppp;
    Rect::from_min_max(
        pos2(snap(rect.left()), snap(rect.top())),
        pos2(snap(rect.right()), snap(rect.bottom())),
    )
}

/// The width that a browser gives a border: whole device pixels, at least one.
pub fn border_width(width: f32, ppp: f32) -> f32 {
    if width <= 0. {
        0.
    } else {
        (width * ppp + 0.01).floor().max(1.) / ppp
    }
}

fn corners(rect: Rect, radius: [f32; 4]) -> CornerRadius {
    let most = rect.width().min(rect.height()) / 2.;
    let [nw, ne, se, sw] = radius.map(|side| side.min(most).round() as u8);
    CornerRadius { nw, ne, sw, se }
}

/// The shapes of a shadow, below a box with these corners.
fn cast(rect: Rect, radius: [f32; 4], shade: &Shade) -> Vec<Shape> {
    let place = rect.translate(vec2(shade.x, shade.y)).expand(shade.spread);
    let (wide, high) = (place.width(), place.height());
    let strength = f32::from(shade.color.a()) / 255.;
    if wide.min(high) <= 0. || strength <= 0. {
        return Vec::new();
    }
    let round = |more: f32| {
        let more = more + shade.spread;
        radius.map(|side| if side > 0. { (side + more).max(0.) } else { 0. })
    };
    if shade.blur <= 0. {
        let round = corners(place, round(0.));
        return vec![RectShape::filled(place, round, shade.color).into()];
    }
    // A browser blurs along a bell curve whose deviation is half of the blur,
    // egui fades in a straight line. A short and a long line together follow
    // the curve. Each has the strength that gives the whole one over both.
    let half = (1. - (1. - strength).sqrt()) / strength;
    let layer = |part: f32| {
        let fade = part * shade.blur;
        // A box narrower than the fade casts a wider and weaker shadow.
        let more = |length: f32| (fade - length).max(0.);
        let weak = wide.min(fade) / fade * high.min(fade) / fade;
        let grown = place.expand2(vec2(more(wide), more(high)) / 2.);
        let round = corners(grown, round(more(wide.min(high)) / 2.));
        RectShape::filled(grown, round, shade.color.gamma_multiply(half * weak))
            .with_blur_width(fade.min(wide).min(high))
            .into()
    };
    vec![layer(1.), layer(2.2)]
}

pub(super) fn paint(painter: &Painter, rect: Rect, borders: [f32; 4], skin: &Skin) {
    let round = corners(rect, skin.radius);
    for shade in &skin.shades {
        painter.extend(cast(rect, skin.radius, shade));
    }
    let visible: Vec<usize> = (0..4)
        .filter(|&side| borders[side] > 0. && skin.edge[side].a() > 0)
        .collect();
    let even = visible.len() == 4
        && borders.windows(2).all(|pair| pair[0] == pair[1])
        && skin.edge.windows(2).all(|pair| pair[0] == pair[1]);
    let square = round == CornerRadius::ZERO;
    if even || visible.is_empty() || square {
        if skin.fill != Color32::TRANSPARENT {
            painter.rect_filled(rect, round, skin.fill);
        }
        if let Some(wash) = &skin.wash {
            painter.add(washed(rect, round, wash));
        }
        inset(painter, rect, round, borders, skin);
        if even && skin.dashed {
            dashes(painter, rect, round, borders[0], skin.edge[0]);
        } else if even {
            let stroke = Stroke::new(borders[0], skin.edge[0]);
            painter.rect_stroke(rect, round, stroke, StrokeKind::Inside);
        } else {
            for side in visible {
                let mut line = rect;
                match side {
                    0 => line.max.y = line.min.y + borders[0],
                    1 => line.min.x = line.max.x - borders[1],
                    2 => line.min.y = line.max.y - borders[2],
                    _ => line.max.x = line.min.x + borders[3],
                }
                painter.rect_filled(line, 0, skin.edge[side]);
            }
        }
        return;
    }
    painter.add(uneven(
        rect,
        round,
        borders,
        skin,
        painter.pixels_per_point(),
    ));
    inset(painter, rect, round, borders, skin);
}

/// A round box whose sides differ. The sides at a corner meet on the line from
/// the outer corner to the inner one, and the curve inside is as much flatter
/// as each side is wide. Every pixel there gets the part that each one covers.
fn uneven(rect: Rect, round: CornerRadius, borders: [f32; 4], skin: &Skin, ppp: f32) -> Shape {
    const STEPS: usize = 6;
    let [top, right, bottom, left] = skin.edge.map(|edge| match (edge.a(), skin.fill.a()) {
        (0, _) => skin.fill,
        (_, 255) => over(edge, skin.fill),
        _ => edge,
    });
    let mut mesh = Mesh::default();
    let mut add = |x: [f32; 2], y: [f32; 2], color: Color32| {
        if color.a() > 0 && x[1] > x[0] && y[1] > y[0] {
            let cell = Rect::from_x_y_ranges(x[0]..=x[1], y[0]..=y[1]);
            mesh.add_colored_rect(cell, color);
        }
    };
    let widest = borders.into_iter().fold(0., f32::max);
    let curve = [round.nw, round.ne, round.se, round.sw].map(f32::from);
    let size = curve.into_iter().fold(widest, f32::max);
    let most = (rect.width().min(rect.height()) / 2. * ppp).floor();
    let count = (size * ppp).ceil().min(most);
    let size = count / ppp;
    let (x, y) = (rect.x_range(), rect.y_range());
    let [xa, xb] = [x.min + size, x.max - size];
    let [ya, yb] = [y.min + size, y.max - size];
    add([xa, xb], [y.min, y.min + borders[0]], top);
    add([xa, xb], [y.min + borders[0], ya], skin.fill);
    add([x.min, x.min + borders[3]], [ya, yb], left);
    add(
        [x.min + borders[3], x.max - borders[1]],
        [ya, yb],
        skin.fill,
    );
    add([x.max - borders[1], x.max], [ya, yb], right);
    add([xa, xb], [yb, y.max - borders[2]], skin.fill);
    add([xa, xb], [y.max - borders[2], y.max], bottom);
    let corners = [
        (
            [false, false],
            curve[0],
            [borders[3], borders[0]],
            [left, top],
        ),
        (
            [true, false],
            curve[1],
            [borders[1], borders[0]],
            [right, top],
        ),
        (
            [true, true],
            curve[2],
            [borders[1], borders[2]],
            [right, bottom],
        ),
        (
            [false, true],
            curve[3],
            [borders[3], borders[2]],
            [left, bottom],
        ),
    ];
    let step = 1. / (ppp * STEPS as f32);
    for ([far, low], radius, width, edge) in corners {
        // What stands at a place counted from the outer corner.
        let part = |at: [f32; 2]| {
            let from = at.map(|at| radius - at);
            if from.iter().all(|&from| from > 0.) && from[0].hypot(from[1]) > radius {
                return Color32::TRANSPARENT;
            }
            let bend = width.map(|width| (radius - width).max(0.));
            let [x, y] = [0, 1].map(|i| (width[i] + bend[i] - at[i]) / bend[i].max(0.001));
            let within = at[0] >= width[0] && at[1] >= width[1];
            if within && (x <= 0. || y <= 0. || x.hypot(y) <= 1.) {
                skin.fill
            } else if at[1] * width[0] < at[0] * width[1] {
                edge[1]
            } else {
                edge[0]
            }
        };
        for row in 0..count as usize {
            let line = row as f32 / ppp;
            for cell in 0..count as usize {
                let start = cell as f32 / ppp;
                let mut sum = [0_f32; 4];
                for place in 0..STEPS * STEPS {
                    let x = start + ((place % STEPS) as f32 + 0.5) * step;
                    let y = line + ((place / STEPS) as f32 + 0.5) * step;
                    let color = part([x, y]).to_array();
                    for (sum, part) in sum.iter_mut().zip(color) {
                        *sum += f32::from(part);
                    }
                }
                let [r, g, b, a] = sum.map(|sum| (sum / (STEPS * STEPS) as f32).round() as u8);
                let place = |low: f32, high: f32, far: bool, at: f32| {
                    if far {
                        [high - at - 1. / ppp, high - at]
                    } else {
                        [low + at, low + at + 1. / ppp]
                    }
                };
                add(
                    place(x.min, x.max, far, start),
                    place(y.min, y.max, low, line),
                    Color32::from_rgba_premultiplied(r, g, b, a),
                );
            }
        }
    }
    Shape::mesh(mesh)
}

/// The length of a round corner as a browser counts it: along straight lines
/// that stay within half a point of it.
fn turn(radius: f32) -> f32 {
    let (mut angle, mut lines) = (FRAC_PI_2, 1.);
    while radius * (1. - (angle / 2.).cos()) > 0.5 {
        angle /= 2.;
        lines *= 2.;
    }
    lines * 2. * radius * (angle / 2.).sin()
}

/// How far apart short lines of this length start on a way around a box, so
/// that they are spread evenly with gaps close to `gap`.
fn period(way: f32, line: f32, gap: f32) -> f32 {
    let way = way.floor();
    let few = (way / (line + gap)).floor().max(1.);
    let gap_of = |count: f32| (way - count * line) / count;
    let (wide, tight) = (gap_of(few), gap_of(few + 1.));
    let count = if tight <= 0. || (wide - gap).abs() < (tight - gap).abs() {
        few
    } else {
        few + 1.
    };
    way / count
}

/// `border-style: dashed`. It starts after the top left corner and goes
/// around with the clock.
fn dashes(painter: &Painter, rect: Rect, round: CornerRadius, width: f32, color: Color32) {
    let ppp = painter.pixels_per_point();
    let [nw, ne, se, sw] = [round.nw, round.ne, round.se, round.sw].map(f32::from);
    let line = rect.shrink(width / 2.);
    let corners = [
        (ne, pos2(rect.right() - ne, rect.top() + ne)),
        (se, pos2(rect.right() - se, rect.bottom() - se)),
        (sw, pos2(rect.left() + sw, rect.bottom() - sw)),
        (nw, pos2(rect.left() + nw, rect.top() + nw)),
    ];
    let sides = [
        (line.left_top(), line.right_top(), [nw, ne]),
        (line.right_top(), line.right_bottom(), [ne, se]),
        (line.right_bottom(), line.left_bottom(), [se, sw]),
        (line.left_bottom(), line.left_top(), [sw, nw]),
    ];
    let lengths = [
        rect.width() - nw - ne,
        turn(ne),
        rect.height() - ne - se,
        turn(se),
        rect.width() - se - sw,
        turn(sw),
        rect.height() - sw - nw,
        turn(nw),
    ];
    let way: f32 = lengths.iter().sum();
    let (long, gap) = if width * ppp < 3. {
        (3. * width, 2. * width)
    } else {
        (2. * width, width)
    };
    let period = period(way, long, gap);
    let mut start = 0.;
    while start < way {
        let end = (start + long).min(way);
        let mut before = 0.;
        for (index, length) in lengths.into_iter().enumerate() {
            let from = (start - before).max(0.);
            let to = (end - before).min(length);
            before += length;
            if from >= to {
                continue;
            }
            let side = index / 2;
            if index % 2 == 0 {
                let (a, b, [skip, _]) = sides[side];
                let along = (b - a).normalized();
                let first = a + along * (skip - width / 2.);
                let part = Rect::from_two_pos(first + along * from, first + along * to);
                let level = side % 2 == 0;
                let across = if level {
                    vec2(0., width / 2.)
                } else {
                    vec2(width / 2., 0.)
                };
                soft(painter, part.expand2(across), level, color);
            } else {
                let (radius, center) = corners[side];
                let zero = side as f32 * FRAC_PI_2 - FRAC_PI_2;
                let points = (0..=6).map(|step| {
                    let part = (from + (to - from) * step as f32 / 6.) / length;
                    let turned = egui::Vec2::angled(zero + part * FRAC_PI_2);
                    center + turned * (radius - width / 2.)
                });
                painter.add(Shape::line(points.collect(), Stroke::new(width, color)));
            }
        }
        start += period;
    }
}

/// Fills a box that ends between two pixels, each pixel as much as it covers.
/// The pixels go into one mesh: egui fades a single one that it gets as a
/// rectangle.
fn soft(painter: &Painter, rect: Rect, level: bool, color: Color32) {
    let ppp = painter.pixels_per_point();
    let ends = if level {
        [rect.left() * ppp, rect.right() * ppp]
    } else {
        // A browser looks at each pixel at four heights.
        [rect.top(), rect.bottom()].map(|end| (end * ppp * 4.).round() / 4.)
    };
    let mut at = ends[0];
    let mut mesh = egui::Mesh::default();
    while at < ends[1] - 0.001 {
        let pixel = (at + 0.001).floor();
        let next = (pixel + 1.).min(ends[1]);
        let mut cell = rect;
        let side = if level { 0 } else { 1 };
        cell.min[side] = pixel / ppp;
        cell.max[side] = (pixel + 1.) / ppp;
        mesh.add_colored_rect(cell, color.gamma_multiply(next - at));
        at = next;
    }
    painter.add(mesh);
}

fn inset(painter: &Painter, rect: Rect, round: CornerRadius, borders: [f32; 4], skin: &Skin) {
    let Some(([x, y], width, color)) = skin.inset else {
        return;
    };
    let inner = Rect::from_min_max(
        rect.min + vec2(borders[3], borders[0]),
        rect.max - vec2(borders[1], borders[2]),
    );
    if width > 0. {
        let stroke = Stroke::new(width, color);
        painter.rect_stroke(inner, round, stroke, StrokeKind::Inside);
    }
    if skin.fill.a() == 255 && skin.wash.is_none() && round != CornerRadius::ZERO {
        moved(painter, inner, round, borders, vec2(x, y), color, skin.fill);
        return;
    }
    // A shadow that only moves is a line along one side.
    if y != 0. {
        let mut clip = inner;
        if y > 0. {
            clip.max.y = clip.min.y + y;
        } else {
            clip.min.y = clip.max.y + y;
        }
        let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
        painter.rect_filled(inner, round, color);
    }
    if x != 0. {
        let mut clip = inner;
        if x > 0. {
            clip.max.x = clip.min.x + x;
        } else {
            clip.min.x = clip.max.x + x;
        }
        let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
        painter.rect_filled(inner, round, color);
    }
}

/// The inner shadow of a round box: what a copy of the box, moved by this
/// much, leaves uncovered. It follows the corners.
fn moved(
    painter: &Painter,
    inner: Rect,
    round: CornerRadius,
    borders: [f32; 4],
    by: Vec2,
    color: Color32,
    fill: Color32,
) {
    if by == Vec2::ZERO {
        return;
    }
    let less = |radius: u8, a: f32, b: f32| (f32::from(radius) - a.max(b)).max(0.).round() as u8;
    let round = CornerRadius {
        nw: less(round.nw, borders[0], borders[3]),
        ne: less(round.ne, borders[0], borders[1]),
        se: less(round.se, borders[2], borders[1]),
        sw: less(round.sw, borders[2], borders[3]),
    };
    let widest = round.nw.max(round.ne).max(round.se).max(round.sw);
    let reach = by.abs() + vec2(f32::from(widest), f32::from(widest));
    let mut part = inner;
    match by.x {
        x if x > 0. => part.max.x = part.min.x + reach.x,
        x if x < 0. => part.min.x = part.max.x - reach.x,
        _ => {}
    }
    match by.y {
        y if y > 0. => part.max.y = part.min.y + reach.y,
        y if y < 0. => part.min.y = part.max.y - reach.y,
        _ => {}
    }
    let painter = painter.with_clip_rect(part.intersect(painter.clip_rect()));
    painter.rect_filled(inner, round, over(color, fill));
    painter.rect_filled(inner.translate(by), round, fill);
}

/// A round box filled with a wash, with a soft edge of its own.
pub(super) fn washed(rect: Rect, round: CornerRadius, wash: &Wash) -> Shape {
    let mut outline = Vec::new();
    rounded_rectangle(&mut outline, rect, round.into());
    let (cells, color): ([usize; 2], Box<dyn Fn(Pos2) -> Color32>) = match *wash {
        Wash::Linear { degrees, from, to } => {
            let turn = degrees.to_radians();
            let along = vec2(turn.sin(), -turn.cos());
            let length = (rect.width() * along.x).abs() + (rect.height() * along.y).abs();
            let color = move |point: Pos2| {
                let part = (point - rect.center()).dot(along) / length.max(0.01) + 0.5;
                from.lerp_to_gamma(to, part.clamp(0., 1.))
            };
            ([1, 1], Box::new(color))
        }
        Wash::Radial {
            center,
            radius,
            from,
            to,
        } => {
            let center = rect.min + rect.size() * vec2(center[0], center[1]);
            let radius = rect.size() * vec2(radius[0], radius[1]);
            let color = move |point: Pos2| {
                let part = ((point - center) / radius).length();
                from.lerp_to_gamma(to, part.clamp(0., 1.))
            };
            ([24, 24], Box::new(color))
        }
    };
    let mut mesh = Mesh::default();
    let vertex = |mesh: &mut Mesh, point: Pos2, color: Color32| {
        let index = mesh.vertices.len() as u32;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: point,
            uv: WHITE_UV,
            color,
        });
        index
    };
    let step = rect.size() / vec2(cells[0] as f32, cells[1] as f32);
    for row in 0..cells[1] {
        for column in 0..cells[0] {
            let min = rect.min + step * vec2(column as f32, row as f32);
            let part = clipped(&outline, Rect::from_min_size(min, step));
            if part.len() < 3 {
                continue;
            }
            let first = vertex(&mut mesh, part[0], color(part[0]));
            let mut last = vertex(&mut mesh, part[1], color(part[1]));
            for &point in &part[2..] {
                let next = vertex(&mut mesh, point, color(point));
                mesh.add_triangle(first, last, next);
                last = next;
            }
        }
    }
    // A thin rim that fades out keeps round corners smooth.
    if round != CornerRadius::ZERO {
        let center = rect.center();
        let count = outline.len();
        let rim: Vec<_> = (0..count)
            .map(|index| {
                let before = outline[(index + count - 1) % count];
                let after = outline[(index + 1) % count];
                let away = (after - before).rot90().normalized();
                let point = outline[index];
                let away = if away.dot(point - center) < 0. {
                    -away
                } else {
                    away
                };
                let color = color(point);
                let inside = vertex(&mut mesh, point, color);
                let outside = vertex(&mut mesh, point + away * 0.5, Color32::TRANSPARENT);
                (inside, outside)
            })
            .collect();
        for index in 0..count {
            let (a, b) = (rim[index], rim[(index + 1) % count]);
            mesh.add_triangle(a.0, a.1, b.0);
            mesh.add_triangle(a.1, b.1, b.0);
        }
    }
    Shape::mesh(mesh)
}

/// Which coordinate of a point a side of a cell limits.
type Axis = fn(Pos2) -> f32;

/// The part of a convex outline that lies in a cell.
fn clipped(outline: &[Pos2], cell: Rect) -> Vec<Pos2> {
    let mut points = outline.to_vec();
    let sides: [(Axis, f32, f32); 4] = [
        (|point| point.x, cell.left(), 1.),
        (|point| point.x, cell.right(), -1.),
        (|point| point.y, cell.top(), 1.),
        (|point| point.y, cell.bottom(), -1.),
    ];
    for (axis, limit, sign) in sides {
        let from = std::mem::take(&mut points);
        for (index, &point) in from.iter().enumerate() {
            let next = from[(index + 1) % from.len()];
            let (a, b) = ((axis(point) - limit) * sign, (axis(next) - limit) * sign);
            if a >= 0. {
                points.push(point);
            }
            if (a >= 0.) != (b >= 0.) {
                points.push(point.lerp(next, a / (a - b)));
            }
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_and_its_border_sit_on_device_pixels() {
        let rect = Rect::from_min_max(pos2(0.4, 1.5), pos2(10.6, 20.49));
        let snapped = Rect::from_min_max(pos2(0., 2.), pos2(11., 20.));
        assert_eq!(snap(rect, 1.), snapped);
        assert_eq!(border_width(1.8, 1.), 1.);
        assert_eq!(border_width(1.8, 2.), 1.5);
        assert_eq!(border_width(0.4, 1.), 1.);
        assert_eq!(border_width(0., 1.), 0.);
    }

    #[test]
    fn a_shadow_reaches_as_far_as_in_a_browser() {
        let shade = Shade {
            x: 0.,
            y: 15.,
            blur: 48.,
            spread: 0.,
            color: Color32::from_black_alpha(100),
        };
        let size = |high| Rect::from_min_size(pos2(0., 0.), vec2(300., high));
        let shapes = |high, shade: Shade| {
            let shapes = cast(size(high), [18.; 4], &shade).into_iter();
            let shapes = shapes.map(|shape| match shape {
                Shape::Rect(shape) => shape,
                _ => panic!("a shadow is a box"),
            });
            shapes.collect::<Vec<_>>()
        };
        // Half of the fade lies outside of the box.
        let reach = |shape: &RectShape| shape.rect.bottom() + shape.blur_width / 2.;
        let tall = shapes(400., shade);
        assert_eq!(reach(&tall[0]), 439.);
        assert!((reach(&tall[1]) - 467.8).abs() < 0.1);
        let whole = tall.iter().fold(1., |rest, shape| {
            rest * (1. - f32::from(shape.fill.a()) / 255.)
        });
        assert!((1. - whole - 100. / 255.).abs() < 0.01);
        // A note at the bottom is lower than the fade of its shadow.
        let low = shapes(44., shade);
        assert!(low[1].fill.a() < tall[1].fill.a() / 2);
        assert!((reach(&low[1]) - (59. + (105.6 - 44.) / 2. + 22.)).abs() < 0.1);
        // The ring around a field has no fade and takes its corners along.
        let ring = Shade {
            y: 0.,
            blur: 0.,
            spread: 3.,
            ..shade
        };
        let ring = shapes(40., ring);
        assert_eq!(ring.len(), 1);
        assert_eq!(ring[0].corner_radius, CornerRadius::same(21));
        assert!(
            cast(
                size(5.),
                [2.; 4],
                &Shade {
                    spread: -4.,
                    ..shade
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn a_group_fades_toward_the_color_behind_it_and_leaves_nothing_at_the_end() {
        let (back, fill) = (Color32::from_gray(20), Color32::from_gray(220));
        let half = Tone::default().fade(0.5, back);
        assert_eq!(half.of(fill), Color32::from_gray(120));
        assert_eq!(half.of(Color32::TRANSPARENT), Color32::TRANSPARENT);
        // A part of it can lie over another box, which stays as it is.
        let gone = Tone::default().fade(0., back);
        assert_eq!(gone.of(fill), Color32::TRANSPARENT);
        assert_eq!(gone.fade(0.5, back).of(fill), Color32::TRANSPARENT);
    }

    #[test]
    fn the_sides_of_a_box_meet_in_its_corners() {
        let [thick, thin, fill] = [Color32::RED, Color32::GREEN, Color32::BLUE];
        let skin = Skin {
            fill,
            edge: [thin, thin, thin, thick],
            ..Skin::default()
        };
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(40., 30.));
        let borders = [1., 1., 1., 3.];
        let Shape::Mesh(mesh) = uneven(rect, CornerRadius::same(6), borders, &skin, 1.) else {
            panic!("the box is a mesh");
        };
        let at = |x: f32, y: f32| {
            let cells: Vec<_> = mesh
                .vertices
                .chunks(4)
                .filter(|four| Rect::from_two_pos(four[0].pos, four[3].pos).contains(pos2(x, y)))
                .map(|four| four[0].color)
                .collect();
            assert!(cells.len() < 2, "{x},{y} is painted twice");
            cells.first().copied().unwrap_or(Color32::TRANSPARENT)
        };
        assert_eq!(at(0.5, 0.5), Color32::TRANSPARENT);
        assert_eq!([at(1.5, 15.5), at(3.5, 15.5)], [thick, fill]);
        assert_eq!([at(20.5, 0.5), at(20.5, 1.5)], [thin, fill]);
        assert_eq!([at(39.5, 15.5), at(38.5, 15.5)], [thin, fill]);
        // The thick side goes on into the curve, the thin one starts there.
        assert_eq!(at(1.5, 3.5), thick);
        assert!(at(4.5, 0.5).g() > 60 && at(4.5, 0.5).r() == 0);
    }

    #[test]
    fn short_lines_go_evenly_around_a_box() {
        // A box of 106 by 34 with round corners of 6, as Chrome draws it.
        let way = 2. * (94. + 22.) + 4. * turn(6.);
        assert!((way - 268.74).abs() < 0.01, "{way}");
        let step = period(way, 3., 2.);
        assert!((step - 268. / 54.).abs() < 0.001, "{step}");
        // The gap is wider where one line more would leave too little.
        assert!((period(11., 3., 2.) - 5.5).abs() < 0.001);
    }

    #[test]
    fn a_wash_covers_the_whole_box_once() {
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(80., 40.));
        let wash = Wash::Radial {
            center: [0., 0.],
            radius: [1., 1.],
            from: Color32::WHITE,
            to: Color32::BLACK,
        };
        let Shape::Mesh(mesh) = washed(rect, CornerRadius::ZERO, &wash) else {
            panic!("a wash is a mesh");
        };
        let area: f32 = mesh
            .indices
            .chunks(3)
            .map(|three| {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[three[i] as usize].pos);
                let (b, c) = (b - a, c - a);
                (b.x * c.y - b.y * c.x).abs() / 2.
            })
            .sum();
        assert!((area - 3200.).abs() < 1., "{area}");
    }
}
