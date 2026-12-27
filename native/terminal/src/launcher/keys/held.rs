//! What someone types and clicks right after a frame that failed. Egui takes the
//! open dialogs and the places of the buttons from the frame before, and a
//! failed one had none. So the next frame runs without events, and they come
//! with the one after it. Otherwise a letter for a dialog would go into the
//! terminal below it.
use eframe::egui::{Event, ImeEvent, RawInput, TouchPhase};

#[derive(Default)]
pub struct Held {
    /// The last frame failed.
    failed: bool,
    /// This frame runs without events.
    waits: bool,
    /// Another page opened, and nobody has seen it yet.
    left: bool,
    events: Vec<Event>,
    /// What went up in the input of this frame, until egui has it.
    ends: Vec<Event>,
}

impl Held {
    /// Runs first in a frame. False when its events wait for the next one.
    pub fn begin(&mut self, input: &mut RawInput) -> bool {
        self.waits = std::mem::take(&mut self.failed);
        self.ends.clear();
        self.events.append(&mut input.events);
        if self.waits {
            if self.left {
                self.events.retain(ends);
            }
            return false;
        }
        self.left = false;
        std::mem::swap(&mut self.events, &mut input.events);
        let up = input.events.iter().filter(|event| goes_up(event));
        self.ends.extend(up.cloned());
        true
    }

    /// Egui has the input of this frame. Returns whether the next one has to
    /// come soon.
    pub fn arrived(&mut self) -> bool {
        self.ends.clear();
        self.waits
    }

    /// The frame failed, `in_a_row` counts from 1. Egui gets an event once at
    /// most, so none can fail every frame. When the frame without events fails
    /// too, only what ends something waits on.
    pub fn failed(&mut self, in_a_row: u32) {
        self.failed = true;
        if in_a_row > 1 {
            self.events.retain(ends);
        }
        self.events.append(&mut self.ends);
    }

    /// Another page opens in place of the one that failed. Until it shows, what
    /// someone clicks is still for the old one.
    pub fn leave_page(&mut self) {
        self.left = true;
    }
}

/// Without these something would stay held down, or the window would think that
/// it still has the keyboard.
fn ends(event: &Event) -> bool {
    match event {
        Event::Key { pressed, .. } => !pressed,
        Event::WindowFocused(_) => true,
        _ => goes_up(event),
    }
}

/// The same without the keys, which `Keys` lets go by itself.
fn goes_up(event: &Event) -> bool {
    match event {
        Event::PointerButton { pressed, .. } => !pressed,
        Event::Touch { phase, .. } => matches!(phase, TouchPhase::End | TouchPhase::Cancel),
        Event::Ime(ImeEvent::Preedit(text)) => text.is_empty(),
        Event::Ime(ImeEvent::Disabled) | Event::PointerGone => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Key, Modifiers, PointerButton, pos2};

    fn text(text: &str) -> Event {
        Event::Text(text.into())
    }

    fn key(pressed: bool) -> Event {
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn button(pressed: bool) -> Event {
        Event::PointerButton {
            pos: pos2(5., 5.),
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Returns what egui gets in this frame.
    fn frame(held: &mut Held, events: Vec<Event>) -> Vec<Event> {
        let mut input = RawInput {
            events,
            ..RawInput::default()
        };
        let comes = held.begin(&mut input);
        assert_eq!(held.arrived(), !comes, "nothing else asks for a frame");
        input.events
    }

    #[test]
    fn what_comes_after_a_failed_frame_waits_for_one_frame_in_its_order() {
        let mut held = Held::default();
        assert_eq!(frame(&mut held, vec![text("a")]), [text("a")]);
        held.failed(1);
        let word = [
            Event::Ime(ImeEvent::Enabled),
            Event::Ime(ImeEvent::Preedit("に".into())),
            Event::Ime(ImeEvent::Preedit(String::new())),
            Event::Ime(ImeEvent::Commit("日".into())),
            key(true),
            key(false),
        ];
        assert!(frame(&mut held, word.to_vec()).is_empty());
        let all = [&word[..], &[text("b")]].concat();
        assert_eq!(frame(&mut held, vec![text("b")]), all);
        assert!(frame(&mut held, vec![]).is_empty(), "only once");
    }

    #[test]
    fn of_several_failures_in_a_row_only_what_ends_something_is_left() {
        let mut held = Held::default();
        held.failed(1);
        let up = [
            key(false),
            button(false),
            Event::PointerGone,
            Event::Ime(ImeEvent::Preedit(String::new())),
            Event::Ime(ImeEvent::Disabled),
            Event::WindowFocused(false),
        ];
        let down = [key(true), text("a"), button(true)];
        let paste = Event::Paste("words".into());
        let commit = Event::Ime(ImeEvent::Commit("日".into()));
        let events = [&down[..], &up, &[paste, commit]].concat();
        assert!(frame(&mut held, events).is_empty());
        for nth in 2..50 {
            held.failed(nth);
            assert!(frame(&mut held, down.to_vec()).is_empty());
        }
        // The last frame was a good one, so what came with it counts.
        let all = [&up[..], &down].concat();
        assert_eq!(frame(&mut held, vec![]), all);
    }

    #[test]
    fn events_that_fail_a_frame_never_come_again() {
        let mut held = Held::default();
        held.failed(1);
        let events = [key(true), key(false), button(true), button(false)];
        assert!(frame(&mut held, events.to_vec()).is_empty());
        assert_eq!(frame(&mut held, vec![]), events);
        held.failed(1);
        for _ in 0..3 {
            assert!(frame(&mut held, vec![]).is_empty());
        }
    }

    #[test]
    fn a_button_that_went_up_comes_until_egui_has_it() {
        let mut held = Held::default();
        // A frame that fails before egui has its input.
        let unseen = |held: &mut Held| {
            let mut input = RawInput::default();
            held.begin(&mut input);
            held.failed(1);
            input.events
        };
        held.failed(1);
        let events = [text("a"), button(false)];
        assert!(frame(&mut held, events.to_vec()).is_empty());
        assert_eq!(unseen(&mut held), events);
        for _ in 0..3 {
            assert!(frame(&mut held, vec![]).is_empty());
            assert_eq!(unseen(&mut held), [button(false)]);
        }
        assert!(frame(&mut held, vec![]).is_empty());
        assert_eq!(frame(&mut held, vec![]), [button(false)]);
        assert!(frame(&mut held, vec![]).is_empty());
    }

    #[test]
    fn a_click_for_a_page_that_closed_reaches_no_other_page() {
        let mut held = Held::default();
        let click = || vec![button(true), button(false)];
        held.failed(3);
        held.leave_page();
        assert!(frame(&mut held, click()).is_empty());
        // The new page fails too, so the old one is still in view.
        held.failed(4);
        assert!(frame(&mut held, click()).is_empty());
        let all = [button(false), button(false), text("b")];
        assert_eq!(frame(&mut held, vec![text("b")]), all);
        // Now the new page is there.
        held.failed(1);
        assert!(frame(&mut held, click()).is_empty());
        assert_eq!(frame(&mut held, vec![]), click());
    }
}
