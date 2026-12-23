//! Sound as the recognizers want it: 16 kHz mono in frames of 32 ms, cut
//! into phrases at the pauses.
use std::collections::VecDeque;
use std::f32::consts::PI;

pub const RATE: u32 = 16_000;
pub const FRAME: usize = 512;
pub const FRAME_MS: u64 = 32;

/// The root mean square of a stretch of sound.
pub fn loudness(sound: &[f32]) -> f32 {
    let energy: f32 = sound.iter().map(|sample| sample * sample).sum();
    (energy / sound.len().max(1) as f32).sqrt()
}

/// Loudness for a meter, from 0 to 100. Speech covers most of the range.
pub fn meter(loudness: f32) -> u8 {
    let decibels = 20.0 * loudness.max(1e-6).log10();
    (((decibels + 60.0) / 48.0).clamp(0.0, 1.0) * 100.0).round() as u8
}

const TAPS: usize = 96;
/// Places between two input samples that have a filter of their own.
const PLACES: usize = 64;
/// Speech reaches about 7 kHz. What is above 8 kHz would fold back into it.
const CUTOFF: f32 = 7_000.0;

/// Turns the device's sample rate into 16 kHz, through a low-pass filter. A
/// headset in a call may give only 8 kHz.
pub struct Convert {
    /// Input samples for each output sample.
    ratio: f64,
    filters: Vec<[f32; TAPS]>,
    recent: VecDeque<f32>,
    /// Where the next output sample lies, in input samples after the one
    /// before the newest.
    next: f64,
}

impl Convert {
    pub fn new(rate: u32) -> Self {
        let share = CUTOFF.min(rate as f32 * 0.45) / rate as f32;
        Self {
            ratio: f64::from(rate) / f64::from(RATE),
            filters: (0..PLACES)
                .map(|place| low_pass(share, place as f32 / PLACES as f32))
                .collect(),
            recent: std::iter::repeat_n(0.0, TAPS).collect(),
            next: 1.0,
        }
    }

    pub fn push(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        if self.ratio == 1.0 {
            out.extend_from_slice(sound);
            return;
        }
        for sample in sound {
            self.recent.pop_front();
            self.recent.push_back(*sample);
            while self.next <= 1.0 {
                let place = ((1.0 - self.next) * PLACES as f64).round() as usize;
                let filter = &self.filters[place.min(PLACES - 1)];
                out.push(self.recent.iter().zip(filter).map(|(a, b)| a * b).sum());
                self.next += self.ratio;
            }
            self.next -= 1.0;
        }
    }
}

/// A windowed low-pass filter for a moment `late` samples before the newest.
/// `share` is the highest frequency that passes, as a share of the rate.
fn low_pass(share: f32, late: f32) -> [f32; TAPS] {
    let last = (TAPS - 1) as f32;
    let mut taps = std::array::from_fn(|at| {
        let at = (at as f32 + late).min(last);
        let x = at - last / 2.0;
        let wave = if x == 0.0 {
            2.0 * share
        } else {
            (2.0 * PI * share * x).sin() / (PI * x)
        };
        let turn = 2.0 * PI * at / last;
        wave * (0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos())
    });
    let sum: f32 = taps.iter().sum();
    for tap in &mut taps {
        *tap /= sum;
    }
    taps
}

/// Collects samples until there is a whole frame.
#[derive(Default)]
pub struct Frames(VecDeque<f32>);

impl Frames {
    pub fn push(&mut self, sound: &[f32]) {
        self.0.extend(sound);
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn next(&mut self) -> Option<Vec<f32>> {
        (self.0.len() >= FRAME).then(|| self.0.drain(..FRAME).collect())
    }

    /// The rest, shorter than a frame.
    pub fn rest(&mut self) -> Vec<f32> {
        self.0.drain(..).collect()
    }

    /// Leaves out the oldest sound, so a slow moment does not delay the rest.
    pub fn keep_newest(&mut self, samples: usize) {
        let excess = self.0.len().saturating_sub(samples);
        self.0.drain(..excess);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece {
    /// The phrase is over. Without sound it was too short to be one.
    Whole,
    /// A pause: what was said may already be complete.
    Pause,
    /// What was said so far, while they go on.
    SoFar,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub piece: Piece,
    pub sound: Vec<f32>,
    /// When it began, on the clock that was passed in.
    pub at: u64,
    /// The same for every piece of one phrase.
    pub phrase: u64,
}

// About 100 ms of sound is speech. The 320 ms before it keep the first
// syllable.
const START_FRAMES: usize = 3;
const BEFORE_FRAMES: usize = 10;
const END_MS: u64 = 600;
/// A breath between sentences.
const PAUSE_FRAMES: usize = 8;
/// After this long a shorter pause ends the phrase. At the hard limit it is
/// cut at the quietest recent moment, never in a word.
const LONG_MS: u64 = 15_000;
const LONG_END_MS: u64 = 250;
const LONGEST_MS: u64 = 28_000;
const CUT_FRAMES: usize = 47;
/// Speech always has gaps. A fan or music does not.
const NO_GAP_MS: u64 = 8_000;
const FIRST_LIVE_MS: u64 = 700;
const LIVE_EVERY_MS: u64 = 1_000;
/// Sound this quiet is not speech on any microphone. The microphone comes as
/// it is here. The browser of the older app made quiet ones louder first, and
/// that app started at three times this.
const FLOOR: f32 = 0.002;

/// Cuts a stream of frames into phrases by their loudness.
pub struct Cutter {
    /// Also gives pieces of a phrase that is still being said.
    live: bool,
    shortest: u64,
    noise: f32,
    speaking: bool,
    loud: usize,
    quiet: usize,
    frames: Vec<Vec<f32>>,
    levels: Vec<f32>,
    before: VecDeque<Vec<f32>>,
    at: u64,
    phrase: u64,
    shown: u64,
    without_gap: usize,
    paused: bool,
}

impl Cutter {
    pub fn new(live: bool, shortest: u64) -> Self {
        Self {
            live,
            shortest,
            noise: FLOOR,
            speaking: false,
            loud: 0,
            quiet: 0,
            frames: Vec::new(),
            levels: Vec::new(),
            before: VecDeque::new(),
            at: 0,
            phrase: 0,
            shown: 0,
            without_gap: 0,
            paused: false,
        }
    }

    /// Someone speaks now.
    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// `now` is when the frame was heard, in milliseconds.
    pub fn push(&mut self, frame: Vec<f32>, now: u64) -> Option<Cut> {
        let level = loudness(&frame);
        let threshold = (self.noise * 3.0).max(FLOOR);
        if !self.speaking {
            // The noise estimate follows drops quickly and rises slowly.
            self.noise = if level < self.noise {
                self.noise * 0.9 + level * 0.1
            } else {
                self.noise * 0.998 + level * 0.002
            };
            self.before.push_back(frame);
            if self.before.len() > BEFORE_FRAMES {
                self.before.pop_front();
            }
            self.loud = if level > threshold { self.loud + 1 } else { 0 };
            if self.loud >= START_FRAMES {
                let frames: Vec<_> = self.before.drain(..).collect();
                let levels = vec![0.0; frames.len()];
                let at = now.saturating_sub(frames.len() as u64 * FRAME_MS);
                self.begin(frames, levels, at, now);
            }
            return None;
        }
        self.frames.push(frame);
        self.levels.push(level);
        self.quiet = if level > threshold * 0.7 {
            0
        } else {
            self.quiet + 1
        };
        self.without_gap = if level > threshold {
            self.without_gap + 1
        } else {
            0
        };
        if self.without_gap as u64 * FRAME_MS >= NO_GAP_MS {
            let steady = &self.levels[self.levels.len() - self.without_gap..];
            self.noise = steady.iter().copied().fold(f32::INFINITY, f32::min) / 2.0;
            self.without_gap = 0;
        }
        let length = self.frames.len() as u64 * FRAME_MS;
        let end = if length >= LONG_MS {
            LONG_END_MS
        } else {
            END_MS
        };
        if self.quiet as u64 * FRAME_MS >= end {
            return self.finish();
        }
        if length >= LONGEST_MS {
            return Some(self.cut_at_quietest(now));
        }
        if !self.live {
            return None;
        }
        if self.quiet == PAUSE_FRAMES && length >= self.shortest {
            self.paused = true;
            return Some(self.piece(Piece::Pause));
        }
        if self.quiet == 0 && (self.paused || now.saturating_sub(self.shown) >= LIVE_EVERY_MS) {
            self.paused = false;
            self.shown = now;
            return Some(self.piece(Piece::SoFar));
        }
        None
    }

    fn begin(&mut self, frames: Vec<Vec<f32>>, levels: Vec<f32>, at: u64, now: u64) {
        self.speaking = true;
        self.frames = frames;
        self.levels = levels;
        self.before.clear();
        self.quiet = 0;
        self.without_gap = 0;
        self.paused = false;
        self.at = at;
        self.phrase += 1;
        self.shown = now.saturating_sub(LIVE_EVERY_MS - FIRST_LIVE_MS);
    }

    fn piece(&self, piece: Piece) -> Cut {
        Cut {
            piece,
            sound: self.frames.concat(),
            at: self.at,
            phrase: self.phrase,
        }
    }

    fn cut_at_quietest(&mut self, now: u64) -> Cut {
        let from = self.levels.len().saturating_sub(CUT_FRAMES).max(1);
        let at = (from..self.levels.len())
            .min_by(|a, b| self.levels[*a].total_cmp(&self.levels[*b]))
            .unwrap_or(from);
        let rest = self.frames.split_off(at);
        let levels = self.levels.split_off(at);
        let cut = self.piece(Piece::Whole);
        self.begin(rest, levels, cut.at + at as u64 * FRAME_MS, now);
        cut
    }

    /// Ends the phrase now. None when nobody speaks, or for a sound too short
    /// to be a phrase when nothing of it was shown yet.
    pub fn finish(&mut self) -> Option<Cut> {
        if !self.speaking {
            return None;
        }
        self.speaking = false;
        self.loud = 0;
        // Most of the silence at the end goes, about 200 ms stay.
        let keep = self.frames.len() - self.quiet.saturating_sub(6);
        self.frames.truncate(keep);
        let mut cut = self.piece(Piece::Whole);
        self.frames.clear();
        self.levels.clear();
        if (keep as u64) * FRAME_MS < self.shortest {
            cut.sound.clear();
            return self.live.then_some(cut);
        }
        Some(cut)
    }
}

#[cfg(test)]
pub fn tone(frames: usize, loudness: f32) -> Vec<Vec<f32>> {
    // A square wave: its loudness is its height.
    (0..frames)
        .map(|_| {
            (0..FRAME)
                .map(|at| if at / 8 % 2 == 0 { loudness } else { -loudness })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_sound_becomes_16_khz_without_folding_high_tones_into_speech() {
        for rate in [48_000_u32, 44_100, 16_000, 8_000] {
            let hear = |hertz: f32| {
                let sound: Vec<f32> = (0..rate)
                    .map(|at| (2.0 * PI * hertz * at as f32 / rate as f32).sin())
                    .collect();
                let mut out = Vec::new();
                let mut convert = Convert::new(rate);
                for block in sound.chunks(441) {
                    convert.push(block, &mut out);
                }
                assert!(out.len().abs_diff(16_000) <= 2, "{rate}: {}", out.len());
                loudness(&out[2_000..])
            };
            for hertz in [300.0, 1_000.0, 3_000.0] {
                let heard = hear(hertz);
                assert!((heard - 0.707).abs() < 0.02, "{rate} {hertz}: {heard}");
            }
            if rate > 30_000 {
                // 15 kHz would come out as 1 kHz.
                assert!(hear(15_000.0) < 0.001);
            }
        }
    }

    #[test]
    fn a_meter_covers_speech() {
        assert_eq!(meter(0.0), 0);
        assert_eq!(meter(1.0), 100);
        assert!((35..75).contains(&meter(0.03)));
    }

    fn feed(cutter: &mut Cutter, now: &mut u64, frames: Vec<Vec<f32>>) -> Vec<Cut> {
        frames
            .into_iter()
            .filter_map(|frame| {
                *now += FRAME_MS;
                cutter.push(frame, *now)
            })
            .collect()
    }

    #[test]
    fn phrases_end_at_a_pause_and_keep_their_first_syllable() {
        let mut cutter = Cutter::new(false, 160);
        let now = &mut 0;
        assert!(feed(&mut cutter, now, tone(20, 0.000_5)).is_empty());
        assert!(feed(&mut cutter, now, tone(30, 0.05)).is_empty());
        assert!(cutter.speaking());
        let cuts = feed(&mut cutter, now, tone(30, 0.000_5));
        assert_eq!(cuts.len(), 1);
        let cut = &cuts[0];
        assert_eq!(cut.piece, Piece::Whole);
        // The sound itself, 7 frames before it and 6 after it.
        assert_eq!(cut.sound.len() / FRAME, 43);
        assert_eq!(cut.at, 13 * FRAME_MS);
        // Speaking on is a new phrase.
        feed(&mut cutter, now, tone(30, 0.05));
        let next = cutter.finish().unwrap();
        assert_ne!(next.phrase, cut.phrase);
        assert!(cutter.finish().is_none());
    }

    #[test]
    fn a_quiet_microphone_is_heard_and_a_click_is_not() {
        let mut cutter = Cutter::new(false, 160);
        let now = &mut 0;
        feed(&mut cutter, now, tone(20, 0.000_1));
        feed(&mut cutter, now, tone(2, 0.4));
        assert!(!cutter.speaking());
        feed(&mut cutter, now, tone(20, 0.000_1));
        feed(&mut cutter, now, tone(10, 0.003));
        assert!(cutter.speaking());
    }

    #[test]
    fn captions_come_while_someone_speaks_and_at_a_pause() {
        let mut cutter = Cutter::new(true, 600);
        let now = &mut 0;
        feed(&mut cutter, now, tone(12, 0.000_5));
        let cuts = feed(&mut cutter, now, tone(70, 0.05));
        let pieces: Vec<_> = cuts.iter().map(|cut| cut.piece).collect();
        assert_eq!(pieces, [Piece::SoFar, Piece::SoFar]);
        assert!(cuts[0].sound.len() < cuts[1].sound.len());
        let cuts = feed(&mut cutter, now, tone(10, 0.000_5));
        assert_eq!(cuts[0].piece, Piece::Pause);
        // They go on: a caption right away.
        let cuts = feed(&mut cutter, now, tone(1, 0.05));
        assert_eq!(cuts[0].piece, Piece::SoFar);
        // A cough was shown, so its end is reported without sound.
        let mut cough = Cutter::new(true, 600);
        feed(&mut cough, now, tone(12, 0.000_5));
        feed(&mut cough, now, tone(4, 0.05));
        let cuts = feed(&mut cough, now, tone(20, 0.000_5));
        assert!(cuts.last().unwrap().sound.is_empty());
    }

    #[test]
    fn a_long_talk_is_cut_at_its_quietest_moment_and_goes_on() {
        let mut cutter = Cutter::new(false, 160);
        let now = &mut 0;
        feed(&mut cutter, now, tone(12, 0.000_5));
        let mut talk = tone(900, 0.05);
        // A short breath every two seconds, and a deeper one near the end.
        for at in (0..900).step_by(60) {
            talk[at] = tone(1, 0.001).remove(0);
        }
        talk[850] = tone(1, 0.000_1).remove(0);
        let cuts = feed(&mut cutter, now, talk);
        assert_eq!(cuts.len(), 1);
        assert!(cutter.speaking());
        let rest = cutter.finish().unwrap();
        assert_eq!(
            rest.at,
            cuts[0].at + (cuts[0].sound.len() / FRAME) as u64 * FRAME_MS
        );
        let quietest = &rest.sound[..FRAME];
        assert!(loudness(quietest) < 0.000_2);
    }
}
