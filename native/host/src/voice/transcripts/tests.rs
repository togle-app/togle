use super::super::store;
use super::*;
use crate::voice::{Recording, store::fixture_key};
use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use togle_session::MeetingAudio;
use togle_session::voice::SpeechState;

const RATE: usize = 16_000;

/// Recognizers that only count. No model runs and nothing is downloaded.
#[derive(Default)]
pub(in crate::voice) struct MadeUp {
    /// The phrases that were heard, over all meetings.
    heard: Arc<AtomicUsize>,
    opened: AtomicUsize,
    /// So many of the opened models left the memory again.
    closed: Arc<AtomicUsize>,
    /// The engine breaks at the next phrase.
    broken: Arc<AtomicBool>,
    /// Phrases wait until this opens.
    shut: Arc<(Mutex<bool>, Condvar)>,
    lacks: AtomicBool,
    downloads: Mutex<Vec<SyncSender<Result<()>>>>,
}

struct Counting {
    heard: Arc<AtomicUsize>,
    closed: Arc<AtomicUsize>,
    broken: Arc<AtomicBool>,
    shut: Arc<(Mutex<bool>, Condvar)>,
}

impl MadeUp {
    pub(in crate::voice) fn new() -> Arc<Self> {
        Arc::default()
    }

    pub(in crate::voice) fn shut(&self, shut: bool) {
        *self.shut.0.lock().unwrap() = shut;
        self.shut.1.notify_all();
    }

    pub(in crate::voice) fn heard(&self) -> usize {
        self.heard.load(Ordering::Acquire)
    }
}

impl Engine for MadeUp {
    fn lacks(&self, _: &str) -> Option<SpeechState> {
        self.lacks
            .load(Ordering::Acquire)
            .then(|| SpeechState::Missing {
                what: vec!["Parakeet".into()],
                bytes: 600,
            })
    }

    fn open(&self) -> Result<Arc<dyn Ears>> {
        self.opened.fetch_add(1, Ordering::AcqRel);
        Ok(Arc::new(Counting {
            heard: self.heard.clone(),
            closed: self.closed.clone(),
            broken: self.broken.clone(),
            shut: self.shut.clone(),
        }))
    }

    fn install(&self, _: &str) -> Result<Install> {
        let (install, end) = Install::made_up(200, 600);
        self.downloads.lock().unwrap().push(end);
        Ok(install)
    }
}

impl Drop for Counting {
    fn drop(&mut self) {
        self.closed.fetch_add(1, Ordering::AcqRel);
    }
}

impl Ears for Counting {
    fn dictation(&self, _: &[f32], _: &str, _: &str) -> Result<String> {
        panic!("nobody dictates")
    }

    fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>> {
        assert!(!clip.partial && !clip.sound.is_empty());
        let mut shut = self.shut.0.lock().unwrap();
        while *shut {
            shut = self.shut.1.wait(shut).unwrap();
        }
        drop(shut);
        ensure!(!self.broken.load(Ordering::Acquire), "The engine broke");
        let at = self.heard.fetch_add(1, Ordering::AcqRel) + 1;
        Ok(Some(format!("Phrase {at}")))
    }

    fn live(&self) -> bool {
        false
    }
}

pub(in crate::voice) fn open(root: &Path, engine: &Arc<MadeUp>) -> Voice {
    let mut voice = Voice::new(root.into());
    voice.key = Some(fixture_key());
    voice.speech = super::super::speech::Speech::new(None);
    voice.transcripts.engine = Some(engine.clone());
    voice
}

/// A recording where someone speaks for a second in every two.
pub(in crate::voice) fn record(
    voice: &Voice,
    meeting: u64,
    clip: u64,
    seconds: usize,
    silent: bool,
) {
    let folder = voice.directory(meeting);
    fs::create_dir_all(&folder).unwrap();
    let mut file = File::create(audio_path(&folder, clip)).unwrap();
    store::header(&mut file, RATE as u32).unwrap();
    let scope = Scope {
        meeting,
        clip,
        rate: RATE as u32,
    };
    for second in 0..seconds.max(1) {
        let speaks = second % 2 == 0 && !silent;
        // Less than a second when there are none.
        let samples = if seconds == 0 { RATE / 2 } else { RATE };
        let sound: Vec<u8> = (0..samples)
            .map(|at| match (speaks, at / 16 % 2) {
                (false, _) => 0_i16,
                (true, 0) => 8_000,
                (true, _) => -8_000,
            })
            .flat_map(i16::to_le_bytes)
            .collect();
        let key = fixture_key();
        key.seal(&mut file, scope, second as u32, &sound).unwrap();
    }
}

/// Asks like a window until this holds.
#[track_caller]
pub(in crate::voice) fn until(
    voice: &mut Voice,
    meeting: u64,
    holds: impl Fn(&MeetingAudio) -> bool,
) -> MeetingAudio {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let audio = voice.status(1, meeting).unwrap();
        if holds(&audio) {
            return audio;
        }
        assert!(Instant::now() < end, "{audio:#?}");
        std::thread::sleep(Duration::from_millis(3));
    }
}

pub(in crate::voice) fn step(audio: &MeetingAudio) -> Option<&WritingStep> {
    audio.local.as_ref()?.step.as_ref()
}

fn written(audio: &MeetingAudio) -> bool {
    audio.clips.iter().all(|clip| clip.transcript.is_some()) && step(audio).is_none()
}

pub(in crate::voice) fn marks(voice: &Voice, meeting: u64) -> usize {
    let rows = fs::read_dir(voice.directory(meeting)).unwrap().flatten();
    rows.filter(|row| row.file_name().to_string_lossy().ends_with(".tmw"))
        .count()
}

pub(in crate::voice) fn write(voice: &mut Voice, meeting: u64) -> Result<()> {
    voice.meeting_transcripts(meeting, TranscriptCommand::Write)
}

#[test]
fn every_recording_of_a_meeting_is_written_down_in_the_background() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 6, false);
    record(&voice, 7, 2, 2, false);
    engine.shut(true);
    write(&mut voice, 7)?;
    let audio = until(&mut voice, 7, |audio| {
        step(audio) == Some(&WritingStep::Working(0))
    });
    assert!(audio.clips.iter().all(|clip| clip.transcribing));
    assert_eq!(audio.local_transcription, Some(true));
    // It goes on after an update of the host, so it holds none up.
    assert!(!voice.busy());
    // Asking twice doesn't write twice, whichever way someone asks.
    write(&mut voice, 7)?;
    voice.transcribe(7, 2, true)?;
    // An account can take over what only waits, and not what runs.
    let own = voice.directory(7);
    assert!(!voice.transcripts.leave(&own, 7, 1));
    assert!(voice.transcripts.leave(&own, 7, 2));
    write(&mut voice, 7)?;
    engine.shut(false);
    let audio = until(&mut voice, 7, written);
    let said = |at: usize| audio.clips[at].transcript.clone().unwrap();
    assert_eq!(said(0), "Phrase 1\nPhrase 2\nPhrase 3");
    assert_eq!(said(1), "Phrase 4");
    assert!(audio.clips.iter().all(|clip| !clip.live_caption));
    assert_eq!((engine.heard(), marks(&voice, 7)), (4, 0));
    // The recap and the questions read it like any other one.
    assert_eq!(voice.meeting_transcript(7, 2)?, "Phrase 4");
    assert_eq!(voice.said_after(7, 0)?.lines().count(), 4);
    assert_eq!(voice.said_after(7, 1)?, "Phrase 4");
    assert!(write(&mut voice, 7).is_err());
    Ok(())
}

#[test]
fn a_failure_keeps_the_recording_and_waits_for_another_try() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 2, false);
    record(&voice, 7, 2, 2, false);
    engine.broken.store(true, Ordering::Release);
    write(&mut voice, 7)?;
    let failed = |audio: &MeetingAudio| matches!(step(audio), Some(WritingStep::Failed(why)) if why == "The engine broke");
    let audio = until(&mut voice, 7, failed);
    assert!(audio.clips.iter().all(|clip| !clip.transcribing));
    assert!(audio.clips.iter().all(|clip| clip.transcript.is_none()));
    assert_eq!(audio.clips.len(), 2);
    drop(voice);

    // The host still knows after a restart, and tries nothing by itself.
    engine.broken.store(false, Ordering::Release);
    let mut voice = open(folder.path(), &engine);
    let audio = voice.status(1, 7)?;
    assert!(failed(&audio) && audio.clips.iter().all(|clip| !clip.transcribing));
    std::thread::sleep(Duration::from_millis(50));
    voice.advance();
    assert_eq!(engine.heard(), 0);
    write(&mut voice, 7)?;
    until(&mut voice, 7, written);
    assert_eq!((engine.heard(), marks(&voice, 7)), (2, 0));
    Ok(())
}

#[test]
fn stopping_ends_it_and_a_new_start_writes_everything() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 4, false);
    record(&voice, 7, 2, 2, false);
    engine.shut(true);
    write(&mut voice, 7)?;
    let works = |audio: &MeetingAudio| matches!(step(audio), Some(WritingStep::Working(_)));
    until(&mut voice, 7, works);
    voice.meeting_transcripts(7, TranscriptCommand::Stop)?;
    let audio = voice.status(1, 7)?;
    assert!(step(&audio).is_none() && audio.clips.iter().all(|clip| !clip.transcribing));
    assert_eq!((audio.clips.len(), marks(&voice, 7)), (2, 0));
    // The phrase that was already on its way ends, and nothing comes of it.
    engine.shut(false);
    let end = Instant::now() + Duration::from_secs(10);
    while voice.transcripts.shared.lock().runs {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(2));
    }
    let before = engine.heard();
    assert!(before <= 1);
    assert!(voice.said_after(7, 0)?.is_empty());
    write(&mut voice, 7)?;
    let audio = until(&mut voice, 7, written);
    assert_eq!(
        audio.clips[0].transcript.as_ref().unwrap().lines().count(),
        2
    );
    assert_eq!(engine.heard(), before + 3);
    Ok(())
}

#[test]
fn a_restart_goes_on_with_what_is_left_and_writes_nothing_twice() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 2, false);
    write(&mut voice, 7)?;
    until(&mut voice, 7, written);
    engine.shut(true);
    record(&voice, 7, 2, 2, false);
    record(&voice, 7, 3, 2, false);
    write(&mut voice, 7)?;
    until(&mut voice, 7, |audio| step(audio).is_some());
    drop(voice);
    engine.shut(false);

    // A new host. Nobody has to open the meeting.
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    // The transcript of the first one is there although its mark is too.
    fs::write(mark_path(&voice.directory(7), 1), b"{}")?;
    fs::write(mark_path(&voice.directory(7), 9), b"{}")?;
    let end = Instant::now() + Duration::from_secs(10);
    while marks(&voice, 7) > 0 {
        voice.advance();
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(2));
    }
    let audio = until(&mut voice, 7, written);
    assert_eq!(audio.clips[0].transcript.as_deref(), Some("Phrase 1"));
    assert_eq!(engine.heard(), 2);
    Ok(())
}

#[test]
fn a_long_meeting_shows_how_far_it_is() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    for clip in 1..=3 {
        record(&voice, 7, clip, 120, false);
    }
    write(&mut voice, 7)?;
    let mut last = 0;
    let mut seen = std::collections::BTreeSet::new();
    let end = Instant::now() + Duration::from_secs(60);
    let audio = loop {
        let audio = voice.status(1, 7)?;
        match step(&audio) {
            Some(WritingStep::Working(part)) => {
                assert!(*part >= last && *part < 100, "{part} after {last}");
                last = *part;
                seen.insert(last);
            }
            Some(other) => assert_eq!(*other, WritingStep::Waiting),
            None => break audio,
        }
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(written(&audio) && !seen.is_empty());
    // A phrase in every two seconds, and all of them in their order.
    let said = voice.said_after(7, 0)?;
    let numbers: Vec<usize> = said
        .lines()
        .map(|line| line.trim_start_matches("Phrase ").parse().unwrap())
        .collect();
    assert_eq!(numbers, (1..=180).collect::<Vec<_>>());
    Ok(())
}

#[test]
fn a_recording_without_a_voice_is_done_and_asks_no_engine() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 0, false);
    assert!(write(&mut voice, 7).is_err());
    let short = voice.transcribe(7, 1, true).unwrap_err();
    assert_eq!(short.to_string(), "Record at least one second of audio");
    record(&voice, 7, 2, 5, true);
    write(&mut voice, 7)?;
    let audio = until(&mut voice, 7, |audio| {
        audio.clips[1].transcript.is_some() && step(audio).is_none()
    });
    assert_eq!(audio.clips[1].transcript.as_deref(), Some(""));
    assert_eq!(engine.heard(), 0);
    assert!(voice.said_after(7, 0)?.is_empty());
    Ok(())
}

#[test]
fn two_meetings_come_one_after_the_other() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 2, false);
    record(&voice, 8, 1, 2, false);
    engine.shut(true);
    write(&mut voice, 7)?;
    write(&mut voice, 8)?;
    let works = |audio: &MeetingAudio| matches!(step(audio), Some(WritingStep::Working(_)));
    until(&mut voice, 7, works);
    assert_eq!(step(&voice.status(1, 8)?), Some(&WritingStep::Waiting));
    // The first one fails, and the second one doesn't suffer from it.
    engine.broken.store(true, Ordering::Release);
    engine.shut(false);
    until(&mut voice, 7, |audio| {
        matches!(step(audio), Some(WritingStep::Failed(_)))
    });
    until(&mut voice, 8, |audio| {
        !matches!(step(audio), Some(WritingStep::Waiting))
    });
    engine.broken.store(false, Ordering::Release);
    let _ = write(&mut voice, 8);
    let _ = write(&mut voice, 7);
    until(&mut voice, 8, written);
    until(&mut voice, 7, written);
    assert_eq!(engine.heard(), 2);
    Ok(())
}

#[test]
fn a_damaged_recording_doesnt_keep_the_others_from_their_words() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    for clip in 1..=3 {
        record(&voice, 7, clip, 2, false);
    }
    let path = audio_path(&voice.directory(7), 1);
    let mut bytes = fs::read(&path)?;
    let last = bytes.len() - 9;
    bytes[last] ^= 1;
    fs::write(&path, &bytes)?;
    write(&mut voice, 7)?;
    let audio = until(&mut voice, 7, |audio| {
        matches!(step(audio), Some(WritingStep::Failed(_)))
    });
    let Some(WritingStep::Failed(why)) = step(&audio) else {
        unreachable!()
    };
    assert_eq!(why, "Could not verify the recording data");
    assert!(audio.clips[0].transcript.is_none());
    assert_eq!(voice.said_after(7, 0)?.lines().count(), 2);
    assert_eq!(marks(&voice, 7), 1);
    // Trying again hears only that one.
    write(&mut voice, 7)?;
    until(&mut voice, 7, |audio| {
        matches!(step(audio), Some(WritingStep::Failed(_)))
    });
    assert_eq!(engine.heard(), 2);
    Ok(())
}

#[test]
fn models_that_disappear_lead_back_to_the_offer() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 4, false);
    record(&voice, 7, 2, 2, false);
    engine.shut(true);
    write(&mut voice, 7)?;
    until(&mut voice, 7, |audio| {
        matches!(step(audio), Some(WritingStep::Working(_)))
    });
    // Someone deletes the files while they are in use.
    engine.lacks.store(true, Ordering::Release);
    engine.broken.store(true, Ordering::Release);
    engine.shut(false);
    let end = Instant::now() + Duration::from_secs(10);
    while voice.transcripts.shared.lock().runs {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(2));
    }
    let audio = voice.status(1, 7)?;
    assert!(audio.local.as_ref().unwrap().lacks.is_some() && step(&audio).is_none());
    assert!(audio.clips.iter().all(|clip| !clip.transcribing));
    assert_eq!((audio.clips.len(), engine.heard()), (2, 0));

    // They come back, and the click on the download was the wish for it.
    voice.meeting_transcripts(7, TranscriptCommand::Download)?;
    // Nothing shows as being written while the files are on their way.
    let audio = voice.status(1, 7)?;
    assert!(audio.clips.iter().all(|clip| !clip.transcribing));
    engine.lacks.store(false, Ordering::Release);
    engine.broken.store(false, Ordering::Release);
    let sent = engine.downloads.lock().unwrap().remove(0);
    sent.send(Ok(())).unwrap();
    until(&mut voice, 7, written);
    Ok(())
}

#[test]
fn an_account_that_comes_or_goes_changes_nothing_here() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 2, false);
    record(&voice, 7, 2, 2, false);
    engine.shut(true);
    write(&mut voice, 7)?;
    until(&mut voice, 7, |audio| {
        matches!(step(audio), Some(WritingStep::Working(_)))
    });
    let geni = crate::geni::Geni::new(folder.path().into());
    let key = togle_session::SecretText("sk-made-up-0000000000000000".into());
    geni.save("gpt-5".into(), key)?;
    assert!(crate::geni::api::load(folder.path())?.is_some());
    engine.shut(false);
    until(&mut voice, 7, written);
    assert_eq!(engine.heard(), 2);
    assert!(voice.transcription.is_none());

    // With an account someone chooses who writes the next one down.
    record(&voice, 7, 3, 2, false);
    capture(&mut voice, 7).send(Ok(())).unwrap();
    let audio = voice.status(1, 7)?;
    assert!(!audio.capturing && step(&audio).is_none());
    assert_eq!(marks(&voice, 7), 0);
    Ok(())
}

/// The microphone of a meeting that runs, without any sound.
pub(in crate::voice) fn capture(voice: &mut Voice, meeting: u64) -> SyncSender<Result<()>> {
    let (end, result) = mpsc::sync_channel(1);
    let clip = Arc::new(AtomicU64::new(1));
    voice.recording = Some(Recording::new(1, meeting, clip, Arc::default(), result));
    end
}

#[test]
fn a_meeting_that_runs_goes_first_and_is_written_down_after_it() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 30, false);
    record(&voice, 8, 1, 2, false);
    engine.shut(true);
    write(&mut voice, 7)?;
    let works = |audio: &MeetingAudio| matches!(step(audio), Some(WritingStep::Working(_)));
    until(&mut voice, 7, works);
    let end = capture(&mut voice, 8);
    assert_eq!(step(&voice.status(1, 7)?), Some(&WritingStep::Waiting));
    engine.shut(false);
    // Only the phrase that was on its way. Then the models leave the memory.
    let started = std::time::Instant::now();
    while engine.closed.load(Ordering::Acquire) == 0 {
        assert!(started.elapsed() < Duration::from_secs(30), "still open");
        std::thread::sleep(Duration::from_millis(10));
    }
    let heard = engine.heard();
    assert!(heard <= 1);
    std::thread::sleep(Duration::from_millis(100));
    let opened = engine.opened.load(Ordering::Acquire);
    assert_eq!((engine.heard(), opened), (heard, 1));
    assert!(voice.transcribe(8, 1, true).is_err());

    // Nobody has a key for OpenAI here, so this computer writes both.
    end.send(Ok(())).unwrap();
    until(&mut voice, 8, |audio| !audio.capturing && written(audio));
    until(&mut voice, 7, written);
    assert_eq!(engine.opened.load(Ordering::Acquire), 2);
    assert_eq!(voice.said_after(7, 0)?.lines().count(), 15);
    Ok(())
}

#[test]
fn speech_recognition_comes_only_after_a_click_and_then_it_writes() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    engine.lacks.store(true, Ordering::Release);
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 2, false);
    let end = capture(&mut voice, 7);
    end.send(Ok(())).unwrap();
    let audio = voice.status(1, 7)?;
    let local = audio.local.clone().unwrap();
    assert!(matches!(
        local.lacks,
        Some(SpeechState::Missing { bytes: 600, .. })
    ));
    assert!(local.download.is_none() && local.step.is_none());
    assert_eq!(audio.local_transcription, Some(false));
    assert_eq!(
        write(&mut voice, 7).unwrap_err().to_string(),
        offline::MISSING
    );
    assert!(engine.downloads.lock().unwrap().is_empty());

    let get = |voice: &mut Voice| voice.meeting_transcripts(7, TranscriptCommand::Download);
    get(&mut voice)?;
    get(&mut voice)?;
    assert_eq!(engine.downloads.lock().unwrap().len(), 1);
    let progress = voice.status(1, 7)?.local.unwrap().download.unwrap();
    assert_eq!((progress.received, progress.total), (200, Some(600)));
    // It breaks off. The recording is safe, and someone can try again.
    let sent = engine.downloads.lock().unwrap().remove(0);
    sent.send(Err(anyhow!("Offline"))).unwrap();
    let local = voice.status(1, 7)?.local.unwrap();
    assert_eq!(local.problem.as_deref(), Some("Offline"));
    assert!(local.download.is_none());
    // Someone stops the next one, and the wish for a transcript goes too.
    get(&mut voice)?;
    voice.meeting_transcripts(7, TranscriptCommand::Stop)?;
    assert!(voice.status(1, 7)?.local.unwrap().download.is_none());
    assert_eq!(marks(&voice, 7), 0);
    engine.downloads.lock().unwrap().clear();

    get(&mut voice)?;
    assert_eq!(marks(&voice, 7), 1);
    assert_eq!(engine.heard(), 0);
    let sent = engine.downloads.lock().unwrap().remove(0);
    engine.lacks.store(false, Ordering::Release);
    sent.send(Ok(())).unwrap();
    until(&mut voice, 7, written);
    assert_eq!(engine.heard(), 1);
    Ok(())
}

#[test]
fn a_recording_that_is_removed_takes_its_place_in_line_along() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let engine = MadeUp::new();
    engine.lacks.store(true, Ordering::Release);
    let mut voice = open(folder.path(), &engine);
    record(&voice, 7, 1, 2, false);
    voice.meeting_transcripts(7, TranscriptCommand::Download)?;
    assert_eq!(marks(&voice, 7), 1);
    voice.remove_recording(7, 1)?;
    assert_eq!(marks(&voice, 7), 0);

    engine.lacks.store(false, Ordering::Release);
    engine.shut(true);
    record(&voice, 7, 2, 2, false);
    write(&mut voice, 7)?;
    assert!(voice.remove_recording(7, 2).is_err());
    engine.shut(false);
    until(&mut voice, 7, written);
    voice.remove_recording(7, 2)?;
    Ok(())
}
