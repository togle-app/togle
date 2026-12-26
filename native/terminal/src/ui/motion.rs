//! How things move. A press counts at once and the movement follows it.
//! With "Remove animations" nothing moves.
use egui::Context;

/// How far a movement got at each moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    /// What a browser does when a page names no curve.
    Easing,
    /// `ease-out` of a browser.
    EasingOut,
    /// A row goes to its new place in a list.
    Sorting,
}

impl Curve {
    /// How far a movement got after this part of its time.
    pub fn at(self, time: f32) -> f32 {
        let time = time.clamp(0., 1.);
        match self {
            Self::Easing => bezier([0.25, 0.1, 0.25, 1.], time),
            Self::EasingOut => bezier([0., 0., 0.58, 1.], time),
            Self::Sorting => bezier([0.2, 0.75, 0.2, 1.], time),
        }
    }
}

/// The height of a curve from (0, 0) to (1, 1) with two more points.
fn bezier([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let along = |a: f32, b: f32, t: f32| {
        let rest = 1. - t;
        3. * rest * rest * t * a + 3. * rest * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0., 1.);
    for _ in 0..24 {
        let middle = (low + high) / 2.;
        if along(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    along(y1, y2, (low + high) / 2.)
}

/// Nothing moves on this device.
pub fn still(ctx: &Context) -> bool {
    ctx.style().animation_time <= 0.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_starts_and_ends_where_the_movement_does() {
        for curve in [Curve::Easing, Curve::EasingOut, Curve::Sorting] {
            assert_eq!(curve.at(-1.), curve.at(0.), "{curve:?}");
            assert!(curve.at(0.).abs() < 1e-5, "{curve:?}");
            assert!((curve.at(1.) - 1.).abs() < 1e-5, "{curve:?}");
            // The first half of the time covers most of the way.
            assert!(curve.at(0.5) > 0.5, "{curve:?}");
        }
    }

    #[test]
    fn nothing_moves_when_the_device_asks_for_that() {
        let ctx = Context::default();
        assert!(!still(&ctx));
        crate::theme::set_reduced_motion(&ctx, true);
        assert!(still(&ctx));
    }
}
