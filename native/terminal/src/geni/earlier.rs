//! A separate Windows-only reading view. The old thread is never appended
//! to Geni's messages, sent as context, or exposed to a paired computer.
use super::{panel::Act, screen_name};
use eframe::egui::{Context, Id};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use togle_native_terminal::{
    pages::geni::{Answer, Button, Part, Reading, Turn},
    view::Look,
};
use togle_session::{GeniScreen, geni_history::Entry};

type Saved = Vec<(Entry, Option<GeniScreen>)>;

#[derive(Default)]
pub(super) struct Earlier {
    opened: bool,
    read: bool,
    failed: bool,
    pending: Option<Receiver<Option<Saved>>>,
    rows: Saved,
}

impl Earlier {
    pub fn close(&mut self) {
        self.opened = false;
    }

    /// Shows the old conversation, or the one of today again.
    pub fn show(&mut self, open: bool) {
        self.opened = open;
    }

    /// A test draws the panel without the conversation of the person who runs
    /// it.
    #[cfg(test)]
    pub fn read_nothing(&mut self) {
        self.read = true;
    }

    /// Reads it once, when the panel is open for the first time.
    pub fn load(&mut self, ctx: &Context) {
        if !self.read {
            self.read = true;
            let (tx, rx) = mpsc::sync_channel(1);
            let ctx = ctx.clone();
            self.pending = Some(rx);
            let _ = std::thread::Builder::new()
                .name("togle-earlier-chat".into())
                .spawn(move || {
                    let _ = tx.send(togle_native_host::earlier_geni().ok());
                    ctx.request_repaint();
                });
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Some(saved)) => self.prepare(saved),
                Ok(None) | Err(TryRecvError::Disconnected) => self.failed = true,
                Err(TryRecvError::Empty) => return,
            }
            self.pending = None;
        }
    }

    fn prepare(&mut self, saved: Saved) {
        self.rows = saved
            .into_iter()
            .map(|(entry, screen)| (entry, screen.filter(|screen| opens(*screen))))
            .collect();
    }

    /// The words of the button that opens it, when there is one.
    pub fn button(&self) -> Option<&'static str> {
        (!self.rows.is_empty()).then_some("Earlier on this PC")
    }

    pub fn problem(&self) -> Option<&'static str> {
        self.failed
            .then_some("The earlier conversation couldn’t be opened on this PC.")
    }

    /// The conversation while it is open. Nobody can go on with it, and it
    /// has no proposals.
    pub fn reading<'a>(&self) -> Option<Reading<'a, Act>> {
        if !self.opened || self.rows.is_empty() {
            return None;
        }
        let turns = self.rows.iter().enumerate();
        let turns = turns.map(|(index, (entry, screen))| {
            let key = Id::new(("earlier", index));
            let mut parts = vec![Part::Prose(key, entry.answer.clone())];
            parts.extend(screen.map(|screen| {
                let words = format!("Open {}", screen_name(screen));
                Part::Button(Button::new(Look::Soft, words, Act::Screen(screen)))
            }));
            Turn {
                question: Some(entry.question.clone()),
                answer: Answer::Open(parts),
                copy: false,
            }
        });
        Some(Reading {
            title: "Earlier on this PC".to_owned(),
            note: "Read-only · Saved on this computer".to_owned(),
            turns: turns.collect(),
        })
    }
}

/// A page to look at. None of these starts anything.
fn opens(screen: GeniScreen) -> bool {
    matches!(
        screen,
        GeniScreen::Inbox | GeniScreen::Meetings | GeniScreen::Tasks | GeniScreen::Agents
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_history_is_explicit_read_only_and_never_starts_a_saved_action() {
        let mut earlier = Earlier {
            read: true,
            ..Default::default()
        };
        let entry = |id: &str| Entry {
            id: id.to_owned(),
            at: 1000,
            question: "Private question".into(),
            answer: "Earlier reply".into(),
            model: Some("Sample".into()),
        };
        earlier.prepare(vec![
            (entry("a"), Some(GeniScreen::Inbox)),
            (entry("b"), Some(GeniScreen::GithubSetup)),
        ]);
        assert_eq!(earlier.button(), Some("Earlier on this PC"));
        for open in [false, true, false] {
            earlier.show(open);
            let reading = earlier.reading();
            assert_eq!(reading.is_some(), open);
            let Some(reading) = reading else { continue };
            assert_eq!(reading.note, "Read-only · Saved on this computer");
            let does = |turn: &Turn<'_, Act>| {
                let Answer::Open(parts) = &turn.answer else {
                    panic!("an old answer is always open");
                };
                let acts = parts.iter().filter_map(|part| match part {
                    Part::Button(button) => Some(button.press.clone()),
                    Part::Prose(..) => None,
                    _ => panic!("only words and a button"),
                });
                acts.collect::<Vec<_>>()
            };
            // Only a page that shows something can open. Setup can't start.
            assert_eq!(does(&reading.turns[0]), [Act::Screen(GeniScreen::Inbox)]);
            assert!(does(&reading.turns[1]).is_empty());
            assert!(!reading.turns.iter().any(|turn| turn.copy));
        }
        assert!(Earlier::default().button().is_none());
    }
}
