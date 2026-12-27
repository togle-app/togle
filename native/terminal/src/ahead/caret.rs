//! Where the next letter appears. An input method puts its list of candidates
//! there, also while the program hides its cursor.
//!
//! Claude Code hides the cursor all the time and draws its own in inverse
//! video. The hidden one stands somewhere else then. Codex and shells hide
//! theirs only for a redraw, and it comes back where it was. Hermes starts
//! with a hidden one in front of its placeholder.
use super::{
    DRAWS,
    spot::{Place, Spot, blank, end},
};
use std::ops::Range;
use togle_session::{Cell, CellStyle, Frame};

type At = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The column and the row.
    pub at: (u16, u16),
    /// In the message box of an agent, which can move while the agent works.
    pub boxed: bool,
}

/// Follows that place from one screen to the next.
#[derive(Default)]
pub struct Caret {
    /// The last cursor that the program showed, and since when it hides it.
    cursor: Option<At>,
    hidden: Option<f64>,
    /// The last place, whatever it came from.
    last: Option<At>,
}

impl Caret {
    /// `now` is in seconds. None only on a screen without cells.
    pub fn find(&mut self, frame: &Frame, now: f64) -> Option<Found> {
        let rows = &frame.rows;
        let columns = rows.first().map_or(0, Vec::len);
        if columns == 0 {
            return None;
        }
        let there = |at: &At| at.0 < columns && at.1 < rows.len();
        let cursor = frame.cursor.map(|(x, y)| (usize::from(x), usize::from(y)));
        let mut place = Place::find(rows, cursor);
        // Hermes shows it at the edge of its box while it draws the row.
        let draws = |(x, y): At| {
            let place = place.as_ref();
            place.is_some_and(|place| place.rows().contains(&y) && x < place.left)
        };
        let shown = cursor.filter(there).filter(|at| !draws(*at));
        let at = if let Some(at) = shown {
            (self.cursor, self.hidden) = (Some(at), None);
            at
        } else {
            if cursor.is_some() {
                place = Place::find(rows, None);
            }
            let hidden = now - *self.hidden.get_or_insert(now);
            let redraws = (0. ..DRAWS.as_secs_f64()).contains(&hidden);
            let before = self.cursor.filter(there).filter(|_| redraws);
            let last = self.last.filter(there);
            // This comes first. An old box can stand above a shell that hides
            // its cursor for each letter.
            before.unwrap_or_else(|| match &place {
                Some(place) => boxed(rows, place, last),
                None => only(rows, 0..rows.len(), 0)
                    .or(last)
                    .unwrap_or_else(|| (0, used(rows))),
            })
        };
        self.last = Some(at);
        Some(Found {
            at: (at.0 as u16, at.1 as u16),
            boxed: place.is_some_and(|place| place.holds(at)),
        })
    }
}

/// The place in a message box without a cursor.
fn boxed(rows: &[Vec<Cell>], place: &Place, last: Option<At>) -> At {
    // The first letter takes the place of a suggestion.
    let start = place.hint.then_some((place.left, place.top));
    only(rows, place.rows(), place.left)
        .or(start)
        .or_else(|| last.filter(|at| place.holds(*at)))
        .unwrap_or_else(|| {
            let row = place.bottom - 1;
            let end = end(&rows[row]).min(rows[row].len() - 1);
            (end.max(place.left), row)
        })
}

/// The only letter in inverse video. The second half of a wide one has the
/// same look.
fn only(rows: &[Vec<Cell>], lines: Range<usize>, left: usize) -> Option<At> {
    let inverse = |cell: &Cell| cell.style.has(CellStyle::INVERSE);
    let mut found = lines.flat_map(|y| {
        let row = &rows[y];
        (left..row.len())
            .filter(move |&x| {
                let half = x > left && row[x].text.is_empty() && inverse(&row[x - 1]);
                inverse(&row[x]) && !half
            })
            .map(move |x| (x, y))
    });
    let at = found.next()?;
    found.next().is_none().then_some(at)
}

/// The last row that has something in it.
fn used(rows: &[Vec<Cell>]) -> usize {
    let used = |row: &Vec<Cell>| row.iter().any(|cell| !blank(cell));
    rows.iter().rposition(used).unwrap_or_default()
}

/// Whether the program asks for something here that it doesn't show, such as a
/// password.
pub fn secret(frame: &Frame, (_, y): (u16, u16)) -> bool {
    let rows = &frame.rows;
    Spot::read(frame)
        .or_else(|| Spot::row(rows, y.into(), None))
        .is_some_and(|spot| spot.private(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Rgb;
    use unicode_width::UnicodeWidthChar as _;

    /// A letter behind `~` is in inverse video.
    fn screen(rows: &[&str], cursor: Option<(u16, u16)>) -> Frame {
        let blank = Cell {
            style: CellStyle::default(),
            text: String::new(),
            foreground: Rgb(200, 200, 200),
            background: Rgb::default(),
            selected: false,
        };
        let row = |words: &&str| {
            let mut row = Vec::new();
            let mut flags = 0;
            for letter in words.chars() {
                if letter == '~' {
                    flags = CellStyle::INVERSE;
                    continue;
                }
                let mut cell = blank.clone();
                cell.style.flags = std::mem::take(&mut flags);
                let half = cell.clone();
                cell.text = letter.into();
                row.push(cell);
                row.extend((letter.width() == Some(2)).then_some(half));
            }
            row.resize(20, blank.clone());
            row
        };
        Frame {
            rows: rows.iter().map(row).collect(),
            background: Rgb::default(),
            cursor,
        }
    }

    const EDGE: &str = "────────────────────";

    #[test]
    fn a_cursor_that_a_program_draws_counts() {
        let claude = |words| screen(&["● Done", EDGE, words, EDGE, "  ? for shortcuts"], None);
        for (words, column) in [("❯ fix~ ", 5), ("❯ f~ix", 3), ("❯ ~한 b", 2)] {
            let found = Caret::default().find(&claude(words), 0.).unwrap();
            assert_eq!((found.at, found.boxed), ((column, 2), true), "{words}");
        }
        // The answer to a question can have one without a box.
        let answer = screen(&["Which color?", "  1. Red", "❯ 2. blu~e"], None);
        let found = Caret::default().find(&answer, 0.).unwrap();
        assert_eq!((found.at, found.boxed), ((8, 2), false));
    }

    #[test]
    fn a_redraw_does_not_move_it() {
        let codex = |cursor| screen(&[EDGE, "› look here", EDGE], cursor);
        let mut caret = Caret::default();
        for step in 0..100 {
            // The words end somewhere else.
            let cursor = (step % 3 == 0).then_some((5, 1));
            let found = caret.find(&codex(cursor), f64::from(step) * 0.02).unwrap();
            assert_eq!((found.at, found.boxed), ((5, 1), true));
        }
        // It stays in the box after a longer time as well.
        let found = caret.find(&codex(None), 10.).unwrap();
        assert_eq!(found.at, (5, 1));
        // Without another word about it, the next letter comes at the end.
        let found = Caret::default().find(&codex(None), 0.).unwrap();
        assert_eq!(found.at, (11, 1));
    }

    #[test]
    fn a_shell_below_an_old_box_keeps_its_cursor() {
        let shell = |cursor| screen(&[EDGE, "❯ ~ ", EDGE, "$ ls"], cursor);
        let mut caret = Caret::default();
        for cursor in [Some((4, 3)), None, Some((4, 3))] {
            let found = caret.find(&shell(cursor), 0.).unwrap();
            assert_eq!((found.at, found.boxed), ((4, 3), false));
        }
    }

    #[test]
    fn there_is_always_a_place() {
        for (rows, at) in [
            (vec!["", ""], (0, 0)),
            (vec!["one", "two", ""], (0, 1)),
            // Several cells in inverse video are a mark and no cursor.
            (vec!["~o~n~e", "two"], (0, 1)),
        ] {
            let screen = screen(&rows, None);
            let found = Caret::default().find(&screen, 0.).unwrap();
            assert_eq!(found.at, at, "{rows:?}");
        }
        // A smaller screen came, and the last place is not on it.
        let mut caret = Caret::default();
        caret.find(&screen(&["", "", "$ "], Some((2, 2))), 0.);
        let found = caret.find(&screen(&["$ "], None), 0.).unwrap();
        assert_eq!(found.at, (0, 0));
        assert!(Caret::default().find(&screen(&[], None), 0.).is_none());
    }

    #[test]
    fn a_password_stays_a_secret() {
        for cursor in [Some((10, 0)), None] {
            assert!(secret(&screen(&["Password: "], cursor), (10, 0)));
            assert!(!secret(&screen(&["$ ls"], cursor), (4, 0)));
        }
    }
}
