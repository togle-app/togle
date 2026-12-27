//! What someone types while the terminal that they opened has no prompt yet.
//! It waits here and goes to that terminal, in its order, once the program
//! shows where it takes words. Otherwise it goes nowhere. An agent that starts
//! can throw away what came before its first screen, and a question that nobody
//! has seen yet would take an Enter for an answer.
use crate::terminal_pane::PASTE;
use eframe::egui::{
    Context, Event, Id, ImeEvent, InputState, Key, Modifiers, Popup, Rect, TouchPhase,
    output::IMEOutput, vec2,
};
use std::time::Duration;
use togle_native_terminal::{Frame, ahead::Ahead, view};
use togle_session::INPUT_BYTES;

/// The words wait so long, in seconds, for a terminal that opens.
pub(crate) const OPENING: f64 = 30.;
/// An unclear screen can still become a prompt or a question so long. A ready
/// terminal also has the keyboard by then.
pub(super) const SOON: f64 = 1.;
/// So long without a key ends a sentence that goes nowhere.
pub(super) const PAUSE: f64 = 1.;
/// An Enter follows the letters before it after this time. Codex counts one
/// within 0.12 seconds as a line break in a paste.
pub(super) const BEHIND: f64 = 0.2;
/// The keyboard can be on its way from a field or a dialog for so many frames.
const HANDOVER: u8 = 3;
/// What a key counts, whatever it sends.
const KEY: usize = 8;

/// The title of the note about words that went nowhere.
pub(crate) const UNSENT: &str = "Your words were not sent.";
pub(super) const TOO_LONG: &str = "The terminal took too long to open. Type them again.";
pub(super) const TOO_MUCH: &str =
    "That was too much to keep while the terminal opens. Paste it again.";
pub(super) const ASKS: &str = "The agent asks something first. Answer it, then type them again.";

/// How far the program in a terminal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    /// It has no screen yet.
    Opens,
    /// It runs and has drawn nothing.
    Blank,
    /// Its screen doesn't say where a letter goes.
    Unclear,
    /// It takes words.
    Takes,
    /// It asks something that nobody has seen yet.
    Asks,
    /// It doesn't open.
    Never,
}

impl First {
    /// What the screen of an agent says.
    pub fn of_agent(frame: &Frame) -> Self {
        let mut cells = frame.rows.iter().flatten();
        if cells.all(|cell| cell.text.trim().is_empty()) {
            return Self::Blank;
        }
        match Ahead::takes_words(frame) {
            Some(true) => Self::Takes,
            Some(false) => Self::Asks,
            None => Self::Unclear,
        }
    }
}

/// The terminal that gets the words, as this frame finds it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub terminal: Id,
    /// The page around it.
    pub page: Rect,
    /// Where the keyboard was in the last frame when this terminal had it.
    pub keyboard: Option<Id>,
    /// Nothing gives it the keyboard in this frame. A frame that does takes no
    /// letters.
    pub settled: bool,
    pub first: First,
    /// How long the words may wait, in seconds.
    pub most: f64,
}

/// The words, and what is known about the way to their terminal.
#[derive(Default)]
pub(super) struct Early {
    /// The frame with the press that led here. Its keys belong to that press.
    began: u64,
    /// The last frame that had the page of the terminal.
    shown: Option<u64>,
    since: f64,
    /// The keys that were down then. Someone can still hold them.
    held: Vec<Key>,
    terminal: Option<Id>,
    events: Vec<Event>,
    letters: usize,
    pasted: usize,
    /// Someone is in the middle of a word that an input method writes.
    composing: bool,
    /// So many frames in a row something else had the keyboard.
    taken: u8,
    /// The program had no screen when the words began to wait.
    starts: bool,
    unclear: Option<f64>,
    ready: Option<f64>,
    /// The next part of the words goes out then.
    next: Option<f64>,
    /// The words go nowhere, and neither does the rest of the sentence. This
    /// is when its last key came.
    lost: Option<f64>,
}

pub(super) enum Step {
    Waits,
    Over,
    /// They will not be sent, and the terminal says why.
    Lost(&'static str),
}

/// What the keys of a frame were.
#[derive(Default)]
struct Came {
    words: bool,
    /// A key for the program stays in the input. What waits comes after it.
    stays: bool,
}

/// These keys write a line, or go through what someone wrote before.
fn writes(key: Key, modifiers: Modifiers) -> bool {
    let own = matches!(
        key,
        Key::Enter
            | Key::Backspace
            | Key::Delete
            | Key::Tab
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::ArrowUp
            | Key::ArrowDown
            | Key::Home
            | Key::End
    );
    // Togle uses these for its own terminals.
    own && !(modifiers.command && modifiers.shift)
}

/// A press can give the keyboard to something else.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    None,
    Here,
    Elsewhere,
}

impl Press {
    fn of(input: &InputState, page: Rect) -> Self {
        let mut found = Self::None;
        for event in &input.events {
            let at = match event {
                Event::PointerButton {
                    pos, pressed: true, ..
                }
                | Event::Touch {
                    pos,
                    phase: TouchPhase::Start,
                    ..
                } => pos,
                Event::PointerButton { .. }
                | Event::Touch { .. }
                | Event::AccessKitActionRequest(_) => {
                    found = Self::Here;
                    continue;
                }
                _ => continue,
            };
            if !page.contains(*at) {
                return Self::Elsewhere;
            }
            found = Self::Here;
        }
        found
    }
}

impl Early {
    pub fn begin(ctx: &Context) -> Self {
        let (since, held) = ctx.input(|input| {
            let held = input.keys_down.iter().copied().collect();
            (input.time, held)
        });
        Self {
            began: ctx.cumulative_frame_nr(),
            since,
            held,
            ..Self::default()
        }
    }

    /// Whether its page can still show in this frame. It showed in the last
    /// one, or the press came right before.
    pub fn current(&self, ctx: &Context) -> bool {
        let last = self.shown.unwrap_or(self.began + 1);
        ctx.cumulative_frame_nr() <= last + 1
    }

    pub fn holds(&self) -> bool {
        !self.events.is_empty()
    }

    /// Runs once in a frame, before the page draws the terminal.
    pub fn step(&mut self, ctx: &Context, place: &Place) -> Step {
        let frame = ctx.cumulative_frame_nr();
        if self.shown == Some(frame) {
            return Step::Waits;
        }
        if !self.current(ctx) {
            return Step::Over;
        }
        self.shown = Some(frame);
        if self.terminal.replace(place.terminal) != Some(place.terminal) {
            self.forget();
        }
        if frame == self.began {
            return Step::Waits;
        }
        let (now, press) = ctx.input(|input| (input.time, Press::of(input, place.page)));
        if press == Press::Elsewhere {
            return Step::Over;
        }
        if kept(ctx, place) {
            self.taken += 1;
            return if self.taken > HANDOVER {
                Step::Over
            } else {
                Step::Waits
            };
        }
        self.taken = 0;
        if self.lost.is_some_and(|last| now - last >= PAUSE) {
            return Step::Over;
        }
        let came = ctx.input_mut(|input| self.take(input));
        let step = if self.lost.is_some() {
            if came.words {
                self.lost = Some(now);
            }
            Step::Waits
        } else {
            self.turn(ctx, place, now, press == Press::None && !came.stays)
        };
        if !matches!(step, Step::Over) {
            self.stay(ctx, place);
        }
        step
    }

    /// `free` says that nothing in this frame comes before the words or takes
    /// the keyboard away.
    fn turn(&mut self, ctx: &Context, place: &Place, now: f64, free: bool) -> Step {
        if self.letters > INPUT_BYTES || self.pasted > PASTE {
            return self.lose(now, TOO_MUCH);
        }
        let ready = match place.first {
            First::Never if self.events.is_empty() => return Step::Over,
            First::Never => {
                // Its page says why.
                self.lose(now, "");
                return Step::Waits;
            }
            First::Asks => return self.lose(now, ASKS),
            First::Opens | First::Blank => {
                self.starts = true;
                false
            }
            First::Unclear => !self.starts || now - *self.unclear.get_or_insert(now) >= SOON,
            First::Takes => {
                self.unclear = None;
                true
            }
        };
        if ready {
            let since = *self.ready.get_or_insert(now);
            let focused = ctx.memory(|memory| memory.focused());
            if place.settled && focused.is_some() && focused == place.keyboard {
                return if free {
                    self.hand_over(ctx, now)
                } else {
                    Step::Waits
                };
            }
            if now - since >= SOON {
                return self.lose(now, TOO_LONG);
            }
        } else {
            self.ready = None;
        }
        if now - self.since >= place.most {
            return self.lose(now, TOO_LONG);
        }
        Step::Waits
    }

    fn lose(&mut self, now: f64, why: &'static str) -> Step {
        if self.events.is_empty() {
            return Step::Over;
        }
        self.forget();
        self.lost = Some(now);
        Step::Lost(why)
    }

    fn forget(&mut self) {
        self.events.clear();
        (self.letters, self.pasted) = (0, 0);
    }

    /// Hands the words to this frame. An Enter goes a moment after the letters
    /// before it. A program takes one right behind them for a part of a paste.
    fn hand_over(&mut self, ctx: &Context, now: f64) -> Step {
        if self.next.is_some_and(|next| now < next) {
            return Step::Waits;
        }
        let enter = |event: &Event| {
            matches!(
                event,
                Event::Key {
                    key: Key::Enter,
                    ..
                }
            )
        };
        let end = match self.events.iter().position(enter) {
            Some(0) => 1,
            Some(enter) => enter,
            None => self.events.len(),
        };
        let words: Vec<_> = self.events.drain(..end).collect();
        ctx.input_mut(|input| drop(input.events.splice(0..0, words)));
        if self.events.is_empty() {
            return Step::Over;
        }
        self.next = Some(now + BEHIND);
        Step::Waits
    }

    /// Takes the words out of the input. Escape and the commands for a program
    /// stay there, and what someone wrote before them is over.
    fn take(&mut self, input: &mut InputState) -> Came {
        let mut came = Came::default();
        // An Enter beside a composed word chooses that word, as in a terminal.
        let mut chooses = self.composing;
        let mut led = false;
        let events = std::mem::take(&mut input.events);
        let mut events = events.into_iter().peekable();
        while let Some(event) = events.next() {
            let next = events.peek();
            let text = matches!(next, Some(Event::Text(_)));
            let word = matches!(
                next,
                Some(Event::Ime(ImeEvent::Commit(_) | ImeEvent::Preedit(_)))
            );
            let words = match &event {
                Event::Key {
                    key,
                    pressed: false,
                    ..
                } => {
                    self.held.retain(|held| held != key);
                    chooses &= *key != Key::Enter;
                    false
                }
                Event::Key { key, repeat, .. } if *repeat && self.held.contains(key) => {
                    led = text;
                    continue;
                }
                // The input method has the keys until its word is there.
                Event::Key { .. } if self.composing => {
                    came.words = true;
                    continue;
                }
                Event::Key { key, modifiers, .. } => {
                    led = false;
                    self.held.retain(|held| held != key);
                    let chosen = std::mem::take(&mut chooses) || word;
                    let words = text || writes(*key, *modifiers);
                    let chord = modifiers.alt || modifiers.ctrl || modifiers.command;
                    if words && *key == Key::Enter && (chosen || self.events.is_empty()) {
                        // Without words before it, it would answer something
                        // else.
                        came.words = true;
                        continue;
                    }
                    if !words && (chord || *key == Key::Escape) {
                        self.forget();
                        came.stays = true;
                    }
                    words
                }
                Event::Text(_) if std::mem::take(&mut led) => continue,
                Event::Text(_) | Event::Paste(_) => true,
                Event::Ime(ime) => {
                    let written = match ime {
                        ImeEvent::Preedit(text) | ImeEvent::Commit(text) => !text.is_empty(),
                        ImeEvent::Enabled | ImeEvent::Disabled => false,
                    };
                    self.composing = written && matches!(ime, ImeEvent::Preedit(_))
                        || self.composing && matches!(ime, ImeEvent::Enabled);
                    chooses |= written;
                    written || !self.events.is_empty()
                }
                Event::Copy | Event::Cut => {
                    self.forget();
                    came.stays = true;
                    false
                }
                _ => false,
            };
            if words {
                came.words = true;
                self.keep(event);
            } else {
                input.events.push(event);
            }
        }
        came
    }

    fn keep(&mut self, event: Event) {
        if self.lost.is_some() {
            return;
        }
        match &event {
            Event::Paste(words) => self.pasted += words.len(),
            Event::Text(words) | Event::Ime(ImeEvent::Preedit(words) | ImeEvent::Commit(words)) => {
                self.letters += words.len();
            }
            _ => self.letters += KEY,
        }
        self.events.push(event);
    }

    /// Input methods write only where the window says that it takes words.
    fn stay(&self, ctx: &Context, place: &Place) {
        let size = vec2(1., 20.);
        let cursor = Rect::from_min_size(place.page.left_bottom() - vec2(0., size.y), size);
        ctx.output_mut(|output| {
            output.ime.get_or_insert(IMEOutput {
                rect: place.page,
                cursor_rect: cursor,
            });
        });
        let rests = self.events.is_empty() && self.lost.is_none() && self.ready.is_none();
        let wait = if rests { 500 } else { 50 };
        ctx.request_repaint_after(Duration::from_millis(wait));
    }
}

/// Something else has the keyboard, or a dialog or a menu is open.
fn kept(ctx: &Context, place: &Place) -> bool {
    let focused = ctx.memory(|memory| memory.focused());
    let elsewhere = focused
        .filter(|id| Some(*id) != place.keyboard)
        // The field of a page that is gone keeps the keyboard for a moment.
        .is_some_and(|id| ctx.read_response(id).is_some());
    elsewhere || view::under_dialog(ctx) || Popup::is_any_open(ctx)
}
