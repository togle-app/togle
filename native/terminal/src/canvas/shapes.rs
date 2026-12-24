//! Lines, boxes and blocks. Each one fills its cell, so neighbors meet
//! without a gap at every size of the letters.
use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

/// The arms of U+2500 to U+257F: up, right, down and left. 1 is light, 2 is
/// heavy and 3 is double.
#[rustfmt::skip]
const ARMS: [[u8; 4]; 128] = [
    *b"0101", *b"0202", *b"1010", *b"2020", *b"0101", *b"0202", *b"1010", *b"2020",
    *b"0101", *b"0202", *b"1010", *b"2020", *b"0110", *b"0210", *b"0120", *b"0220",
    *b"0011", *b"0012", *b"0021", *b"0022", *b"1100", *b"1200", *b"2100", *b"2200",
    *b"1001", *b"1002", *b"2001", *b"2002", *b"1110", *b"1210", *b"2110", *b"1120",
    *b"2120", *b"2210", *b"1220", *b"2220", *b"1011", *b"1012", *b"2011", *b"1021",
    *b"2021", *b"2012", *b"1022", *b"2022", *b"0111", *b"0112", *b"0211", *b"0212",
    *b"0121", *b"0122", *b"0221", *b"0222", *b"1101", *b"1102", *b"1201", *b"1202",
    *b"2101", *b"2102", *b"2201", *b"2202", *b"1111", *b"1112", *b"1211", *b"1212",
    *b"2111", *b"1121", *b"2121", *b"2112", *b"2211", *b"1122", *b"1221", *b"2212",
    *b"1222", *b"2122", *b"2221", *b"2222", *b"0101", *b"0202", *b"1010", *b"2020",
    *b"0303", *b"3030", *b"0310", *b"0130", *b"0330", *b"0013", *b"0031", *b"0033",
    *b"1300", *b"3100", *b"3300", *b"1003", *b"3001", *b"3003", *b"1310", *b"3130",
    *b"3330", *b"1013", *b"3031", *b"3033", *b"0313", *b"0131", *b"0333", *b"1303",
    *b"3101", *b"3303", *b"1313", *b"3131", *b"3333", *b"0110", *b"0011", *b"1001",
    *b"1100", *b"0000", *b"0000", *b"0000", *b"0001", *b"1000", *b"0100", *b"0010",
    *b"0002", *b"2000", *b"0200", *b"0020", *b"0201", *b"1020", *b"0102", *b"2010",
];
const NONE: u8 = b'0';
const HEAVY: u8 = b'2';
const DOUBLE: u8 = b'3';

/// Draws the letter when it is one of these. The cell stands on whole pixels
/// of the screen, and `scale` is how many of them make a point.
pub(super) fn draw(
    output: &mut Vec<Shape>,
    cell: Rect,
    letter: char,
    color: Color32,
    scale: f32,
) -> bool {
    let size = (cell.size() * scale).round();
    let place = |at: Pos2| cell.min + at.to_vec2() / scale;
    let (parts, color) = match letter {
        '─'..='╿' => {
            let line = Stroke::new(thin(size) / scale, color);
            for points in curves(letter, size) {
                let points = points.into_iter().map(place).collect();
                output.push(Shape::line(points, line));
            }
            (lines(letter, size), color)
        }
        '▀'..='▟' => {
            let share = match letter {
                '░' => 0.25,
                '▒' => 0.5,
                '▓' => 0.75,
                _ => 1.,
            };
            (blocks(letter, size), color.gamma_multiply(share))
        }
        _ => return false,
    };
    for part in parts {
        let part = Rect::from_min_max(place(part.min), place(part.max));
        output.push(Shape::rect_filled(part, 0, color));
    }
    true
}

/// How many pixels a light line has.
fn thin(size: Vec2) -> f32 {
    (size.x / 8.).round().max(1.)
}

/// Where a bar begins that stands in the middle.
fn middle(room: f32, bar: f32) -> f32 {
    ((room - bar) / 2.).floor()
}

/// The radius of a round corner, up to the inner edge of its line.
fn radius(size: Vec2) -> f32 {
    middle(size.min_elem(), thin(size))
}

/// The straight lines of a letter, in pixels from the corner of its cell.
fn lines(letter: char, size: Vec2) -> Vec<Rect> {
    let [up, right, down, left] = ARMS[letter as usize - 0x2500];
    let bars = Bars {
        thin: thin(size),
        gap: matches!(letter, '╭'..='╰').then(|| radius(size)),
        dashes: match letter {
            '┄'..='┇' => 3,
            '┈'..='┋' => 4,
            '╌'..='╏' => 2,
            _ => 1,
        },
    };
    let mut parts = bars.level([left, right], [up, down], size);
    let swap = |at: Pos2| pos2(at.y, at.x);
    let upright = bars.level([up, down], [left, right], vec2(size.y, size.x));
    parts.extend(
        upright
            .into_iter()
            .map(|part| Rect::from_min_max(swap(part.min), swap(part.max))),
    );
    parts
}

struct Bars {
    thin: f32,
    /// Leaves out this much around the middle, for a round corner.
    gap: Option<f32>,
    dashes: usize,
}

impl Bars {
    /// The arms to the left and the right. `sides` are the ones above and
    /// below, which these have to meet.
    fn level(&self, arms: [u8; 2], sides: [u8; 2], room: Vec2) -> Vec<Rect> {
        let thin = self.thin;
        let center = middle(room.x, thin);
        let heavy = middle(room.x, 2. * thin);
        let mut parts = Vec::new();
        for (end, arm) in arms.into_iter().enumerate() {
            // The bars of this arm: how many lines off the middle each one
            // is, and how many lines past the middle it begins.
            let bars = match arm {
                NONE => continue,
                DOUBLE => {
                    let begin = |near, far| match (near, far) {
                        (DOUBLE, _) => 1.,
                        (NONE, DOUBLE) => -1.,
                        _ => 0.,
                    };
                    let [above, below] = sides;
                    vec![(-1., begin(above, below)), (1., begin(below, above))]
                }
                _ if arms[1 - end] != NONE => vec![(0., 0.)],
                _ => match sides {
                    [DOUBLE, DOUBLE] => vec![(0., 1.)],
                    [DOUBLE, _] | [_, DOUBLE] => vec![(0., -1.)],
                    _ => vec![(0., 0.)],
                },
            };
            let thick = if arm == HEAVY { 2. * thin } else { thin };
            for (off, begin) in bars {
                let mut from = center + begin * thin;
                let mut to = center + thin - begin * thin;
                if sides.contains(&HEAVY) {
                    from = from.min(heavy);
                    to = to.max(heavy + 2. * thin);
                }
                if let Some(gap) = self.gap {
                    from = center + thin + gap;
                    to = center - gap;
                }
                let across = if end == 0 { 0.0..=to } else { from..=room.x };
                let top = middle(room.y, thick) + off * thin;
                let part = Rect::from_x_y_ranges(across, top..=top + thick);
                if part.is_positive() {
                    parts.push(part);
                }
            }
        }
        match parts[..] {
            [first, second] if self.dashes > 1 => self.dashed(first.union(second)),
            _ => parts,
        }
    }

    /// Half a gap at both ends lets the next cell go on in the same rhythm.
    fn dashed(&self, line: Rect) -> Vec<Rect> {
        let step = line.width() / self.dashes as f32;
        let gap = (step * 0.4).max(1.);
        let dash = |index| {
            let from = (line.left() + index as f32 * step + gap / 2.).round();
            let to = (from + step - gap).round().max(from + 1.);
            Rect::from_x_y_ranges(from..=to, line.y_range())
        };
        (0..self.dashes).map(dash).collect()
    }
}

/// The lines of a letter that are not straight.
fn curves(letter: char, size: Vec2) -> Vec<Vec<Pos2>> {
    let slash = || vec![pos2(size.x, 0.), pos2(0., size.y)];
    let backslash = || vec![pos2(0., 0.), pos2(size.x, size.y)];
    // Where the center of a round corner is, seen from the middle.
    let toward = match letter {
        '╱' => return vec![slash()],
        '╲' => return vec![backslash()],
        '╳' => return vec![slash(), backslash()],
        '╭' => vec2(1., 1.),
        '╮' => vec2(-1., 1.),
        '╯' => vec2(-1., -1.),
        '╰' => vec2(1., -1.),
        _ => return Vec::new(),
    };
    let thin = thin(size);
    let radius = radius(size) + thin / 2.;
    let middle = pos2(middle(size.x, thin), middle(size.y, thin)) + Vec2::splat(thin / 2.);
    let center = middle + toward * radius;
    let turn = |step| {
        let angle = FRAC_PI_2 * step as f32 / 8.;
        center - toward * radius * vec2(angle.cos(), angle.sin())
    };
    vec![(0..=8).map(turn).collect()]
}

/// The filled parts of a block, in pixels from the corner of its cell.
fn blocks(letter: char, size: Vec2) -> Vec<Rect> {
    let code = letter as u32;
    let part = |left: u32, top: u32, right: u32, bottom: u32| {
        let at = |x: u32, y: u32| (size * vec2(x as f32, y as f32) / 8.).round().to_pos2();
        Rect::from_min_max(at(left, top), at(right, bottom))
    };
    match letter {
        '▀' => vec![part(0, 0, 8, 4)],
        '▁'..='█' => vec![part(0, 0x2588 - code, 8, 8)],
        '▉'..='▏' => vec![part(0, 0, 0x2590 - code, 8)],
        '▐' => vec![part(4, 0, 8, 8)],
        '▔' => vec![part(0, 0, 8, 1)],
        '▕' => vec![part(7, 0, 8, 8)],
        '▖'..='▟' => {
            // 1 is the quarter at the upper left, 2 at the upper right, 4 at
            // the lower left and 8 at the lower right.
            let set = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][code as usize - 0x2596];
            let quarters = [(1, 0, 0), (2, 4, 0), (4, 0, 4), (8, 4, 4)];
            let shown = quarters.into_iter().filter(|(bit, ..)| set & bit != 0);
            shown.map(|(_, x, y)| part(x, y, x + 4, y + 4)).collect()
        }
        _ => vec![part(0, 0, 8, 8)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELLS: [Vec2; 5] = [
        vec2(5., 10.),
        vec2(6., 12.),
        vec2(8., 15.),
        vec2(12., 23.),
        vec2(29., 55.),
    ];

    /// Whether something of the letter touches the upper, right, lower and
    /// left edge of its cell.
    fn touches(parts: &[Rect], size: Vec2) -> [bool; 4] {
        // The points of a curve are not exact.
        let any = |far: &dyn Fn(&Rect) -> f32| parts.iter().any(|part| far(part).abs() < 0.01);
        [
            any(&|part| part.top()),
            any(&|part| part.right() - size.x),
            any(&|part| part.bottom() - size.y),
            any(&|part| part.left()),
        ]
    }

    #[test]
    fn every_arm_of_a_line_reaches_the_next_cell() {
        for size in CELLS {
            for (letter, arms) in ('─'..='╿').zip(ARMS) {
                let parts = lines(letter, size);
                let inside = Rect::from_min_size(Pos2::ZERO, size);
                assert!(
                    parts.iter().all(|part| inside.contains_rect(*part)),
                    "{letter} in {size}"
                );
                if matches!(letter, '┄'..='┋' | '╌'..='╏') {
                    continue;
                }
                let curves = curves(letter, size).into_iter();
                let curves = curves.map(|points| Rect::from_points(&points));
                let all: Vec<_> = parts.iter().copied().chain(curves).collect();
                if !matches!(letter, '╱'..='╳') {
                    let reached = arms.map(|arm| arm != NONE);
                    assert_eq!(touches(&all, size), reached, "{letter} in {size}");
                }
                // The pieces of a line form one shape, except the two halves
                // of a double line and the two ends of a round corner.
                let double = arms.contains(&DOUBLE);
                if !double && !matches!(letter, '╭'..='╰') {
                    let first = parts.first().copied().unwrap_or(Rect::NOTHING);
                    assert!(
                        parts.iter().all(|part| part.intersects(first)),
                        "{letter} in {size}: {parts:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_double_line_turns_without_filling_its_corner() {
        let size = vec2(8., 15.);
        let at = |parts: &[Rect], x: f32, y: f32| {
            let pixel = pos2(x + 0.5, y + 0.5);
            parts.iter().any(|part| part.contains(pixel))
        };
        // The lines of this cell are at 2 and 4 across, and at 6 and 8 down.
        let corner = lines('╔', size);
        assert!(at(&corner, 2., 6.) && at(&corner, 4., 8.));
        assert!(!at(&corner, 3., 7.) && !at(&corner, 4., 7.) && !at(&corner, 1., 6.));
        let cross = lines('╬', size);
        assert!(at(&cross, 2., 6.) && !at(&cross, 3., 7.) && !at(&cross, 3., 6.));
        let side = lines('╟', size);
        assert!(at(&side, 2., 7.) && !at(&side, 3., 7.) && at(&side, 4., 7.) && at(&side, 7., 7.));
    }

    #[test]
    fn blocks_share_their_edges_with_their_neighbors() {
        for size in CELLS {
            let whole = blocks('█', size)[0];
            assert_eq!(whole, Rect::from_min_size(Pos2::ZERO, size));
            let (upper, lower) = (blocks('▀', size)[0], blocks('▄', size)[0]);
            assert_eq!(upper.bottom(), lower.top());
            let (left, right) = (blocks('▌', size)[0], blocks('▐', size)[0]);
            assert_eq!(left.right(), right.left());
            let area = |letter| -> f32 { blocks(letter, size).iter().map(Rect::area).sum() };
            assert_eq!(area('▙') + area('▝'), whole.area());
            assert_eq!(area('▚') + area('▞'), whole.area());
            assert_eq!(area('▟') + area('▘'), whole.area());
            assert_eq!(area('▛') + area('▗'), whole.area());
            assert_eq!(area('▜') + area('▖'), whole.area());
            // The narrowest cells have fewer pixels than there are widths.
            let wide = size.x >= 8.;
            for (less, more) in [('▁', '▂'), ('▆', '▇'), ('▏', '▎'), ('▊', '▉')] {
                let grows = area(more) - area(less);
                assert!(
                    grows > 0. || (grows == 0. && !wide),
                    "{less} and {more} in {size}"
                );
            }
        }
    }
}
