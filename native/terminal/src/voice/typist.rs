//! Works in other apps on a thread of its own. Any app can hang, so every
//! request has a time limit, and one that was given up types nothing later.
use super::field::{self, Desk, Entered, Field, Target, UNAVAILABLE};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_millis(3_500);

pub enum Order {
    /// Look which field has the cursor.
    Note {
        picture: bool,
    },
    Enter {
        field: Field,
        text: String,
    },
    Picture {
        field: Field,
        file: PathBuf,
    },
    Copy {
        text: String,
        picture: Option<PathBuf>,
    },
    /// Whether the paste that was just pressed took the copied words.
    Pasted,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Noted(Target),
    Entered(Entered),
    Copied(bool),
    Pasted(bool),
}

/// Nothing has reached the other app yet.
const WAITING: u8 = 0;
const STARTED: u8 = 1;
const GIVEN_UP: u8 = 2;

struct Job {
    ticket: u64,
    order: Order,
    state: Arc<AtomicU8>,
}

struct Waiting {
    ticket: u64,
    /// The answer when the app does not respond.
    otherwise: Done,
    until: Instant,
    state: Arc<AtomicU8>,
}

type Open = Arc<dyn Fn() -> Box<dyn Desk> + Send + Sync>;
type Say = Arc<dyn Fn(u64, Done) + Send + Sync>;

pub struct Typist {
    open: Open,
    say: Say,
    orders: Option<Sender<Job>>,
    waiting: VecDeque<Waiting>,
}

impl Typist {
    /// `open` runs on the new thread. `say` gets the answers there too.
    pub fn new(open: Open, say: Say) -> Self {
        Self {
            open,
            say,
            orders: None,
            waiting: VecDeque::new(),
        }
    }

    pub fn ask(&mut self, ticket: u64, order: Order, now: Instant) {
        let otherwise = match &order {
            Order::Note { .. } => Done::Noted(Target::unknown(UNAVAILABLE)),
            Order::Enter { .. } | Order::Picture { .. } => {
                Done::Entered(Entered::No("The text box did not respond.".into()))
            }
            Order::Copy { .. } => Done::Copied(false),
            Order::Pasted => Done::Pasted(false),
        };
        let state = Arc::new(AtomicU8::new(WAITING));
        let job = Job {
            ticket,
            order,
            state: state.clone(),
        };
        self.waiting.push_back(Waiting {
            ticket,
            otherwise,
            until: now + LIMIT,
            state,
        });
        let job = match &self.orders {
            Some(orders) => match orders.send(job) {
                Ok(()) => return,
                // The thread is gone.
                Err(job) => job.0,
            },
            None => job,
        };
        let (send, orders) = mpsc::channel();
        let _ = send.send(job);
        let (open, say) = (self.open.clone(), self.say.clone());
        let started = std::thread::Builder::new()
            .name("togle-typing".into())
            .spawn(move || run(open().as_ref(), &orders, &say));
        self.orders = started.is_ok().then_some(send);
    }

    /// Whether anyone still waits for this answer.
    pub fn answered(&mut self, ticket: u64) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|waiting| waiting.ticket != ticket);
        self.waiting.len() != before
    }

    pub fn next(&self) -> Option<Instant> {
        self.waiting.iter().map(|waiting| waiting.until).min()
    }

    /// The answers for apps that did not respond in time.
    pub fn tick(&mut self, now: Instant) -> Vec<(u64, Done)> {
        if self.waiting.iter().all(|waiting| waiting.until > now) {
            return Vec::new();
        }
        // The thread hangs in the first request. The rest never got a turn.
        self.orders = None;
        let given_up = self.waiting.drain(..).map(|waiting| {
            let unused = waiting.state.compare_exchange(
                WAITING,
                GIVEN_UP,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            let answer = match (unused, waiting.otherwise) {
                // The keys were sent. Nobody can tell where they went.
                (Err(_), Done::Entered(_)) => Done::Entered(Entered::No(field::UNSURE.into())),
                (_, otherwise) => otherwise,
            };
            (waiting.ticket, answer)
        });
        given_up.collect()
    }
}

fn run(desk: &dyn Desk, orders: &Receiver<Job>, say: &Say) {
    // The field after a picture went in: the words follow it there.
    let mut moved: Option<(u64, Field)> = None;
    let mut copied: Option<(u32, String)> = None;
    while let Ok(Job {
        ticket,
        order,
        state,
    }) = orders.recv()
    {
        let start = || {
            state
                .compare_exchange(WAITING, STARTED, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        };
        let done = match order {
            Order::Note { picture } => {
                moved = None;
                Done::Noted(field::note(desk, picture))
            }
            Order::Enter { field, text } => {
                let field = moved
                    .take_if(|moved| moved.0 == ticket)
                    .map_or(field, |moved| moved.1);
                Done::Entered(field::enter(desk, &field, &text, &start))
            }
            Order::Picture { mut field, file } => {
                let entered = field::enter_picture(desk, &mut field, &file, &start);
                moved = Some((ticket, field));
                Done::Entered(entered)
            }
            Order::Copy { text, picture } => {
                let done = start() && desk.copy(&text, picture.as_deref());
                copied = done.then(|| (desk.clipboard_number(), text));
                Done::Copied(done)
            }
            Order::Pasted => {
                let ours = |(number, text): &(u32, String)| {
                    // Another app that asks for the words can change the
                    // number. Then the words themselves decide.
                    *number == desk.clipboard_number()
                        || desk.clipboard_text().is_some_and(|now| {
                            now.replace("\r\n", "\n") == text.replace("\r\n", "\n")
                        })
                };
                Done::Pasted(copied.as_ref().is_some_and(ours) && desk.takes_paste())
            }
        };
        say(ticket, done);
    }
}

#[cfg(test)]
mod tests {
    use super::super::field::fixture::{Box_, Pretend};
    use super::*;
    use std::sync::Mutex;

    type Answers = Receiver<(u64, Done)>;

    fn typist(desk: impl Fn() -> Pretend + Send + Sync + 'static) -> (Typist, Answers) {
        let (send, answers) = mpsc::channel();
        let send = Mutex::new(send);
        let typist = Typist::new(
            Arc::new(move || Box::new(desk())),
            Arc::new(move |ticket, done| {
                let _ = send.lock().unwrap().send((ticket, done));
            }),
        );
        (typist, answers)
    }

    fn answer(typist: &mut Typist, answers: &Answers) -> Done {
        let (ticket, done) = answers.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(typist.answered(ticket));
        done
    }

    fn field(typist: &mut Typist, answers: &Answers) -> Field {
        typist.ask(1, Order::Note { picture: false }, Instant::now());
        match answer(typist, answers) {
            Done::Noted(target) => target.field.unwrap(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn words_follow_their_picture_into_the_same_field() {
        let (mut typist, answers) = typist(|| Pretend::with(Box_::default()));
        let now = Instant::now();
        let field = field(&mut typist, &answers);
        let picture = Order::Picture {
            field: field.clone(),
            file: "show.png".into(),
        };
        typist.ask(1, picture, now);
        let yes = Done::Entered(Entered::Yes(None));
        assert_eq!(answer(&mut typist, &answers), yes);
        // The picture moved the cursor. The old field would not match.
        let words = || Order::Enter {
            field: field.clone(),
            text: " this one".into(),
        };
        typist.ask(1, words(), now);
        assert_eq!(answer(&mut typist, &answers), yes);
        typist.ask(2, words(), now);
        assert!(matches!(
            answer(&mut typist, &answers),
            Done::Entered(Entered::No(_))
        ));
        assert_eq!(typist.next(), None);
    }

    #[test]
    fn a_paste_counts_while_the_copied_words_are_still_there() {
        let (mut typist, answers) = typist(|| {
            let desk = Pretend::with(Box_::default());
            desk.0.borrow_mut().copies = 40;
            desk
        });
        let now = Instant::now();
        typist.ask(1, Order::Pasted, now);
        assert_eq!(answer(&mut typist, &answers), Done::Pasted(false));
        let words = Order::Copy {
            text: "words".into(),
            picture: None,
        };
        typist.ask(2, words, now);
        assert_eq!(answer(&mut typist, &answers), Done::Copied(true));
        typist.ask(3, Order::Pasted, now);
        assert_eq!(answer(&mut typist, &answers), Done::Pasted(true));
    }

    #[test]
    fn an_app_that_hangs_is_given_up_and_gets_nothing_later() {
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (closed, count) = (gate.clone(), opened.clone());
        let (mut typist, answers) = typist(move || {
            // The first thread hangs before its first request.
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                let open = closed.0.lock().unwrap();
                drop(closed.1.wait_while(open, |open| !*open).unwrap());
            }
            Pretend::with(Box_::default())
        });
        let start = Instant::now();
        typist.ask(1, Order::Note { picture: false }, start);
        let copy = Order::Copy {
            text: "late".into(),
            picture: None,
        };
        typist.ask(2, copy, start);
        // On a busy computer the first thread takes a moment to begin.
        while opened.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(typist.tick(start + Duration::from_secs(3)).is_empty());
        let given_up = typist.tick(start + LIMIT);
        assert_eq!(
            given_up,
            [
                (1, Done::Noted(Target::unknown(UNAVAILABLE))),
                (2, Done::Copied(false))
            ]
        );
        // A new thread serves the next request while the old one hangs.
        typist.ask(3, Order::Note { picture: false }, start);
        assert!(matches!(answer(&mut typist, &answers), Done::Noted(_)));
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        let late: Vec<_> = (0..2)
            .map(|_| answers.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(late[1], (2, Done::Copied(false)));
        assert!(!typist.answered(1) && !typist.answered(2));
    }
}
