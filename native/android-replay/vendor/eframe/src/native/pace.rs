//! Togle: when a window makes its next frame after one that changed nothing. The screen holds up a
//! frame that brings a picture, so frames run no faster than the screen. Without a picture nothing
//! holds them up, and an app that always asks for the next frame would keep the processor busy.

use std::{
    collections::HashMap,
    hash::Hash,
    time::{Duration, Instant},
};

/// So many frames may follow each other at once. egui makes three for a key, and the window should
/// be ready again when the letter comes.
const AT_ONCE: u32 = 4;

/// A window can move to another screen, but asking for its rate takes time.
const RATE_HOLDS: Duration = Duration::from_secs(1);

/// Each window counts on its own.
pub struct Paces<W>(HashMap<W, Pace>);

impl<W> Default for Paces<W> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<W: Eq + Hash> Paces<W> {
    pub fn of(&mut self, window: W) -> &mut Pace {
        self.0.entry(window).or_default()
    }

    pub fn forget(&mut self, window: W) {
        self.0.remove(&window);
    }

    /// Someone pressed a key, and that is worth a frame at once.
    pub fn hurry(&mut self, window: W) {
        if let Some(pace) = self.0.get_mut(&window) {
            pace.next = None;
        }
    }

    /// Moves a frame that is due to a later time when it is too early for it.
    pub fn hold(&self, window: W, now: Instant, frame: &mut Instant) -> bool {
        let next = self.0.get(&window).and_then(|pace| pace.wait(now));
        *frame = next.unwrap_or(*frame);
        next.is_some()
    }
}

#[derive(Default)]
pub struct Pace {
    /// When the screen would be done with a picture for each frame so far.
    done: Option<Instant>,

    /// The next frame waits until then.
    next: Option<Instant>,

    /// How long the screen shows a picture, and when it said so.
    rate: Option<(Instant, Duration)>,
}

impl Pace {
    /// A frame began at this time. It is `still` when it brought no picture. `rate` asks the screen
    /// for its pictures in 1 000 seconds.
    pub fn frame(&mut self, began: Instant, still: bool, rate: impl FnOnce() -> Option<u32>) {
        let old = |(asked, _): &(Instant, Duration)| began.duration_since(*asked) >= RATE_HOLDS;
        if self.rate.as_ref().is_none_or(old) {
            self.rate = Some((began, on_screen(rate())));
        }
        let picture = self.rate.map_or(Duration::ZERO, |(_, picture)| picture);
        let ahead = self
            .done
            .map_or(Duration::ZERO, |done| done.saturating_duration_since(began));
        // A screen that doesn't hold up its pictures would let this grow for ever.
        let ahead = (ahead + picture).min(picture * AT_ONCE);
        self.done = Some(began + ahead);
        let wait = ahead.saturating_sub(picture * (AT_ONCE - 1));
        self.next = (still && !wait.is_zero()).then(|| began + wait);
    }

    /// The time of the next frame, if it is too early for it.
    fn wait(&self, now: Instant) -> Option<Instant> {
        self.next.filter(|next| now < *next)
    }
}

/// How long the screen shows a picture. A driver can say 0 or 1 when it doesn't know its rate.
fn on_screen(rate: Option<u32>) -> Duration {
    let rate = rate.filter(|rate| *rate >= 20_000).unwrap_or(60_000);
    Duration::from_secs(1_000) / rate.min(500_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Duration = Duration::from_millis(10);
    const RATE: Option<u32> = Some(100_000);

    #[test]
    fn a_loop_without_changes_runs_as_fast_as_the_screen() {
        let start = Instant::now();
        let mut pace = Pace::default();
        let mut now = start;
        let mut frames = 0;
        while now < start + Duration::from_secs(1) {
            pace.frame(now, true, || RATE);
            frames += 1;
            // The frame itself takes a part of the time.
            now += Duration::from_millis(1);
            now = pace.wait(now).unwrap_or(now);
        }
        assert!((100..=100 + AT_ONCE).contains(&frames), "{frames}");
    }

    #[test]
    fn the_frames_after_a_key_come_at_once_and_again_after_a_pause() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        for _ in 0..3 {
            for _ in 1..AT_ONCE {
                pace.frame(now, true, || RATE);
                assert_eq!(pace.wait(now), None);
            }
            pace.frame(now, true, || RATE);
            assert_eq!(pace.wait(now), Some(now + PICTURE));
            assert_eq!(pace.wait(now + PICTURE), None);
            now += PICTURE * AT_ONCE;
        }
    }

    #[test]
    fn a_window_holds_its_own_frames_and_none_for_a_key() {
        let [one, other] = [1, 2];
        let mut paces = Paces::default();
        let now = Instant::now();
        for _ in 0..AT_ONCE {
            paces.of(one).frame(now, true, || RATE);
        }
        paces.of(other).frame(now, true, || RATE);
        let hold = |paces: &Paces<i32>, window, at| {
            let mut frame = now;
            (paces.hold(window, at, &mut frame), frame)
        };
        assert_eq!(hold(&paces, one, now), (true, now + PICTURE));
        assert_eq!(hold(&paces, one, now + PICTURE), (false, now));
        assert_eq!(hold(&paces, other, now), (false, now));
        paces.hurry(other);
        assert!(hold(&paces, one, now).0);
        paces.hurry(one);
        assert_eq!(hold(&paces, one, now), (false, now));
        // The frame for the key changed nothing, and the loop goes on as before.
        paces.of(one).frame(now, true, || RATE);
        assert!(hold(&paces, one, now).0);
        paces.forget(one);
        assert!(!hold(&paces, one, now).0);
    }

    #[test]
    fn a_picture_holds_up_nothing_here() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        // A screen that takes each picture at once.
        for _ in 0..1_000 {
            pace.frame(now, false, || RATE);
            assert_eq!(pace.wait(now), None);
            now += Duration::from_micros(100);
        }
        pace.frame(now, true, || RATE);
        assert_eq!(pace.wait(now), Some(now + PICTURE));
        // The picture after it is ready, and the frame that asks for it can come.
        pace.frame(now, false, || RATE);
        assert_eq!(pace.wait(now), None);
    }

    #[test]
    fn the_rate_comes_from_the_screen_and_not_for_each_frame() {
        assert_eq!(on_screen(Some(100_000)), PICTURE);
        for unknown in [None, Some(0), Some(1_000)] {
            assert_eq!(on_screen(unknown), Duration::from_secs(1) / 60);
        }
        assert_eq!(on_screen(Some(u32::MAX)), Duration::from_millis(2));

        let mut pace = Pace::default();
        let now = Instant::now();
        pace.frame(now, true, || RATE);
        pace.frame(now + RATE_HOLDS / 2, true, || panic!("asked again"));
        let mut asked = false;
        pace.frame(now + RATE_HOLDS, true, || {
            asked = true;
            RATE
        });
        assert!(asked);
    }
}
