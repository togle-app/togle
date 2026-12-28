//! What the wheel does in a terminal. A program that fills the screen, such
//! as an editor, keeps no lines above it. It takes the wheel itself.
use crate::Provider;
use serde::{Deserialize, Serialize};

/// More steps than one turn of a wheel makes.
const MOST: u32 = 60;
/// The last column and row that a report in single bytes can name.
const LAST_BYTE: u16 = 94;
/// Codex shows its conversation at the top, and the first row can be a heading
/// that ignores the wheel.
const CODEX_ROW: u16 = 2;
/// Claude Code moves one row for a report, and this many more for the first of
/// those that come together.
const CLAUDE_FIRST: i32 = 2;
/// It speeds up when reports follow each other within a tenth of a second.
const CLAUDE_RESTS: f64 = 0.15;

/// How the program on the screen takes the wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wheel {
    /// It asked for the mouse, with the cell in digits.
    Mouse,
    /// Codex asked for the mouse. It moves one row for each report, and only
    /// with the pointer over its conversation. Only a viewer that knows the
    /// agent says this.
    #[serde(skip_deserializing, rename = "mouse")]
    Codex,
    /// Claude Code asked for the mouse. It speeds up while the wheel turns
    /// quickly. Only a viewer that knows the agent says this.
    #[serde(skip_deserializing, rename = "mouse")]
    Claude,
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

    /// How an agent takes the wheel. An older host says nothing about it.
    /// Claude Code and Codex scroll with reports of the mouse while they fill
    /// the screen, and then no lines are `above` it. They ignore the reports
    /// at other times.
    pub fn of_agent(agent: Provider, said: Option<Self>, above: u64) -> Self {
        let reads = matches!(agent, Provider::Claude | Provider::Codex);
        let unsaid = if reads && above == 0 {
            Self::Mouse
        } else {
            Self::History
        };
        match (said.unwrap_or(unsaid), agent) {
            (Self::Mouse, Provider::Claude) => Self::Claude,
            (Self::Mouse, Provider::Codex) => Self::Codex,
            (wheel, _) => wheel,
        }
    }

    pub fn is_history(&self) -> bool {
        *self == Self::History
    }

    /// A primary click at a zero-based cell. Only call this when the live
    /// program explicitly enabled mouse reporting. A wheel fallback on an
    /// older host is not evidence that it accepts clicks.
    pub fn click(self, (x, y): (u16, u16)) -> Option<String> {
        match self {
            Self::Mouse | Self::Claude | Self::Codex => {
                // Codex routes wheel reports to the transcript, but a click
                // must keep the exact row the user chose.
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

    /// The rows that a wheel turns for one step. Most programs move about
    /// three lines for each report of the mouse.
    pub fn rows(self) -> f32 {
        match self {
            Self::Mouse | Self::Claude | Self::MouseBytes => 3.,
            Self::Codex | Self::Arrows | Self::Keypad | Self::History => 1.,
        }
    }

    /// The steps for a finger that moved over this many rows, and the rows that
    /// they turn. The text should not run away from the finger.
    pub fn swiped(self, rows: i32) -> (i32, i32) {
        let (first, each) = match self {
            Self::Claude => (CLAUDE_FIRST, 1),
            _ => (0, self.rows() as i32),
        };
        let steps = ((rows.saturating_abs() - first) / each).clamp(0, MOST as i32);
        let turned = if steps == 0 { 0 } else { first + steps * each };
        (rows.signum() * steps, rows.signum() * turned)
    }

    /// The seconds between two groups of steps for a finger.
    pub fn rests(self) -> f64 {
        if self == Self::Claude {
            CLAUDE_RESTS
        } else {
            0.
        }
    }

    /// What the program gets for these steps, up above zero. `cell` counts
    /// from the top left. None when the wheel belongs to the lines above.
    pub fn keys(self, steps: i32, cell: (u16, u16)) -> Option<String> {
        let up = steps > 0;
        let (x, y) = match self {
            Self::Codex => (cell.0, CODEX_ROW),
            _ => cell,
        };
        let step = match self {
            Self::History => return None,
            Self::Mouse | Self::Claude | Self::Codex => {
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
    fn navigation_in_a_batch_does_not_hide_real_typing() {
        let mut batch = String::from("\x1b[I\x1b[D\x1bOC\x1b[5~\x1b[6~");
        for mode in [
            Wheel::Mouse,
            Wheel::MouseBytes,
            Wheel::Codex,
            Wheel::Claude,
            Wheel::Arrows,
            Wheel::Keypad,
        ] {
            for steps in [-4, 2] {
                batch += &mode.keys(steps, (30, 97)).unwrap();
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
        for mode in [Wheel::Mouse, Wheel::Codex, Wheel::Claude] {
            assert_eq!(
                mode.click((113, 27)).as_deref(),
                Some("\x1b[<0;114;28M\x1b[<0;114;28m")
            );
        }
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

    #[test]
    fn an_agent_scrolls_with_a_host_that_says_nothing() {
        let old = |agent, above| Wheel::of_agent(agent, None, above);
        assert_eq!(old(Provider::Claude, 0), Wheel::Claude);
        assert_eq!(old(Provider::Codex, 0), Wheel::Codex);
        // Its lines are above the screen, or nobody knows what it reads.
        assert_eq!(old(Provider::Claude, 380), Wheel::History);
        assert_eq!(old(Provider::Codex, 1), Wheel::History);
        assert_eq!(old(Provider::Hermes, 0), Wheel::History);
    }

    #[test]
    fn a_host_knows_better_and_codex_moves_as_far_as_the_others() {
        let new = |agent, said| Wheel::of_agent(agent, Some(said), 0);
        assert_eq!(new(Provider::Claude, Wheel::History), Wheel::History);
        let claude = new(Provider::Claude, Wheel::Mouse);
        assert_eq!(claude.rows(), Wheel::Mouse.rows());
        assert_eq!(claude.keys(2, (4, 9)), Wheel::Mouse.keys(2, (4, 9)));
        assert_eq!(new(Provider::Hermes, Wheel::Mouse), Wheel::Mouse);
        assert_eq!(new(Provider::Codex, Wheel::Arrows), Wheel::Arrows);
        let codex = new(Provider::Codex, Wheel::Mouse);
        assert_eq!((codex.rows(), Wheel::Mouse.rows()), (1., 3.));
        // Its input box at the bottom ignores the wheel.
        assert_eq!(codex.keys(3, (4, 9)), Wheel::Mouse.keys(3, (4, 2)));
        assert_eq!(codex.keys(-1, (0, 0)).unwrap(), "\x1b[<65;1;3M");
        // Others read what they know.
        for wheel in [claude, codex] {
            assert_eq!(serde_json::to_string(&wheel).unwrap(), "\"mouse\"");
        }
        assert_eq!(
            serde_json::from_str::<Wheel>("\"mouse\"").unwrap(),
            Wheel::Mouse
        );
    }

    #[test]
    fn a_finger_moves_every_program_as_far_as_itself() {
        // Measured with Claude Code 2.1.357 in one write each: 1 report moves
        // 3 rows, 5 move 7, and 20 move 22.
        let claude = |rows| Wheel::Claude.swiped(rows);
        assert_eq!(
            [claude(3), claude(7), claude(-22)],
            [(1, 3), (5, 7), (-20, -22)]
        );
        assert_eq!([claude(0), claude(2), claude(-2)], [(0, 0); 3]);
        assert_eq!(Wheel::Codex.swiped(-7), (-7, -7));
        assert_eq!(Wheel::Mouse.swiped(7), (2, 6));
        assert_eq!(Wheel::Arrows.swiped(i32::MIN), (-60, -60));
        assert!(Wheel::Claude.rests() > 0.1 && Wheel::Mouse.rests() == 0.);
    }
}
