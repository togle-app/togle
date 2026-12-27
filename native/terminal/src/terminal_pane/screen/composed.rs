//! The word that someone is still composing with an input method. The program
//! gets it only when it is finished, so the terminal draws it until then.
use crate::enter::writes;
use eframe::egui::{Event, ImeEvent};
use togle_native_terminal::{Frame, ahead::caret::Caret};
use unicode_width::UnicodeWidthStr as _;

/// A program shows a finished word within this many seconds, or not at all.
const SHOWS: f64 = 1.;

type At = (u16, u16);

#[derive(Default)]
pub(super) struct Composed {
    caret: Caret,
    word: String,
    /// Where it began. The list of candidates stays there until it is finished.
    began: Option<At>,
    /// Finished words that the screen doesn't show yet. The next one comes
    /// behind them.
    sent: Option<Sent>,
}

struct Sent {
    from: At,
    cells: u16,
    at: f64,
}

/// Where the list of candidates stands, and where the word does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Places {
    pub list: At,
    pub word: At,
}

impl Composed {
    pub fn word(&self) -> &str {
        &self.word
    }

    /// The word is finished, or nobody goes on with it.
    pub fn ends(&mut self) {
        self.word.clear();
        self.began = None;
    }

    /// `events` go to the program that shows `frame`. `now` is in seconds.
    pub fn follow(&mut self, frame: &Frame, events: &[Event], now: f64) -> Option<Places> {
        let found = self.caret.find(frame, now)?;
        let last = frame.rows.first()?.len().saturating_sub(1) as u16;
        self.shown(found.at, now);
        let next = |sent: &Option<Sent>| {
            let cells = sent.as_ref().map_or(0, |sent| sent.cells);
            (found.at.0.saturating_add(cells).min(last), found.at.1)
        };
        let mut finished = None;
        for event in events {
            match event {
                Event::Ime(ImeEvent::Preedit(word)) if !word.is_empty() => {
                    self.word.clone_from(word);
                    self.began.get_or_insert_with(|| next(&self.sent));
                }
                Event::Ime(ImeEvent::Preedit(_) | ImeEvent::Disabled) => self.ends(),
                Event::Ime(ImeEvent::Commit(word)) => {
                    self.ends();
                    self.sends(word, found.at, now);
                    finished = Some(word);
                }
                // Some systems report a finished word as a text as well.
                Event::Text(text) if finished.take() != Some(text) => {
                    self.sends(text, found.at, now);
                }
                Event::Paste(_) => self.sent = None,
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if self.word.is_empty()
                    && (writes(*key, *modifiers) || modifiers.ctrl || modifiers.alt) =>
                {
                    self.sent = None;
                }
                _ => {}
            }
        }
        let next = next(&self.sent);
        let list = self.began.unwrap_or(next);
        Some(Places {
            list,
            // The box of an agent moves while the agent works. Its letters go
            // with it.
            word: if found.boxed { next } else { list },
        })
    }

    fn sends(&mut self, words: &str, from: At, now: f64) {
        let cells = u16::try_from(words.width()).unwrap_or(u16::MAX);
        let sent = self.sent.get_or_insert(Sent {
            from,
            cells: 0,
            at: now,
        });
        sent.cells = sent.cells.saturating_add(cells);
        sent.at = now;
    }

    /// The cursor moves on when the screen shows those words.
    fn shown(&mut self, (x, y): At, now: f64) {
        let Some(sent) = &mut self.sent else { return };
        let (from, row) = sent.from;
        let shown = x.checked_sub(from).filter(|_| row == y);
        sent.cells = shown.map_or(0, |shown| sent.cells.saturating_sub(shown));
        sent.from.0 = x;
        if sent.cells == 0 || !(0. ..SHOWS).contains(&(now - sent.at)) {
            self.sent = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::drawn;

    fn part(word: &str) -> Event {
        Event::Ime(ImeEvent::Preedit(word.into()))
    }

    /// What Windows sends when a Korean word ends and the next one begins.
    fn next(word: &str, part: &str) -> Vec<Event> {
        [
            ImeEvent::Preedit(String::new()),
            ImeEvent::Commit(word.into()),
            ImeEvent::Disabled,
            ImeEvent::Enabled,
            ImeEvent::Preedit(part.into()),
        ]
        .map(Event::Ime)
        .into()
    }

    #[test]
    fn the_next_word_comes_behind_one_that_the_screen_does_not_show_yet() {
        let mut composed = Composed::default();
        let mut at = |cursor, events: &[Event], now| {
            let mut frame = drawn(&["$ |"]);
            frame.cursor = Some((cursor, 0));
            let places = composed.follow(&frame, events, now).unwrap();
            assert_eq!(places.list, places.word);
            places.list.0
        };
        assert_eq!(at(2, &[part("ㅎ")], 0.), 2);
        assert_eq!(at(2, &[part("한")], 0.1), 2);
        assert_eq!(at(2, &next("한", "ㄱ"), 0.2), 4);
        assert_eq!(at(2, &next("구", "ㅇ"), 0.3), 6);
        // The screen shows the first one, and then the other one.
        for cursor in [4, 6] {
            assert_eq!(at(cursor, &[part("어")], 0.4), 6);
        }
        // This one never showed, as in a prompt for a password.
        assert_eq!(at(6, &[Event::Ime(ImeEvent::Commit("어".into()))], 0.5), 8);
        assert_eq!(at(6, &[], 2.), 6);
        // The system can report a finished word twice.
        let twice = [
            Event::Ime(ImeEvent::Commit("에".into())),
            Event::Text("에".into()),
        ];
        assert_eq!(at(6, &twice, 3.), 8);
        // Nobody knows the end of the row for this one.
        assert_eq!(at(39, &[Event::Text("a".into()), part("ㅎ")], 4.), 39);
    }

    #[test]
    fn a_word_goes_with_the_box_and_its_list_stays() {
        let edge = "─".repeat(40);
        let mut composed = Composed::default();
        let mut follow = |above, events: &[Event]| {
            let mut rows = vec!["● Works"; above];
            rows.extend([&edge, "› |", &edge]);
            composed.follow(&drawn(&rows), events, 0.).unwrap()
        };
        let first = follow(1, &[part("に")]);
        assert_eq!((first.list, first.word), ((2, 2), (2, 2)));
        let moved = follow(4, &[part("にほ")]);
        assert_eq!((moved.list, moved.word), ((2, 2), (2, 5)));
        let ended = follow(4, &[Event::Ime(ImeEvent::Disabled)]);
        assert_eq!((ended.list, ended.word), ((2, 5), (2, 5)));
    }
}
