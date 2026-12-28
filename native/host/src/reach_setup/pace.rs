//! The relay takes only so many messages in a second. What someone waits for
//! while they type goes out evenly in that second, not all at its start.
use std::time::{Duration, Instant};
use togle_native_reach::RELAY_MESSAGES;

/// The echoes of someone who types all the time are this far apart.
pub(super) const EVEN: Duration = Duration::from_millis(40);
/// After a pause so many go out right after each other, and then another one
/// after each of these times.
const QUICK: u32 = 4;
const AGAIN: Duration = Duration::from_millis(50);

/// How far apart messages have to go from now on so that the relay takes each
/// of them in time. `kept` places stay free beside them. `spare_in` says how
/// long until the relay takes so many messages more.
pub(super) fn apart(kept: usize, spare_in: impl FnMut(usize) -> Duration) -> Duration {
    let waits = ahead(kept, spare_in).map(|(wait, count)| wait / count);
    waits.max().unwrap_or_default()
}

/// How long until they can go out as evenly as `EVEN` says.
pub(super) fn calm(kept: usize, spare_in: impl FnMut(usize) -> Duration) -> Duration {
    let waits = ahead(kept, spare_in).map(|(wait, count)| wait.saturating_sub(EVEN * count));
    waits.max().unwrap_or_default()
}

/// How long until there is room for the next one after the message that goes
/// now, for the one after that, and so on.
fn ahead(
    kept: usize,
    mut spare_in: impl FnMut(usize) -> Duration,
) -> impl Iterator<Item = (Duration, u32)> {
    let places = kept + 2..=RELAY_MESSAGES;
    places
        .zip(1..)
        .map(move |(messages, count)| (spare_in(messages), count))
}

/// When the next echo or the next keys can go out.
#[derive(Clone, Default)]
pub(super) struct Pace {
    /// When the last one went out, and how much time the quick ones took from
    /// the next ones then.
    last: Option<(Instant, Duration)>,
    apart: Duration,
}

impl Pace {
    const TAKES: Duration = AGAIN.saturating_mul(QUICK - 1);

    /// None says that it can go at once.
    pub fn next(&self) -> Option<Instant> {
        let (at, taken) = self.last?;
        Some(at + taken.saturating_sub(Self::TAKES).min(self.apart))
    }

    /// One goes out now, and the next one so long after it. `counts` says
    /// that it takes the place of a quick one.
    pub fn went(&mut self, now: Instant, apart: Duration, counts: bool) {
        let taken = self.last.map_or(Duration::ZERO, |(at, taken)| {
            taken.saturating_sub(now.saturating_duration_since(at))
        });
        let taken = match counts {
            true => taken.min(Self::TAKES) + AGAIN,
            false => taken,
        };
        self.last = Some((now, taken));
        self.apart = apart;
    }

    /// Whether one took a quick place that is not free again.
    #[cfg(test)]
    pub fn took(&self) -> bool {
        self.last.is_some_and(|(_, taken)| !taken.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    /// So many messages went out, one `every` so often. The next one is due.
    fn spare_in(sent: usize, every: Duration) -> impl FnMut(usize) -> Duration {
        move |messages| {
            let missing = messages.saturating_sub(RELAY_MESSAGES - sent);
            let later = (sent + 1).saturating_sub(missing) as u32;
            match missing {
                0 => Duration::ZERO,
                _ => Duration::from_secs(1).saturating_sub(every * later),
            }
        }
    }

    #[test]
    fn a_free_relay_asks_for_no_pause_and_a_full_one_for_its_whole_second() {
        assert_eq!(apart(9, spare_in(0, ms(0))), ms(0));
        assert_eq!(calm(9, spare_in(0, ms(0))), ms(0));
        // All went out at once. The next one waits for a second.
        assert_eq!(apart(9, spare_in(34, ms(0))), ms(1_000));
        assert_eq!(calm(9, spare_in(34, ms(0))), ms(1_000) - EVEN);
        // There is room for five more, so that the sixth one is the first
        // that waits.
        assert_eq!(apart(9, spare_in(19, ms(0))), ms(1_000) / 6);
        assert_eq!(calm(9, spare_in(19, ms(0))), ms(1_000) - EVEN * 6);
        // An even pace goes on.
        assert!(apart(9, spare_in(22, ms(45))) <= EVEN);
        assert_eq!(calm(9, spare_in(22, ms(45))), ms(0));
    }

    #[test]
    fn a_few_are_quick_after_a_pause_and_the_others_even() {
        let start = Instant::now();
        let mut pace = Pace::default();
        let mut went = |from: u64, to: u64, counts: bool| {
            let mut went = Vec::new();
            for step in from..to {
                let now = start + ms(step);
                if step % 16 == 0 && pace.next().is_none_or(|at| at <= now) {
                    pace.went(now, ms(64), counts);
                    went.push(step);
                }
            }
            went
        };
        // The time of the first four is enough for a fifth one. Later another
        // quick one goes out for each 50 ms.
        assert_eq!(went(0, 240, true), [0, 16, 32, 48, 64, 112, 160, 208]);
        assert_eq!(went(1_600, 1_660, true), [1_600, 1_616, 1_632, 1_648]);
        // Those that don't count leave the quick ones to the others.
        assert_eq!(went(3_200, 3_250, false), [3_200, 3_216, 3_232, 3_248]);
        assert_eq!(went(3_264, 3_324, true), [3_264, 3_280, 3_296, 3_312]);
    }
}
