//! What moves a terminal in its pane: the wheel, the handle beside the
//! screen, and a new size. This part only counts. It draws nothing and sends
//! nothing.
use eframe::egui::{Event, Key, Modifiers, MouseWheelUnit, Vec2};
use std::{ops::Range, time::Duration};
use togle_session::Wheel;

/// The furthest that a pane looks back.
pub(super) const HISTORY: u32 = 50_000;
/// How wide the place of the handle is.
pub(super) const TRACK: f32 = 10.;
/// The rows for one notch of a wheel.
const NOTCH: f32 = 3.;
/// How far a touchpad moves for one size of the letters.
const LETTER: f32 = 40.;

/// What the wheel did with one frame, up above zero.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Turned {
    pub rows: f32,
    /// The same with Shift, which always moves through the lines above.
    pub saved: f32,
    /// Sizes of the letters, with Ctrl.
    pub letters: f32,
}

/// A trackpad can announce a scroll phase without moving. Some systems
/// turn the wheel to the side while Shift is down.
pub(super) fn wheel_distance(delta: Vec2, modifiers: Modifiers) -> f32 {
    if !delta.is_finite() {
        0.
    } else if modifiers.shift && !modifiers.command && delta.x.abs() > delta.y.abs() {
        delta.x
    } else {
        delta.y
    }
}

/// `row` is the height of a row, and `page` the rows of the pane.
pub(super) fn turned(events: &[Event], row: f32, page: f32) -> Turned {
    let mut turned = Turned::default();
    for event in events {
        let Event::MouseWheel {
            unit,
            delta,
            modifiers,
        } = event
        else {
            continue;
        };
        let turn = wheel_distance(*delta, *modifiers);
        if turn == 0. {
            continue;
        }
        if modifiers.command {
            turned.letters += match unit {
                MouseWheelUnit::Point => turn / LETTER,
                MouseWheelUnit::Line | MouseWheelUnit::Page => turn,
            };
            continue;
        }
        let rows = match unit {
            MouseWheelUnit::Line => turn * NOTCH,
            MouseWheelUnit::Point => turn / row,
            MouseWheelUnit::Page => turn * page,
        };
        if modifiers.shift {
            turned.saved += rows;
        } else {
            turned.rows += rows;
        }
    }
    turned
}

/// Turns that were too small to do something. They count with the next ones.
#[derive(Default)]
pub(super) struct Turning {
    wheel: Wheel,
    rows: f64,
    letters: f64,
}

impl Turning {
    /// Whole steps for whoever takes the wheel.
    pub fn rows(&mut self, wheel: Wheel, turn: f32) -> i32 {
        if turn == 0. {
            return 0;
        }
        if self.wheel != wheel {
            self.wheel = wheel;
            self.rows = 0.;
        }
        steps(&mut self.rows, f64::from(turn) / f64::from(wheel.rows()))
    }

    pub fn letters(&mut self, turn: f32) -> i32 {
        steps(&mut self.letters, f64::from(turn))
    }
}

fn steps(rest: &mut f64, turn: f64) -> i32 {
    if turn == 0. || !turn.is_finite() {
        return 0;
    }
    // Someone who turns back does not first undo what is left.
    if *rest * turn < 0. {
        *rest = 0.;
    }
    *rest += turn;
    // Allow rounding in the original f32 events, without advancing a row
    // early or carrying an opposite-sign remainder into the next turn.
    let steps = (*rest + turn.signum() * f64::from(f32::EPSILON) * 4.).trunc();
    *rest -= steps;
    if *rest * turn < 0. {
        *rest = 0.;
    }
    steps as i32
}

/// Shift+Page traverses saved rows. Ctrl+Shift+Home/End go to either edge.
pub(super) fn history_key(event: &Event, page: i32) -> Option<i32> {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if !modifiers.shift || modifiers.alt {
        return None;
    }
    match (modifiers.command || modifiers.ctrl, key) {
        (false, Key::PageUp) => Some(page),
        (false, Key::PageDown) => Some(-page),
        (true, Key::Home) => Some(HISTORY as i32),
        (true, Key::End) => Some(-(HISTORY as i32)),
        _ => None,
    }
}

/// One size up or down for Ctrl with plus or minus, and 0 for the usual size.
pub(super) fn size_key(event: &Event) -> Option<i32> {
    let Event::Key {
        key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    if !modifiers.command || modifiers.alt {
        return None;
    }
    match key {
        // Many keyboards have plus above the equals sign.
        Key::Plus | Key::Equals => Some(1),
        // Ctrl+Shift+Minus is Ctrl+_, which programs use to undo.
        Key::Minus if !modifiers.shift => Some(-1),
        Key::Num0 if !modifiers.shift => Some(0),
        _ => None,
    }
}

/// The place for the handle beside a screen.
pub(super) struct Bar {
    /// How tall the place is.
    pub track: f32,
    /// The rows above the screen, and the rows on it.
    pub above: u32,
    pub shown: u32,
}

impl Bar {
    fn tall(&self) -> f32 {
        const LEAST: f32 = 28.;
        let share = self.shown as f32 / (self.above + self.shown) as f32;
        (self.track * share).max(LEAST).min(self.track)
    }

    /// From its top to its bottom, when the screen looks so many rows back.
    pub fn handle(&self, back: u32) -> Range<f32> {
        let tall = self.tall();
        let share = back.min(self.above) as f32 / self.above as f32;
        let top = (self.track - tall) * (1. - share);
        top..top + tall
    }

    /// How many rows back the screen looks with the handle at this height.
    pub fn back(&self, top: f32) -> u32 {
        let room = (self.track - self.tall()).max(1.);
        let share = 1. - (top / room).clamp(0., 1.);
        (share * self.above as f32).round() as u32
    }

    pub fn movable(&self) -> bool {
        self.track - self.tall() >= 1.
    }
}

/// Holds a new size back until the pane and its letters stop changing.
#[derive(Default)]
pub(super) struct Fitting {
    size: Option<(u16, u16)>,
    /// When the program got it.
    told: f64,
    /// A newer size, and since when it is the same.
    next: Option<((u16, u16), f64)>,
}

impl Fitting {
    pub const REST: Duration = Duration::from_millis(150);
    /// The same while someone holds the edge that changes the size.
    const HELD: Duration = Duration::from_millis(1500);
    /// How long a program can take to draw its screen for a new size.
    const REDRAW: f64 = 2.;

    /// Whether the program can have this size now.
    pub fn rests(&mut self, size: (u16, u16), now: f64, held: bool) -> bool {
        if self.size == Some(size) {
            self.next = None;
            return true;
        }
        let since = match self.next {
            Some((next, since)) if next == size => since,
            _ => now,
        };
        let wait = if held { Self::HELD } else { Self::REST };
        // The first size does not wait.
        if self.size.is_some() && now - since < wait.as_secs_f64() {
            self.next = Some((size, since));
            return false;
        }
        self.size = Some(size);
        self.told = now;
        self.next = None;
        true
    }

    /// The screen is not the one for the pane yet, but it soon will be.
    pub fn redraws(&self, drawn: (u16, u16), now: f64) -> bool {
        self.next.is_some() || (self.size != Some(drawn) && now - self.told < Self::REDRAW)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    fn wheel(unit: MouseWheelUnit, delta: Vec2, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit,
            delta,
            modifiers,
        }
    }

    fn lines(turn: f32, modifiers: Modifiers) -> Event {
        wheel(MouseWheelUnit::Line, vec2(0., turn), modifiers)
    }

    #[test]
    fn one_notch_is_three_rows_and_a_touchpad_moves_by_its_own_length() {
        let none = Modifiers::NONE;
        let rows = |event| turned(&[event], 15., 40.).rows;
        assert_eq!(rows(lines(1., none)), 3.);
        assert_eq!(rows(lines(-2., none)), -6.);
        assert_eq!(rows(wheel(MouseWheelUnit::Point, vec2(0., 30.), none)), 2.);
        assert_eq!(rows(wheel(MouseWheelUnit::Page, vec2(0., -1.), none)), -40.);
        // A turn to the side is not for a terminal.
        assert_eq!(rows(wheel(MouseWheelUnit::Point, vec2(50., 0.), none)), 0.);

        let shift = [
            lines(1., Modifiers::SHIFT),
            wheel(MouseWheelUnit::Line, vec2(1., 0.), Modifiers::SHIFT),
        ];
        let both = turned(&shift, 15., 40.);
        assert_eq!((both.rows, both.saved, both.letters), (0., 6., 0.));
        let ctrl = [
            lines(1., Modifiers::COMMAND),
            wheel(MouseWheelUnit::Point, vec2(0., 20.), Modifiers::COMMAND),
        ];
        let both = turned(&ctrl, 15., 40.);
        assert_eq!((both.rows, both.saved, both.letters), (0., 0., 1.5));
    }

    #[test]
    fn small_turns_add_up_to_whole_rows() {
        let mut turning = Turning::default();
        let mut moved = |turn| turning.rows(Wheel::History, turn);
        let slow: Vec<_> = (0..9).map(|_| moved(1. / 3.)).collect();
        assert_eq!(slow, [0, 0, 1, 0, 0, 1, 0, 0, 1]);
        assert_eq!(moved(2.6), 2);
        assert_eq!(moved(0.), 0);
        assert_eq!(moved(0.5), 1);
        // Turned back: nothing of the last turn is in the way.
        assert_eq!(moved(0.9), 1);
        assert_eq!(moved(-1.), -1);
        let total: i32 = (0..1000).map(|_| moved(-0.07)).sum();
        assert_eq!(total, -70);
    }

    #[test]
    fn fractional_motion_never_borrows_the_next_row_or_poisons_the_next_event() {
        let mut turning = Turning::default();
        let mut moved = |turn| turning.rows(Wheel::History, turn);
        assert_eq!(moved(0.9995), 0);
        assert_eq!(moved(f32::NAN), 0);
        assert_eq!(moved(0.0005), 1);
        assert_eq!(moved(f32::INFINITY), 0);
        assert_eq!(moved(-1.), -1);
        let diagonal = wheel(MouseWheelUnit::Point, vec2(15., -2.), Modifiers::SHIFT);
        assert_eq!(turned(&[diagonal], 15., 40.).saved, 1.);
    }

    #[test]
    fn most_programs_get_one_step_of_the_mouse_for_three_rows() {
        let mut turning = Turning::default();
        assert_eq!(turning.rows(Wheel::Mouse, 3.), 1);
        assert_eq!(turning.rows(Wheel::Mouse, 1.5), 0);
        assert_eq!(turning.rows(Wheel::Mouse, 1.5), 1);
        assert_eq!(turning.rows(Wheel::Mouse, 2.), 0);
        assert_eq!(turning.rows(Wheel::Codex, 3.), 3);
        // What is left is not for the next one who takes the wheel.
        assert_eq!(turning.rows(Wheel::Arrows, 0.5), 0);
        assert_eq!(turning.rows(Wheel::Arrows, -3.), -3);
        assert_eq!(turning.letters(0.5), 0);
        assert_eq!(turning.letters(0.5), 1);
    }

    #[test]
    fn ctrl_with_plus_minus_and_zero_changes_the_letters() {
        let press = |key, modifiers| {
            size_key(&Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            })
        };
        let (ctrl, shift) = (Modifiers::COMMAND, Modifiers::SHIFT);
        assert_eq!(press(Key::Plus, ctrl), Some(1));
        assert_eq!(press(Key::Equals, ctrl | shift), Some(1));
        assert_eq!(press(Key::Minus, ctrl), Some(-1));
        assert_eq!(press(Key::Num0, ctrl), Some(0));
        for (key, modifiers) in [
            (Key::Minus, ctrl | shift),
            (Key::Minus, Modifiers::NONE),
            (Key::Num0, ctrl | Modifiers::ALT),
            (Key::C, ctrl),
        ] {
            assert_eq!(press(key, modifiers), None, "{key:?} {modifiers:?}");
        }
    }

    #[test]
    fn the_handle_and_the_lines_move_together() {
        let bar = Bar {
            track: 400.,
            above: 300,
            shown: 100,
        };
        assert_eq!(bar.handle(0), 300.0..400.);
        assert_eq!(bar.handle(300), 0.0..100.);
        assert_eq!(bar.handle(150), 150.0..250.);
        for back in [0, 1, 42, 150, 299, 300] {
            assert_eq!(bar.back(bar.handle(back).start), back);
        }
        assert_eq!((bar.back(-50.), bar.back(900.)), (300, 0));
        // A long history leaves a handle that a person can still catch.
        let long = Bar {
            above: HISTORY,
            ..bar
        };
        let handle = long.handle(20_000);
        assert!(handle.end - handle.start >= 28. && handle.end <= 400.);
        // Every pixel is many rows there. The two ends are still reached.
        assert_eq!(long.back(long.handle(0).start), 0);
        assert_eq!(long.back(0.), HISTORY);
        let small = Bar { track: 20., ..long };
        assert_eq!(small.handle(7), 0.0..20.);
        assert!(!small.movable());
    }

    #[test]
    fn a_program_gets_a_new_size_once() {
        let mut fitting = Fitting::default();
        let first = (100, 30);
        assert!(fitting.rests(first, 0., false) && fitting.rests(first, 0.1, false));
        // Someone drags the edge for two seconds, and lets go of it.
        let mut told = std::collections::BTreeSet::new();
        for step in 1..80_u16 {
            let (now, held) = (1. + f64::from(step) * 0.05, step <= 40);
            let size = (100 - step.min(35), 30);
            if fitting.rests(size, now, held) {
                assert!(!held, "{size:?} at {now}");
                told.insert(size);
            }
        }
        assert_eq!(told.into_iter().collect::<Vec<_>>(), [(65, 30)]);

        // Letters that grow and shrink again leave the program alone.
        let before = fitting.told;
        assert!(!fitting.rests((70, 26), 6., false));
        assert!(fitting.rests((65, 30), 6.05, false));
        assert_eq!(fitting.told, before);

        // Someone who holds the edge still wants to see what it does.
        assert!(!fitting.rests((40, 30), 7., true));
        assert!(!fitting.rests((40, 30), 8., true));
        assert!(fitting.rests((40, 30), 8.6, true));
    }

    #[test]
    fn letters_keep_their_size_while_a_program_draws_anew() {
        let mut fitting = Fitting::default();
        fitting.rests((100, 30), 0., false);
        assert!(fitting.redraws((80, 24), 0.5));
        assert!(!fitting.redraws((100, 30), 0.5));
        // Its host gives the program another size than the pane has.
        assert!(!fitting.redraws((80, 24), 2.5));
        assert!(!fitting.rests((90, 27), 3., false));
        assert!(fitting.redraws((100, 30), 3.1));
        assert!(fitting.rests((90, 27), 3.2, false));
        assert!(fitting.redraws((100, 30), 3.3));
        assert!(!fitting.redraws((90, 27), 3.4));
    }
}
