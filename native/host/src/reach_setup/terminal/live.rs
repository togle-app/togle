//! When a viewer hears of a terminal that it follows. It gets each new screen
//! without asking, and with it which of its keys the program has.
use crate::reach_setup::pace::EVEN;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Programs draw in steps. The first one waits this long for the rest.
const DRAWS: Duration = Duration::from_millis(5);
/// While a key, wheel or pointer event is being drawn, let the first
/// few replies follow the display. If a viewer falls one acknowledgement
/// batch behind, coalesce again instead of filling its entire window. Only a
/// few go out like this after each other, see `Pace`.
const INTERACTIVE: Duration = Duration::from_millis(16);
const INTERACTIVE_WINDOW: usize = 4;
/// The time between two screens while someone types there.
const TYPING: Duration = EVEN;
/// Streaming output can use up to 23 of the 26 unsolicited messages
/// available each second. Back off after one unconfirmed batch so slow
/// viewers see the latest output rather than a queue of intermediate frames.
/// All terminals in which nobody types share this pace. Without it two of them
/// fill the relay in half a second, and a letter then waits for the other half.
pub(super) const STREAMING: Duration = Duration::from_millis(45);
const WATCHING: Duration = Duration::from_millis(100);
/// Someone who types into a program that draws a lot takes all the room. One
/// of the others that waits this long then goes out before the next echo. The
/// echo loses at most three of its 26 messages in a second to them.
pub(super) const PATIENCE: Duration = Duration::from_millis(350);
/// Someone types for this long after a key.
const TYPES: Duration = Duration::from_secs(1);
/// A program that shows a key has done so by then.
const SETTLES: Duration = Duration::from_millis(80);
/// Keys without a screen are confirmed by then, even while more of them come.
const CONFIRMS: Duration = Duration::from_millis(250);
/// So many screens can be on their way. A slow viewer then gets only the
/// newest one.
const WINDOW: usize = 10;
/// A screen that the viewer has not confirmed by now never arrived.
const LOST: Duration = Duration::from_secs(3);
/// The list of terminals beside it can change without its screen.
const LOOKS: Duration = Duration::from_secs(1);
/// A busy program is asked again after this.
const BUSY: Duration = Duration::from_millis(15);

pub(super) struct Live {
    /// The screen that went out last, and when.
    sent: u64,
    at: Instant,
    /// Screens that the viewer has not confirmed.
    open: VecDeque<(u64, Instant)>,
    /// When the program first drew something newer.
    noticed: Option<Instant>,
    /// A screen got lost. The next one goes out even if it is the same.
    again: bool,
    busy: Option<Instant>,
    /// The bytes that this viewer typed until then.
    keys: VecDeque<(Instant, u64)>,
    typed: u64,
    /// The bytes that the program had long enough to show.
    taken: u64,
    last_key: Option<Instant>,
    /// Keys that the viewer does not know to have arrived.
    owed: Option<Instant>,
    told: u64,
    looked: Instant,
    /// A note of the host about the last keys.
    pub notice: Option<String>,
}

impl Live {
    pub fn new(sent: u64, now: Instant) -> Self {
        Self {
            sent,
            at: now,
            open: VecDeque::new(),
            noticed: None,
            again: false,
            busy: None,
            keys: VecDeque::new(),
            typed: 0,
            taken: 0,
            last_key: None,
            owed: None,
            told: 0,
            looked: now,
            notice: None,
        }
    }

    /// The screen that the viewer has or will have.
    pub fn sent(&self) -> u64 {
        self.sent
    }

    /// The same for the question whether there is a newer one.
    pub fn after(&self) -> Option<u64> {
        (!self.again).then_some(self.sent)
    }

    pub fn typed(&mut self, bytes: usize, now: Instant) {
        self.typed += bytes as u64;
        self.keys.push_back((now, self.typed));
        self.last_key = Some(now);
        self.owed.get_or_insert(now);
    }

    /// Whether someone types there.
    pub fn types(&self, now: Instant) -> bool {
        self.last_key
            .is_some_and(|at| now.saturating_duration_since(at) < TYPES)
    }

    /// The viewer has this screen and all before it.
    pub fn confirmed(&mut self, screen: u64) {
        while self.open.front().is_some_and(|(open, _)| *open <= screen) {
            self.open.pop_front();
        }
    }

    /// The viewer lacks the screen on which the next one builds.
    pub fn whole(&mut self) {
        self.open.clear();
        self.again = true;
    }

    pub fn changed(&mut self, now: Instant) {
        self.noticed.get_or_insert(now);
    }

    /// When the next screen goes out.
    fn screen(&self, now: Instant) -> Option<Instant> {
        let pace = match self.last_key.map(|at| now.saturating_duration_since(at)) {
            Some(age) if age < SETTLES && self.open.len() < INTERACTIVE_WINDOW => INTERACTIVE,
            Some(age) if age < TYPES => TYPING,
            _ if self.open.len() < INTERACTIVE_WINDOW
                && self.noticed.is_some_and(|at| at < self.at + WATCHING) =>
            {
                STREAMING
            }
            _ => WATCHING,
        };
        let noticed = self.noticed.filter(|_| self.open.len() < WINDOW);
        let next = noticed.map(|at| (at + DRAWS).max(self.at + pace));
        [next, self.lost()].into_iter().flatten().min()
    }

    /// When one that never arrived goes out again.
    fn lost(&self) -> Option<Instant> {
        if self.again {
            return Some(self.at);
        }
        self.open.front().map(|(_, at)| *at + LOST)
    }

    /// When the viewer hears of its keys, if no screen tells it before.
    fn word(&self) -> Option<Instant> {
        let last = self.last_key.filter(|_| self.told < self.typed)?;
        let settled = last + SETTLES;
        let word = self.owed.map_or(settled, |at| settled.min(at + CONFIRMS));
        (self.open.len() < WINDOW).then_some(word)
    }

    /// When the viewer hears something next, as far as one knows now.
    pub fn due(&self, now: Instant) -> Instant {
        self.asked(self.waits(now))
    }

    /// When it has waited too long for the terminals in which someone types.
    pub fn overdue(&self, now: Instant) -> Instant {
        self.asked(self.waits(now) + PATIENCE)
    }

    /// Since when there is something to say, or when there will be.
    pub fn waits(&self, now: Instant) -> Instant {
        let looks = self.looked + LOOKS;
        let next = [self.screen(now), self.word()].into_iter().flatten();
        next.min().map_or(looks, |at| at.min(looks))
    }

    /// A busy program is not asked before its time.
    fn asked(&self, at: Instant) -> Instant {
        self.busy.map_or(at, |busy| at.max(busy))
    }

    /// The viewer hears something now. Its keys never go without the screen
    /// that shows them.
    pub fn wants(&mut self, now: Instant) -> bool {
        if self.busy.is_some_and(|busy| busy > now) {
            return false;
        }
        self.busy = None;
        if self.lost().is_some_and(|at| at <= now) {
            self.whole();
        }
        let due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        due(self.screen(now)) || due(self.word())
    }

    /// Whether a screen went out at this time or later.
    pub fn drew(&self, now: Instant) -> bool {
        self.at >= now
    }

    /// The program was asked for its screen. None says that it is the same.
    pub fn drawn(&mut self, screen: Option<u64>, now: Instant) {
        self.noticed = None;
        if let Some(screen) = screen {
            self.again = false;
            self.sent = screen;
            self.at = now;
            self.open.push_back((screen, now));
        }
    }

    /// The program was too busy to say what it shows.
    pub fn later(&mut self, now: Instant) {
        self.busy = Some(now + BUSY);
        self.noticed.get_or_insert(now);
    }

    /// Whether to look at all that belongs to the terminal.
    pub fn looks(&mut self, now: Instant) -> bool {
        let looks = now >= self.looked + LOOKS;
        if looks {
            self.looked = now;
        }
        looks
    }

    /// The viewer hears now that its keys arrived. Returns how many bytes of
    /// them the program had long enough to show.
    pub fn tell(&mut self, now: Instant) -> u64 {
        while let Some((_, typed)) = self.keys.front().filter(|(at, _)| *at + SETTLES <= now) {
            self.taken = *typed;
            self.keys.pop_front();
        }
        self.told = self.taken;
        self.owed = None;
        self.taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(count: u64) -> Duration {
        Duration::from_millis(count)
    }

    /// A viewer that saw nothing new for a while.
    fn quiet() -> (Live, Instant) {
        let start = Instant::now();
        (Live::new(1, start), start + ms(500))
    }

    #[test]
    fn the_answer_to_a_key_goes_out_as_soon_as_it_is_drawn() {
        let (mut live, at) = quiet();
        live.typed(1, at);
        assert!(!live.wants(at));
        live.changed(at + ms(8));
        live.changed(at + ms(10));
        assert_eq!(live.due(at + ms(8)), at + ms(13));
        assert!(live.wants(at + ms(13)));
        live.drawn(Some(2), at + ms(13));
        // The program could still draw more for this key.
        assert_eq!(live.tell(at + ms(13)), 0);
        assert_eq!(live.due(at + ms(14)), at + SETTLES);
        assert!(!live.wants(at + SETTLES - ms(1)) && live.wants(at + SETTLES));
        live.drawn(None, at + SETTLES);
        assert_eq!(live.tell(at + SETTLES), 1);
        assert!(!live.wants(at + ms(999)));
    }

    #[test]
    fn an_interaction_can_draw_each_frame_until_the_viewer_falls_behind() {
        let (mut live, start) = quiet();
        for step in 0..=INTERACTIVE_WINDOW {
            let at = start + ms(16 * step as u64);
            live.typed(1, at);
            live.changed(at);
            if step == INTERACTIVE_WINDOW {
                // A slow link never accumulates a full-speed replay.
                assert_eq!(live.due(at), at + DRAWS - INTERACTIVE + TYPING);
                live.confirmed(live.sent());
                assert_eq!(live.due(at), at + DRAWS);
            }
            assert_eq!(live.due(at), at + DRAWS);
            assert!(live.wants(at + DRAWS));
            live.drawn(Some(live.sent() + 1), at + DRAWS);
            live.tell(at + DRAWS);
        }
    }

    #[test]
    fn keys_that_show_nothing_are_confirmed_while_more_of_them_come() {
        let (mut live, at) = quiet();
        let mut told = Vec::new();
        for step in 0..60 {
            let now = at + ms(step * 10);
            if step % 5 == 0 && step < 40 {
                live.typed(1, now);
            }
            if live.wants(now) {
                live.drawn(None, now);
                told.push((step * 10, live.tell(now)));
            }
        }
        assert_eq!(told, [(250, 4), (430, 8)]);
    }

    #[test]
    fn streaming_follows_a_fast_viewer_without_polling_while_idle() {
        let (mut live, at) = quiet();
        let mut sent = Vec::new();
        for step in 0..1_000 {
            let now = at + ms(step);
            live.changed(now);
            if live.wants(now) {
                sent.push(step);
                live.drawn(Some(live.sent() + 1), now);
                if sent.len().is_multiple_of(INTERACTIVE_WINDOW) {
                    live.confirmed(live.sent());
                }
            }
        }
        assert_eq!(sent.len(), 23);
        assert!(sent.windows(2).all(|pair| pair[1] - pair[0] == 45));
        let last = at + ms(*sent.last().unwrap());
        live.drawn(None, last + STREAMING);
        assert!(live.looks(last + STREAMING));
        assert_eq!(live.due(last + STREAMING), last + STREAMING + LOOKS);
    }

    #[test]
    fn a_backlogged_stream_coalesces_then_speeds_up_on_confirmation() {
        let (mut live, start) = quiet();
        for step in 0..INTERACTIVE_WINDOW {
            let at = start + STREAMING * step as u32;
            live.changed(at);
            assert!(live.wants(at + DRAWS));
            live.drawn(Some(live.sent() + 1), at + DRAWS);
        }
        let last = live.at;
        live.changed(last + ms(1));
        assert_eq!(live.due(last + ms(1)), last + WATCHING);
        assert!(!live.wants(last + STREAMING));
        live.confirmed(live.sent());
        assert!(live.wants(last + STREAMING));
    }

    #[test]
    fn a_viewer_that_asks_for_a_whole_screen_gets_it_at_once_and_once() {
        let (mut live, at) = quiet();
        assert!(!live.wants(at));
        live.whole();
        assert_eq!(live.after(), None, "even if the program drew nothing new");
        assert!(live.due(at) <= at && live.wants(at));
        live.drawn(Some(1), at);
        assert_eq!(live.after(), Some(1));
        assert!(!live.wants(at + ms(900)));
        live.confirmed(1);
        assert!(!live.wants(at + LOST));
    }

    #[test]
    fn a_busy_program_fills_neither_the_way_nor_a_slow_viewer() {
        let (mut live, at) = quiet();
        let mut screen = 1;
        let mut run = |live: &mut Live, from: u64, to: u64| {
            let mut screens = 0;
            for now in (from..to).step_by(5) {
                live.changed(at + ms(now));
                if live.wants(at + ms(now)) {
                    screen += 1;
                    screens += 1;
                    live.drawn(Some(screen), at + ms(now));
                }
            }
            screens
        };
        assert_eq!(run(&mut live, 0, 1_000), WINDOW);
        assert_eq!(run(&mut live, 1_000, 3_000), 0);
        live.confirmed(live.sent());
        // Four quick frames, then only one per 100 ms without confirmation.
        assert_eq!(run(&mut live, 3_000, 3_500), 7);
        live.confirmed(live.sent());
        live.typed(1, at + ms(3_500));
        assert!((6..=12).contains(&run(&mut live, 3_500, 3_900)));
    }

    #[test]
    fn a_screen_that_never_arrived_goes_out_again() {
        let (mut live, at) = quiet();
        live.changed(at);
        assert!(live.wants(at + DRAWS));
        live.drawn(Some(2), at + DRAWS);
        assert_eq!(live.after(), Some(2));
        let late = at + DRAWS + LOST;
        assert!(!live.wants(late - ms(1)));
        // The same screen counts as a new one now.
        assert!(live.wants(late) && live.after().is_none());
        // A program that is busy then is asked again.
        live.later(late);
        assert!(!live.wants(late) && live.due(late) == late + BUSY);
        assert!(live.wants(late + BUSY) && live.after().is_none());
        live.drawn(Some(2), late + BUSY);
        assert_eq!(live.after(), Some(2));
        live.confirmed(2);
        assert!(!live.wants(late + LOST + LOST));
    }
}
