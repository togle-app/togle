//! How long the other computer takes to show a key.
use std::time::Duration;

/// A guess waits at least and at most this long for the real screen.
const LEAST: Duration = Duration::from_millis(300);
pub(super) const MOST: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pace {
    /// The mean time in seconds, and how far a key differs from it. None until
    /// one key was shown.
    known: Option<(f32, f32)>,
}

impl Pace {
    pub fn took(&mut self, time: Duration) {
        let time = time.as_secs_f32();
        let (mean, spread) = self.known.unwrap_or((time, time / 2.));
        let off = (time - mean).abs();
        self.known = Some((mean + (time - mean) / 8., spread + (off - spread) / 4.));
    }

    /// Most keys show up within this time.
    pub fn usual(&self) -> Duration {
        let most = |(mean, spread): (f32, f32)| mean + 2. * spread;
        Duration::from_secs_f32(self.known.map_or(0., most))
    }

    /// Later than this a key will not show up any more. A program can take a
    /// while longer for one key, for example when a turn starts.
    pub fn limit(&self) -> Duration {
        let limit =
            |(mean, spread): (f32, f32)| Duration::from_secs_f32(1.5 * mean + 4. * spread + 0.2);
        self.known.map_or(MOST, limit).clamp(LEAST, MOST)
    }
}
