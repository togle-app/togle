mod capture;
mod playback;
mod store;

use crate::realtime_captions::{self as realtime, capture_stopped, stop_capture};
use anyhow::{Context, Result, ensure};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use store::{Key, Scope};
use togle_session::{MeetingAudio, MeetingClip};

const MAX_CLIPS: u64 = 24;
const MAX_BYTES: u64 = 23_500_000;

struct Recording {
    owner: u64,
    meeting: u64,
    clip: Arc<AtomicU64>,
    control: Arc<AtomicU64>,
    result: Receiver<Result<()>>,
}

struct Transcription {
    meeting: u64,
    clip: u64,
    key: Key,
    result: Receiver<Result<String>>,
}

struct Dictation {
    owner: u64,
    session: u64,
    control: Arc<AtomicU64>,
    upload: Arc<AtomicBool>,
    result: Receiver<Result<Option<String>>>,
}

struct Playback {
    owner: u64,
    meeting: u64,
    clip: u64,
    stop: Arc<AtomicBool>,
    result: Receiver<Result<()>>,
}

struct LiveCaptions {
    meeting: u64,
    clip: u64,
    captions: Arc<Mutex<realtime::Caption>>,
    key: Key,
    result: Receiver<Result<()>>,
}

pub struct Voice {
    root: PathBuf,
    recording: Option<Recording>,
    transcription: Option<Transcription>,
    dictation: Option<Dictation>,
    live: Option<LiveCaptions>,
    playback: Option<Playback>,
    notice: Option<(u64, String)>,
    key: Option<Key>,
}

impl Voice {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            recording: None,
            transcription: None,
            dictation: None,
            live: None,
            playback: None,
            notice: None,
            key: None,
        }
    }

    fn directory(&self, meeting: u64) -> PathBuf {
        self.root.join("meeting-audio").join(meeting.to_string())
    }

    fn tick(&mut self) {
        if let Some(playback) = &self.playback
            && let Some(result) = finished(&playback.result)
        {
            if let Err(error) = result {
                self.notice = Some((playback.meeting, error.to_string()));
            }
            self.playback = None;
        }
        if let Some(recording) = &self.dictation
            && capture_stopped(recording.control.load(Ordering::Acquire))
            && !recording.upload.load(Ordering::Acquire)
            && finished(&recording.result).is_some()
        {
            self.dictation = None;
        }
        if let Some(recording) = &self.recording
            && let Some(result) = finished(&recording.result)
        {
            self.notice = result
                .err()
                .map(|error| (recording.meeting, error.to_string()));
            self.recording = None;
        }
        if let Some(transcription) = &self.transcription
            && let Some(result) = finished(&transcription.result)
        {
            let meeting = transcription.meeting;
            let directory = self.directory(meeting);
            let result = result.and_then(|text| {
                let mut file = tempfile::NamedTempFile::new_in(&directory)?;
                let scope = Scope {
                    meeting,
                    clip: transcription.clip,
                    rate: 0,
                };
                transcription
                    .key
                    .seal(&mut file, scope, 0, text.as_bytes())?;
                file.as_file().sync_all()?;
                file.persist_noclobber(transcript_path(&directory, transcription.clip))?;
                Ok(())
            });
            self.notice = result.err().map(|error| (meeting, error.to_string()));
            self.transcription = None;
        }
        if let Some(live) = &self.live
            && let Some(result) = finished(&live.result)
        {
            let meeting = live.meeting;
            let text = live.captions.lock().unwrap().visible(false);
            let save = if text.is_empty() {
                Ok(())
            } else {
                self.save_live_text(live, &text)
            };
            if let Err(error) = save.and(result) {
                self.notice = Some((meeting, error.to_string()));
            }
            self.live = None;
        }
    }

    fn save_live_text(&self, live: &LiveCaptions, text: &str) -> Result<()> {
        let directory = self.directory(live.meeting);
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        let scope = Scope {
            meeting: live.meeting,
            clip: live.clip,
            rate: 0,
        };
        live.key.seal(&mut file, scope, 0, text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(captions_path(&directory, live.clip))?;
        Ok(())
    }

    pub fn busy(&mut self) -> bool {
        self.tick();
        self.recording.is_some()
            || self.transcription.is_some()
            || self.dictation.is_some()
            || self.live.is_some()
            || self.playback.is_some()
    }

    pub fn disconnect(&mut self, client: u64) {
        if let Some(playback) = &self.playback
            && playback.owner == client
        {
            playback.stop.store(true, Ordering::Release);
        }
        self.release(client);
    }

    /// Ends every recording and dictation that this window started.
    pub fn release(&self, client: u64) {
        if let Some(recording) = &self.recording
            && recording.owner == client
        {
            stop_capture(&recording.control);
        }
        if let Some(recording) = &self.dictation
            && recording.owner == client
        {
            recording.upload.store(false, Ordering::Release);
            stop_capture(&recording.control);
        }
    }

    pub fn start(&mut self, client: u64, meeting: u64, live: bool) -> Result<()> {
        self.tick();
        ensure!(
            self.recording.is_none()
                && self.dictation.is_none()
                && self.live.is_none()
                && self.playback.is_none(),
            "Finish recording or playback first"
        );
        let key = self.key(true)?;
        let directory = self.directory(meeting);
        fs::create_dir_all(&directory)?;
        let clips = (1..=MAX_CLIPS)
            .filter_map(|clip| {
                let path = audio_path(&directory, clip);
                (!path.exists()).then_some((
                    path,
                    Scope {
                        meeting,
                        clip,
                        rate: 0,
                    },
                ))
            })
            .collect::<std::collections::VecDeque<_>>();
        let clip = clips
            .front()
            .context("This meeting has reached its recording limit")?
            .1
            .clip;
        let active_clip = Arc::new(AtomicU64::new(clip));
        let files = capture::Files {
            clips,
            active: Some(active_clip.clone()),
        };
        let control = Arc::new(AtomicU64::new(0));
        let feed = if live {
            let credential = crate::geni::api::load(&self.root)?
                .context("Connect an AI model in Settings to use live transcription")?;
            // Keep a bounded microphone backlog while the provider opens the session.
            let (send, audio) = mpsc::sync_channel(256);
            let (complete, result) = mpsc::sync_channel(1);
            let captions = Arc::new(Mutex::new(realtime::Caption::default()));
            let worker_captions = captions.clone();
            let worker_control = control.clone();
            std::thread::Builder::new()
                .name("togle-meeting-transcription-live".into())
                .spawn(move || {
                    let _ = complete.send(realtime::transcribe(
                        credential,
                        audio,
                        worker_control,
                        worker_captions,
                    ));
                })?;
            self.live = Some(LiveCaptions {
                meeting,
                clip,
                captions,
                result,
                key: key.clone(),
            });
            Some(send)
        } else {
            None
        };
        let worker_control = control.clone();
        let stop_after_capture = control.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-meeting-capture".into())
            .spawn(move || {
                let result = capture::record(files, key, worker_control, 120, feed);
                stop_capture(&stop_after_capture);
                let _ = tx.send(result);
            })?;
        self.notice = None;
        self.recording = Some(Recording {
            owner: client,
            meeting,
            clip: active_clip,
            control,
            result,
        });
        Ok(())
    }

    pub fn start_dictation(&mut self, client: u64, session: u64) -> Result<()> {
        self.tick();
        ensure!(
            self.recording.is_none() && self.dictation.is_none() && self.playback.is_none(),
            "Finish recording or playback first"
        );
        let credential = crate::geni::api::load(&self.root)?
            .context("Connect an AI model in Settings to use dictation")?;
        let directory = tempfile::Builder::new()
            .prefix("dictation-")
            .tempdir_in(&self.root)?;
        let control = Arc::new(AtomicU64::new(0));
        let upload = Arc::new(AtomicBool::new(false));
        let capture_control = control.clone();
        let capture_upload = upload.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-dictation".into())
            .spawn(move || {
                let result = (|| -> Result<Option<String>> {
                    let key = Key::temporary()?;
                    let scope = Scope {
                        meeting: 0,
                        clip: session,
                        rate: 0,
                    };
                    let path = directory.path().join("audio.sealed");
                    let files = capture::Files {
                        clips: [(path.clone(), scope)].into(),
                        active: None,
                    };
                    capture::record(files, key.clone(), capture_control, 45, None)?;
                    if !capture_upload.load(Ordering::Acquire) || !path.is_file() {
                        return Ok(None);
                    }
                    let audio = wav(&path, scope, &key)?;
                    if audio.len() == 44 {
                        return Ok(None);
                    }
                    let text = crate::geni::api::transcribe(credential, audio)?;
                    Ok(Some(text))
                })();
                let _ = tx.send(result);
            })?;
        self.dictation = Some(Dictation {
            owner: client,
            session,
            control,
            upload,
            result,
        });
        Ok(())
    }

    pub fn finish_dictation(&mut self, client: u64, session: u64, upload: bool) -> Result<()> {
        let recording = self
            .dictation
            .as_ref()
            .filter(|recording| recording.owner == client && recording.session == session)
            .context("This window has no matching dictation")?;
        if capture_stopped(recording.control.load(Ordering::Acquire)) {
            return Ok(());
        }
        recording.upload.store(upload, Ordering::Release);
        stop_capture(&recording.control);
        Ok(())
    }

    pub fn dictation(&mut self, client: u64, session: u64) -> Result<(bool, Option<String>)> {
        let Some(recording) = self
            .dictation
            .as_ref()
            .filter(|recording| recording.owner == client && recording.session == session)
        else {
            return Ok((false, None));
        };
        if let Some(result) = finished(&recording.result) {
            self.dictation = None;
            Ok((false, result?))
        } else {
            Ok((true, None))
        }
    }

    pub fn pause(&self, client: u64, meeting: u64, paused: bool) -> Result<()> {
        let recording = self.controlled(client, meeting)?;
        let epoch = recording.control.load(Ordering::Acquire);
        ensure!(!capture_stopped(epoch), "The recording has stopped");
        if (epoch & 1 != 0) != paused {
            recording
                .control
                .compare_exchange(epoch, epoch + 1, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| anyhow::anyhow!("The recording has stopped"))?;
        }
        Ok(())
    }

    pub fn stop(&self, client: u64, meeting: u64) -> Result<()> {
        stop_capture(&self.controlled(client, meeting)?.control);
        Ok(())
    }

    pub fn play(&mut self, client: u64, meeting: u64, clip: u64) -> Result<()> {
        self.tick();
        ensure!(
            self.recording.is_none() && self.dictation.is_none() && self.playback.is_none(),
            "Finish recording or playback first"
        );
        ensure!((1..=MAX_CLIPS).contains(&clip), "Unknown recording");
        let path = audio_path(&self.directory(meeting), clip);
        ensure!(path.is_file(), "The recording is unavailable");
        let key = self.key(false)?;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-meeting-playback".into())
            .spawn(move || {
                let scope = Scope {
                    meeting,
                    clip,
                    rate: 0,
                };
                let result =
                    wav(&path, scope, &key).and_then(|wave| playback::play(wave, worker_stop));
                let _ = tx.send(result);
            })?;
        self.playback = Some(Playback {
            owner: client,
            meeting,
            clip,
            stop,
            result,
        });
        self.notice = None;
        Ok(())
    }

    pub fn stop_playback(&mut self, client: u64, meeting: u64) -> Result<()> {
        let playback = self
            .playback
            .as_ref()
            .filter(|playback| playback.owner == client && playback.meeting == meeting)
            .context("This window does not control playback")?;
        playback.stop.store(true, Ordering::Release);
        Ok(())
    }

    fn controlled(&self, client: u64, meeting: u64) -> Result<&Recording> {
        self.recording
            .as_ref()
            .filter(|recording| {
                recording.owner == client
                    && recording.meeting == meeting
                    && !capture_stopped(recording.control.load(Ordering::Acquire))
            })
            .context("This window does not control that microphone")
    }

    pub fn transcribe(&mut self, meeting: u64, clip: u64) -> Result<()> {
        self.tick();
        ensure!(
            self.transcription.is_none(),
            "Geni is transcribing a recording"
        );
        ensure!((1..=MAX_CLIPS).contains(&clip), "Unknown recording");
        ensure!(
            !self
                .recording
                .as_ref()
                .is_some_and(|r| r.meeting == meeting && r.clip.load(Ordering::Acquire) == clip)
                && !self
                    .live
                    .as_ref()
                    .is_some_and(|r| r.meeting == meeting && r.clip == clip),
            "Stop the recording before transcribing"
        );
        let directory = self.directory(meeting);
        ensure!(
            !transcript_path(&directory, clip).exists(),
            "The recording already has a transcript"
        );
        let path = audio_path(&directory, clip);
        let scope = Scope {
            meeting,
            clip,
            rate: 0,
        };
        let (rate, bytes) = store::scan(
            File::open(&path).context("Recording is unavailable")?,
            scope,
            None,
        )?;
        ensure!(
            bytes >= u64::from(rate) * 2,
            "Record at least one second of audio"
        );
        let credential =
            crate::geni::api::load(&self.root)?.context("Connect an AI model in Settings")?;
        let key = self.key(false)?;
        let worker_key = key.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-meeting-transcription".into())
            .spawn(move || {
                let _ = tx.send(
                    wav(&path, scope, &worker_key)
                        .and_then(|wav| crate::geni::api::transcribe(credential, wav)),
                );
            })?;
        self.transcription = Some(Transcription {
            meeting,
            clip,
            key,
            result,
        });
        self.notice = None;
        Ok(())
    }

    pub(crate) fn recording_meeting(&self) -> Option<u64> {
        self.recording.as_ref().map(|recording| recording.meeting)
    }

    pub fn status(&mut self, client: u64, meeting: u64) -> Result<MeetingAudio> {
        self.tick();
        let active = self.recording.as_ref().filter(|r| r.meeting == meeting);
        let capturing = active.is_some();
        let paused = active.is_some_and(|r| r.control.load(Ordering::Acquire) & 1 != 0);
        let active_clip = active.map(|r| r.clip.load(Ordering::Acquire));
        let playback = self
            .playback
            .as_ref()
            .filter(|playback| playback.meeting == meeting)
            .map(|playback| (playback.clip, playback.owner));
        let mut clips = Vec::new();
        let directory = self.directory(meeting);
        for id in 1..=MAX_CLIPS {
            if active_clip == Some(id) {
                continue;
            }
            let file = match File::open(audio_path(&directory, id)) {
                Ok(file) => file,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            let scope = Scope {
                meeting,
                clip: id,
                rate: 0,
            };
            let Ok((rate, bytes)) = store::scan(file, scope, None) else {
                continue;
            };
            let (transcript, live_caption) = match open_transcript(&directory, id)? {
                Some((file, live)) => (Some(self.key(false)?.transcript(file, meeting, id)?), live),
                None => (None, false),
            };
            clips.push(MeetingClip {
                id,
                seconds: (bytes / (u64::from(rate) * 2)) as u32,
                transcribing: self
                    .transcription
                    .as_ref()
                    .is_some_and(|t| t.meeting == meeting && t.clip == id)
                    || self
                        .live
                        .as_ref()
                        .is_some_and(|t| t.meeting == meeting && t.clip == id),
                transcript: transcript
                    .map(|text| text[..text.floor_char_boundary(12_000)].to_owned()),
                live_caption,
            });
        }
        Ok(MeetingAudio {
            available: true,
            capturing,
            paused,
            can_control: self.controlled(client, meeting).is_ok(),
            clips,
            notice: self
                .notice
                .as_ref()
                .filter(|(id, _)| *id == meeting)
                .map(|(_, text)| text.clone()),
            live_transcript: self
                .live
                .as_ref()
                .filter(|live| live.meeting == meeting)
                .map(|live| live.captions.lock().unwrap().visible(true)),
            playing: playback.map(|(clip, _)| clip),
            can_stop_playback: playback.is_some_and(|(_, owner)| owner == client),
        })
    }

    pub fn live_text(&self, meeting: u64) -> Option<String> {
        self.live
            .as_ref()
            .filter(|live| live.meeting == meeting)
            .map(|live| live.captions.lock().unwrap().visible(false))
            .filter(|text| !text.is_empty())
    }

    fn key(&mut self, create: bool) -> Result<Key> {
        if self.key.is_none() {
            self.key = Some(Key::load(&self.root, create)?);
        }
        self.key.clone().context("The audio key is unavailable")
    }

    pub fn meeting_transcript(&mut self, meeting: u64, clip: u64) -> Result<String> {
        ensure!((1..=MAX_CLIPS).contains(&clip), "Unknown recording");
        let (file, _) = open_transcript(&self.directory(meeting), clip)?
            .context("The recording has no transcript")?;
        self.key(false)?.transcript(file, meeting, clip)
    }
}

fn finished<T>(receiver: &Receiver<Result<T>>) -> Option<Result<T>> {
    match receiver.try_recv() {
        Ok(result) => Some(result),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("The audio worker stopped"))),
    }
}

fn audio_path(directory: &Path, clip: u64) -> PathBuf {
    directory.join(format!("{clip}.tma"))
}

fn transcript_path(directory: &Path, clip: u64) -> PathBuf {
    directory.join(format!("{clip}.tmt"))
}

fn captions_path(directory: &Path, clip: u64) -> PathBuf {
    directory.join(format!("{clip}.tml"))
}

fn open_transcript(directory: &Path, clip: u64) -> Result<Option<(File, bool)>> {
    for (path, live) in [
        (transcript_path(directory, clip), false),
        (captions_path(directory, clip), true),
    ] {
        match File::open(path) {
            Ok(file) => return Ok(Some((file, live))),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(None)
}

fn wav(path: &Path, scope: Scope, key: &Key) -> Result<Vec<u8>> {
    let mut wave = vec![0; 44];
    let (rate, bytes) = store::scan(File::open(path)?, scope, Some((key, &mut wave)))?;
    let size = u32::try_from(bytes)?;
    wave[..4].copy_from_slice(b"RIFF");
    wave[4..8].copy_from_slice(&(36 + size).to_le_bytes());
    wave[8..16].copy_from_slice(b"WAVEfmt ");
    wave[16..20].copy_from_slice(&16_u32.to_le_bytes());
    wave[20..22].copy_from_slice(&1_u16.to_le_bytes());
    wave[22..24].copy_from_slice(&1_u16.to_le_bytes());
    wave[24..28].copy_from_slice(&rate.to_le_bytes());
    wave[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
    wave[32..34].copy_from_slice(&2_u16.to_le_bytes());
    wave[34..36].copy_from_slice(&16_u16.to_le_bytes());
    wave[36..40].copy_from_slice(b"data");
    wave[40..44].copy_from_slice(&size.to_le_bytes());
    Ok(wave)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releasing_the_microphone_ends_only_this_windows_capture() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut voice = Voice::new(directory.path().into());
        let control = Arc::new(AtomicU64::new(0));
        let (_recording, result) = mpsc::sync_channel(1);
        voice.recording = Some(Recording {
            owner: 2,
            meeting: 5,
            clip: Arc::new(AtomicU64::new(1)),
            control: control.clone(),
            result,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let (_playing, result) = mpsc::sync_channel(1);
        voice.playback = Some(Playback {
            owner: 2,
            meeting: 5,
            clip: 1,
            stop: stop.clone(),
            result,
        });
        voice.release(3);
        assert!(!capture_stopped(control.load(Ordering::Acquire)));
        voice.release(2);
        assert!(capture_stopped(control.load(Ordering::Acquire)));
        assert!(!stop.load(Ordering::Acquire));
        voice.disconnect(2);
        assert!(stop.load(Ordering::Acquire));
        Ok(())
    }

    #[test]
    fn cancelled_dictation_cannot_upload_and_keeps_the_microphone_until_drained() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut voice = Voice::new(directory.path().into());
        let (finished, result) = mpsc::sync_channel(1);
        let control = Arc::new(AtomicU64::new(0));
        let upload = Arc::new(AtomicBool::new(false));
        voice.dictation = Some(Dictation {
            owner: 2,
            session: 7,
            control: control.clone(),
            upload: upload.clone(),
            result,
        });
        assert!(voice.finish_dictation(3, 7, true).is_err());
        assert!(voice.finish_dictation(2, 8, true).is_err());
        voice.finish_dictation(2, 7, false)?;
        voice.finish_dictation(2, 7, true)?;
        assert!(capture_stopped(control.load(Ordering::Acquire)));
        assert!(!upload.load(Ordering::Acquire));

        voice.disconnect(2);
        assert!(voice.busy());
        assert_eq!(
            voice.start_dictation(3, 7).unwrap_err().to_string(),
            "Finish recording or playback first"
        );
        finished.send(Ok(None))?;
        assert!(!voice.busy());
        Ok(())
    }

    #[test]
    fn only_the_recording_window_can_resume_and_disconnect_stops_capture() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut voice = Voice::new(directory.path().into());
        let (_tx, result) = mpsc::sync_channel(1);
        let state = Arc::new(AtomicU64::new(0));
        voice.recording = Some(Recording {
            owner: 2,
            meeting: 1,
            clip: Arc::new(AtomicU64::new(1)),
            control: state.clone(),
            result,
        });
        assert!(voice.busy());
        assert!(voice.pause(3, 1, true).is_err());
        voice.pause(2, 1, true)?;
        assert_eq!(state.load(Ordering::Acquire), 1);
        voice.disconnect(3);
        assert_eq!(state.load(Ordering::Acquire), 1);
        voice.disconnect(2);
        assert!(capture_stopped(state.load(Ordering::Acquire)));
        assert_eq!(realtime::capture_epoch(state.load(Ordering::Acquire)), 1);
        assert!(voice.pause(2, 1, false).is_err());
        let reopened = Voice::new(directory.path().into());
        assert!(reopened.recording.is_none());
        Ok(())
    }

    #[test]
    fn recovers_complete_encrypted_audio_and_limits_it_to_its_meeting() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = audio_path(directory.path(), 1);
        let scope = Scope {
            meeting: 1,
            clip: 1,
            rate: 16_000,
        };
        let key = store::fixture_key();
        let mut bytes = Vec::new();
        store::header(&mut bytes, scope.rate)?;
        key.seal(&mut bytes, scope, 0, &[42, 0, 255, 127])?;
        let complete = bytes.len();
        key.seal(&mut bytes, scope, 1, &[5, 0])?;
        fs::write(&path, &bytes[..complete + 18])?;
        assert!(
            wav(
                &path,
                Scope {
                    meeting: 2,
                    ..scope
                },
                &key
            )
            .is_err()
        );
        let wav = wav(&path, scope, &key)?;
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[24..28], &16_000_u32.to_le_bytes());
        assert_eq!(&wav[40..44], &4_u32.to_le_bytes());
        assert_eq!(&wav[44..], &[42, 0, 255, 127]);
        Ok(())
    }
}
