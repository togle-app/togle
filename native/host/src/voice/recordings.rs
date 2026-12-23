//! The recordings on this computer as a list, and their removal.
use super::store::{self, Scope};
use super::{MAX_CLIPS, Voice, audio_path, captions_path, capture_stopped, transcript_path};
use anyhow::{Result, ensure};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::UNIX_EPOCH;

/// A finished recording. `at` is when it began, in seconds.
#[derive(Debug, PartialEq, Eq)]
pub struct Kept {
    pub meeting: u64,
    pub clip: u64,
    pub at: i64,
    pub seconds: u32,
}

impl Voice {
    pub fn recordings(&mut self) -> Result<Vec<Kept>> {
        self.tick();
        let running = self
            .recording
            .as_ref()
            .map(|row| (row.meeting, row.clip.load(Ordering::Acquire)));
        let folders = match fs::read_dir(self.root.join("meeting-audio")) {
            Ok(folders) => folders,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut found = Vec::new();
        for folder in folders {
            let folder = folder?;
            let Some(meeting) = folder
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u64>().ok())
            else {
                continue;
            };
            for clip in 1..=MAX_CLIPS {
                if running != Some((meeting, clip))
                    && let Some(row) = kept(&folder.path(), meeting, clip)
                {
                    found.push(row);
                }
            }
        }
        found.sort_by_key(|row| (std::cmp::Reverse(row.at), row.meeting, row.clip));
        Ok(found)
    }

    /// Removes the sound and what was written down from it.
    pub fn remove_recording(&mut self, meeting: u64, clip: u64) -> Result<()> {
        ensure!((1..=MAX_CLIPS).contains(&clip), "Unknown recording");
        self.unused(meeting, Some(clip))?;
        let folder = self.directory(meeting);
        for path in [
            transcript_path(&folder, clip),
            captions_path(&folder, clip),
            // The sound goes last. Without it the recording is off the list, so a failure before can be repeated.
            audio_path(&folder, clip),
        ] {
            match fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether a recording of this meeting is being made, played or written down.
    pub fn unused(&mut self, meeting: u64, clip: Option<u64>) -> Result<()> {
        self.tick();
        let touches = |other: u64| clip.is_none_or(|clip| clip == other);
        let recording = self.recording.as_ref().is_some_and(|row| {
            row.meeting == meeting
                && (clip.is_none() || !capture_stopped(row.control.load(Ordering::Acquire)))
                && touches(row.clip.load(Ordering::Acquire))
        });
        ensure!(!recording, "Stop the recording first.");
        let heard = self
            .transcription
            .as_ref()
            .is_some_and(|row| row.meeting == meeting && touches(row.clip))
            || self
                .live
                .as_ref()
                .is_some_and(|row| row.meeting == meeting && touches(row.clip));
        ensure!(!heard, "Wait until the recording is transcribed.");
        ensure!(
            !self
                .playback
                .as_ref()
                .is_some_and(|row| row.meeting == meeting && touches(row.clip)),
            "Stop the playback first."
        );
        Ok(())
    }
}

fn kept(folder: &Path, meeting: u64, clip: u64) -> Option<Kept> {
    let file = File::open(audio_path(folder, clip)).ok()?;
    let ended = file.metadata().ok()?.modified().ok()?;
    let ended = ended.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let scope = Scope {
        meeting,
        clip,
        rate: 0,
    };
    let (rate, bytes) = store::scan(file, scope, None).ok()?;
    let seconds = (bytes / (u64::from(rate) * 2)) as u32;
    Some(Kept {
        meeting,
        clip,
        at: ended - i64::from(seconds),
        seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sealed clip has a header with its rate and blocks of samples. The list never opens them.
    fn clip(folder: &Path, name: &str, seconds: u32) {
        fs::create_dir_all(folder).unwrap();
        let mut bytes = b"TMA1".to_vec();
        bytes.extend(8_000_u32.to_le_bytes());
        for _ in 0..seconds {
            let block = 8_000 * 2 + 16;
            bytes.extend((block as u32).to_le_bytes());
            bytes.extend([0; 12]);
            bytes.extend(vec![0; block]);
        }
        fs::write(folder.join(name), bytes).unwrap();
    }

    #[test]
    fn recordings_are_listed_and_removed_with_their_transcripts() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut voice = Voice::new(root.path().to_owned());
        assert!(voice.recordings()?.is_empty());
        let audio = root.path().join("meeting-audio");
        clip(&audio.join("3"), "1.tma", 2);
        clip(&audio.join("3"), "2.tma", 1);
        clip(&audio.join("9"), "1.tma", 3);
        fs::write(audio.join("3").join("1.tmt"), "sealed")?;
        fs::write(audio.join("3").join("5.tma"), "damaged")?;
        fs::create_dir(audio.join("not-a-meeting"))?;
        let rows = voice.recordings()?;
        let mut found: Vec<_> = rows
            .iter()
            .map(|row| (row.meeting, row.clip, row.seconds))
            .collect();
        found.sort();
        assert_eq!(found, [(3, 1, 2), (3, 2, 1), (9, 1, 3)]);
        assert!(rows.iter().all(|row| row.at > 0));

        voice.remove_recording(3, 1)?;
        assert!(!audio.join("3").join("1.tmt").exists());
        assert_eq!(voice.recordings()?.len(), 2);
        // Removing it again changes nothing, and a made-up number is refused.
        voice.remove_recording(3, 1)?;
        assert!(voice.remove_recording(3, 0).is_err());
        assert!(voice.remove_recording(3, MAX_CLIPS + 1).is_err());
        Ok(())
    }
}
