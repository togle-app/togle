//! The rest of a line whose beginning went nowhere. Alone it could be another
//! command, so it goes nowhere either, and its Enter with it.
use eframe::egui::{Event, ImeEvent, InputState, Key, Modifiers};

/// These keys write a line, or go through what someone wrote before.
pub(crate) fn writes(key: Key, modifiers: Modifiers) -> bool {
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

/// These events of an input method write something.
pub(crate) fn written(ime: &ImeEvent) -> bool {
    match ime {
        ImeEvent::Preedit(text) | ImeEvent::Commit(text) => !text.is_empty(),
        ImeEvent::Enabled | ImeEvent::Disabled => false,
    }
}

/// Ctrl+C leaves the line in a terminal and begins a new one.
pub(crate) fn interrupts(event: &Event) -> bool {
    matches!(event, Event::Key { key: Key::C, pressed: true, modifiers, .. }
        if modifiers.ctrl && !modifiers.alt && !modifiers.shift)
}

/// The window calls Ctrl+C a copy until a terminal has the keyboard. On a Mac
/// a copy is Cmd+C, which leaves no line.
fn copies(event: &Event) -> bool {
    matches!(event, Event::Copy) && !cfg!(target_os = "macos")
}

#[derive(Default)]
pub(crate) struct Rest {
    /// Why the beginning went nowhere, as long as the line goes on.
    why: Option<&'static str>,
    /// Someone is in the middle of a word that an input method writes.
    composing: bool,
    /// The Enter that ended the line is still down. Its repeats are no keys
    /// for the program.
    down: bool,
}

impl Rest {
    pub fn begins(&mut self, why: &'static str) {
        self.why = Some(why);
        self.composing = false;
    }

    /// Someone clicked into the terminal and types something new.
    pub fn ends(&mut self) {
        self.why = None;
    }

    pub fn why(&self) -> Option<&'static str> {
        self.why
    }

    pub fn down(&self) -> bool {
        self.down
    }

    /// Takes the line out of the input. Escape and the commands for a program
    /// stay, and so does all that follows its Enter.
    pub fn drop(&mut self, input: &mut InputState) {
        if self.why.is_none() && !self.down {
            return;
        }
        // An Enter beside a composed word chooses that word.
        let mut chooses = self.composing;
        let events = std::mem::take(&mut input.events);
        let mut events = events.into_iter().peekable();
        while let Some(event) = events.next() {
            let next = events.peek();
            let goes = match &event {
                Event::Key {
                    key: Key::Enter,
                    pressed,
                    repeat,
                    modifiers,
                    ..
                } if self.why.is_none() => {
                    let repeats = self.down && *pressed && *repeat;
                    self.down &= repeats;
                    !(repeats && writes(Key::Enter, *modifiers))
                }
                _ if self.why.is_none() => true,
                event if interrupts(event) || copies(event) => {
                    self.ends();
                    true
                }
                Event::Key { pressed: false, .. } => true,
                Event::Key { key, modifiers, .. } => {
                    let word = matches!(
                        next,
                        Some(Event::Ime(ImeEvent::Commit(_) | ImeEvent::Preedit(_)))
                    );
                    let text = matches!(next, Some(Event::Text(_)));
                    let line = text || writes(*key, *modifiers);
                    let chosen = std::mem::take(&mut chooses) || word || self.composing;
                    if line && *key == Key::Enter && !chosen {
                        (self.why, self.down) = (None, true);
                    }
                    !line
                }
                Event::Text(_) | Event::Paste(_) => false,
                Event::Ime(ime) => {
                    if let ImeEvent::Preedit(words) | ImeEvent::Commit(words) = ime {
                        chooses |= !words.is_empty();
                        self.composing = matches!(ime, ImeEvent::Preedit(_)) && !words.is_empty();
                    }
                    self.composing &= !matches!(ime, ImeEvent::Disabled);
                    false
                }
                _ => true,
            };
            if goes {
                input.events.push(event);
            }
        }
        self.down &= input.keys_down.contains(&Key::Enter);
    }
}
