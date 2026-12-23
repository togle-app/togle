//! One recognizer: a queue in front of a worker process that is started when
//! it is needed, replaced when it breaks, and given up after repeated failures.
use super::library::{Hint, Said};
use super::worker::Talk;
use anyhow::{Result, anyhow};
use std::collections::VecDeque;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// More failures than this within the window is a loop.
const WINDOW: Duration = Duration::from_secs(5 * 60);

/// Whose sound a clip is. A newer live caption replaces an older one of the
/// same person that still waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Dictation,
    Me,
    Them,
}

#[derive(Debug, Clone)]
pub struct Ask {
    pub source: Source,
    pub language: String,
    pub words: String,
    /// A live caption of a sentence that is still being said.
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Asleep,
    Loading,
    Ready,
    Failed(String),
}

pub trait Recognize: Send + Sync {
    fn state(&self) -> State;
    /// Load the model before the first clip.
    fn warm(&self);
    /// Waits for the answer. None when a newer caption replaced this one.
    fn hear(&self, sound: &[f32], ask: &Ask) -> Result<Option<Said>>;
}

type Outcome = Option<Result<Said>>;
type Open = Box<dyn Fn() -> Result<Box<dyn Talk>> + Send + Sync>;

struct Job {
    sound: Vec<f32>,
    ask: Ask,
    answer: SyncSender<Outcome>,
    retried: bool,
}

struct Line {
    jobs: VecDeque<Job>,
    state: State,
    wanted: bool,
    closing: bool,
}

pub struct Limits {
    /// A clip that takes longer has hung.
    pub answer: Duration,
    pub restarts: usize,
    /// Wait this long before the next start, times the number of failures.
    pub pause: Duration,
    /// Hear a finished sentence again after a crash.
    pub retry: bool,
}

struct Shared {
    line: Mutex<Line>,
    wake: Condvar,
    open: Open,
    limits: Limits,
}

pub struct Recognizer(Arc<Shared>);

impl Recognizer {
    pub fn new(
        name: &str,
        limits: Limits,
        open: impl Fn() -> Result<Box<dyn Talk>> + Send + Sync + 'static,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            line: Mutex::new(Line {
                jobs: VecDeque::new(),
                state: State::Asleep,
                wanted: false,
                closing: false,
            }),
            wake: Condvar::new(),
            open: Box::new(open),
            limits,
        });
        let worker = shared.clone();
        std::thread::Builder::new()
            .name(format!("togle-{name}"))
            .spawn(move || worker.run())?;
        Ok(Self(shared))
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        self.0.lock().closing = true;
        self.0.wake.notify_all();
    }
}

impl Recognize for Recognizer {
    fn state(&self) -> State {
        self.0.lock().state.clone()
    }

    fn warm(&self) {
        let mut line = self.0.lock();
        if line.state == State::Asleep {
            line.wanted = true;
            line.state = State::Loading;
            self.0.wake.notify_all();
        }
    }

    fn hear(&self, sound: &[f32], ask: &Ask) -> Result<Option<Said>> {
        let (answer, outcome) = mpsc::sync_channel(1);
        {
            let mut line = self.0.lock();
            if let State::Failed(reason) = &line.state {
                return Err(anyhow!(reason.clone()));
            }
            // What still waits for the same person is out of date now.
            line.jobs.retain(|job| {
                let stale = job.ask.partial && job.ask.source == ask.source;
                if stale {
                    let _ = job.answer.send(None);
                }
                !stale
            });
            line.jobs.push_back(Job {
                sound: sound.to_vec(),
                ask: ask.clone(),
                answer,
                retried: false,
            });
        }
        self.0.wake.notify_all();
        outcome
            .recv()
            .map_err(|_| anyhow!("Speech recognition stopped"))?
            .transpose()
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn run(&self) {
        let mut engine: Option<Box<dyn Talk>> = None;
        let mut failures: VecDeque<Instant> = VecDeque::new();
        loop {
            let mut line = self.lock();
            while !line.closing && line.jobs.is_empty() && (engine.is_some() || !line.wanted) {
                line = self
                    .wake
                    .wait(line)
                    .unwrap_or_else(|error| error.into_inner());
            }
            if line.closing {
                return;
            }
            let Some(talk) = &mut engine else {
                line.state = State::Loading;
                drop(line);
                match (self.open)() {
                    Ok(talk) => {
                        engine = Some(talk);
                        let mut line = self.lock();
                        line.state = State::Ready;
                        line.wanted = false;
                    }
                    Err(error) => {
                        if !self.recover(&mut failures, &error) {
                            return;
                        }
                    }
                }
                continue;
            };
            line.state = State::Ready;
            let first = line.jobs.iter().position(|job| !job.ask.partial);
            let Some(mut job) = line.jobs.remove(first.unwrap_or_default()) else {
                continue;
            };
            drop(line);
            let hint = Hint {
                language: &job.ask.language,
                words: &job.ask.words,
                quick: job.ask.partial,
            };
            match talk.ask(&job.sound, &hint, self.limits.answer) {
                Ok(said) => {
                    let _ = job.answer.send(Some(said));
                }
                Err(error) => {
                    engine = None;
                    let again = self.limits.retry && !job.retried && !job.ask.partial;
                    if again {
                        job.retried = true;
                        self.lock().jobs.push_front(job);
                    } else {
                        let _ = job.answer.send(Some(Err(anyhow!(error.to_string()))));
                    }
                    if !self.recover(&mut failures, &error) {
                        return;
                    }
                }
            }
        }
    }

    /// Waits before the next start, or gives up for the rest of the window.
    /// False when Togle closes meanwhile.
    fn recover(&self, failures: &mut VecDeque<Instant>, error: &anyhow::Error) -> bool {
        let now = Instant::now();
        failures.retain(|at| now.duration_since(*at) < WINDOW);
        failures.push_back(now);
        let gave_up = failures.len() > self.limits.restarts;
        let mut line = self.lock();
        // Without a second try, the other recognizer hears these clips.
        if gave_up || !self.limits.retry {
            for job in line.jobs.drain(..) {
                let _ = job.answer.send(Some(Err(anyhow!(error.to_string()))));
            }
        }
        let wait = if gave_up {
            line.state = State::Failed(format!("{error:#}. It keeps failing. Try again later."));
            line.wanted = false;
            WINDOW
        } else {
            line.state = State::Loading;
            line.wanted = true;
            self.limits.pause * u32::try_from(failures.len()).unwrap_or(1)
        };
        let until = now + wait;
        while !line.closing {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            line = self
                .wake
                .wait_timeout(line, left)
                .unwrap_or_else(|error| error.into_inner())
                .0;
        }
        if gave_up {
            line.state = State::Asleep;
            failures.clear();
        }
        !line.closing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ask(source: Source, partial: bool) -> Ask {
        Ask {
            source,
            language: "en".into(),
            words: String::new(),
            partial,
        }
    }

    fn limits(retry: bool) -> Limits {
        Limits {
            answer: Duration::from_secs(1),
            restarts: 2,
            pause: Duration::from_millis(1),
            retry,
        }
    }

    /// Answers with the length of the clip. The first `broken` clips end it.
    #[derive(Default)]
    struct Fake {
        broken: Arc<AtomicUsize>,
        /// The clips it was given.
        asked: Arc<AtomicUsize>,
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    }

    impl Talk for Fake {
        fn ask(&mut self, sound: &[f32], hint: &Hint<'_>, _: Duration) -> Result<Result<Said>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if let Some(gate) = &self.gate {
                let open = gate.0.lock().unwrap();
                drop(gate.1.wait_while(open, |open| !*open).unwrap());
            }
            if self.broken.load(Ordering::SeqCst) > 0
                && self.broken.fetch_sub(1, Ordering::SeqCst) > 0
            {
                anyhow::bail!("The engine crashed");
            }
            Ok(Ok(Said {
                text: format!("{} {}", sound.len(), hint.quick),
                sure: 1.0,
            }))
        }
    }

    #[test]
    fn a_crash_starts_it_again_and_hears_the_sentence_once_more() -> Result<()> {
        let starts = Arc::new(AtomicUsize::new(0));
        let broken = Arc::new(AtomicUsize::new(1));
        let count = starts.clone();
        let crashes = broken.clone();
        let recognizer = Recognizer::new("fixture", limits(true), move || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Fake {
                broken: crashes.clone(),
                ..Fake::default()
            }))
        })?;
        assert_eq!(recognizer.state(), State::Asleep);
        assert_eq!(starts.load(Ordering::SeqCst), 0);
        let said = recognizer.hear(&[0.0; 3], &ask(Source::Dictation, false))?;
        assert_eq!(said.unwrap().text, "3 false");
        assert_eq!(starts.load(Ordering::SeqCst), 2);
        assert_eq!(recognizer.state(), State::Ready);

        // Without a second try, the other recognizer takes the sentence.
        broken.store(1, Ordering::SeqCst);
        let crashes = broken.clone();
        let once = Recognizer::new("fixture", limits(false), move || {
            Ok(Box::new(Fake {
                broken: crashes.clone(),
                ..Fake::default()
            }))
        })?;
        assert!(once.hear(&[0.0; 3], &ask(Source::Me, false)).is_err());
        Ok(())
    }

    #[test]
    fn repeated_failures_stop_it_with_the_reason() -> Result<()> {
        let recognizer = Recognizer::new("fixture", limits(true), || anyhow::bail!("No GPU"))?;
        let error = recognizer
            .hear(&[0.0; 3], &ask(Source::Me, false))
            .unwrap_err();
        assert_eq!(error.to_string(), "No GPU");
        let State::Failed(reason) = recognizer.state() else {
            panic!("it stopped trying");
        };
        assert!(reason.starts_with("No GPU. It keeps failing"));
        assert!(recognizer.hear(&[0.0; 3], &ask(Source::Me, false)).is_err());
        Ok(())
    }

    #[test]
    fn a_newer_caption_replaces_the_waiting_one_and_sentences_go_first() -> Result<()> {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let asked = Arc::new(AtomicUsize::new(0));
        let (closed, count) = (gate.clone(), asked.clone());
        let recognizer = Arc::new(Recognizer::new("fixture", limits(true), move || {
            Ok(Box::new(Fake {
                asked: count.clone(),
                gate: Some(closed.clone()),
                ..Fake::default()
            }))
        })?);
        let hear = |samples: usize, ask: Ask| {
            let recognizer = recognizer.clone();
            std::thread::spawn(move || recognizer.hear(&vec![0.0; samples], &ask).unwrap())
        };
        let wait = |what: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while !what() {
                assert!(Instant::now() < end, "the queue did not settle");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let waiting = |clips: usize| recognizer.0.lock().jobs.len() == clips;
        // The first clip is with the engine, which waits for the gate.
        let first = hear(1, ask(Source::Me, false));
        wait(&|| asked.load(Ordering::SeqCst) == 1);
        let old = hear(2, ask(Source::Them, true));
        wait(&|| waiting(1));
        let mine = hear(3, ask(Source::Me, true));
        wait(&|| waiting(2));
        let new = hear(4, ask(Source::Them, true));
        assert_eq!(old.join().unwrap(), None);
        wait(&|| waiting(2));
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        assert_eq!(first.join().unwrap().unwrap().text, "1 false");
        assert_eq!(mine.join().unwrap().unwrap().text, "3 true");
        assert_eq!(new.join().unwrap().unwrap().text, "4 true");
        Ok(())
    }
}
