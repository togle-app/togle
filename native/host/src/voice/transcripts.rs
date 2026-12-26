//! Transcripts that this computer writes after a meeting. One thread works
//! through the recordings that wait. It gives way to a recording and to
//! dictation, and nothing of it reaches the network.
//!
//! A small file beside each recording says that it waits. The host goes on
//! with those after a restart, and the transcript itself ends the wait, so
//! no recording is written down twice.
use super::offline;
use super::shelf::{Entry, GAP, whole};
use super::speech::{Clip, Ears, Engine, Install};
use super::store::{Key, Scope};
use super::{Voice, audio_path, transcript_path};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use togle_session::transcripts::{LocalTranscripts, TranscriptCommand, WritingStep};
use togle_session::voice::SpeechSetup;

/// The models leave the memory when something else goes first for this long.
const KEEP: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// After each phrase the engine rests as long as it worked, at most this.
const REST: Duration = Duration::from_secs(1);
/// Below a recording that still waits for a part of its words.
const OPEN: &str = "[The rest of this recording has no transcript yet.]";
/// Samples for each millisecond that the recognizers get.
const SAMPLES: usize = super::speech::RATE / 1_000;

/// One file of a recording that waits or is being written down.
#[derive(Clone)]
struct Job {
    meeting: u64,
    clip: u64,
    /// How long it is, in milliseconds.
    length: u64,
    folder: PathBuf,
    key: Key,
    language: String,
    /// Names and terms of the person here.
    words: String,
}

/// What the file beside a recording says.
#[derive(Default, Serialize, Deserialize)]
struct Mark {
    /// Why it did not work the last time. Nobody tries again by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}

#[derive(Default)]
struct State {
    line: VecDeque<Job>,
    now: Option<Now>,
    /// Milliseconds written down for a meeting since it got in line.
    done: BTreeMap<u64, u64>,
    failed: BTreeMap<u64, String>,
    /// Files that nobody can read, with what went wrong. They get their place
    /// in the transcript when the rest of the recording is written down.
    damaged: Vec<(Job, String)>,
    /// The engine failed, and not the recording that it got.
    broken: bool,
    /// A recording or dictation goes first.
    held: bool,
    /// The thread is there.
    runs: bool,
    closing: bool,
}

/// The file that is being written down.
struct Now {
    meeting: u64,
    clip: u64,
    folder: PathBuf,
    length: u64,
    heard: u64,
    end: Option<End>,
}

/// Why a recording ends before its transcript is there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Stopped,
    /// It starts again when nothing goes first any more.
    Later,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// The line of recordings, and the download that it can wait for.
#[derive(Default)]
pub struct Transcripts {
    shared: Arc<Shared>,
    /// The marks of the last run were read.
    known: bool,
    download: Option<Install>,
    problem: Option<String>,
    #[cfg(test)]
    pub engine: Option<Arc<dyn Engine>>,
}

impl Drop for Transcripts {
    fn drop(&mut self) {
        self.shared.lock().closing = true;
        self.shared.changed.notify_all();
    }
}

impl Transcripts {
    /// Whether this recording waits or is being written down.
    pub fn has(&self, meeting: u64, recording: u64) -> bool {
        self.shared.lock().has(meeting, Some(recording))
    }

    /// An account writes this one down instead. False when this computer
    /// already began with it.
    pub fn leave(&self, folder: &Path, meeting: u64, recording: u64) -> bool {
        let mut state = self.shared.lock();
        let is = |of: u64, one: u64| (of, whole(one)) == (meeting, recording);
        let now = state.now.as_ref();
        if now.is_some_and(|now| now.end != Some(End::Stopped) && is(now.meeting, now.clip)) {
            return false;
        }
        state.drop_jobs(|job| is(job.meeting, job.clip));
        unmark(folder, recording);
        true
    }

    /// Whether the thread needs this recording now.
    pub fn works_on(&self, meeting: u64, recording: Option<u64>) -> bool {
        let state = self.shared.lock();
        state.runs && state.has(meeting, recording)
    }

    /// The recording goes away.
    pub fn forget(&self, folder: &Path, meeting: u64, recording: u64) {
        let mut state = self.shared.lock();
        state.drop_jobs(|job| (job.meeting, whole(job.clip)) == (meeting, recording));
        unmark(folder, recording);
    }

    fn step(&self, meeting: u64) -> Option<WritingStep> {
        let state = self.shared.lock();
        let waits = state.line.iter().filter(|job| job.meeting == meeting);
        let waits: u64 = waits.map(|job| job.length).sum();
        let now = state.now.as_ref();
        let now = now.filter(|now| now.meeting == meeting && now.end != Some(End::Stopped));
        if now.is_none() && waits == 0 {
            return state.failed.get(&meeting).cloned().map(WritingStep::Failed);
        }
        let done = state.done.get(&meeting).copied().unwrap_or_default();
        let (heard, length) = now.map_or((0, 0), |now| (now.heard, now.length));
        // Between two recordings of the same meeting nothing else happens.
        if state.held || now.is_none() && done == 0 {
            return Some(WritingStep::Waiting);
        }
        let all = (done + length + waits).max(1);
        let part = (done + heard.min(length)) * 100 / all;
        Some(WritingStep::Working(part.min(99) as u8))
    }

    fn stop(&self, meeting: u64) {
        let mut state = self.shared.lock();
        for (folder, recording) in state.marked(|job| job.meeting == meeting) {
            unmark(&folder, recording);
        }
        state.drop_jobs(|job| job.meeting == meeting);
        state.done.remove(&meeting);
        if let Some(now) = state.now.as_mut().filter(|now| now.meeting == meeting) {
            unmark(&now.folder, whole(now.clip));
            now.end = Some(End::Stopped);
        }
        self.shared.changed.notify_all();
    }

    /// Starts the thread when something waits and it isn't there.
    fn run(&self, held: bool, engine: impl FnOnce() -> Option<Arc<dyn Engine>>) {
        let mut state = self.shared.lock();
        if state.held != held {
            state.held = held;
            self.shared.changed.notify_all();
        }
        if state.runs || held || state.line.is_empty() {
            return;
        }
        let Some(engine) = engine() else { return };
        let shared = self.shared.clone();
        let started = std::thread::Builder::new()
            .name("togle-meeting-transcripts".into())
            .spawn(move || shared.work(engine.as_ref()));
        state.runs = started.is_ok();
    }
}

impl State {
    fn has(&self, meeting: u64, recording: Option<u64>) -> bool {
        let is = |of: u64, one: u64| {
            of == meeting && recording.is_none_or(|recording| recording == whole(one))
        };
        self.line.iter().any(|job| is(job.meeting, job.clip))
            || self
                .now
                .as_ref()
                .is_some_and(|now| now.end != Some(End::Stopped) && is(now.meeting, now.clip))
    }

    fn drop_jobs(&mut self, goes: impl Fn(&Job) -> bool) {
        self.line.retain(|job| !goes(job));
        self.damaged.retain(|(job, _)| !goes(job));
    }

    /// The recordings of these jobs. Each has one mark for all of its files.
    fn marked(&self, is: impl Fn(&Job) -> bool) -> BTreeSet<(PathBuf, u64)> {
        let jobs = self.line.iter();
        let jobs = jobs.chain(self.damaged.iter().map(|(job, _)| job));
        jobs.filter(|job| is(job))
            .map(|job| (job.folder.clone(), whole(job.clip)))
            .collect()
    }

    /// Another file of a recording is done. After the last one, the parts
    /// that nobody can read get their place in the transcript.
    fn close(&mut self, job: &Job) {
        let own = |one: &Job| (one.meeting, whole(one.clip)) == (job.meeting, whole(job.clip));
        if !self.line.iter().any(own) {
            let (damaged, rest) = std::mem::take(&mut self.damaged)
                .into_iter()
                .partition::<Vec<_>, _>(|(one, _)| own(one));
            self.damaged = rest;
            let mut problem = None;
            if let Some((_, why)) = damaged.first() {
                // When nobody can read any of it, that is a failure. It can
                // have another reason than the files.
                problem = (!written(job)).then(|| why.clone());
            }
            if problem.is_none() {
                for (one, _) in &damaged {
                    if let Err(error) = save(one, GAP) {
                        problem = Some(error.to_string());
                    }
                }
            }
            match problem {
                None => unmark(&job.folder, whole(job.clip)),
                Some(why) => {
                    let failed = Some(why.clone());
                    let _ = mark(&job.folder, whole(job.clip), &Mark { failed });
                    self.failed.insert(job.meeting, why);
                }
            }
        }
        if self.line.iter().any(|one| one.meeting == job.meeting) {
            *self.done.entry(job.meeting).or_default() += job.length;
        } else {
            self.done.remove(&job.meeting);
        }
    }
}

/// Whether a file of this recording has a transcript.
fn written(job: &Job) -> bool {
    let files = fs::read_dir(&job.folder).into_iter().flatten().flatten();
    let clips = files.filter_map(|file| {
        let name = file.file_name();
        name.to_str()?.strip_suffix(".tmt")?.parse::<u64>().ok()
    });
    clips.map(whole).any(|one| one == whole(job.clip))
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, most: Duration) -> MutexGuard<'a, State> {
        let waited = self.changed.wait_timeout(state, most);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    fn work(&self, engine: &dyn Engine) {
        let mut ears: Option<Arc<dyn Ears>> = None;
        while let Some(job) = self.next(&mut ears) {
            let text = match &ears {
                Some(ears) => Ok(ears.clone()),
                None => engine.open(),
            }
            .and_then(|opened| {
                ears = Some(opened.clone());
                self.write(&job, opened)
            });
            // Without an engine nothing else of this meeting works either.
            // A damaged recording says nothing about the others.
            let all = ears.is_none() || self.lock().broken;
            self.settle(job, text, all, &mut ears);
        }
    }

    /// The next recording. None ends the thread, and with it the engine.
    fn next(&self, ears: &mut Option<Arc<dyn Ears>>) -> Option<Job> {
        let mut state = self.lock();
        let mut since = Instant::now();
        loop {
            if state.closing {
                return None;
            }
            if state.held {
                // Without the models it only waits for the end of the meeting.
                let left = KEEP.saturating_sub(since.elapsed());
                state = self.wait(state, if ears.is_some() { left } else { KEEP });
                if since.elapsed() >= KEEP {
                    *ears = None;
                }
                continue;
            }
            since = Instant::now();
            let Some(job) = state.line.pop_front() else {
                state.runs = false;
                return None;
            };
            // Another window may have had it written down meanwhile.
            if transcript_path(&job.folder, job.clip).exists() {
                state.close(&job);
                continue;
            }
            state.broken = false;
            state.now = Some(Now {
                meeting: job.meeting,
                clip: job.clip,
                folder: job.folder.clone(),
                length: job.length,
                heard: 0,
                end: None,
            });
            return Some(job);
        }
    }

    fn write(&self, job: &Job, ears: Arc<dyn Ears>) -> Result<String> {
        let scope = Scope {
            meeting: job.meeting,
            clip: job.clip,
            rate: 0,
        };
        let path = audio_path(&job.folder, job.clip);
        let patient = Patient {
            ears,
            shared: self,
            words: &job.words,
        };
        offline::transcribe(&path, scope, &job.key, &patient, &job.language)
    }

    fn settle(&self, job: Job, text: Result<String>, all: bool, ears: &mut Option<Arc<dyn Ears>>) {
        let end = self.lock().now.as_ref().and_then(|now| now.end);
        let saved = match end {
            Some(End::Stopped) => Ok(()),
            Some(End::Later) => {
                *ears = None;
                Ok(())
            }
            None => text.and_then(|text| save(&job, &text)),
        };
        let mut state = self.lock();
        state.now = None;
        match (end, saved) {
            (Some(End::Later), _) if !state.closing => state.line.push_front(job),
            (Some(End::Later), _) => {}
            (Some(End::Stopped), _) => {}
            (None, Ok(())) => state.close(&job),
            (None, Err(error)) if !all => {
                state.damaged.push((job.clone(), error.to_string()));
                state.close(&job);
            }
            (None, Err(error)) => {
                // The next meeting starts with a new engine.
                *ears = None;
                let reason = error.to_string();
                let own = |one: &Job| one.meeting == job.meeting;
                let mut marked = state.marked(own);
                marked.insert((job.folder.clone(), whole(job.clip)));
                for (folder, recording) in marked {
                    let failed = Some(reason.clone());
                    let _ = mark(&folder, recording, &Mark { failed });
                }
                state.drop_jobs(own);
                state.done.remove(&job.meeting);
                state.failed.insert(job.meeting, reason);
            }
        }
    }

    /// Waits until nothing goes first. An error ends this recording for now.
    fn turn(&self) -> Result<()> {
        let mut state = self.lock();
        let since = Instant::now();
        loop {
            let closing = state.closing;
            let held = state.held;
            let now = state.now.as_mut().context("The transcript was stopped")?;
            if closing || held && since.elapsed() >= KEEP {
                now.end.get_or_insert(End::Later);
            }
            ensure!(now.end.is_none(), "The transcript was stopped");
            if !held {
                return Ok(());
            }
            // A wait may end a moment early. The next one takes only the rest.
            state = self.wait(state, KEEP.saturating_sub(since.elapsed()));
        }
    }

    fn heard(&self, samples: usize, took: Duration) {
        let mut state = self.lock();
        if let Some(now) = &mut state.now {
            now.heard += (samples / SAMPLES) as u64;
        }
        let until = Instant::now() + took.min(REST);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let ends = state.now.as_ref().is_none_or(|now| now.end.is_some());
            if left.is_zero() || ends || state.closing {
                return;
            }
            state = self.wait(state, left);
        }
    }
}

/// Hears a recording phrase by phrase and gives way before each of them.
struct Patient<'a> {
    ears: Arc<dyn Ears>,
    shared: &'a Shared,
    words: &'a str,
}

impl Ears for Patient<'_> {
    fn dictation(&self, _: &[f32], _: &str, _: &str) -> Result<String> {
        Err(anyhow!("Dictation has recognizers of its own"))
    }

    fn sentence(&self, clip: Clip<'_>) -> Result<Option<String>> {
        self.shared.turn()?;
        let began = Instant::now();
        let samples = clip.sound.len();
        let words = self.words;
        let said = self.ears.sentence(Clip { words, ..clip });
        self.shared.lock().broken = !matches!(said, Ok(Some(_)));
        self.shared.heard(samples, began.elapsed());
        said
    }

    fn live(&self) -> bool {
        false
    }
}

fn save(job: &Job, text: &str) -> Result<()> {
    save_words(&job.folder, &job.key, job.meeting, job.clip, text)
}

/// Keeps what was said in one file. The first one who does it wins.
pub(super) fn save_words(
    folder: &Path,
    key: &Key,
    meeting: u64,
    clip: u64,
    text: &str,
) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    let scope = Scope {
        meeting,
        clip,
        rate: 0,
    };
    key.seal(&mut file, scope, 0, text.as_bytes())?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(transcript_path(folder, clip)) {
        Err(error) if error.error.kind() != ErrorKind::AlreadyExists => Err(error.error.into()),
        _ => Ok(()),
    }
}

fn mark_path(folder: &Path, recording: u64) -> PathBuf {
    folder.join(format!("{recording}.tmw"))
}

/// Nothing is lost with a mark that a crash took along: the page then offers
/// the transcript again.
fn mark(folder: &Path, recording: u64, mark: &Mark) -> Result<()> {
    Ok(fs::write(
        mark_path(folder, recording),
        serde_json::to_vec(mark)?,
    )?)
}

fn unmark(folder: &Path, recording: u64) {
    let _ = fs::remove_file(mark_path(folder, recording));
}

impl Voice {
    /// Goes on with what waits, also when no window asks.
    pub fn advance(&mut self) {
        self.tick();
    }

    fn engine(&self) -> Arc<dyn Engine> {
        #[cfg(test)]
        if let Some(engine) = &self.transcripts.engine {
            return engine.clone();
        }
        Arc::new(self.speech.files())
    }

    fn language(&mut self) -> String {
        self.keep.settings().language_code()
    }

    /// A recording of this meeting just ended. Without a key for OpenAI
    /// nobody has to choose who writes it down.
    pub(super) fn recorded(&mut self, meeting: u64) {
        if matches!(crate::geni::api::load(&self.root), Ok(None)) {
            // Without speech recognition the page offers to get it.
            let _ = self.write_here(meeting, None);
        }
    }

    pub(super) fn follow_transcripts(&mut self) {
        if !self.transcripts.known {
            self.transcripts.known = true;
            self.resume_transcripts();
        }
        let download = self.transcripts.download.as_ref();
        if let Some(result) = download.and_then(Install::finished) {
            self.transcripts.download = None;
            self.transcripts.problem = result.err().map(|error| format!("{error:#}"));
        }
        let held = self.recording.is_some() || self.live.is_some() || self.dictating();
        let (engine, language) = (self.engine(), self.language());
        self.transcripts
            .run(held, || engine.lacks(&language).is_none().then_some(engine));
    }

    /// What waited when the host ended.
    fn resume_transcripts(&mut self) {
        let Ok(folders) = fs::read_dir(self.root.join("meeting-audio")) else {
            return;
        };
        for folder in folders.flatten() {
            let name = folder.file_name();
            let Some(meeting) = name.to_str().and_then(|name| name.parse().ok()) else {
                continue;
            };
            let folder = folder.path();
            let marked = |entry: fs::DirEntry| {
                let name = entry.file_name();
                name.to_str()?.strip_suffix(".tmw")?.parse::<u64>().ok()
            };
            let marks = fs::read_dir(&folder).into_iter().flatten().flatten();
            let mut marks: Vec<_> = marks.filter_map(marked).collect();
            if marks.is_empty() {
                continue;
            }
            marks.sort_unstable();
            let Ok(entries) = self.shelf(meeting) else {
                continue;
            };
            let mut waits = Vec::new();
            for recording in marks {
                let Ok(text) = fs::read(mark_path(&folder, recording)) else {
                    continue;
                };
                let entry = Self::entry(&entries, recording);
                if entry.is_none_or(|entry| entry.open().next().is_none()) {
                    unmark(&folder, recording);
                    continue;
                }
                match serde_json::from_slice::<Mark>(&text).unwrap_or_default() {
                    Mark { failed: Some(why) } => {
                        self.transcripts.shared.lock().failed.insert(meeting, why);
                    }
                    Mark { failed: None } => waits.push(recording),
                }
            }
            if !waits.is_empty() {
                let _ = self.line_up(meeting, &waits);
            }
        }
    }

    /// Writes down one recording, or all of a meeting that have no words yet.
    pub(super) fn write_here(&mut self, meeting: u64, recording: Option<u64>) -> Result<()> {
        let language = self.language();
        ensure!(self.engine().lacks(&language).is_none(), offline::MISSING);
        self.want(meeting, recording)?;
        self.follow_transcripts();
        Ok(())
    }

    /// A recording that someone can still write down, with the reason when
    /// nobody can.
    pub(super) fn writable<'a>(
        &self,
        entries: &'a [Entry],
        meeting: u64,
        recording: u64,
    ) -> Result<&'a Entry> {
        let running = self.recording.as_ref();
        let running = running.filter(|row| (row.meeting, row.id()) == (meeting, recording));
        let live = self.live.as_ref();
        let live = live.filter(|row| (row.meeting, row.clip) == (meeting, recording));
        ensure!(
            running.is_none() && live.is_none(),
            "Stop the recording before transcribing"
        );
        let entry = Self::entry(entries, recording).context("Recording is unavailable")?;
        ensure!(
            entry.open().next().is_some() || !entry.has_words(),
            "The recording already has a transcript"
        );
        ensure!(
            entry.open().next().is_some(),
            "Record at least one second of audio"
        );
        Ok(entry)
    }

    /// Puts recordings in line. They can wait there for a download.
    fn want(&mut self, meeting: u64, recording: Option<u64>) -> Result<()> {
        let entries = self.shelf(meeting)?;
        let online = self.transcription.as_ref();
        let online = online.filter(|row| row.meeting == meeting);
        let online = online.map(|row| row.recording);
        if let Some(recording) = recording {
            ensure!(
                online != Some(recording),
                "Geni is transcribing a recording"
            );
            self.writable(&entries, meeting, recording)?;
        }
        let open: Vec<_> = entries
            .iter()
            .filter(|entry| recording.is_none_or(|one| one == entry.id))
            .filter(|entry| online != Some(entry.id))
            .filter(|entry| self.writable(&entries, meeting, entry.id).is_ok())
            .map(|entry| entry.id)
            .collect();
        ensure!(!open.is_empty(), "There is no recording to transcribe");
        self.line_up(meeting, &open)
    }

    fn line_up(&mut self, meeting: u64, recordings: &[u64]) -> Result<()> {
        let entries = self.shelf(meeting)?;
        let folder = self.directory(meeting);
        let key = self.key(false)?;
        let language = self.language();
        // Unreadable words must not keep a transcript away.
        let words = self.keep.words(|_| Ok(key.clone())).unwrap_or_default();
        let words = super::dictation::spellings(&words).join(", ");
        let mut jobs = Vec::new();
        for entry in entries.iter().filter(|one| recordings.contains(&one.id)) {
            if self.transcripts.has(meeting, entry.id) {
                continue;
            }
            mark(&folder, entry.id, &Mark::default())?;
            jobs.extend(entry.open().map(|part| Job {
                meeting,
                clip: part.clip,
                length: part.length.unwrap_or_default(),
                folder: folder.clone(),
                key: key.clone(),
                language: language.clone(),
                words: words.clone(),
            }));
        }
        let mut state = self.transcripts.shared.lock();
        state.failed.remove(&meeting);
        state.line.extend(jobs);
        Ok(())
    }

    /// What someone wants for the recordings of a meeting.
    pub fn meeting_transcripts(&mut self, meeting: u64, command: TranscriptCommand) -> Result<()> {
        self.tick();
        match command {
            TranscriptCommand::Write => self.write_here(meeting, None),
            TranscriptCommand::Stop => {
                self.transcripts.stop(meeting);
                let online = self.transcription.as_ref();
                if let Some(online) = online.filter(|row| row.meeting == meeting) {
                    online.stop();
                }
                self.install_speech(false)
            }
            TranscriptCommand::Download => {
                // Its recordings may be gone. The download still helps.
                let _ = self.want(meeting, None);
                self.install_speech(true)
            }
        }
    }

    /// Gets the speech recognition of this computer, or stops getting it.
    pub(super) fn install_speech(&mut self, get: bool) -> Result<()> {
        if get && self.transcripts.download.is_some() {
            return Ok(());
        }
        self.transcripts.download = None;
        self.transcripts.problem = None;
        if get {
            let language = self.language();
            let install = self.engine().install(&language)?;
            self.transcripts.download = Some(install);
        }
        Ok(())
    }

    pub(super) fn speech_setup(&self) -> SpeechSetup {
        let download = self.transcripts.download.as_ref();
        SpeechSetup {
            download: download.map(Install::progress),
            problem: self.transcripts.problem.clone(),
        }
    }

    pub(super) fn local_transcripts(&mut self, meeting: u64) -> LocalTranscripts {
        let language = self.language();
        let lacks = self.engine().lacks(&language);
        let SpeechSetup { download, problem } = self.speech_setup();
        LocalTranscripts {
            download,
            problem,
            step: self.transcripts.step(meeting).filter(|_| lacks.is_none()),
            lacks,
        }
    }

    /// What was said in every recording after `after`, in their order.
    pub fn said_after(&mut self, meeting: u64, after: u64) -> Result<String> {
        let entries = self.shelf(meeting)?;
        let folder = self.directory(meeting);
        let mut said = Vec::new();
        let spoken = |entry: &&Entry| entry.id > after && entry.has_words();
        for entry in entries.iter().filter(spoken) {
            let text = entry.text(&folder, meeting, &self.key(false)?);
            if text.trim().is_empty() {
                continue;
            }
            said.push(text);
            if entry.open().next().is_some() {
                said.push(OPEN.into());
            }
        }
        Ok(said.join("\n"))
    }
}

#[cfg(test)]
pub(super) mod tests;
