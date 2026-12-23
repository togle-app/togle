//! Keeps the sound of a call when the person asked for it: both sides mixed
//! into one track, in the sealed recordings of the meeting.
use super::Clock;
use crate::voice::capture::{Clip, Files, append_recording};
use crate::voice::sound::{FRAME, FRAME_MS, RATE};
use crate::voice::store::Key;
use crate::voice::{MAX_CLIPS, audio_path};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;
use zeroize::Zeroize;

/// One recording holds ten minutes. A longer call goes on in the next one.
const SECONDS: u64 = 10 * 60;
const BLOCK_SECONDS: usize = 5;
/// Both sides of one moment arrive within this time.
const LATE_MS: i64 = 1_500;
const STEP: i64 = FRAME_MS as i64;
/// Quick notes have no meeting. Their recordings get a number of their own.
const QUICK: u64 = 1 << 40;

/// The number under which the sound of a call is kept.
pub fn place(meeting: Option<u64>, call: u64) -> u64 {
    meeting.unwrap_or(QUICK + call)
}

pub struct Recorder {
    pub since: i64,
    frames: SyncSender<(i64, Vec<f32>)>,
}

impl Recorder {
    /// Never waits: a slow disk must not stop the transcript.
    pub fn take(&self, at: i64, frame: &[f32]) {
        let _ = self.frames.try_send((at, frame.to_vec()));
    }
}

/// A recording that runs, or that is being closed.
pub struct Recording {
    pub meeting: u64,
    pub clip: Arc<AtomicU64>,
    result: Receiver<Result<()>>,
}

impl Recording {
    pub fn holds(&self, meeting: u64, clip: Option<u64>) -> bool {
        let own = self.clip.load(Ordering::Acquire);
        self.meeting == meeting && clip.is_none_or(|clip| clip == own)
    }

    /// How it ended, once it is on the disk.
    pub fn ended(&self) -> Option<Result<()>> {
        crate::voice::finished(&self.result)
    }
}

pub fn start(folder: PathBuf, meeting: u64, key: Key, clock: Clock) -> Result<(Recorder, Recording)> {
    std::fs::create_dir_all(&folder)?;
    let files = Files::free(&folder, meeting, BLOCK_SECONDS);
    let first = files
        .clips
        .front()
        .with_context(|| format!("This meeting already has {MAX_CLIPS} recordings"))?;
    let clip = Arc::new(AtomicU64::new(first.1.clip));
    let files = Files {
        active: Some(clip.clone()),
        ..files
    };
    let since = clock.now();
    // Half a minute of both sides.
    let (frames, heard) = mpsc::sync_channel(2_000);
    let (send, result) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("togle-call-recorder".into())
        .spawn(move || {
            let _ = send.send(keep(files, &key, since, &heard, || clock.now()));
        })?;
    Ok((
        Recorder { since, frames },
        Recording {
            meeting,
            clip,
            result,
        },
    ))
}

/// Adds up the frames of one moment and writes them in their order. A moment
/// in which nobody was heard stays silent.
struct Mix {
    since: i64,
    /// The next moment to write.
    next: i64,
    moments: BTreeMap<i64, Vec<f32>>,
}

impl Mix {
    fn add(&mut self, at: i64, frame: Vec<f32>) {
        let moment = (at - self.since + STEP / 2).div_euclid(STEP);
        if moment < self.next {
            return;
        }
        match self.moments.get_mut(&moment) {
            Some(known) => {
                for (sum, sample) in known.iter_mut().zip(frame) {
                    *sum += sample;
                }
            }
            None => {
                self.moments.insert(moment, frame);
            }
        }
    }

    /// The sound up to a time, as 16-bit samples.
    fn until(&mut self, at: i64, out: &mut Vec<u8>) {
        let end = (at - self.since).div_euclid(STEP);
        while self.next < end {
            match self.moments.remove(&self.next) {
                Some(mut frame) => {
                    for sample in &frame {
                        let sample = (sample.clamp(-1.0, 1.0) * 32_767.0) as i16;
                        out.extend(sample.to_le_bytes());
                    }
                    frame.zeroize();
                }
                None => out.resize(out.len() + FRAME * 2, 0),
            }
            self.next += 1;
        }
    }

    fn last(&self) -> i64 {
        let moments = self.moments.last_key_value();
        self.since + moments.map_or(self.next, |(moment, _)| moment + 1) * STEP
    }
}

fn keep(
    mut files: Files,
    key: &Key,
    since: i64,
    heard: &Receiver<(i64, Vec<f32>)>,
    now: impl Fn() -> i64,
) -> Result<()> {
    let (path, scope) = files
        .clips
        .pop_front()
        .context("No recording can be saved")?;
    let mut clip = Clip::open(&path, scope, RATE, &files)?;
    let limit = u64::from(RATE) * 2 * SECONDS;
    let mut mix = Mix {
        since,
        next: 0,
        moments: BTreeMap::new(),
    };
    let mut sound = Vec::new();
    let full = loop {
        let over = match heard.recv_timeout(Duration::from_millis(200)) {
            Ok((at, frame)) => {
                mix.add(at, frame);
                false
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => true,
        };
        let until = if over { mix.last() } else { now() - LATE_MS };
        mix.until(until, &mut sound);
        let room = append_recording(&mut clip, &mut files, key, limit, &sound)?;
        sound.zeroize();
        if over || !room {
            break !room;
        }
    };
    clip.finish(key)?;
    if full {
        bail!("Recording saved at the available clip limit");
    }
    Ok(())
}

/// The files of a meeting that are still free.
impl Files {
    pub fn free(folder: &std::path::Path, meeting: u64, block_seconds: usize) -> Self {
        let clips = (1..=MAX_CLIPS)
            .map(|clip| (audio_path(folder, clip), clip))
            .filter(|(path, _)| !path.exists())
            .map(|(path, clip)| {
                let scope = crate::voice::store::Scope {
                    meeting,
                    clip,
                    rate: 0,
                };
                (path, scope)
            })
            .collect();
        Self {
            clips,
            active: None,
            block_seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::store::{self, fixture_key};
    use std::fs::File;

    fn samples(bytes: &[u8]) -> Vec<i16> {
        let pairs = bytes.as_chunks::<2>().0;
        pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
    }

    #[test]
    fn both_sides_become_one_track_with_their_pauses() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let (send, heard) = mpsc::sync_channel(100);
        let frame = |level: f32| vec![level; FRAME];
        // The microphone and the speakers do not start at the same moment.
        send.send((1_000, frame(0.25)))?;
        send.send((1_005, frame(0.25)))?;
        send.send((1_096, frame(0.5)))?;
        send.send((1_100, frame(0.75)))?;
        drop(send);
        let key = fixture_key();
        let files = Files::free(folder.path(), 7, BLOCK_SECONDS);
        keep(files, &key, 1_000, &heard, || 0)?;
        let scope = store::Scope {
            meeting: 7,
            clip: 1,
            rate: 0,
        };
        let mut sound = Vec::new();
        let file = File::open(audio_path(folder.path(), 1))?;
        let (rate, bytes) = store::scan(file, scope, Some((&key, &mut sound)))?;
        assert_eq!((rate, bytes), (RATE, 4 * 2 * FRAME as u64));
        let sound = samples(&sound);
        let level = |at: usize| f32::from(sound[at * FRAME + 5]) / 32_767.0;
        assert!((level(0) - 0.5).abs() < 0.001, "both sides at once");
        assert_eq!(level(1), 0.0, "nobody spoke");
        assert!((level(3) - 1.0).abs() < 0.001, "as loud as it gets");
        Ok(())
    }

    #[test]
    fn quick_notes_keep_their_sound_apart_from_every_meeting() {
        assert_eq!(place(Some(4), 9), 4);
        assert_eq!(place(None, 9), QUICK + 9);
    }

    #[test]
    fn a_meeting_with_every_recording_taken_says_so() -> Result<()> {
        let folder = tempfile::tempdir()?;
        for clip in 1..=MAX_CLIPS {
            std::fs::write(audio_path(folder.path(), clip), "taken")?;
        }
        let started = start(folder.path().into(), 1, fixture_key(), Clock::start());
        let error = started.err().context("No room is left")?.to_string();
        assert_eq!(error, "This meeting already has 24 recordings");
        Ok(())
    }
}
