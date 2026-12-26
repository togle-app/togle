//! Message cards and actions that Ask Geni and Inbox share.
#[cfg(feature = "window")]
use egui::Stroke;
use egui::{Color32, CornerRadius, Rect, Shape, vec2};

/// A soft card. Its 3 px edge follows the rounded left corners.
pub(crate) fn edged(
    rect: Rect,
    [left, right]: [u8; 2],
    edge: Color32,
    fill: Color32,
) -> [Shape; 2] {
    let corners = |left, right| CornerRadius {
        nw: left,
        sw: left,
        ne: right,
        se: right,
    };
    let strip = Rect::from_min_size(rect.min, vec2(14., rect.height()));
    let inner = Rect::from_min_max(rect.min + vec2(3., 0.), rect.max);
    [
        Shape::rect_filled(strip, corners(left, 0), edge),
        Shape::rect_filled(inner, corners(left - 2, right), fill),
    ]
}

/// A card with a thin line around it and a 3 px edge at its left side. The two
/// meet inside the round corners, like the borders of a style sheet.
#[cfg(feature = "window")]
pub(crate) fn framed(
    rect: Rect,
    radius: u8,
    edge: Color32,
    line: Color32,
    fill: Color32,
) -> [Shape; 3] {
    let inner = Rect::from_min_max(rect.min + vec2(3., 1.), rect.max - vec2(1., 1.));
    let corners = CornerRadius {
        nw: radius - 2,
        sw: radius - 2,
        ne: radius - 1,
        se: radius - 1,
    };
    // The line from the outer to the inner corner crosses the curve here.
    const MEET: f32 = 57.7;
    let round = f32::from(radius).min(rect.height() / 2.);
    let curve = |step: i32| {
        let turn = (MEET * step as f32 / 8.).to_radians();
        round * vec2(1. - turn.cos(), 1. - turn.sin())
    };
    let above = (0..=8).rev().map(|step| rect.min + curve(step));
    let below = (0..=8).map(|step| rect.left_bottom() + curve(step) * vec2(1., -1.));
    let side = above.chain(below).collect();
    [
        Shape::rect_filled(rect, radius, line),
        Shape::convex_polygon(side, edge, Stroke::NONE),
        Shape::rect_filled(inner, corners, fill),
    ]
}
