//! What the wheel does in a terminal. A program that fills the screen, such
//! as an editor, keeps no lines above it. It takes the wheel itself.
use serde::{Deserialize, Serialize};

/// More steps than one turn of a wheel makes.
const MOST: u32 = 60;
/// The last column and row that a report in single bytes can name.
const LAST_BYTE: u16 = 94;

/// How the program on the screen takes the wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wheel {
    /// It asked for the mouse, with the cell in digits.
    Mouse,
    /// It asked for the mouse the old way, with a byte for each number.
    MouseBytes,
    /// It fills the screen, and the arrow keys move it.
    Arrows,
    /// The same, with the arrow keys in the form that it chose.
    Keypad,
    /// It leaves the wheel alone, so the wheel moves through the lines above.
    /// So does a host that says nothing, or something newer.
    #[default]
    #[serde(other)]
    History,
}

impl Wheel {
    pub fn is_history(&self) -> bool {
        *self == Self::History
    }

    /// The rows that a wheel turns for one step. Programs move about three
    /// lines for each report of the mouse.
    pub fn rows(self) -> f32 {
        match self {
            Self::Mouse | Self::MouseBytes => 3.,
            Self::Arrows | Self::Keypad | Self::History => 1.,
        }
    }

    /// What the program gets for these steps, up above zero. `cell` counts
    /// from the top left. None when the wheel belongs to the lines above.
    pub fn keys(self, steps: i32, cell: (u16, u16)) -> Option<String> {
        let up = steps > 0;
        let (x, y) = cell;
        let step = match self {
            Self::History => return None,
            Self::Mouse => {
                let button = if up { 64 } else { 65 };
                format!(
                    "\x1b[<{button};{};{}M",
                    x.saturating_add(1),
                    y.saturating_add(1)
                )
            }
            Self::MouseBytes => {
                let byte = |place: u16| char::from(33 + place.min(LAST_BYTE) as u8);
                let button = if up { '`' } else { 'a' };
                format!("\x1b[M{button}{}{}", byte(x), byte(y))
            }
            Self::Arrows => (if up { "\x1b[A" } else { "\x1b[B" }).to_owned(),
            Self::Keypad => (if up { "\x1bOA" } else { "\x1bOB" }).to_owned(),
        };
        Some(step.repeat(steps.unsigned_abs().min(MOST) as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_gets_the_wheel_in_the_form_it_asked_for() {
        assert_eq!(Wheel::History.keys(3, (0, 0)), None);
        let sent = |wheel: Wheel, steps| wheel.keys(steps, (4, 9)).unwrap();
        assert_eq!(sent(Wheel::Mouse, 2), "\x1b[<64;5;10M\x1b[<64;5;10M");
        assert_eq!(sent(Wheel::Mouse, -1), "\x1b[<65;5;10M");
        assert_eq!(sent(Wheel::MouseBytes, 1), "\x1b[M`%*");
        assert_eq!(sent(Wheel::Arrows, -2), "\x1b[B\x1b[B");
        assert_eq!(sent(Wheel::Keypad, 1), "\x1bOA");
        assert_eq!(sent(Wheel::Mouse, 0), "");
        // A report in bytes stays plain text at the far end of a wide screen.
        let far = Wheel::MouseBytes.keys(1, (400, 300)).unwrap();
        assert!(far.is_ascii() && far.len() == 6);
        assert_eq!(sent(Wheel::Arrows, i32::MIN).len(), 3 * MOST as usize);
    }

    #[test]
    fn an_unknown_answer_leaves_the_lines_above() {
        let read = |text: &str| serde_json::from_str::<Wheel>(text).unwrap();
        assert_eq!(read("\"mouse\""), Wheel::Mouse);
        assert_eq!(read("\"mouse_bytes\""), Wheel::MouseBytes);
        assert_eq!(read("\"something_newer\""), Wheel::History);
        assert_eq!(serde_json::to_string(&Wheel::Keypad).unwrap(), "\"keypad\"");
    }
}
