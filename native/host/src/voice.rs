mod capture;
mod commands;
mod dictation;
#[expect(dead_code, reason = "calls use the rest")]
mod input;
mod keep;
mod offline;
mod online;
mod playback;
#[cfg(feature = "geni-api")]
mod recordings;
mod room;
mod shelf;
#[expect(dead_code, reason = "calls use the rest")]
mod sound;
#[expect(dead_code, reason = "calls use the rest")]
pub mod speech;
mod store;
mod studio;
mod transcripts;

use crate::realtime_captions::{self as realtime, capture_stopped, stop_capture};
use anyhow::{Context, Result, ensure};
pub use dictation::Editor;
use shelf::{Entry, captions_path, whole};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use store::{Key, Scope};
use togle_session::transcripts::TranscriptPage;
use togle_session::voice::DictationPhase;
use togle_session::{MeetingAudio, MeetingClip};

const MAX_BYTES: u64 = 23_500_000;

struct Recording {
    owner: u64,
    meeting: u64,
    clip: Arc<AtomicU64>,
    control: Arc<AtomicU64>,
    result: Receiver<Result<()>>,
    /// Why this computer stopped it.
    why: Option<String>,
    /// When it last looked for free space.
    looked: Option<std::time::Instant>,
}

impl Recording {
    fn new(
        owner: u64,
        meeting: u64,
        clip: Arc<AtomicU64>,
        control: Arc<AtomicU64>,
        result: Receiver<Result<()>>,
    ) -> Self {
        Self {
            owner,
            meeting,
            clip,
            control,
            result,
            why: None,
            looked: None,
        }
    }

    /// The recording that its files belong to.
    fn id(&self) -> u64 {
        whole(self.clip.load(Ordering::Acquire))
    }
}

struct Playback {
    owner: u64,
    meeting: u64,
    clip: u64,
    /// Where it is, in milliseconds.
    heard: Arc<AtomicU64>,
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
    transcription: Option<online::Transcription>,
    dictation: Option<dictation::Dictation>,
    live: Option<LiveCaptions>,
    playback: Option<Playback>,
    notice: Option<(u64, String)>,
    key: Option<Key>,
    keep: keep::Keep,
    speech: speech::Speech,
    transcripts: transcripts::Transcripts,
    inputs: Arc<dyn input::Inputs>,
    shelf: shelf::Shelf,
    disk: room::Disk,
    #[cfg(test)]
    online: Option<online::Upload>,
}

impl Voice {
    pub fn new(root: PathBuf) -> Self {
        Self {
            keep: keep::Keep::new(root.clone()),
            speech: speech::Speech::new(speech::home()),
            transcripts: transcripts::Transcripts::default(),
            inputs: Arc::new(input::Devices),
            shelf: shelf::Shelf::default(),
            disk: room::disk(),
            #[cfg(test)]
            online: None,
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
        self.watch_room();
        if let Some(recording) = &mut self.recording
            && let Some(result) = finished(&recording.result)
        {
            let meeting = recording.meeting;
            let clip = recording.clip.load(Ordering::Acquire);
            let why = recording.why.take();
            self.recording = None;
            let error = result.err().map(|error| error.to_string());
            let why = why.or_else(|| Some(self.said_at_end(meeting, clip, error?)));
            self.notice = why.map(|why| (meeting, why));
            self.recorded(meeting);
        }
        if let Some(transcription) = &self.transcription
            && let Some(result) = finished(&transcription.result)
        {
            let meeting = transcription.meeting;
            self.notice = result.err().map(|error| (meeting, error.to_string()));
            self.transcription = None;
        }
        if let Some(live) = &self.live
            && let Some(result) = finished(&live.result)
        {
            let meeting = live.meeting;
            let text = live.captions.lock().unwrap().whole();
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
        self.follow_transcripts();
    }

    fn save_live_text(&self, live: &LiveCaptions, text: &str) -> Result<()> {
        let directory = self.directory(live.meeting);
        // Captions can end before the recording. What nobody wrote along then
        // waits for a transcript, and that starts with the last file they had.
        let running = self.recording.as_ref().filter(|recording| {
            recording.meeting == live.meeting
                && recording.id() == live.clip
                && !capture_stopped(recording.control.load(Ordering::Acquire))
        });
        let last = match running {
            Some(recording) => recording.clip.load(Ordering::Acquire) - 1,
            None => live.clip + shelf::PARTS - 1,
        };
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        let scope = Scope {
            meeting: live.meeting,
            clip: live.clip,
            rate: 0,
        };
        live.key.seal(&mut file, scope, 0, text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(captions_path(&directory, live.clip, last))?;
        Ok(())
    }

    pub fn busy(&mut self) -> bool {
        self.tick();
        self.recording.is_some()
            || self.transcription.is_some()
            || self.dictating()
            || self.live.is_some()
            || self.playback.is_some()
    }

    fn dictating(&self) -> bool {
        self.dictation
            .as_ref()
            .is_some_and(|running| running.active())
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
    pub fn release(&mut self, client: u64) {
        if let Some(recording) = &self.recording
            && recording.owner == client
        {
            stop_capture(&recording.control);
        }
        self.dictation.take_if(|running| running.owner == client);
    }

    pub fn start(
        &mut self,
        client: u64,
        meeting: u64,
        live: bool,
        review: Option<&togle_session::geni_connections::CaptionReview>,
    ) -> Result<()> {
        self.tick();
        ensure!(
            self.recording.is_none() && self.live.is_none() && self.playback.is_none(),
            "Finish recording or playback first"
        );
        self.check_room()?;
        let key = self.key(true)?;
        fs::create_dir_all(self.directory(meeting))?;
        let clip = self.next_recording(meeting)?;
        let active_clip = Arc::new(AtomicU64::new(clip));
        let files = capture::Files {
            clips: self.files(meeting, clip),
            active: Some(active_clip.clone()),
        };
        let control = Arc::new(AtomicU64::new(0));
        let feed = if live {
            let credential = crate::geni::api::load_for_captions(&self.root, review)?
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
        let use_studio = self.keep.settings().studio_for_meetings;
        let worker_control = control.clone();
        let stop_after_capture = control.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-meeting-capture".into())
            .spawn(move || {
                let result = capture::record(
                    files,
                    key,
                    worker_control,
                    shelf::PART_SECONDS,
                    feed,
                    use_studio,
                );
                stop_capture(&stop_after_capture);
                let _ = tx.send(result);
            })?;
        self.notice = None;
        self.recording = Some(Recording::new(
            client,
            meeting,
            active_clip,
            control,
            result,
        ));
        Ok(())
    }

    /// The files that one recording can fill, from its first one.
    fn files(&self, meeting: u64, first: u64) -> std::collections::VecDeque<(PathBuf, Scope)> {
        let folder = self.directory(meeting);
        let files = (first..first + shelf::PARTS).map(|clip| {
            let scope = Scope {
                meeting,
                clip,
                rate: 0,
            };
            (audio_path(&folder, clip), scope)
        });
        files.collect()
    }

    /// Windows from before the voice bar dictate into one Chat with these.
    pub fn start_dictation(&mut self, client: u64, session: u64) -> Result<()> {
        self.dictate(client, session, false, false)?;
        Ok(())
    }

    pub fn finish_dictation(&mut self, client: u64, session: u64, upload: bool) -> Result<()> {
        let running = self
            .dictation
            .as_ref()
            .filter(|running| running.owner == client && running.id == session)
            .context("This window has no matching dictation")?;
        if upload {
            running.finish();
        } else {
            self.dictation = None;
        }
        Ok(())
    }

    pub fn dictation(&mut self, client: u64, session: u64) -> Result<(bool, Option<String>)> {
        let status = self.dictation_status(client, session);
        if status.phase.active() {
            return Ok((true, None));
        }
        if status.phase != DictationPhase::Gone {
            self.dictation = None;
        }
        ensure!(
            status.phase != DictationPhase::Failed,
            status.problem.unwrap_or_default()
        );
        Ok((false, status.text))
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

    /// Plays a whole recording, or the rest of it from this second.
    pub fn play(&mut self, client: u64, meeting: u64, clip: u64, from: u32) -> Result<()> {
        self.tick();
        // The same window can go to another place in what it plays.
        let own = self.playback.take_if(|playback| {
            (playback.owner, playback.meeting, playback.clip) == (client, meeting, clip)
        });
        if let Some(playback) = own {
            playback.stop.store(true, Ordering::Release);
        }
        ensure!(
            self.recording.is_none() && !self.dictating() && self.playback.is_none(),
            "Finish recording or playback first"
        );
        let entries = self.shelf(meeting)?;
        let entry = Self::entry(&entries, clip).context("The recording is unavailable")?;
        let waves = self.waves(meeting, entry, from)?;
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let heard = Arc::new(AtomicU64::new(u64::from(from) * 1_000));
        let worker_heard = heard.clone();
        let (tx, result) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("togle-meeting-playback".into())
            .spawn(move || {
                let _ = tx.send(playback::play(waves, worker_heard, worker_stop));
            })?;
        self.playback = Some(Playback {
            owner: client,
            meeting,
            clip,
            heard,
            stop,
            result,
        });
        self.notice = None;
        Ok(())
    }

    /// The sound of a recording from this second on, one file after the other.
    fn waves(
        &mut self,
        meeting: u64,
        entry: &Entry,
        from: u32,
    ) -> Result<impl FnMut() -> Option<Result<playback::Wave>> + Send + use<>> {
        let folder = self.directory(meeting);
        let key = self.key(false)?;
        let from = u64::from(from) * 1_000;
        let mut at = 0;
        let mut parts = entry.parts.clone().into_iter();
        Ok(move || {
            loop {
                let part = parts.next()?;
                let Some(length) = part.length else {
                    return Some(Err(anyhow::anyhow!("Invalid recording")));
                };
                let began = at;
                at += length;
                if length == 0 || at <= from {
                    continue;
                }
                let scope = Scope {
                    meeting,
                    clip: part.clip,
                    rate: 0,
                };
                let sound = wav(&audio_path(&folder, part.clip), scope, &key);
                let skip = from.saturating_sub(began);
                return Some(sound.and_then(|sound| playback::Wave::new(sound, began, skip)));
            }
        })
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

    pub fn transcribe(&mut self, meeting: u64, clip: u64, local: bool) -> Result<()> {
        self.tick();
        if local {
            self.write_here(meeting, Some(clip))
        } else {
            self.write_online(meeting, clip)
        }
    }

    /// An AI account gets the sound of the microphone at this moment.
    pub(crate) fn captions_run(&self) -> bool {
        self.live.is_some()
    }

    pub(crate) fn recording_meeting(&self) -> Option<u64> {
        self.recording.as_ref().map(|recording| recording.meeting)
    }

    pub fn status(&mut self, client: u64, meeting: u64) -> Result<MeetingAudio> {
        self.tick();
        let active = self.recording.as_ref().filter(|r| r.meeting == meeting);
        let capturing = active.is_some();
        let paused = active.is_some_and(|r| r.control.load(Ordering::Acquire) & 1 != 0);
        let playback = self
            .playback
            .as_ref()
            .filter(|playback| playback.meeting == meeting);
        let playing = playback.map(|playback| playback.clip);
        let playing_at =
            playback.map(|playback| (playback.heard.load(Ordering::Acquire) / 1_000) as u32);
        let owns = playback.is_some_and(|playback| playback.owner == client);
        let room = self.room(meeting);
        let local = self.local_transcripts(meeting);
        let entries = self.shelf(meeting)?;
        let key = match entries.iter().any(Entry::has_words) {
            true => Some(self.key(false)?),
            false => None,
        };
        let folder = self.directory(meeting);
        let clips = entries.iter().map(|entry| {
            let key = key.as_ref().filter(|_| entry.has_words());
            let head = key.map(|key| entry.head(&folder, meeting, key));
            let text = head.map(|head| head.text.clone());
            let whole = entry.open().next().is_none();
            let online = self.transcription.as_ref();
            let online = online.filter(|t| t.meeting == meeting && t.recording == entry.id);
            let live = self.live.as_ref();
            MeetingClip {
                id: entry.id,
                seconds: (entry.length() / 1_000) as u32,
                transcribing: online.is_some()
                    || live.is_some_and(|t| t.meeting == meeting && t.clip == entry.id)
                    // Without speech recognition it only waits for that.
                    || local.lacks.is_none() && self.transcripts.has(meeting, entry.id),
                transcript: text.clone().filter(|_| whole),
                so_far: text.filter(|_| !whole),
                pages: head.map_or(0, |head| head.pages),
                live_caption: entry.captioned(),
                online: online.map(online::Transcription::part),
                size: entry.size(),
            }
        });
        let clips = clips.collect();
        Ok(MeetingAudio {
            available: true,
            local_transcription: Some(local.lacks.is_none()),
            local: Some(local),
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
            playing,
            playing_at,
            can_stop_playback: owns,
            room,
        })
    }

    pub fn live_text(&self, meeting: u64) -> Option<String> {
        self.live
            .as_ref()
            .filter(|live| live.meeting == meeting)
            .map(|live| live.captions.lock().unwrap().whole())
            .filter(|text| !text.is_empty())
    }

    /// A recording that nobody can hear, with what was said in its files.
    #[cfg(all(test, feature = "geni-api"))]
    pub(crate) fn pretend_recording(&mut self, meeting: u64, said: &[String]) -> Result<u64> {
        let key = store::fixture_key();
        let folder = self.directory(meeting);
        fs::create_dir_all(&folder)?;
        let first = self.next_recording(meeting)?;
        for (clip, text) in (first..).zip(said) {
            let mut file = File::create(audio_path(&folder, clip))?;
            store::header(&mut file, 8_000)?;
            let scope = Scope {
                meeting,
                clip,
                rate: 8_000,
            };
            key.seal(&mut file, scope, 0, &[0; 16_000])?;
            transcripts::save_words(&folder, &key, meeting, clip, text)?;
        }
        self.key = Some(key);
        Ok(first)
    }

    fn key(&mut self, create: bool) -> Result<Key> {
        if self.key.is_none() {
            self.key = Some(Key::load(&self.root, create)?);
        }
        self.key.clone().context("The audio key is unavailable")
    }

    /// One page of a long transcript, counted from 0.
    pub fn transcript_page(
        &mut self,
        meeting: u64,
        clip: u64,
        page: u32,
    ) -> Result<TranscriptPage> {
        let entries = self.shelf(meeting)?;
        let entry = Self::entry(&entries, clip).filter(|entry| entry.has_words());
        let entry = entry.context("The recording has no transcript")?;
        let key = self.key(false)?;
        let pages = entry.pages();
        let page = page.min(pages - 1);
        Ok(TranscriptPage {
            text: entry.page(&self.directory(meeting), meeting, &key, page),
            page,
            pages,
        })
    }

    /// All of what was said in one recording.
    pub fn meeting_transcript(&mut self, meeting: u64, clip: u64) -> Result<String> {
        let entries = self.shelf(meeting)?;
        let entry = Self::entry(&entries, clip).filter(|entry| entry.has_words());
        let entry = entry.context("The recording has no transcript")?;
        let key = self.key(false)?;
        Ok(entry.text(&self.directory(meeting), meeting, &key))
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

fn wav(path: &Path, scope: Scope, key: &Key) -> Result<Vec<u8>> {
    let mut wave = vec![0; 44];
    let (rate, bytes) = store::scan(File::open(path)?, scope, Some((key, &mut wave)))?;
    wave[..44].copy_from_slice(&wave_header(rate, u32::try_from(bytes)?));
    Ok(wave)
}

/// The start of a wave file with 16-bit mono sound.
fn wave_header(rate: u32, size: u32) -> [u8; 44] {
    let mut wave = [0; 44];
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
    wave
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
        voice.recording = Some(Recording::new(
            2,
            5,
            Arc::new(AtomicU64::new(1)),
            control.clone(),
            result,
        ));
        let stop = Arc::new(AtomicBool::new(false));
        let (_playing, result) = mpsc::sync_channel(1);
        voice.playback = Some(Playback {
            owner: 2,
            meeting: 5,
            clip: 1,
            heard: Arc::default(),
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
    fn an_older_window_dictates_into_its_chat() -> Result<()> {
        use togle_session::voice::{SpeechPlace, VoiceSettings};
        let directory = tempfile::tempdir()?;
        let mut voice = Voice::new(directory.path().into());
        voice.inputs = Arc::new(input::fixture::Tape::says(vec![0.0; 16_000]));
        voice.keep.save(VoiceSettings {
            place: SpeechPlace::Online,
            ..VoiceSettings::default()
        })?;
        voice.start_dictation(2, 7)?;
        assert!(voice.finish_dictation(3, 7, true).is_err());
        assert!(voice.finish_dictation(2, 8, true).is_err());
        assert!(voice.dictation(2, 7)?.0);
        voice.finish_dictation(2, 7, true)?;
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let text = loop {
            let (busy, text) = voice.dictation(2, 7)?;
            if !busy {
                break text;
            }
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        // Silence never reaches a recognizer.
        assert_eq!(text, None);
        assert!(!voice.busy());
        voice.start_dictation(2, 7)?;
        voice.finish_dictation(2, 7, false)?;
        assert!(!voice.busy());
        Ok(())
    }

    #[test]
    fn only_the_recording_window_can_resume_and_disconnect_stops_capture() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut voice = Voice::new(directory.path().into());
        let (_tx, result) = mpsc::sync_channel(1);
        let state = Arc::new(AtomicU64::new(0));
        voice.recording = Some(Recording::new(
            2,
            1,
            Arc::new(AtomicU64::new(1)),
            state.clone(),
            result,
        ));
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
