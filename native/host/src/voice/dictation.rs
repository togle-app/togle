//! One dictation: the microphone is open while the person speaks, phrases are
//! heard as they come, and the words are cleaned up at the end. The sound
//! stays in memory and is wiped once it was heard.
use super::input::{Heard, Inputs, Listen};
use super::sound::{Convert, Cutter, FRAME_MS, Frames, loudness, meter};
use super::speech::Ears;
use anyhow::Result;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use togle_session::voice::{DictationPhase, DictationStatus, MAX_TEXT, Vocabulary, prepare};
use zeroize::Zeroize;

/// One recording. A dictation for a picture may take longer.
pub const LIMIT: Duration = Duration::from_secs(120);
const OPENING: Duration = Duration::from_secs(12);
const CLEANUP: Duration = Duration::from_secs(8);
/// A shorter sound is a click.
const SHORTEST_MS: u64 = 160;
/// This much digital silence means that the microphone is muted.
const MUTED: usize = 16_000 * 3 / 5;
const QUEUE: usize = 8;
/// An answer is cut at 8,000 bytes. Cleaned up text may be a little longer.
const LONGEST_CLEANUP: usize = 6_000;

const NO_START: &str =
    "The microphone did not start. Check microphone access in your system settings.";
const LOST: &str =
    "Microphone disconnected. Reconnect it or choose another under Settings → Voice & meetings.";
const STOPPED: &str = "Dictation stopped. Try again.";
const TOO_SLOW: &str = "Dictation could not keep up. Try a shorter phrase.";
const TOO_LONG: &str = "Typed as heard: it is too long to clean up.";
const NOT_SIGNED_IN: &str = "Typed as heard. Sign in to your AI plan in Settings to clean it up.";
const PRIVATE: &str = "Typed as heard: it may hold a password or key, so it stayed here.";

/// Takes the final words and answers with the cleaned ones. The connection
/// opens while the person speaks.
pub type Editor = Box<dyn FnOnce(String) -> Receiver<Result<String>> + Send>;

pub struct Job {
    pub inputs: Arc<dyn Inputs>,
    pub ears: Arc<dyn Ears>,
    pub microphone: String,
    pub language: String,
    pub vocabulary: Vocabulary,
    pub clean_up: bool,
    pub limit: Option<Duration>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wish {
    Listen,
    Finish,
    Cancel,
}

struct State {
    status: DictationStatus,
    wish: Wish,
    as_heard: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn update(&self, change: impl FnOnce(&mut DictationStatus)) {
        change(&mut self.lock().status);
        self.changed.notify_all();
    }

    fn wish(&self) -> Wish {
        self.lock().wish
    }

    /// The thread of this dictation failed, and the microphone closed with it.
    /// The words that were heard before stay.
    fn failed(&self) {
        self.update(|status| {
            if status.phase.active() {
                status.phase = DictationPhase::Failed;
                status.level = 0;
                status.muted = false;
                status.problem = Some(STOPPED.into());
            }
        });
    }
}

pub struct Dictation {
    pub owner: u64,
    pub id: u64,
    started: Instant,
    shared: Arc<Shared>,
}

impl Dictation {
    /// `editor` delivers None without a connection to an AI model.
    pub fn start(owner: u64, id: u64, job: Job, editor: Receiver<Option<Editor>>) -> Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                status: DictationStatus {
                    phase: DictationPhase::Opening,
                    ..DictationStatus::gone(id)
                },
                wish: Wish::Listen,
                as_heard: false,
            }),
            changed: Condvar::new(),
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name("togle-dictation".into())
            .spawn(move || {
                // The window asks how it goes until someone says that it ended.
                let work = AssertUnwindSafe(|| run(job, editor, &worker));
                if catch_unwind(work).is_err() {
                    worker.failed();
                }
            })?;
        Ok(Self {
            owner,
            id,
            started: Instant::now(),
            shared,
        })
    }

    pub fn status(&self) -> DictationStatus {
        let mut state = self.shared.lock();
        if state.status.phase == DictationPhase::Opening && self.started.elapsed() > OPENING {
            // A driver that hangs keeps its thread, but not the person.
            state.wish = Wish::Cancel;
            state.status.phase = DictationPhase::Failed;
            state.status.problem = Some(NO_START.into());
        }
        state.status.clone()
    }

    pub fn active(&self) -> bool {
        self.status().phase.active()
    }

    /// Closes the microphone and hears the rest.
    pub fn finish(&self) {
        let mut state = self.shared.lock();
        if state.wish == Wish::Listen {
            state.wish = Wish::Finish;
        }
    }

    pub fn cancel(&self) {
        let mut state = self.shared.lock();
        state.wish = Wish::Cancel;
        self.shared.changed.notify_all();
    }

    pub fn as_heard(&self) {
        self.shared.lock().as_heard = true;
        self.shared.changed.notify_all();
    }
}

impl Drop for Dictation {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(job: Job, editor: Receiver<Option<Editor>>, shared: &Shared) {
    let (phrases, queue) = mpsc::sync_channel(QUEUE);
    let (listened, words) = std::thread::scope(|scope| {
        let job = &job;
        let hearing = scope.spawn(move || hear(job, shared, queue));
        let listened = listen(job, shared, &phrases);
        drop(phrases);
        let words = hearing
            .join()
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Speech recognition stopped")));
        (listened, words)
    });
    if shared.wish() == Wish::Cancel {
        return;
    }
    // A lost microphone keeps the words that were heard before.
    let problem = listened
        .err()
        .map(str::to_owned)
        .or_else(|| words.as_ref().err().map(|error| format!("{error:#}")));
    let raw = match words {
        Ok(words) => words,
        Err(_) => shared.lock().status.text.clone().unwrap_or_default(),
    };
    let (text, as_heard) = clean(&job, &editor, shared, &raw);
    shared.update(|status| {
        if status.phase.active() {
            status.phase = if problem.is_some() {
                DictationPhase::Failed
            } else {
                DictationPhase::Ready
            };
            status.level = 0;
            status.heard = (!raw.is_empty()).then_some(raw);
            status.text = (!text.is_empty()).then_some(text);
            status.as_heard = as_heard;
            status.problem = problem;
        }
    });
}

/// Keeps the microphone open until the person lets go.
fn listen(job: &Job, shared: &Shared, phrases: &SyncSender<Vec<f32>>) -> Result<(), &'static str> {
    // Two seconds of a device that sends every 10 ms.
    let (send, heard) = mpsc::sync_channel(200);
    let what = Listen::Microphone(job.microphone.clone());
    let opened = job
        .inputs
        .open(&what, send)
        .map_err(super::input::Refusal::dictation)?;
    shared.update(|status| {
        if status.phase == DictationPhase::Opening {
            status.phase = DictationPhase::Listening;
            status.microphone = Some(opened.name.clone());
        }
    });
    // A virtual microphone passes the last words on a little later.
    let virtual_one = ["Togle Microphone", "BlackHole", "CABLE Output"]
        .iter()
        .any(|name| opened.name.contains(name));
    let tail = Duration::from_millis(if virtual_one { 90 } else { 0 });
    let mut stream = Some(opened.stream);
    let mut sound = Sound {
        convert: Convert::new(opened.rate),
        frames: Frames::default(),
        cutter: Cutter::new(false, SHORTEST_MS),
        silent: 0,
        now: 0,
    };
    let started = Instant::now();
    let mut finish_at = None;
    loop {
        match shared.wish() {
            Wish::Cancel => return Ok(()),
            Wish::Finish if finish_at.is_none() => finish_at = Some(Instant::now() + tail),
            Wish::Listen if job.limit.is_some_and(|limit| started.elapsed() >= limit) => {
                shared.lock().wish = Wish::Finish;
            }
            _ => {}
        }
        if finish_at.is_some_and(|at| at <= Instant::now()) {
            // Closes the microphone first, then hears what already came in.
            drop(stream.take());
            shared.update(|status| {
                status.phase = DictationPhase::Hearing;
                status.level = 0;
                status.muted = false;
            });
        }
        let message = if stream.is_some() {
            heard.recv_timeout(Duration::from_millis(30))
        } else {
            heard.try_recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(Heard::Sound(samples)) => sound.take(&samples, shared, phrases)?,
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Heard::Stopped) | Err(RecvTimeoutError::Disconnected) => {
                let closed = stream.take().is_none();
                shared.update(|status| status.phase = DictationPhase::Hearing);
                sound.rest(phrases)?;
                return if closed { Ok(()) } else { Err(LOST) };
            }
        }
    }
}

struct Sound {
    convert: Convert,
    frames: Frames,
    cutter: Cutter,
    /// Samples of digital silence in a row.
    silent: usize,
    now: u64,
}

impl Sound {
    fn take(
        &mut self,
        samples: &[f32],
        shared: &Shared,
        phrases: &SyncSender<Vec<f32>>,
    ) -> Result<(), &'static str> {
        let mut converted = Vec::new();
        self.convert.push(samples, &mut converted);
        self.frames.push(&converted);
        converted.zeroize();
        while let Some(frame) = self.frames.next() {
            self.silent = if frame.iter().all(|sample| *sample == 0.0) {
                self.silent + frame.len()
            } else {
                0
            };
            let level = meter(loudness(&frame));
            let muted = self.silent >= MUTED;
            {
                let status = &mut shared.lock().status;
                if status.phase == DictationPhase::Listening {
                    status.level = level;
                    status.muted = muted;
                }
            }
            self.now += FRAME_MS;
            if let Some(cut) = self.cutter.push(frame, self.now) {
                send(phrases, cut.sound)?;
            }
        }
        Ok(())
    }

    fn rest(&mut self, phrases: &SyncSender<Vec<f32>>) -> Result<(), &'static str> {
        let mut last = self.frames.rest();
        if !last.is_empty() {
            last.resize(super::sound::FRAME, 0.0);
            if let Some(cut) = self.cutter.push(last, self.now + FRAME_MS) {
                send(phrases, cut.sound)?;
            }
        }
        match self.cutter.finish() {
            Some(cut) => send(phrases, cut.sound),
            None => Ok(()),
        }
    }
}

fn send(phrases: &SyncSender<Vec<f32>>, sound: Vec<f32>) -> Result<(), &'static str> {
    if sound.is_empty() {
        return Ok(());
    }
    match phrases.try_send(sound) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(TOO_SLOW),
        // The recognizer failed: its reason is the one that counts.
        Err(TrySendError::Disconnected(_)) => Ok(()),
    }
}

fn hear(job: &Job, shared: &Shared, phrases: Receiver<Vec<f32>>) -> Result<String> {
    let hint = spellings(&job.vocabulary).join(", ");
    let mut words = String::new();
    for mut sound in phrases {
        if shared.wish() == Wish::Cancel {
            break;
        }
        let heard = job.ears.dictation(&sound, &job.language, &hint);
        sound.zeroize();
        let heard = heard?;
        if heard.is_empty() || words.len() + heard.len() >= MAX_TEXT {
            continue;
        }
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(&heard);
        shared.update(|status| status.text = Some(words.clone()));
    }
    Ok(words)
}

pub fn spellings(vocabulary: &Vocabulary) -> Vec<String> {
    vocabulary
        .words
        .iter()
        .map(|entry| entry.word.clone())
        .collect()
}

/// The final text, and why it is not cleaned up.
fn clean(
    job: &Job,
    editor: &Receiver<Option<Editor>>,
    shared: &Shared,
    raw: &str,
) -> (String, Option<String>) {
    if raw.is_empty() {
        return (String::new(), None);
    }
    let mut nonce = [0; 8];
    let _ = getrandom::fill(&mut nonce);
    let prepared = prepare(raw, &job.vocabulary, u64::from_le_bytes(nonce));
    let plain = prepared.restore(&prepared.text);
    if !job.clean_up || prepared.only_snippet {
        return (plain, None);
    }
    if prepared.text.len() > LONGEST_CLEANUP {
        return (plain, Some(TOO_LONG.into()));
    }
    if crate::credentials::contains_secret(&prepared.text) {
        return (plain, Some(PRIVATE.into()));
    }
    shared.update(|status| {
        status.phase = DictationPhase::CleaningUp;
        status.text = Some(plain.clone());
    });
    let until = Instant::now() + CLEANUP;
    let edited = match wait(shared, editor, until) {
        Ok(Some(Some(editor))) => wait(shared, &editor(prepared.text.clone()), until),
        Ok(Some(None)) => return (plain, Some(NOT_SIGNED_IN.into())),
        Ok(None) => Ok(None),
        Err(error) => Err(error),
    };
    let edited = match edited {
        Ok(Some(answer)) => answer,
        // The person did not want to wait for it.
        Ok(None) => return (plain, None),
        Err(error) => Err(error),
    };
    let edited = edited.and_then(|text| {
        let text = text.trim();
        let longest = (prepared.text.chars().count() * 3).max(300);
        anyhow::ensure!(
            !text.is_empty()
                && text.len() <= MAX_TEXT
                && text.chars().count() <= longest
                && !text.starts_with("```"),
            "Cleanup did not return usable text"
        );
        Ok(prepared.restore(text))
    });
    match edited {
        Ok(text) => (text, None),
        Err(error) => (plain, Some(reason(&format!("{error:#}")).into())),
    }
}

/// The next message. None once the person takes the words as they are.
fn wait<T>(shared: &Shared, from: &Receiver<T>, until: Instant) -> Result<Option<T>> {
    loop {
        {
            let state = shared.lock();
            if state.as_heard || state.wish == Wish::Cancel {
                return Ok(None);
            }
        }
        let left = until.saturating_duration_since(Instant::now());
        match from.recv_timeout(left.min(Duration::from_millis(40))) {
            Ok(message) => return Ok(Some(message)),
            Err(RecvTimeoutError::Timeout) if !left.is_zero() => {}
            Err(RecvTimeoutError::Timeout) => anyhow::bail!("The cleanup timed out"),
            Err(RecvTimeoutError::Disconnected) => anyhow::bail!("The cleanup stopped"),
        }
    }
}

/// Why the words went in as heard, from what the connection said.
fn reason(error: &str) -> &'static str {
    let error = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| error.contains(word));
    if has(&["limit", "quota", "429"]) {
        "Typed as heard: your plan is at its limit for now."
    } else if has(&["reach", "internet", "network", "offline"]) {
        "Typed as heard: no internet."
    } else if has(&["timed out", "expired", "in time"]) {
        "Typed as heard: the clean-up took too long."
    } else if has(&["sign in", "signed out", "api key", "account changed"]) {
        "Typed as heard: sign in to your AI plan again in Settings."
    } else {
        "Typed as heard: the clean-up did not answer."
    }
}

#[cfg(test)]
mod tests {
    use super::super::input::{Opened, Refusal, fixture::Tape};
    use super::super::sound::tone;
    use super::super::speech::{Clip, fixture::Counting};
    use super::*;
    use std::sync::atomic::Ordering;
    use togle_session::voice::{Microphone, Snippet, Word};

    fn job(tape: Arc<Tape>) -> Job {
        Job {
            inputs: tape,
            ears: Arc::new(Counting::new()),
            microphone: String::new(),
            language: "en".into(),
            vocabulary: Vocabulary::default(),
            clean_up: false,
            limit: Some(LIMIT),
        }
    }

    fn start(id: u64, job: Job) -> Result<Dictation> {
        Dictation::start(1, id, job, ready(None))
    }

    fn ready(editor: Option<Editor>) -> Receiver<Option<Editor>> {
        let (send, receive) = mpsc::sync_channel(1);
        send.send(editor).unwrap();
        receive
    }

    /// Two phrases with a pause between them.
    fn speech() -> Vec<f32> {
        [
            tone(12, 0.000_5),
            tone(20, 0.05),
            tone(25, 0.000_5),
            tone(20, 0.05),
            tone(5, 0.000_5),
        ]
        .concat()
        .concat()
    }

    fn until(dictation: &Dictation, done: impl Fn(&DictationStatus) -> bool) -> DictationStatus {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let status = dictation.status();
            if done(&status) {
                return status;
            }
            assert!(Instant::now() < end, "still {status:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn phrases_are_heard_while_the_person_still_speaks() -> Result<()> {
        let tape = Arc::new(Tape::says(speech()));
        let dictation = start(7, job(tape.clone()))?;
        // The first phrase is there before the key is released.
        let status = until(&dictation, |status| status.text.is_some());
        assert_eq!(status.phase, DictationPhase::Listening);
        assert_eq!(status.text.as_deref(), Some("one"));
        assert_eq!(status.microphone.as_deref(), Some("Desk microphone"));
        assert_eq!(tape.listening.load(Ordering::SeqCst), 1);
        dictation.finish();
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.phase, DictationPhase::Ready);
        assert_eq!(status.text.as_deref(), Some("one two"));
        assert_eq!((status.as_heard, status.problem), (None, None));
        assert_eq!(tape.listening.load(Ordering::SeqCst), 0);
        Ok(())
    }

    #[test]
    fn cancel_closes_the_microphone_and_keeps_no_words() -> Result<()> {
        let tape = Arc::new(Tape::says(speech()));
        let dictation = start(7, job(tape.clone()))?;
        until(&dictation, |status| status.text.is_some());
        dictation.cancel();
        let end = Instant::now() + Duration::from_secs(5);
        while tape.listening.load(Ordering::SeqCst) != 0 {
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_ne!(dictation.status().phase, DictationPhase::Ready);
        Ok(())
    }

    #[test]
    fn silence_shows_as_muted_and_ends_without_words() -> Result<()> {
        let tape = Arc::new(Tape::says(vec![0.0; 16_000]));
        let dictation = start(7, job(tape))?;
        until(&dictation, |status| status.muted);
        dictation.finish();
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!((status.phase, status.text), (DictationPhase::Ready, None));
        Ok(())
    }

    #[test]
    fn a_lost_microphone_keeps_the_words_before_it() -> Result<()> {
        let tape = Arc::new(Tape::says(speech()));
        let dictation = start(7, job(tape.clone()))?;
        until(&dictation, |status| status.text.is_some());
        let line = tape.lines.lock().unwrap().remove(0).1;
        line.send(Heard::Stopped)?;
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.phase, DictationPhase::Failed);
        assert_eq!(status.text.as_deref(), Some("one two"));
        assert_eq!(status.problem.as_deref(), Some(LOST));

        let blocked = Tape::default();
        let refused = Err(Refusal::Unlisted);
        blocked.microphone.lock().unwrap().push_back(refused);
        let dictation = start(8, job(Arc::new(blocked)))?;
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(
            status.problem.as_deref(),
            Some(Refusal::Unlisted.dictation())
        );
        Ok(())
    }

    /// A microphone that takes its thread along when it closes.
    struct Breaks(Arc<Tape>);

    struct Broken {
        _stream: Box<dyn std::any::Any>,
    }

    impl Drop for Broken {
        fn drop(&mut self) {
            panic!("made up");
        }
    }

    impl Inputs for Breaks {
        fn microphones(&self) -> Vec<Microphone> {
            self.0.microphones()
        }
        fn chosen(&self, what: &Listen) -> Option<String> {
            self.0.chosen(what)
        }
        fn open(&self, what: &Listen, heard: SyncSender<Heard>) -> Result<Opened, Refusal> {
            let Opened { name, rate, stream } = self.0.open(what, heard)?;
            let stream = Box::new(Broken { _stream: stream });
            Ok(Opened { name, rate, stream })
        }
    }

    /// Otherwise the bar says for ever that it listens.
    #[test]
    fn a_dictation_whose_thread_fails_ends_and_keeps_the_words_before_it() -> Result<()> {
        let tape = Arc::new(Tape::says(speech()));
        let listens = Job {
            inputs: Arc::new(Breaks(tape.clone())),
            ..job(tape.clone())
        };
        let dictation = start(7, listens)?;
        until(&dictation, |status| status.text.is_some());
        dictation.finish();
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.phase, DictationPhase::Failed);
        assert_eq!(status.problem.as_deref(), Some(STOPPED));
        assert!(status.text.is_some_and(|text| text.starts_with("one")));
        assert_eq!((status.level, status.muted), (0, false));
        assert_eq!(tape.listening.load(Ordering::SeqCst), 0);

        // It can also fail after the last word.
        let cleans = Job {
            ears: Arc::new(Says("um yes")),
            clean_up: true,
            ..job(phrase())
        };
        let editor: Editor = Box::new(|_| panic!("made up"));
        let dictation = Dictation::start(1, 8, cleans, ready(Some(editor)))?;
        dictation.finish();
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.phase, DictationPhase::Failed);
        assert_eq!(status.text.as_deref(), Some("um yes"));
        Ok(())
    }

    #[test]
    fn a_recording_at_its_limit_ends_like_a_released_key() -> Result<()> {
        let job = Job {
            limit: Some(Duration::from_millis(50)),
            ..job(Arc::new(Tape::says(speech())))
        };
        let dictation = start(7, job)?;
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.text.as_deref(), Some("one two"));
        Ok(())
    }

    struct Says(&'static str);

    impl Ears for Says {
        fn dictation(&self, _: &[f32], _: &str, _: &str) -> Result<String> {
            Ok(self.0.into())
        }
        fn sentence(&self, _: Clip<'_>) -> Result<Option<String>> {
            Ok(None)
        }
        fn live(&self) -> bool {
            false
        }
    }

    fn phrase() -> Arc<Tape> {
        let sound = [tone(12, 0.000_5), tone(20, 0.05)].concat().concat();
        Arc::new(Tape::says(sound))
    }

    fn edited(
        said: &'static str,
        vocabulary: Vocabulary,
        answer: impl Fn(&str) -> Result<String> + Send + 'static,
    ) -> Result<(DictationStatus, Option<String>)> {
        let (seen, sent) = mpsc::channel();
        let editor = ready(Some(Box::new(move |text| {
            let (send, receive) = mpsc::sync_channel(1);
            let _ = send.send(answer(&text));
            let _ = seen.send(text);
            receive
        })));
        let job = Job {
            ears: Arc::new(Says(said)),
            vocabulary,
            clean_up: true,
            ..job(phrase())
        };
        let dictation = Dictation::start(1, 7, job, editor)?;
        dictation.finish();
        let status = until(&dictation, |status| !status.phase.active());
        Ok((status, sent.try_recv().ok()))
    }

    #[test]
    fn cleanup_never_sees_a_saved_text_and_falls_back_to_the_words_as_heard() -> Result<()> {
        let vocabulary = Vocabulary {
            words: vec![Word {
                id: 1,
                word: "Kovač".into(),
                heard_as: "kovac".into(),
            }],
            snippets: vec![Snippet {
                id: 2,
                phrase: "my work email".into(),
                text: "ana@example.test".into(),
            }],
        };
        let said = "um write kovac at my work email";
        let (status, sent) = edited(said, vocabulary.clone(), |text| {
            Ok(text.replace("um write", "Write") + ".")
        })?;
        assert_eq!(
            status.text.as_deref(),
            Some("Write Kovač at ana@example.test.")
        );
        assert_eq!(status.heard.as_deref(), Some(said));
        assert_eq!(status.as_heard, None);
        assert!(!sent.unwrap().contains("example.test"));

        let plain = Some("um write Kovač at ana@example.test");
        for (answer, why) in [("```\ncode\n```", "did not answer"), ("", "did not answer")] {
            let (status, _) = edited(said, vocabulary.clone(), move |_| Ok(answer.into()))?;
            assert_eq!(status.text.as_deref(), plain);
            assert!(status.as_heard.unwrap().contains(why));
        }
        let (status, _) = edited(said, vocabulary.clone(), |_| {
            anyhow::bail!("The AI connection reached its usage limit")
        })?;
        assert_eq!(status.phase, DictationPhase::Ready);
        assert_eq!(status.text.as_deref(), plain);
        assert!(status.as_heard.unwrap().contains("at its limit"));

        // A phrase that stands for a text has nothing to clean up.
        let (status, sent) = edited("My work email.", vocabulary, |_| Ok("changed".into()))?;
        assert_eq!(status.text.as_deref(), Some("ana@example.test"));
        assert_eq!(sent, None);
        Ok(())
    }

    #[test]
    fn the_words_can_be_used_before_the_cleanup_answers() -> Result<()> {
        let (hold, waiting) = mpsc::channel::<()>();
        let slow = ready(Some(Box::new(move |_| {
            let (send, receive) = mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let _ = waiting.recv();
                let _ = send.send(Ok("Yes.".into()));
            });
            receive
        })));
        let um = || Job {
            ears: Arc::new(Says("um yes")),
            clean_up: true,
            ..job(phrase())
        };
        let dictation = Dictation::start(1, 7, um(), slow)?;
        dictation.finish();
        let status = until(&dictation, |s| s.phase == DictationPhase::CleaningUp);
        assert_eq!(status.text.as_deref(), Some("um yes"));
        dictation.as_heard();
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.text.as_deref(), Some("um yes"));
        drop(hold);

        let dictation = start(8, um())?;
        dictation.finish();
        let status = until(&dictation, |status| !status.phase.active());
        assert_eq!(status.text.as_deref(), Some("um yes"));
        assert_eq!(status.as_heard.as_deref(), Some(NOT_SIGNED_IN));
        Ok(())
    }
}
