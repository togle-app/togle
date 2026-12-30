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
    /// A viewer can scroll, click, or focus the terminal without taking
    /// over its grid. These reports travel in the same batches as typing.
    /// Wheel arrows and identical keys on a keyboard are indistinguishable.
    pub fn navigation_only(input: &str) -> bool {
        let mut bytes = input.as_bytes();
        while !bytes.is_empty() {
            bytes = match bytes {
                [27, b'[' | b'O', b'A'..=b'D', rest @ ..] => rest,
                [27, b'[', b'I' | b'O', rest @ ..] => rest,
                [27, b'[', b'5' | b'6', b'~', rest @ ..] => rest,
                [27, b'[', b'M', _, _, _, rest @ ..] => rest,
                [27, b'[', b'<', report @ ..] => {
                    let end = report
                        .iter()
                        .take_while(|&&b| b.is_ascii_digit() || b == b';')
                        .count();
                    let [b'M' | b'm', rest @ ..] = &report[end..] else {
                        return false;
                    };
                    rest
                }
                _ => return false,
            };
        }
        true
    }

    pub fn is_history(&self) -> bool {
        *self == Self::History
    }

    /// A primary click at a zero-based cell. Only call this when the live
    /// program explicitly enabled mouse reporting.
    pub fn click(self, (x, y): (u16, u16)) -> Option<String> {
        match self {
            Self::Mouse => {
                let x = u32::from(x) + 1;
                let y = u32::from(y) + 1;
                Some(format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m"))
            }
            Self::MouseBytes if x <= LAST_BYTE && y <= LAST_BYTE => {
                let x = char::from(33 + x as u8);
                let y = char::from(33 + y as u8);
                Some(format!("\x1b[M {x}{y}\x1b[M#{x}{y}"))
            }
            _ => None,
        }
    }

    /// What the program gets when the wheel turns over this many rows, up
    /// above zero. It gets one step for each row, as in any terminal, and
    /// decides itself how far it goes. `cell` counts from the top left. None
    /// when the wheel belongs to the lines above.
    pub fn keys(self, rows: i32, (x, y): (u16, u16)) -> Option<String> {
        let up = rows > 0;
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
        Some(step.repeat(rows.unsigned_abs().min(MOST) as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_in_a_batch_does_not_hide_real_typing() {
        let mut batch = String::from("\x1b[I\x1b[D\x1bOC\x1b[5~\x1b[6~");
        for mode in [
            Wheel::Mouse,
            Wheel::MouseBytes,
            Wheel::Arrows,
            Wheel::Keypad,
        ] {
            for rows in [-4, 2] {
                batch += &mode.keys(rows, (30, 97)).unwrap();
            }
            if let Some(click) = mode.click((90, 15)) {
                batch += &click;
            }
            assert!(Wheel::navigation_only(&batch));
        }
        for key in ["x", "\r", "\x1b", "東京", "\x1b[200~text\x1b[201~"] {
            assert!(!Wheel::navigation_only(&format!("{batch}{key}{batch}")));
        }
    }

    #[test]
    fn a_click_reports_its_exact_cell_and_releases_the_button() {
        assert_eq!(
            Wheel::Mouse.click((113, 27)).as_deref(),
            Some("\x1b[<0;114;28M\x1b[<0;114;28m")
        );
        assert_eq!(
            Wheel::MouseBytes.click((4, 9)).as_deref(),
            Some("\x1b[M %*\x1b[M#%*")
        );
        assert_eq!(Wheel::MouseBytes.click((95, 0)), None);
        for mode in [Wheel::History, Wheel::Arrows, Wheel::Keypad] {
            assert_eq!(mode.click((0, 0)), None);
        }
    }

    #[test]
    fn a_program_gets_the_wheel_in_the_form_it_asked_for() {
        assert_eq!(Wheel::History.keys(3, (0, 0)), None);
        let sent = |wheel: Wheel, rows| wheel.keys(rows, (4, 9)).unwrap();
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
