//! Transcripts of recordings from the account that a person chose. It gets a
//! recording file by file, and each part is saved at once: a failure after an
//! hour keeps that hour, and the next try goes on behind it.
use super::shelf::{GAP, Part};
use super::store::{Key, Scope};
use super::transcripts::save_words;
use super::{Voice, audio_path, wav};
use anyhow::{Context, Result, anyhow, ensure};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};

/// Takes a sound file and returns what was said in it.
pub(super) type Upload = Arc<dyn Fn(Vec<u8>) -> Result<String> + Send + Sync>;

pub(super) struct Transcription {
    pub meeting: u64,
    pub recording: u64,
    /// The account that gets the sound.
    account: Option<String>,
    /// Milliseconds that are written down, of all that had no words.
    done: Arc<AtomicU64>,
    all: u64,
    stop: Arc<AtomicBool>,
    pub result: Receiver<Result<()>>,
}

impl Transcription {
    /// How far it is, of a hundred.
    pub fn part(&self) -> u8 {
        let done = self.done.load(Ordering::Acquire).min(self.all);
        (done * 100 / self.all.max(1)).min(99) as u8
    }

    /// The part that is on its way is still saved.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
}

struct Work {
    folder: PathBuf,
    meeting: u64,
    parts: Vec<Part>,
    /// Other parts of the recording have words, so its sound can be read.
    readable: bool,
    key: Key,
    done: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Work {
    fn run(mut self, upload: &Upload) -> Result<()> {
        let mut damaged = Vec::new();
        let mut problem = None;
        for part in &self.parts {
            if self.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let scope = Scope {
                meeting: self.meeting,
                clip: part.clip,
                rate: 0,
            };
            match wav(&audio_path(&self.folder, part.clip), scope, &self.key) {
                Ok(sound) => {
                    let text = upload(sound)?;
                    self.readable = true;
                    self.save(part.clip, text.trim())?;
                }
                Err(error) => {
                    damaged.push(part.clip);
                    problem = Some(error);
                }
            }
            let length = part.length.unwrap_or_default();
            self.done.fetch_add(length, Ordering::AcqRel);
        }
        if let Some(problem) = problem.filter(|_| !self.readable) {
            return Err(problem);
        }
        // Nobody can hear these any more. The rest is a transcript.
        for clip in damaged {
            self.save(clip, GAP)?;
        }
        Ok(())
    }

    fn save(&self, clip: u64, text: &str) -> Result<()> {
        save_words(&self.folder, &self.key, self.meeting, clip, text)
    }
}

impl Voice {
    /// Someone removed an AI account. A transcript that it writes ends with
    /// the part that is on its way.
    pub(crate) fn account_removed(&self) {
        let Some(running) = &self.transcription else {
            return;
        };
        let left = crate::geni::api::load(&self.root).ok().flatten();
        if left.map(|left| left.context) != running.account {
            running.stop();
        }
    }

    fn upload(&self) -> Result<(Upload, Option<String>)> {
        #[cfg(test)]
        if let Some(upload) = &self.online {
            return Ok((upload.clone(), Some("removed".into())));
        }
        let credential = crate::geni::api::load(&self.root)?;
        let credential = credential.context("Connect an AI model in Settings")?;
        let account = credential.context.clone();
        let upload: Upload = Arc::new(move |sound| {
            crate::geni::api::transcribe(credential.clone(), sound, Default::default())
        });
        Ok((upload, Some(account)))
    }

    /// The account writes down what has no words yet in one recording.
    pub(super) fn write_online(&mut self, meeting: u64, recording: u64) -> Result<()> {
        ensure!(
            self.transcription.is_none(),
            "Geni is transcribing a recording"
        );
        let entries = self.shelf(meeting)?;
        let entry = self.writable(&entries, meeting, recording)?;
        let parts: Vec<_> = entry.open().cloned().collect();
        let key = self.key(false)?;
        let (upload, account) = self.upload()?;
        let folder = self.directory(meeting);
        ensure!(
            self.transcripts.leave(&folder, meeting, recording),
            "This computer already transcribes this recording"
        );
        let done = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let all = parts.iter().filter_map(|part| part.length).sum();
        let work = Work {
            folder,
            meeting,
            parts,
            readable: entry.has_words(),
            key,
            done: done.clone(),
            stop: stop.clone(),
        };
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-meeting-transcription".into())
            .spawn(move || {
                let _ = tx.send(work.run(&upload));
            })
            .map_err(|_| anyhow!("Could not start the transcript"))?;
        self.transcription = Some(Transcription {
            meeting,
            recording,
            account,
            done,
            all,
            stop,
            result,
        });
        self.notice = None;
        Ok(())
    }
}
