//! How much longer a recording can go on. One recording has an end, and so
//! has the disk. Both are told in time, and what was recorded stays.
use super::shelf::{PART_SECONDS, PARTS, whole};
use super::store::SEALED;
use super::{MAX_BYTES, Voice, audio_path, capture_stopped, stop_capture};
use anyhow::{Result, ensure};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use togle_session::transcripts::RecordingRoom;

/// So much of the disk stays free for everything else on this computer.
const RESERVE: u64 = 500_000_000;
const EACH: Duration = Duration::from_secs(1);
/// What the recorder says when it filled its last file.
const FULL: &str = "Recording saved at the available clip limit";

/// The free bytes on the disk with this folder, when the system knows.
pub(super) type Disk = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

pub(super) fn disk() -> Disk {
    Arc::new(|folder| crate::earlier_data::free_space(folder).ok())
}

/// What a second of sound takes: 16 bits for each sample, sealed in a block.
fn second(rate: u32) -> u64 {
    u64::from(rate) * 2 + SEALED
}

/// The seconds of a file before the recorder starts the next one.
fn part_seconds(rate: u32) -> u64 {
    PART_SECONDS.min(MAX_BYTES / (u64::from(rate) * 2))
}

/// The recorder writes the rate at the start of each file.
fn rate(path: &Path) -> Option<u32> {
    let mut header = [0; 8];
    File::open(path).ok()?.read_exact(&mut header).ok()?;
    let rate = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    (8_000..=192_000).contains(&rate).then_some(rate)
}

impl Voice {
    fn spare(&self) -> Option<u64> {
        (self.disk)(&self.root).map(|free| free.saturating_sub(RESERVE))
    }

    /// Before a recording starts.
    pub(super) fn check_room(&self) -> Result<()> {
        ensure!(
            self.spare().is_none_or(|spare| spare > 0),
            "This computer has less than 500 MB of free space. Free some space to record."
        );
        Ok(())
    }

    /// Ends the recording before it fills the disk.
    pub(super) fn watch_room(&mut self) {
        let Some(recording) = &self.recording else {
            return;
        };
        let stopped = capture_stopped(recording.control.load(Ordering::Acquire));
        if stopped || recording.looked.is_some_and(|last| last.elapsed() < EACH) {
            return;
        }
        let full = self.spare() == Some(0);
        if let Some(recording) = &mut self.recording {
            recording.looked = Some(Instant::now());
            if full {
                recording.why = Some(
                    "The recording stopped, because this computer is almost out of space. What was recorded is saved. Free some space first."
                        .into(),
                );
                stop_capture(&recording.control);
            }
        }
    }

    /// What the recording that runs still has.
    pub(super) fn room(&self, meeting: u64) -> Option<RecordingRoom> {
        let recording = self.recording.as_ref().filter(|r| r.meeting == meeting)?;
        let clip = recording.clip.load(Ordering::Acquire);
        let folder = self.directory(meeting);
        let path = audio_path(&folder, clip);
        let rate = rate(&path)?;
        let written = std::fs::metadata(&path).map_or(0, |info| info.len());
        let after = (whole(clip) + PARTS).saturating_sub(clip + 1);
        let each = part_seconds(rate);
        let left = after * each + each.saturating_sub(written / second(rate));
        let disk = self.spare().map(|spare| spare / second(rate));
        Some(RecordingRoom {
            seconds: left.min(disk.unwrap_or(left)),
            disk: disk.is_some_and(|disk| disk < left),
            hour: second(rate) * 3_600,
        })
    }

    /// What to say about a recording that ended by itself.
    pub(super) fn said_at_end(&self, meeting: u64, clip: u64, error: String) -> String {
        if error != FULL {
            return error;
        }
        let rate = rate(&audio_path(&self.directory(meeting), clip));
        let hours = rate.map_or(PART_SECONDS, part_seconds) * PARTS / 3_600;
        format!("The recording is saved. It reached {hours} hours, and one can’t be longer.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::Recording;
    use crate::voice::store::{self, fixture_key};
    use std::sync::atomic::AtomicU64;
    use std::sync::mpsc::{self, SyncSender};

    /// A made-up microphone that writes into the file `clip`.
    fn records(voice: &mut Voice, rate: u32, clip: u64, seconds: u32) -> SyncSender<Result<()>> {
        let folder = voice.directory(7);
        std::fs::create_dir_all(&folder).unwrap();
        let mut file = File::create(audio_path(&folder, clip)).unwrap();
        store::header(&mut file, rate).unwrap();
        let scope = store::Scope {
            meeting: 7,
            clip,
            rate,
        };
        for block in 0..seconds {
            let sound = vec![0; rate as usize * 2];
            fixture_key().seal(&mut file, scope, block, &sound).unwrap();
        }
        let (end, result) = mpsc::sync_channel(1);
        let clip = Arc::new(AtomicU64::new(clip));
        voice.recording = Some(Recording::new(1, 7, clip, Arc::default(), result));
        end
    }

    fn free(voice: &mut Voice, bytes: Option<u64>) {
        voice.disk = Arc::new(move |_| bytes);
        if let Some(recording) = &mut voice.recording {
            recording.looked = None;
        }
    }

    #[test]
    fn an_hour_takes_what_the_format_says() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut voice = Voice::new(root.path().into());
        let _end = records(&mut voice, 48_000, 1_000, 3);
        free(&mut voice, None);
        let room = voice.room(7).unwrap();
        let written = audio_path(&voice.directory(7), 1_000).metadata()?.len() - 8;
        assert_eq!(room.hour, written / 3 * 3_600);
        assert_eq!(room.hour, 345_715_200);
        assert_eq!((room.seconds, room.disk), (16 * 3_600 - 3, false));
        assert!(voice.room(8).is_none());
        // More samples fill a file sooner. It is still a day of work.
        let _end = records(&mut voice, 192_000, 2_000, 1);
        assert!(voice.room(7).unwrap().seconds >= 8 * 3_600 - 1);
        Ok(())
    }

    #[test]
    fn a_full_disk_ends_the_recording_and_keeps_it() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut voice = Voice::new(root.path().into());
        voice.key = Some(fixture_key());
        let end = records(&mut voice, 16_000, 1_000, 2);
        free(&mut voice, Some(RESERVE + 60 * second(16_000)));
        let room = voice.status(1, 7)?.room.unwrap();
        assert_eq!((room.seconds, room.disk), (60, true));
        let control = voice.recording.as_ref().unwrap().control.clone();
        assert!(!capture_stopped(control.load(Ordering::Acquire)));
        // Nobody can write into the last 500 MB.
        free(&mut voice, Some(RESERVE - 1));
        voice.advance();
        assert!(capture_stopped(control.load(Ordering::Acquire)));
        end.send(Ok(()))?;
        let audio = voice.status(1, 7)?;
        assert!(!audio.capturing && audio.room.is_none());
        assert_eq!((audio.clips.len(), audio.clips[0].seconds), (1, 2));
        assert!(audio.notice.unwrap().contains("almost out of space"));
        // Captions without an account: nothing here can open a microphone.
        let refused = voice.start(1, 7, true, None).unwrap_err().to_string();
        assert!(refused.contains("500 MB"), "{refused}");
        assert!(voice.recording.is_none());
        Ok(())
    }

    #[test]
    fn a_recording_at_its_end_says_how_long_it_was() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut voice = Voice::new(root.path().into());
        voice.key = Some(fixture_key());
        free(&mut voice, None);
        let end = records(&mut voice, 8_000, 1_000 + PARTS - 1, 120);
        assert_eq!(voice.status(1, 7)?.room.unwrap().seconds, 0);
        end.send(Err(anyhow::anyhow!(FULL)))?;
        let audio = voice.status(1, 7)?;
        assert_eq!(audio.clips[0].seconds, 120);
        let notice = audio.notice.unwrap();
        assert!(notice.contains("reached 16 hours"), "{notice}");
        // The words of the recorder itself did not change.
        assert!(include_str!("capture.rs").contains(FULL));
        Ok(())
    }
}
