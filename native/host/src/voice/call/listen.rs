//! One side of a call: opens its device, opens it again when it stops, and
//! cuts what it hears into phrases.
use super::{SAMPLES_PER_MS, Setup, Shared, Wish};
use crate::voice::input::{Heard, Listen, Opened, Refusal};
use crate::voice::sound::{Convert, Cutter, FRAME, FRAME_MS, Frames, loudness, meter};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use togle_session::calls::Speaker;
use togle_session::voice::SideState;
use zeroize::Zeroize;

/// A sound shorter than this is no sentence.
const SHORTEST_MS: u64 = 600;
/// Blocks of a device, about two seconds.
const BLOCKS: usize = 200;
const ATTEMPTS: u32 = 5;
const ATTEMPT: Duration = Duration::from_millis(400);
/// The system's choice of a device can change during a call.
const LOOK_EVERY: Duration = Duration::from_secs(3);
/// A device that plays nothing sends nothing.
const GAP_MS: i64 = 200;
/// Enough silence to end a phrase.
const MOST_SILENCE: i64 = 40;
const STEP: i64 = FRAME_MS as i64;

enum Ended {
    /// The person or the call app closed it, or the call is over.
    Closed,
    /// The system now uses another device.
    Changed,
    /// The device is gone.
    Lost,
}

pub(super) fn run(shared: &Shared, setup: &Setup, speaker: Speaker) {
    let what = match speaker {
        Speaker::Me => Listen::Microphone(setup.microphone.clone()),
        Speaker::Them => Listen::Speakers,
    };
    let live = setup.ears.as_ref().is_some_and(|ears| ears.live());
    let mut line = Line {
        shared,
        speaker,
        // The person reads the others. Their own words come when finished.
        cutter: setup
            .ears
            .is_some()
            .then(|| Cutter::new(live && speaker == Speaker::Them, SHORTEST_MS)),
        convert: Convert::new(crate::voice::sound::RATE),
        rate: 0,
        frames: Frames::default(),
        position: shared.clock.now(),
    };
    let mut lost = false;
    loop {
        match shared.wish(speaker) {
            Wish::Over => break,
            Wish::Closed => {
                line.close();
                lost = false;
                let state = shared.lock();
                drop(shared.wait(state, Duration::from_millis(100)));
                continue;
            }
            Wish::Listen => {}
        }
        let (send, heard) = mpsc::sync_channel(BLOCKS);
        let chosen = setup.inputs.chosen(&what);
        match open(shared, speaker, lost, || {
            setup.inputs.open(&what, send.clone())
        }) {
            Ok(Some(opened)) => {
                drop(send);
                lost = matches!(
                    line.follow(opened, &heard, || setup.inputs.chosen(&what) != chosen),
                    Ended::Lost
                );
            }
            Ok(None) => {}
            Err(problem) => {
                line.unavailable(problem);
                wait(shared, speaker, || setup.inputs.chosen(&what) != chosen);
                lost = false;
            }
        }
    }
    line.finish();
}

/// Tries a few times. None when nobody wants it any more.
fn open(
    shared: &Shared,
    speaker: Speaker,
    lost: bool,
    mut open: impl FnMut() -> Result<Opened, Refusal>,
) -> Result<Option<Opened>, String> {
    let mut refusal = Refusal::Busy;
    for attempt in 1..=ATTEMPTS {
        if shared.wish(speaker) != Wish::Listen {
            return Ok(None);
        }
        match open() {
            Ok(opened) => return Ok(Some(opened)),
            Err(reason) => refusal = reason,
        }
        // Waiting doesn't bring a device or a permission.
        if !lost && refusal != Refusal::Busy {
            break;
        }
        std::thread::sleep(ATTEMPT * attempt);
    }
    Err(refusal.call(speaker, lost).to_owned())
}

/// Waits until the person asks again or the system chose another device.
fn wait(shared: &Shared, speaker: Speaker, mut changed: impl FnMut() -> bool) {
    let asked = shared.lock().side(speaker).reconnect;
    let mut looked = Instant::now();
    loop {
        let mut state = shared.lock();
        if state.side(speaker).reconnect != asked {
            return;
        }
        drop(shared.wait(state, Duration::from_millis(100)));
        if shared.wish(speaker) != Wish::Listen {
            return;
        }
        if looked.elapsed() >= LOOK_EVERY {
            if changed() {
                return;
            }
            looked = Instant::now();
        }
    }
}

struct Line<'a> {
    shared: &'a Shared,
    speaker: Speaker,
    /// None while the call is only recorded.
    cutter: Option<Cutter>,
    convert: Convert,
    rate: u32,
    frames: Frames,
    /// Where the next frame begins, on the clock of the call.
    position: i64,
}

impl Line<'_> {
    /// Listens until the device closes.
    fn follow(
        &mut self,
        opened: Opened,
        heard: &Receiver<Heard>,
        mut changed: impl FnMut() -> bool,
    ) -> Ended {
        self.convert = Convert::new(opened.rate);
        self.rate = opened.rate;
        self.frames = Frames::default();
        self.position = self.position.max(self.shared.clock.now());
        self.shared.change(|state| {
            let view = &mut state.side(self.speaker).view;
            view.state = SideState::Ready;
            view.device = Some(opened.name.clone());
            view.problem = None;
        });
        let mut looked = Instant::now();
        loop {
            match self.shared.wish(self.speaker) {
                Wish::Listen => {}
                Wish::Closed => return Ended::Closed,
                Wish::Over => {
                    // Closes the device first, then hears what came in.
                    drop(opened);
                    while let Ok(Heard::Sound(sound)) = heard.try_recv() {
                        self.take(sound);
                    }
                    return Ended::Closed;
                }
            }
            match heard.recv_timeout(Duration::from_millis(100)) {
                Ok(Heard::Sound(sound)) => self.take(sound),
                Err(RecvTimeoutError::Timeout) => {
                    let now = self.shared.clock.now();
                    self.silence_until(now - GAP_MS / 2);
                }
                Ok(Heard::Stopped) | Err(RecvTimeoutError::Disconnected) => return Ended::Lost,
            }
            if looked.elapsed() >= LOOK_EVERY {
                looked = Instant::now();
                if changed() {
                    return Ended::Changed;
                }
            }
        }
    }

    fn take(&mut self, mut sound: Vec<f32>) {
        let length = (sound.len() * 1_000 / self.rate.max(1) as usize) as i64;
        self.silence_until(self.shared.clock.now() - length);
        let mut converted = Vec::with_capacity(sound.len());
        self.convert.push(&sound, &mut converted);
        self.frames.push(&converted);
        sound.zeroize();
        converted.zeroize();
        while let Some(frame) = self.frames.next() {
            self.frame(frame);
        }
    }

    /// Puts silence where the device sent nothing.
    fn silence_until(&mut self, until: i64) {
        let gap = until - self.position;
        if gap > GAP_MS {
            self.frames = Frames::default();
            let silent = (gap / STEP).min(MOST_SILENCE);
            self.position = until - silent * STEP;
            for _ in 0..silent {
                self.frame(vec![0.0; FRAME]);
            }
        } else if gap < -GAP_MS && !self.speaking() {
            // The device's clock is faster than the computer's.
            self.position = until;
        }
    }

    fn speaking(&self) -> bool {
        self.cutter.as_ref().is_some_and(Cutter::speaking)
    }

    fn frame(&mut self, frame: Vec<f32>) {
        let at = self.position;
        self.position += STEP;
        let level = meter(loudness(&frame));
        let speaking = self.speaking();
        self.shared.change(|state| {
            let view = &mut state.side(self.speaker).view;
            view.level = level;
            view.speaking = speaking;
            if let Some(recorder) = &state.recorder {
                recorder.take(at, &frame);
            }
        });
        let cut = self
            .cutter
            .as_mut()
            .and_then(|cutter| cutter.push(frame, self.position as u64));
        if let Some(cut) = cut {
            self.shared.queue(self.speaker, cut);
        }
    }

    /// Drops what was not finished, also from the screen.
    fn close(&mut self) {
        self.frames = Frames::default();
        if let Some(cutter) = &mut self.cutter {
            cutter.forget();
        }
        self.shared.change(|state| {
            state.uncaption(self.speaker, None);
            let side = state.side(self.speaker);
            side.queue
                .retain(|cut| cut.piece == crate::voice::sound::Piece::Whole);
            let view = &mut side.view;
            view.state = SideState::Paused;
            view.level = 0;
            view.speaking = false;
            view.problem = None;
        });
    }

    fn unavailable(&mut self, problem: String) {
        if let Some(cut) = self.cutter.as_mut().and_then(Cutter::finish) {
            self.shared.queue(self.speaker, cut);
        }
        self.shared.change(|state| {
            let view = &mut state.side(self.speaker).view;
            view.state = SideState::Unavailable;
            view.level = 0;
            view.speaking = false;
            view.problem = Some(problem);
        });
    }

    /// Hears the last phrase, however short its pause was.
    fn finish(&mut self) {
        let mut last = self.frames.rest();
        if last.len() > FRAME / 2 {
            last.resize(FRAME, 0.0);
            self.frame(last);
        }
        if let Some(cut) = self.cutter.as_mut().and_then(Cutter::finish) {
            self.shared.queue(self.speaker, cut);
        }
        self.shared.change(|state| {
            let view = &mut state.side(self.speaker).view;
            view.level = 0;
            view.speaking = false;
        });
    }
}

const _: () = assert!(FRAME == FRAME_MS as usize * SAMPLES_PER_MS);
