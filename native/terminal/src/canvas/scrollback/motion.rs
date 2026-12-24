//! How the text follows a finger, and how it goes on after the finger lifts.
use egui::{Pos2, Response, Ui};

/// The share of its speed that the text loses in a second.
const SLOWS: f32 = 2.;
/// What it loses besides that, in points per second for each second. Without
/// it the text would creep for seconds before it stops.
const BRAKE: f32 = 150.;
/// Nobody can follow the text any faster.
const FASTEST: f32 = 9_000.;
/// A finger that lifts this slowly leaves the text where it is.
const SLOWEST: f32 = 60.;
/// Another swipe this soon adds to the speed of the one before.
const SOON: f64 = 0.35;
const CARRIES: f32 = 0.6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Finger {
    #[default]
    Up,
    /// It can still become a tap.
    Down,
    Moves,
    /// Two fingers change the size. The last one to lift moves nothing.
    Ignored,
}

#[derive(Default)]
pub struct Motion {
    finger: Finger,
    /// In points per second, down above zero.
    speed: f32,
    /// When the text was last moved.
    at: f64,
    /// The speed and the time when a finger stopped the text.
    caught: Option<(f32, f64)>,
    lifted: bool,
    /// Where the finger was last.
    pub place: Option<Pos2>,
}

impl Motion {
    /// How far the text goes with this frame, down above zero. `drag` is the
    /// area under the finger.
    pub fn step(&mut self, ui: &Ui, drag: &Response) -> f32 {
        let (now, two, down) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                input.time,
                input.multi_touch().is_some(),
                pointer.any_down(),
            )
        });
        let passed = (now - self.at).clamp(0., 0.25) as f32;
        self.at = now;
        self.lifted = false;
        if two {
            self.finger = Finger::Ignored;
            self.speed = 0.;
            return 0.;
        }
        if drag.dragged() {
            self.place = drag.interact_pointer_pos();
            return self.follow(ui, now);
        }
        match std::mem::take(&mut self.finger) {
            Finger::Up => self.caught = None,
            Finger::Down => {}
            Finger::Ignored if down => self.finger = Finger::Ignored,
            Finger::Ignored => {}
            Finger::Moves => {
                self.lifted = true;
                self.place = drag.interact_pointer_pos().or(self.place);
                self.speed = self.thrown(ui.input(|input| input.pointer.velocity().y), now);
                // The finger itself moved it until now.
                return 0.;
            }
        }
        let (far, speed) = glide(self.speed, passed);
        self.speed = speed;
        far
    }

    fn follow(&mut self, ui: &Ui, now: f64) -> f32 {
        if self.finger == Finger::Up {
            self.finger = Finger::Down;
            self.caught = (self.speed != 0.).then_some((self.speed, now));
            self.speed = 0.;
        }
        // The text waits until it is clear that this is no tap.
        let (moves, by) = ui.input(|input| {
            let pointer = &input.pointer;
            (pointer.is_decidedly_dragging(), pointer.delta().y)
        });
        if self.finger == Finger::Down && moves {
            self.finger = Finger::Moves;
        }
        if self.finger == Finger::Moves { by } else { 0. }
    }

    fn thrown(&self, speed: f32, now: f64) -> f32 {
        if speed.abs() < SLOWEST {
            return 0.;
        }
        let before = self.caught.filter(|(before, at)| {
            now - at < SOON && before.is_sign_positive() == speed.is_sign_positive()
        });
        let speed = speed + before.map_or(0., |(before, _)| before * CARRIES);
        speed.clamp(-FASTEST, FASTEST)
    }

    /// The finger that just touched the text only stopped it. That is no tap.
    pub fn caught(&self) -> bool {
        self.caught.is_some()
    }

    /// The finger moved the text and lifted with this frame.
    pub fn lifted(&self) -> bool {
        self.lifted
    }

    /// The text goes on by itself.
    pub fn glides(&self) -> bool {
        self.speed != 0.
    }

    pub fn is_still(&self) -> bool {
        self.speed == 0. && self.finger == Finger::Up
    }

    pub fn stop(&mut self) {
        self.speed = 0.;
    }

    /// Do not let the rest of a drag or its momentum cross into a different
    /// program. A finger already on the screen has to lift before starting over.
    pub(super) fn cancel(&mut self) {
        let down = self.finger != Finger::Up;
        *self = Self::default();
        if down {
            self.finger = Finger::Ignored;
        }
    }
}

/// How far the text goes in this time, and its speed after that. The result
/// does not depend on how often the screen is drawn.
fn glide(speed: f32, seconds: f32) -> (f32, f32) {
    const REST: f32 = BRAKE / SLOWS;
    let start = speed.abs();
    let stops = (start / REST).ln_1p() / SLOWS;
    let time = seconds.min(stops);
    let left = (-SLOWS * time).exp();
    let far = (start + REST) * (1. - left) / SLOWS - REST * time;
    let speed_left = if seconds < stops {
        (start + REST) * left - REST
    } else {
        0.
    };
    (far.copysign(speed), speed_left.copysign(speed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far it goes until it stops, and how long that takes.
    fn run(mut speed: f32, frames: f32) -> (f32, f32) {
        let (mut far, mut count) = (0., 0);
        while speed != 0. {
            let (step, left) = glide(speed, 1. / frames);
            assert!(left.abs() < speed.abs() && step * speed >= 0.);
            (far, speed, count) = (far + step, left, count + 1);
        }
        (far, count as f32 / frames)
    }

    #[test]
    fn a_throw_goes_equally_far_at_every_frame_rate() {
        for speed in [120., -900., 4_000.] {
            let (far, seconds) = run(speed, 60.);
            assert_eq!(far.is_sign_positive(), speed.is_sign_positive());
            for frames in [24., 90., 120.] {
                let (other, time) = run(speed, frames);
                assert!((far - other).abs() < 1., "{far} {other}");
                assert!((seconds - time).abs() < 0.05, "{seconds} {time}");
            }
        }
        // A quick throw passes about two screens and stops within 2 seconds.
        let (far, seconds) = run(3_000., 60.);
        assert!((1_100. ..1_500.).contains(&far), "{far}");
        assert!((1.5..2.1).contains(&seconds), "{seconds}");
        assert_eq!(glide(0., 0.1), (0., 0.));
    }
}
