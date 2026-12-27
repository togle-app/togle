//! What someone types while the terminal that they opened has no prompt yet.
//! It waits here and goes to that prompt once the program shows it. Otherwise
//! it goes nowhere, and the terminal says so. An agent that starts can throw
//! away what came before its first screen. An Enter never goes out from here.
//! It could answer a question that nobody has seen, so the person presses it
//! at the prompt.
use super::rest::{Rest, writes, written};
use crate::terminal_pane::PASTE;
use eframe::egui::{
    Context, Event, Id, ImeEvent, InputState, Key, Popup, Rect, TouchPhase, output::IMEOutput, vec2,
};
use std::time::Duration;
use togle_native_terminal::{Frame, ahead::Ahead, view};
use togle_session::INPUT_BYTES;

/// The words wait so long, in seconds, for a terminal that opens.
pub(crate) const OPENING: f64 = 30.;
/// A ready terminal has the keyboard by then. A note about words that wait
/// comes after the same time.
pub(super) const SOON: f64 = 1.;
/// The keyboard can be on its way from a field or a dialog for so many frames.
const HANDOVER: u8 = 3;
/// What a key counts, whatever it sends.
const KEY: usize = 8;

/// The title of the note about words that went nowhere.
pub(crate) const UNSENT: &str = "Your words were not sent.";
pub(crate) const TOO_LONG: &str = "The terminal took too long to open.";
pub(crate) const TOO_MUCH: &str = "That was too much to keep.";
pub(crate) const ASKS: &str = "The terminal asks something first.";
pub(crate) const SECOND: &str = "Only one line can wait.";
pub(crate) const CHANGED: &str = "The terminal shows something else now.";
pub(crate) const GONE: &str = "The terminal didn’t open.";
pub(crate) const ELSEWHERE: &str = "Something else took the keyboard.";

/// How far the program in a terminal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    /// It has no screen of now yet.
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

    /// The same for a shell, which keeps what comes before its prompt.
    pub fn of_shell(frame: &Frame) -> Self {
        match Ahead::takes_words(frame) {
            Some(false) => Self::Asks,
            _ => Self::Takes,
        }
    }
}

/// The words in the row of the cursor. None while the program hides that.
pub(crate) fn cursor_row(frame: &Frame) -> Option<String> {
    let (_, row) = frame.cursor?;
    let row = frame.rows.get(usize::from(row))?;
    let words: String = row.iter().map(|cell| cell.text.as_str()).collect();
    Some(words.trim_end().to_owned())
}

/// The terminal that gets the words, as this frame finds it.
#[derive(Clone)]
pub(crate) struct Place {
    pub terminal: Id,
    /// The page around it.
    pub page: Rect,
    /// The terminal itself, as the last frame drew it.
    pub pane: Option<Rect>,
    /// Where the keyboard was in the last frame when this terminal had it.
    pub keyboard: Option<Id>,
    /// Nothing gives it the keyboard in this frame. A frame that does takes no
    /// letters.
    pub settled: bool,
    pub first: First,
    /// A screen of it is in sight, also one from before.
    pub shows: bool,
    /// That screen is from before this shell opened again.
    pub old: bool,
    /// The row of the cursor in a shell.
    pub row: Option<String>,
    /// How long the words may wait, in seconds.
    pub most: f64,
}

/// What the terminal says about words that came before its prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Says {
    #[default]
    Nothing,
    /// So many letters wait. Which ones stays unsaid, because they can be a
    /// password.
    Waits(usize),
    /// The same in front of a screen without a prompt. Someone who clicks it
    /// types there at once.
    Unclear(usize),
    /// They are at the prompt now, without the Enter that came after them.
    Stands,
    /// An Enter came before the prompt, without words, and went nowhere.
    Again,
    /// They were not sent. What someone types goes nowhere until an Enter or a
    /// click into the terminal.
    Drops(&'static str),
    /// They were not sent, and nothing waits any more.
    Lost(&'static str),
}

impl Says {
    /// A sentence for the text of a terminal that opens.
    pub fn waiting(self) -> Option<String> {
        match self {
            Self::Waits(1) | Self::Unclear(1) => Some("1 letter waits.".to_owned()),
            Self::Waits(count @ 2..) | Self::Unclear(count @ 2..) => {
                Some(format!("{count} letters wait."))
            }
            _ => None,
        }
    }

    /// The terminal says it once, and its note stays for a while.
    pub fn once(self) -> bool {
        self.wants_enter() || matches!(self, Self::Lost(_))
    }

    /// The note asks for an Enter.
    pub fn wants_enter(self) -> bool {
        matches!(self, Self::Stands | Self::Again)
    }

    /// The title and the text of a note.
    pub fn note(self) -> Option<(String, String)> {
        let (title, text) = match self {
            Self::Nothing => return None,
            Self::Waits(_) => (
                self.waiting()?,
                "They go to the prompt once it is there.".to_owned(),
            ),
            Self::Unclear(0) => (
                "This terminal shows no prompt yet.".to_owned(),
                "Click it to type there now.".to_owned(),
            ),
            Self::Unclear(_) => (
                self.waiting()?,
                "They go to the prompt once it is there. Click the terminal to type without them."
                    .to_owned(),
            ),
            Self::Stands => (
                "Your words are at the prompt.".to_owned(),
                "Press Enter to send them.".to_owned(),
            ),
            Self::Again => (
                "The terminal was not ready for your Enter.".to_owned(),
                "Check the screen, then press it again.".to_owned(),
            ),
            Self::Drops(why) => (
                UNSENT.to_owned(),
                format!("{why} Press Enter or click the terminal before you type again."),
            ),
            Self::Lost(why) => (UNSENT.to_owned(), format!("{why} Type them again.")),
        };
        Some((title, text))
    }
}

/// The words, and what is known about the way to their terminal.
#[derive(Default)]
pub(super) struct Early {
    /// The frame with the press that led here. Its keys belong to that press.
    began: u64,
    /// The last frame that had the page of the terminal.
    shown: Option<u64>,
    since: f64,
    /// The keys that were down then, and an Enter from later. Someone can
    /// still hold them.
    held: Vec<Key>,
    terminal: Option<Id>,
    events: Vec<Event>,
    /// Bytes of what someone typed, and of what they pasted.
    letters: usize,
    pasted: usize,
    /// So many letters, for the note.
    count: usize,
    /// When the first key came.
    typed: Option<f64>,
    /// Someone is in the middle of a word that an input method writes.
    composing: bool,
    /// An Enter came after the words.
    ended: bool,
    /// More words came after that Enter. Without it, both lines would be one.
    second: bool,
    /// An Enter came without words.
    bare: bool,
    /// So many frames in a row something else had the keyboard.
    taken: u8,
    /// Someone pressed a button of the mouse this many frames ago or less.
    pressed: u8,
    /// The program had no screen when the words began to wait.
    starts: bool,
    ready: Option<f64>,
    /// The row of the cursor before this shell opened again.
    before: Option<Option<String>>,
    /// Another process is in the terminal now.
    replaced: bool,
    rest: Rest,
    /// What the terminal has to say once.
    tells: Says,
}

/// A press can give the keyboard to something else.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    None,
    Here,
    /// Into the terminal itself.
    Into,
    Elsewhere,
}

impl Press {
    fn of(input: &InputState, place: &Place) -> Self {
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
                } => *pos,
                Event::PointerButton { .. }
                | Event::Touch { .. }
                | Event::AccessKitActionRequest(_) => {
                    if found == Self::None {
                        found = Self::Here;
                    }
                    continue;
                }
                _ => continue,
            };
            if !place.page.contains(at) {
                return Self::Elsewhere;
            }
            if place.pane.is_some_and(|pane| pane.contains(at)) {
                found = Self::Into;
            } else if found == Self::None {
                found = Self::Here;
            }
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

    /// Another process runs in the terminal now. The words were not for it.
    pub fn replaced(&mut self) {
        self.replaced = true;
    }

    /// The page has not followed that yet.
    pub fn starts_over(&self) -> bool {
        self.replaced
    }

    /// Runs once in a frame, before the page draws the terminal. Returns
    /// whether it goes on, and what the terminal says.
    pub fn step(&mut self, ctx: &Context, place: &Place) -> (bool, Says) {
        let frame = ctx.cumulative_frame_nr();
        let (now, press) = ctx.input(|input| (input.time, Press::of(input, place)));
        if self.shown == Some(frame) {
            return (true, self.says(place, now));
        }
        if !self.current(ctx) {
            return (false, Says::Nothing);
        }
        self.shown = Some(frame);
        let pressed = press != Press::None || self.pressed > 0;
        self.pressed = match press {
            Press::None => self.pressed.saturating_sub(1),
            _ => HANDOVER + 2,
        };
        let before = self.terminal.replace(place.terminal);
        let other = before.is_some_and(|before| before != place.terminal);
        if std::mem::take(&mut self.replaced) || other {
            (self.starts, self.ready, self.before) = (false, None, None);
            self.since = now;
            if pressed {
                self.forget();
            } else {
                self.lose(CHANGED);
            }
        }
        if frame == self.began {
            return (true, Says::Nothing);
        }
        if press == Press::Elsewhere {
            return (false, Says::Nothing);
        }
        if kept(ctx, place) {
            self.taken += 1;
            if self.taken <= HANDOVER {
                return (true, self.says(place, now));
            }
            // Someone who pressed something else knows why.
            if self.holds() && !pressed {
                return (false, Says::Lost(ELSEWHERE));
            }
            return (false, Says::Nothing);
        }
        self.taken = 0;
        let dropped = self.rest.why().is_some();
        let never = place.first == First::Never && press != Press::None;
        if press == Press::Into || never {
            self.rest.ends();
            if place.first == First::Unclear {
                // They see that screen, and type for it from now on.
                return (false, Says::Nothing);
            }
        }
        let stays = ctx.input_mut(|input| self.take(input, now));
        if dropped && self.rest.why().is_none() {
            // The next line can wait as long as the one before it. Someone who
            // began it saw the screen that is there.
            (self.since, self.ready, self.starts) = (now, None, false);
        }
        let free = press == Press::None && !stays;
        let goes_on = self.rest.why().is_some() || self.turn(ctx, place, now, free);
        let says = self.says(place, now);
        // The next key of a held Enter would go to the program.
        if goes_on || self.rest.down() || self.held.contains(&Key::Enter) {
            self.stay(ctx, place);
            return (true, says);
        }
        (false, says)
    }

    fn says(&mut self, place: &Place, now: f64) -> Says {
        match (std::mem::take(&mut self.tells), self.rest.why()) {
            (Says::Nothing, Some(_)) if place.first == First::Never => Says::Nothing,
            (Says::Nothing, Some(why)) => Says::Drops(why),
            (Says::Nothing, None) => match self.typed {
                // A terminal in sight that opens at once needs no note.
                Some(typed) if place.shows && now - typed < SOON => Says::Nothing,
                Some(_) if place.first == First::Unclear => Says::Unclear(self.count),
                Some(_) => Says::Waits(self.count),
                None => Says::Nothing,
            },
            (tells, _) => tells,
        }
    }

    /// Returns whether it goes on. `free` says that nothing in this frame
    /// comes before the words or takes the keyboard away.
    fn turn(&mut self, ctx: &Context, place: &Place, now: f64, free: bool) -> bool {
        if self.second {
            return self.lose(SECOND);
        }
        if self.letters > INPUT_BYTES || self.pasted > PASTE {
            return self.lose(TOO_MUCH);
        }
        if place.old {
            self.before = Some(place.row.clone());
        }
        let ready = match place.first {
            First::Never => {
                let holds = self.lose(GONE);
                if holds {
                    self.tells = Says::Lost(GONE);
                }
                return holds;
            }
            First::Asks => return self.lose(ASKS),
            First::Opens | First::Blank => {
                self.starts = true;
                false
            }
            // An agent that starts can still ask something.
            First::Unclear => !self.starts,
            First::Takes => true,
        };
        if ready {
            // An editor or a program that runs can be in the shell by now.
            if let Some(before) = self.before.take()
                && (before.is_none() || before != place.row)
            {
                return self.lose(CHANGED);
            }
            let since = *self.ready.get_or_insert(now);
            let focused = ctx.memory(|memory| memory.focused());
            if place.settled && focused.is_some() && focused == place.keyboard {
                if free {
                    self.hand_over(ctx);
                }
                return !free;
            }
            if now - since >= SOON {
                return self.lose(TOO_LONG);
            }
        } else {
            self.ready = None;
        }
        if now - self.since < place.most {
            return true;
        }
        // From now on the keys go to the screen that is there.
        let again = self.bare && !self.holds() && place.first == First::Unclear;
        let holds = self.lose(TOO_LONG);
        if again {
            self.tells = Says::Again;
        }
        holds
    }

    /// The words go nowhere, and neither does the rest of their line. Returns
    /// whether there were any.
    fn lose(&mut self, why: &'static str) -> bool {
        let holds = self.holds();
        if holds {
            self.rest.begins(why);
        }
        self.forget();
        holds
    }

    fn forget(&mut self) {
        self.events.clear();
        (self.letters, self.pasted, self.count) = (0, 0, 0);
        (self.ended, self.second, self.bare) = (false, false, false);
        self.typed = None;
    }

    /// Hands the words to this frame.
    fn hand_over(&mut self, ctx: &Context) {
        if self.ended {
            self.tells = Says::Stands;
        } else if self.bare && !self.holds() {
            self.tells = Says::Again;
        }
        let words = std::mem::take(&mut self.events);
        ctx.input_mut(|input| drop(input.events.splice(0..0, words)));
        self.forget();
    }

    /// Takes the words out of the input. Escape and the commands for a program
    /// stay there, and what someone wrote before them is over. Returns whether
    /// there was one.
    fn take(&mut self, input: &mut InputState, now: f64) -> bool {
        self.rest.drop(input);
        if self.rest.why().is_some() {
            return false;
        }
        let mut stays = false;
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
                Event::Key { .. } if self.composing => continue,
                Event::Key { key, modifiers, .. } => {
                    led = false;
                    self.held.retain(|held| held != key);
                    let chosen = std::mem::take(&mut chooses) || word;
                    let words = text || writes(*key, *modifiers);
                    if words && *key == Key::Enter {
                        self.held.push(Key::Enter);
                        if !chosen {
                            let line = self.holds();
                            self.ended |= line;
                            self.bare |= !line;
                        }
                        self.typed.get_or_insert(now);
                        continue;
                    }
                    let chord = modifiers.alt || modifiers.ctrl || modifiers.command;
                    if !words && (chord || *key == Key::Escape) {
                        self.forget();
                        stays = true;
                    }
                    words
                }
                Event::Text(_) if std::mem::take(&mut led) => continue,
                Event::Text(_) | Event::Paste(_) => true,
                Event::Ime(ime) => {
                    let written = written(ime);
                    self.composing = written && matches!(ime, ImeEvent::Preedit(_))
                        || self.composing && matches!(ime, ImeEvent::Enabled);
                    chooses |= written;
                    written || self.holds()
                }
                // On a Mac these are Cmd+C and Cmd+X, and Ctrl+C is a key.
                Event::Copy | Event::Cut if !cfg!(target_os = "macos") => {
                    self.forget();
                    stays = true;
                    false
                }
                _ => false,
            };
            if words {
                self.keep(event, now);
            } else {
                input.events.push(event);
            }
        }
        if !input.keys_down.contains(&Key::Enter) {
            self.held.retain(|held| *held != Key::Enter);
        }
        stays
    }

    fn keep(&mut self, event: Event, now: f64) {
        self.typed.get_or_insert(now);
        if self.ended {
            self.second |= !matches!(&event, Event::Ime(ime) if !written(ime));
            return;
        }
        match &event {
            Event::Paste(words) => {
                self.pasted += words.len();
                self.count += words.chars().count();
            }
            Event::Text(words) | Event::Ime(ImeEvent::Commit(words)) => {
                self.letters += words.len();
                self.count += words.chars().count();
            }
            Event::Ime(ImeEvent::Preedit(words)) => self.letters += words.len(),
            Event::Key {
                key: Key::Backspace,
                ..
            } => {
                self.letters += KEY;
                self.count = self.count.saturating_sub(1);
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
        let waits = self.typed.is_some() || self.ready.is_some();
        let wait = if waits { 50 } else { 500 };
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
