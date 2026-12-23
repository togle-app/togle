//! A call that is being written down. For each side one thread listens and
//! another one hears what was said. The finished lines wait here until the
//! host takes them into the saved call. Sound is wiped once it was heard.
pub mod lines;
mod listen;
pub mod record;
#[cfg(test)]
mod tests;

use super::input::Inputs;
use super::sound::{Cut, Piece};
use super::speech::{Clip, Ears, Source};
use anyhow::Result;
use record::Recorder;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_session::calls::{CallLine, Speaker, Voice};
use togle_session::voice::{Button, CallButton, CallSide, Caption, SideState, Vocabulary, prepare};
use zeroize::Zeroize;

/// A reading of the call app's button counts for this long.
const FRESH_MS: i64 = 2_500;
/// The last words have this long to be heard.
const LAST_WORDS: Duration = Duration::from_secs(25);
/// Ten minutes of sound may wait for the recognizer.
const BACKLOG: usize = 10 * 60 * super::sound::RATE as usize;
const SAMPLES_PER_MS: usize = super::sound::RATE as usize / 1_000;
const DICTATIONS: usize = 32;

const BEHIND: &str =
    "Togle can't keep up with this call. Some words are missing from the transcript.";

/// The time of the call. It only goes forward, whatever happens to the
/// computer's clock.
#[derive(Clone, Copy)]
pub struct Clock {
    began: Instant,
    at: i64,
}

fn system_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as i64)
}

impl Clock {
    fn start() -> Self {
        Self {
            began: Instant::now(),
            at: system_now(),
        }
    }

    pub fn now(&self) -> i64 {
        self.of(Instant::now())
    }

    fn of(&self, moment: Instant) -> i64 {
        let since = moment.saturating_duration_since(self.began);
        self.at + since.as_millis() as i64
    }

    /// A time that a window read from the computer's clock.
    fn from_system(&self, at: i64) -> i64 {
        at + self.now() - system_now()
    }
}

/// How long a dictation had the microphone. What someone dictates during a
/// call does not belong to the call.
pub struct Span {
    from: Instant,
    to: Mutex<Option<Instant>>,
}

impl Span {
    pub fn begin() -> Arc<Self> {
        Arc::new(Self {
            from: Instant::now(),
            to: Mutex::new(None),
        })
    }

    /// The first end counts.
    pub fn end(&self) {
        let mut to = self.to.lock().unwrap_or_else(|error| error.into_inner());
        to.get_or_insert_with(Instant::now);
    }

    fn covers(&self, clock: &Clock, from: i64, to: i64) -> bool {
        let ended = *self.to.lock().unwrap_or_else(|error| error.into_inner());
        clock.of(self.from) < to && ended.is_none_or(|ended| clock.of(ended) > from)
    }
}

pub struct Setup {
    pub inputs: Arc<dyn Inputs>,
    /// None records without writing anything down.
    pub ears: Option<Arc<dyn Ears>>,
    pub microphone: String,
    pub language: String,
    pub vocabulary: Vocabulary,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wish {
    Listen,
    Closed,
    Over,
}

#[derive(Default)]
struct Side {
    view: CallSide,
    /// By the person, in Togle.
    paused: bool,
    /// Goes up when the person asks to open it again.
    reconnect: u64,
    queue: VecDeque<Cut>,
    /// Nothing more comes into the queue.
    listened: bool,
    /// All of it was heard.
    heard: bool,
}

struct Stop {
    /// When the person left the call.
    left: Option<i64>,
    at: i64,
    by: Instant,
}

#[derive(Default)]
struct State {
    sides: [Side; 2],
    follow: Option<CallButton>,
    captions: Vec<Caption>,
    lines: Vec<CallLine>,
    said: u64,
    notice: Option<String>,
    stop: Option<Stop>,
    /// Nobody waits for the last words.
    dropped: bool,
    dictations: VecDeque<Arc<Span>>,
    recorder: Option<Recorder>,
}

fn index(speaker: Speaker) -> usize {
    match speaker {
        Speaker::Me => 0,
        Speaker::Them => 1,
    }
}

impl State {
    fn side(&mut self, speaker: Speaker) -> &mut Side {
        &mut self.sides[index(speaker)]
    }

    /// The button as it is known now. An old reading says nothing.
    fn button(&self, now: i64) -> Option<Button> {
        let follow = self.follow.as_ref()?;
        Some(if now - follow.read > FRESH_MS {
            Button::Unknown
        } else {
            follow.button
        })
    }

    fn uncaption(&mut self, speaker: Speaker, phrase: Option<u64>) {
        self.captions.retain(|caption| {
            caption.speaker != speaker || phrase.is_some_and(|phrase| phrase != caption.phrase)
        });
    }
}

struct Shared {
    clock: Clock,
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let answer = change(&mut self.lock());
        self.changed.notify_all();
        answer
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, time: Duration) -> MutexGuard<'a, State> {
        let waited = self.changed.wait_timeout(state, time);
        waited.unwrap_or_else(|error| error.into_inner()).0
    }

    fn wish(&self, speaker: Speaker) -> Wish {
        let mut state = self.lock();
        if state.stop.is_some() || state.dropped {
            return Wish::Over;
        }
        let button = state.button(self.clock.now());
        let muted = speaker == Speaker::Me && button.is_some_and(|button| button != Button::Open);
        if state.side(speaker).paused || muted {
            Wish::Closed
        } else {
            Wish::Listen
        }
    }

    /// Hands a piece to the recognizer. A newer piece of the same phrase
    /// takes the place of an older one.
    fn queue(&self, speaker: Speaker, cut: Cut) {
        self.change(|state| {
            let side = state.side(speaker);
            side.queue
                .retain(|old| old.phrase != cut.phrase || old.piece == Piece::Whole);
            let waiting: usize = side.queue.iter().map(|cut| cut.sound.len()).sum();
            if waiting + cut.sound.len() > BACKLOG {
                state.uncaption(speaker, Some(cut.phrase));
                state.notice = Some(BEHIND.into());
            } else {
                side.queue.push_back(cut);
            }
        });
    }

    /// The next piece to hear, or None after the last one.
    fn next(&self, speaker: Speaker) -> Option<Cut> {
        let mut state = self.lock();
        loop {
            if state.dropped {
                return None;
            }
            let side = state.side(speaker);
            if let Some(cut) = side.queue.pop_front() {
                return Some(cut);
            }
            if side.listened {
                return None;
            }
            state = self.wait(state, Duration::from_millis(500));
        }
    }

    /// Whether the call may have this phrase of the microphone. It waits for
    /// a reading of the call app's button from after the phrase.
    fn spoken_into_call(&self, from: i64, to: i64) -> bool {
        let give_up = Instant::now() + Duration::from_millis(FRESH_MS as u64);
        let mut state = self.lock();
        loop {
            if state
                .dictations
                .iter()
                .any(|dictation| dictation.covers(&self.clock, from, to))
            {
                return false;
            }
            let left = state.stop.as_ref().map(|stop| stop.left);
            if let Some(Some(left)) = left
                && to > left
            {
                return false;
            }
            let Some(follow) = &state.follow else {
                return true;
            };
            let open = follow.button == Button::Open && follow.since <= from;
            // After Stop nobody reads the button any more.
            let slack = if left == Some(None) { FRESH_MS } else { 0 };
            if follow.read + slack >= to {
                return open;
            }
            if state.dropped || left.is_some() || Instant::now() >= give_up {
                return false;
            }
            state = self.wait(state, Duration::from_millis(100));
        }
    }

    fn caption(&self, speaker: Speaker, cut: &Cut, text: String) {
        self.change(|state| {
            let known = state
                .captions
                .iter_mut()
                .find(|caption| caption.speaker == speaker && caption.phrase == cut.phrase);
            match known {
                Some(caption) if !text.is_empty() => caption.text = text,
                Some(_) => {}
                None if text.is_empty() => {}
                None => state.captions.push(Caption {
                    phrase: cut.phrase,
                    speaker,
                    text,
                    at: cut.at as i64,
                    voice: None,
                }),
            }
        });
    }

    /// The caption goes in the moment its line comes.
    fn line(&self, speaker: Speaker, cut: &Cut, text: String, end: i64) {
        self.change(|state| {
            state.uncaption(speaker, Some(cut.phrase));
            if text.is_empty() {
                return;
            }
            state.said += 1;
            let id = state.said;
            state.lines.push(CallLine {
                id,
                speaker,
                text,
                at: cut.at as i64,
                end,
                voice: (speaker == Speaker::Me).then(|| Voice {
                    id: "me".into(),
                    name: None,
                    named_by: None,
                    person: None,
                }),
            });
        });
    }
}

/// Hears what one side says, one phrase after the other.
fn hear(shared: &Shared, setup: &Setup, speaker: Speaker) {
    let words = super::dictation::spellings(&setup.vocabulary).join(", ");
    // Snippets are for dictation. In a call the same words are just said.
    let spelling = Vocabulary {
        snippets: Vec::new(),
        ..setup.vocabulary.clone()
    };
    let source = match speaker {
        Speaker::Me => Source::Me,
        Speaker::Them => Source::Them,
    };
    while let Some(mut cut) = shared.next(speaker) {
        let whole = cut.piece == Piece::Whole;
        if whole && speaker == Speaker::Them {
            // What the computer played after the call is not part of it.
            let left = shared.lock().stop.as_ref().and_then(|stop| stop.left);
            if let Some(left) = left {
                let samples = (left - cut.at as i64).max(0) as usize * SAMPLES_PER_MS;
                cut.sound.truncate(samples);
            }
        }
        let end = cut.at as i64 + (cut.sound.len() / SAMPLES_PER_MS) as i64;
        let kept = !cut.sound.is_empty()
            && (!whole || speaker == Speaker::Them || shared.spoken_into_call(cut.at as i64, end));
        let heard = match &setup.ears {
            Some(ears) if kept => ears.sentence(Clip {
                source,
                sound: &cut.sound,
                language: &setup.language,
                words: &words,
                partial: !whole,
            }),
            _ => Ok(None),
        };
        cut.sound.zeroize();
        match heard {
            Ok(text) => {
                let text = prepare(&text.unwrap_or_default(), &spelling, 0).text;
                if whole {
                    shared.line(speaker, &cut, text, end);
                } else {
                    shared.caption(speaker, &cut, text);
                }
            }
            // The next piece of the phrase may work.
            Err(_) if !whole => {}
            Err(error) => shared.change(|state| {
                state.uncaption(speaker, Some(cut.phrase));
                state.notice = Some(format!("{error:#}"));
            }),
        }
    }
    shared.change(|state| {
        state.uncaption(speaker, None);
        state.side(speaker).heard = true;
    });
}

/// What a window sees of the call.
pub struct View {
    pub me: CallSide,
    pub them: CallSide,
    pub follow: Option<CallButton>,
    pub captions: Vec<Caption>,
    pub recording: Option<i64>,
    pub ending: bool,
    pub notice: Option<String>,
}

pub struct LiveCall {
    pub owner: u64,
    /// The number of the saved call.
    pub id: u64,
    pub meeting: Option<u64>,
    pub started_at: i64,
    shared: Arc<Shared>,
}

impl LiveCall {
    pub fn start(
        owner: u64,
        id: u64,
        meeting: Option<u64>,
        follow: Option<CallButton>,
        setup: Setup,
    ) -> Result<Self> {
        let clock = Clock::start();
        let call = Self {
            owner,
            id,
            meeting,
            started_at: clock.now(),
            shared: Arc::new(Shared {
                clock,
                state: Mutex::default(),
                changed: Condvar::new(),
            }),
        };
        call.follow(follow);
        let setup = Arc::new(setup);
        for (speaker, listens, hears) in [
            (Speaker::Me, "togle-call-microphone", "togle-call-me"),
            (Speaker::Them, "togle-call-speakers", "togle-call-them"),
        ] {
            let (shared, own) = (call.shared.clone(), setup.clone());
            std::thread::Builder::new()
                .name(listens.into())
                .spawn(move || {
                    listen::run(&shared, &own, speaker);
                    shared.change(|state| state.side(speaker).listened = true);
                })?;
            let (shared, own) = (call.shared.clone(), setup.clone());
            std::thread::Builder::new()
                .name(hears.into())
                .spawn(move || hear(&shared, &own, speaker))?;
        }
        Ok(call)
    }

    pub fn now(&self) -> i64 {
        self.shared.clock.now()
    }

    pub fn clock(&self) -> Clock {
        self.shared.clock
    }

    pub fn pause(&self, side: Speaker, paused: bool) {
        self.shared.change(|state| state.side(side).paused = paused);
    }

    pub fn follow(&self, button: Option<CallButton>) {
        let clock = &self.shared.clock;
        let button = button.map(|button| CallButton {
            since: clock.from_system(button.since),
            read: clock.from_system(button.read),
            ..button
        });
        self.shared.change(|state| state.follow = button);
    }

    pub fn reconnect(&self) {
        self.shared.change(|state| {
            for side in &mut state.sides {
                if side.view.state == SideState::Unavailable {
                    side.view.state = SideState::Connecting;
                    side.reconnect += 1;
                }
            }
            state.notice = None;
        });
    }

    /// Closes both sides and hears the last words.
    pub fn stop(&self, left: Option<i64>) {
        let now = self.now();
        let left = left.map(|at| self.shared.clock.from_system(at).min(now));
        self.shared.change(|state| {
            if state.stop.is_none() {
                state.stop = Some(Stop {
                    left,
                    at: left.unwrap_or(now),
                    by: Instant::now() + LAST_WORDS,
                });
            }
            state.recorder = None;
        });
    }

    /// A dictation has the microphone.
    pub fn dictated(&self, span: Arc<Span>) {
        self.shared.change(|state| {
            state.dictations.push_back(span);
            if state.dictations.len() > DICTATIONS {
                state.dictations.pop_front();
            }
        });
    }

    /// Starts to keep the sound, or stops it.
    pub fn record(&self, recorder: Option<Recorder>) {
        self.shared.change(|state| state.recorder = recorder);
    }

    pub fn recording(&self) -> bool {
        self.shared.lock().recorder.is_some()
    }

    pub fn tell(&self, notice: String) {
        self.shared.change(|state| state.notice = Some(notice));
    }

    /// The lines that were finished since the last look.
    pub fn take(&self) -> Vec<CallLine> {
        std::mem::take(&mut self.shared.lock().lines)
    }

    /// When the call ended, once its last words were heard.
    pub fn over(&self) -> Option<i64> {
        let mut state = self.shared.lock();
        let stop = state.stop.as_ref()?;
        let (at, late) = (stop.at, Instant::now() >= stop.by);
        if late {
            state.notice = Some("Some of the last words could not be heard in time.".into());
        }
        (late || state.sides.iter().all(|side| side.heard)).then_some(at)
    }

    pub fn view(&self) -> View {
        let now = self.now();
        let state = self.shared.lock();
        let button = state.button(now);
        let [me, them] = &state.sides;
        View {
            me: me.view.clone(),
            them: them.view.clone(),
            follow: state.follow.clone().map(|follow| CallButton {
                button: button.unwrap_or(follow.button),
                ..follow
            }),
            captions: state.captions.clone(),
            recording: state.recorder.as_ref().map(|recorder| recorder.since),
            ending: state.stop.is_some(),
            notice: state.notice.clone(),
        }
    }
}

impl Drop for LiveCall {
    fn drop(&mut self) {
        self.shared.change(|state| {
            state.dropped = true;
            state.recorder = None;
        });
    }
}
