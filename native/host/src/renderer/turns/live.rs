//! The program goes on, and the other devices look at it too. It draws its live
//! picture for each of them again and again, between two of its own steps. A
//! device keeps its last picture until the next one is there. So nobody sees
//! one that was made for another screen.

use super::*;

/// A device keeps a picture of its own so long. After that it sees what the
/// main screen shows. On a busy computer the next one takes its time.
const KEEPS: Duration = Duration::from_secs(4);
/// So long someone who types on the main screen can hold up the others.
const HELD_UP: Duration = Duration::from_secs(1);
/// After the last key someone still types for so long.
const TYPES: Duration = Duration::from_secs(1);
/// A program needs a moment to read a key.
const READS_KEY: Duration = Duration::from_millis(10);
/// It also needs one after it wrote something. Until then it can miss a size.
const WRITES: Duration = Duration::from_millis(5);
/// One that never stops writing gets no more time than this.
const WRITES_ON: Duration = Duration::from_millis(50);
/// It rests so many times as long as the last pictures took, and not longer
/// than `RESTS`.
const REST: u32 = 2;
const RESTS: Duration = Duration::from_millis(400);
/// What it writes so soon after a turn is its answer to that turn.
const ANSWERS: Duration = Duration::from_millis(150);
/// It begins to draw so soon, or it missed the size.
const BEGINS: Duration = Duration::from_millis(250);
/// So many sizes in a row it can miss. Then it is one that doesn't answer.
const MISSES: u32 = 3;

pub(super) struct Live {
    /// Since when the program wrote something that the live pictures lack.
    pub behind: Option<Instant>,
    /// These pictures are being drawn now.
    pub drawing: bool,
    /// When the last turn ended, whatever it was for.
    pub ended: Instant,
    /// When all devices had their live pictures, and how long that took.
    all_ended: Instant,
    all_took: Duration,
    missed: u32,
    /// So many turns in a row had no other cause than the one before.
    caused: u32,
}

impl Live {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            behind: None,
            drawing: false,
            ended: now,
            all_ended: now,
            all_took: Duration::ZERO,
            missed: 0,
            caused: 0,
        }
    }

    /// The program wrote something for the main screen.
    pub fn wrote(&mut self, now: Instant) {
        self.behind.get_or_insert(now);
        if now > self.ended + ANSWERS {
            self.caused = 0;
        }
    }

    /// The program has time for itself until then.
    fn rests_until(&self) -> Instant {
        let longer = 1 << self.caused.saturating_sub(1).min(6);
        self.all_ended + ((self.all_took * REST).min(RESTS) * longer).min(CALM)
    }
}

impl Turns {
    /// The program can draw for the devices while it goes on. It has to clear
    /// the screen for each drawing, or nobody knows where that begins.
    fn draws_live(&self) -> bool {
        self.can_draw_now()
            && (self.clears || !self.answered)
            && self.not_before.is_none_or(|at| Instant::now() >= at)
    }

    /// A device still shows this picture of its own, although the program went
    /// on. The next one is on its way.
    pub(super) fn keeps(&self, own: &DeviceDrawing) -> bool {
        !own.live_frame.rows.is_empty()
            && self.draws_live()
            && (self.live.behind).is_none_or(|behind| behind.elapsed() < KEEPS)
    }

    /// The devices whose live picture `is_old`.
    fn old(&self, is_old: impl Fn(&DeviceDrawing) -> bool) -> Vec<(u16, u16)> {
        let sizes = self.other_sizes.iter().copied();
        let sizes = sizes.filter(|size| *size != self.main_size);
        let old = |size: &(u16, u16)| self.drawings.get(size).is_none_or(&is_old);
        sizes.filter(old).collect()
    }

    /// The device that someone types on. They wait for their own letters.
    fn typist(&self) -> Option<(u16, u16)> {
        let input = self.turn_input.lock().unwrap();
        let types = input.last_typed().elapsed() < TYPES;
        input.typist.filter(|_| types)
    }

    /// When the devices get their next live pictures. The one that someone
    /// types on gets it at once. On the main screen the typist comes first, and
    /// the others wait for a pause.
    pub(super) fn live_at(&self, revision: u64) -> Option<Instant> {
        let behind = self.live.behind.filter(|_| self.draws_live())?;
        let old = self.old(|own| own.main_revision != revision);
        if old.is_empty() {
            return None;
        }
        let typist = self.typist();
        let input = self.turn_input.lock().unwrap();
        let typed = input.last_typed();
        let behind = behind.max((self.last_output + WRITES).min(behind + WRITES_ON));
        let rested = behind.max(self.live.rests_until());
        let at = match typist {
            // They see nothing yet.
            _ if old.iter().any(|size| self.is_first(*size).is_some()) => {
                behind.max(typed + READS_KEY)
            }
            Some(size) if old.contains(&size) => (behind.max(typed + READS_KEY)).min(rested),
            Some(_) => rested,
            None => rested.max((typed + READER_UNTYPED).min(behind + HELD_UP)),
        };
        if input.keys_pending() || input.is_hurry() {
            return Some(at.max(Instant::now() + Duration::from_millis(5)));
        }
        Some(at)
    }

    /// The program draws the live pictures again, and nothing else. This takes
    /// it only a moment.
    pub(super) fn draw_live(&mut self, ctx: &mut TurnContext<'_>) {
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        let mut sizes = self.old(|own| !is_new(own, ctx));
        if sizes.is_empty() {
            // It wrote something, but the picture is the same.
            self.live.behind = None;
            return;
        }
        let now = Instant::now();
        if (self.turn_input.lock().unwrap())
            .try_begin_turn(now, Duration::ZERO)
            .is_err()
        {
            return;
        }
        let rested = now >= self.live.rests_until();
        let typist = self.typist();
        if let Some(typist) = typist.filter(|size| sizes.contains(size)) {
            sizes.retain(|size| *size != typist && rested);
            sizes.insert(0, typist);
        }
        let start = *ctx.revision;
        self.log.clear();
        (self.missed, self.busy, self.turned) = (self.repair, true, false);
        self.live.drawing = true;
        self.stats.live += 1;
        let mut all = rested;
        for size in sizes {
            // The next keys of the typist wait only for the picture there.
            let waits = Some(size) != typist && self.turn_input.lock().unwrap().is_hurry();
            if waits || self.disconnected || !self.draw_live_for(size, start, ctx) {
                all = false;
                break;
            }
            Gate::notify(ctx.on_change);
        }
        self.end_turn(ctx);
        self.live.drawing = false;
        if typist.is_some() {
            self.live.caused = 0;
        } else {
            self.live.caused += 1;
        }
        if all || typist.is_none() {
            self.live.all_ended = self.live.ended;
            self.live.all_took = self.live.ended.saturating_duration_since(now);
        }
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        let old = !self.old(|own| !is_new(own, ctx)).is_empty();
        self.live.behind = old.then_some(self.live.ended);
        Gate::notify(ctx.on_change);
        self.answer_late(false, ctx);
    }

    /// False if there is no new picture for this device.
    fn draw_live_for(&mut self, size: (u16, u16), start: u64, ctx: &mut TurnContext<'_>) -> bool {
        // The first one is at least as full as the main screen.
        let main = ctx.live.0.as_ref().map(|now| &now.frame);
        let before = self.drawings.get(&size).map(|own| &own.live_frame);
        let before = before.filter(|before| !before.rows.is_empty()).or(main);
        let need = before.map_or(0, |before| filled_rows(before));
        let drawn = self.draw_in(size, need, BEGINS, ctx);
        if self.is_hurry() || self.disconnected {
            return false;
        }
        if drawn.is_none() {
            self.live.missed += 1;
            if self.live.missed >= MISSES {
                self.live.missed = 0;
                self.no_answer();
            }
            return false;
        }
        (self.live.missed, self.ignored, self.not_before) = (0, 0, None);
        let Some((frame, view)) = self.spare.as_mut().and_then(|s| s.screen().ok()) else {
            return false;
        };
        *ctx.next_rev = ctx.next_rev.wrapping_add(1);
        let revision = *ctx.next_rev;
        let live_frame = Arc::new(frame);
        if let Some(own) = self.drawings.get_mut(&size) {
            (own.revision, own.main_revision) = (revision, start);
            (own.live_frame, own.live_view) = (live_frame, view);
            return true;
        }
        let first = DeviceDrawing {
            size,
            id: revision,
            revision,
            main_revision: start,
            tall_revision: u64::MAX,
            live_frame,
            live_view: view,
            tall: Arc::default(),
            // Nobody knows yet what is further up.
            above: Some(0),
            more: false,
            made: None,
        };
        self.drawings.insert(size, first);
        true
    }
}
