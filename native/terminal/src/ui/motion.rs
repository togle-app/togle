//! How things move on the phone, as in `mobile/src/motion.tsx`. A page gives
//! way to the next, a sheet rises, a new line settles. A press counts at once
//! and the movement follows it. With "Remove animations" nothing moves.
use egui::{Context, Id, emath::lerp};

/// An arrow turns or a mark changes.
pub const QUICK: f32 = 0.150;
/// A new card or line lands in its place.
pub const SETTLE: f32 = 0.220;
/// A sheet comes in.
pub const PAGE: f32 = 0.300;
/// A page gives way. The next one waits this long.
pub const LEAVE: f32 = 0.090;
/// A sheet sinks away.
pub const SINK: f32 = 0.200;

/// Material's standard curves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    /// Comes in fast and settles.
    Arriving,
    /// Leaves without lingering.
    Leaving,
    /// Goes from one place to another.
    Passing,
    /// Changes at one speed.
    Even,
    /// Goes a little too far and comes back.
    Springing,
}

impl Curve {
    /// How far a movement got after this part of its time.
    pub fn at(self, time: f32) -> f32 {
        let time = time.clamp(0., 1.);
        match self {
            Self::Arriving => bezier([0., 0., 0., 1.], time),
            Self::Leaving => bezier([0.3, 0., 1., 1.], time),
            Self::Passing => bezier([0.2, 0., 0., 1.], time),
            Self::Even => time,
            Self::Springing => {
                let left = 1. - time;
                1. - left * left * (3. * left - 2.)
            }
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

#[derive(Clone, Copy)]
struct Run {
    from: f32,
    to: f32,
    since: f64,
    /// The pass that asked last. Something that was away starts again.
    pass: u64,
}

/// How long a movement takes, and its curve.
#[derive(Clone, Copy, Debug)]
pub struct Pace(pub f32, pub Curve);

impl Pace {
    fn of(self, run: Run, now: f64) -> f32 {
        let part = ((now - run.since) as f32 / self.0).clamp(0., 1.);
        lerp(run.from..=run.to, self.1.at(part))
    }
}

/// A value that follows `to`. When it shows for the first time, it starts at
/// `first`.
pub fn glide(ctx: &Context, id: Id, to: f32, first: f32, pace: Pace) -> f32 {
    let now = ctx.input(|input| input.time);
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|data| data.get_temp::<Run>(id));
    let mut run = last.filter(|run| run.pass + 1 >= pass).unwrap_or(Run {
        from: first,
        to: first,
        since: now,
        pass,
    });
    run.pass = pass;
    if still(ctx) {
        (run.from, run.to) = (to, to);
    } else if run.to != to {
        run = Run {
            from: pace.of(run, now),
            to,
            since: now,
            pass,
        };
    }
    ctx.data_mut(|data| data.insert_temp(id, run));
    let value = pace.of(run, now);
    if value != run.to && now - run.since < f64::from(pace.0) {
        ctx.request_repaint();
    }
    value
}

/// 0 when something shows for the first time, 1 once it settled.
pub fn appear(ctx: &Context, id: Id) -> f32 {
    glide(ctx, id, 1., 0., Pace(SETTLE, Curve::Arriving))
}

/// The size of a mark that bounces when it changes. The first one is simply
/// there.
pub fn pop(ctx: &Context, id: Id, mark: u64) -> f32 {
    let now = ctx.input(|input| input.time);
    let last = ctx.data(|data| data.get_temp::<(u64, f64)>(id));
    let since = match last {
        Some((shown, since)) if shown == mark => since,
        Some(_) if !still(ctx) => now,
        _ => f64::NEG_INFINITY,
    };
    ctx.data_mut(|data| data.insert_temp(id, (mark, since)));
    let part = (now - since) / f64::from(SETTLE);
    if part >= 1. || still(ctx) {
        return 1.;
    }
    ctx.request_repaint();
    lerp(0.6..=1., Curve::Springing.at(part as f32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::RawInput;

    fn at<T>(ctx: &Context, time: f64, read: impl Fn(&Context) -> T) -> T {
        let mut value = None;
        let input = RawInput {
            time: Some(time),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| value = Some(read(ctx)));
        value.unwrap()
    }

    #[test]
    fn every_curve_starts_and_ends_where_it_should() {
        for curve in [
            Curve::Arriving,
            Curve::Leaving,
            Curve::Passing,
            Curve::Even,
            Curve::Springing,
        ] {
            assert_eq!(curve.at(-1.), curve.at(0.), "{curve:?}");
            assert!(curve.at(0.).abs() < 1e-5, "{curve:?}");
            assert!((curve.at(1.) - 1.).abs() < 1e-5, "{curve:?}");
        }
        // It comes in fast, leaves slowly at first, and springs past its end.
        assert!(Curve::Arriving.at(0.3) > 0.6);
        assert!(Curve::Leaving.at(0.3) < 0.2);
        assert!((1..10).any(|part| Curve::Springing.at(part as f32 / 10.) > 1.));
    }

    #[test]
    fn a_value_turns_around_where_it_is_and_starts_again_after_it_was_away() {
        let ctx = Context::default();
        let id = Id::new("value");
        let pace = Pace(1., Curve::Even);
        let read = |to: f32| move |ctx: &Context| glide(ctx, id, to, 0., pace);
        assert_eq!(at(&ctx, 0., read(1.)), 0.);
        assert!((at(&ctx, 0.5, read(1.)) - 0.5).abs() < 0.01);
        assert!((at(&ctx, 0.5, read(0.)) - 0.5).abs() < 0.01);
        assert!((at(&ctx, 1.0, read(0.)) - 0.25).abs() < 0.01);
        assert_eq!(at(&ctx, 2.0, read(0.)), 0.);
        assert_eq!(at(&ctx, 9.0, read(1.)), 0.);
        assert_eq!(at(&ctx, 11., read(1.)), 1.);
        for time in [12., 13., 14.] {
            at(&ctx, time, |_| ());
        }
        assert_eq!(at(&ctx, 15., read(1.)), 0.);
    }

    #[test]
    fn nothing_moves_when_the_device_asks_for_that() {
        let ctx = Context::default();
        crate::theme::set_reduced_motion(&ctx, true);
        assert_eq!(at(&ctx, 0., |ctx| appear(ctx, Id::new("new"))), 1.);
        let mark = Id::new("mark");
        assert_eq!(at(&ctx, 1., |ctx| pop(ctx, mark, 1)), 1.);
        assert_eq!(at(&ctx, 2., |ctx| pop(ctx, mark, 2)), 1.);
    }

    #[test]
    fn a_mark_bounces_only_when_it_changes() {
        let ctx = Context::default();
        let mark = Id::new("mark");
        assert_eq!(at(&ctx, 0., |ctx| pop(ctx, mark, 1)), 1.);
        assert!((at(&ctx, 1., |ctx| pop(ctx, mark, 2)) - 0.6).abs() < 0.01);
        assert!(at(&ctx, 1.1, |ctx| pop(ctx, mark, 2)) > 0.6);
        assert_eq!(at(&ctx, 2., |ctx| pop(ctx, mark, 2)), 1.);
    }
}
