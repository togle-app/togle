//! Words that someone looks for on a screen. The marks are only for the eyes:
//! the screen itself, copying and the program stay as they are.
use super::{cell_text, wide_tail};
use crate::{Frame, Rgb};
use std::ops::Range;
use togle_session::{CellStyle, ColorSource};

/// A place with the words, and the one that someone is at.
const PLACE: Rgb = Rgb(255, 255, 0);
const HERE: Rgb = Rgb(255, 150, 50);

/// The cells of every place with these words, from the top. Small and capital
/// letters are the same. A place goes on in the next row where the line of the
/// program does.
pub fn find(frame: &Frame, words: &str, continues: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let wanted: Vec<char> = small(words).collect();
    let mut places = Vec::new();
    if words.trim().is_empty() {
        return places;
    }
    let cols = frame.rows.first().map_or(0, Vec::len);
    let mut line: Vec<(char, usize)> = Vec::new();
    for (y, row) in frame.rows.iter().enumerate() {
        for x in 0..row.len().min(cols) {
            line.extend(small(cell_text(row, x)).map(|letter| (letter, y * cols + x)));
        }
        if continues(y) && y + 1 < frame.rows.len() {
            continue;
        }
        let mut from = 0;
        while let Some(found) = line.get(from..from + wanted.len()) {
            if found
                .iter()
                .zip(&wanted)
                .any(|((one, _), other)| one != other)
            {
                from += 1;
                continue;
            }
            let (first, last) = (found[0].1, found[found.len() - 1].1);
            let tail =
                (last + 1) % cols != 0 && wide_tail(&frame.rows[last / cols], last % cols + 1);
            places.push(first..last + 1 + usize::from(tail));
            from += wanted.len();
        }
        line.clear();
    }
    places
}

fn small(words: &str) -> impl Iterator<Item = char> + '_ {
    words.chars().flat_map(char::to_lowercase)
}

/// The same screen with these places in the colors of a marker pen. True
/// belongs to the one that someone is at.
pub fn marked(frame: &Frame, places: impl IntoIterator<Item = (Range<usize>, bool)>) -> Frame {
    let mut frame = frame.clone();
    let cols = frame.rows.first().map_or(0, Vec::len).max(1);
    for (place, here) in places {
        let paper = if here { HERE } else { PLACE };
        for at in place {
            let cell = frame.rows.get_mut(at / cols);
            let Some(cell) = cell.and_then(|row| row.get_mut(at % cols)) else {
                continue;
            };
            cell.foreground = Rgb(0, 0, 0);
            cell.background = paper;
            cell.style.foreground = ColorSource::Direct;
            cell.style.background = ColorSource::Direct;
            cell.style.flags &= !(CellStyle::INVERSE | CellStyle::FAINT);
        }
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Cell;

    fn screen(rows: &[&str]) -> Frame {
        let cell = |letter: char| Cell {
            // A wide letter has an empty cell behind it.
            text: if letter == '_' {
                String::new()
            } else {
                letter.into()
            },
            foreground: Rgb(255, 255, 255),
            background: Rgb(0, 0, 0),
            selected: false,
            style: Default::default(),
        };
        let row = |text: &&str| format!("{text:<10}").chars().map(cell).collect();
        Frame {
            rows: rows.iter().map(row).collect(),
            cursor: None,
            background: Rgb(0, 0, 0),
        }
    }

    fn one(place: Range<usize>) -> Vec<Range<usize>> {
        std::iter::once(place).collect()
    }

    #[test]
    fn words_show_in_any_case_and_every_time() {
        let frame = screen(&["Error: no", "an error", "erro"]);
        let found = |words| find(&frame, words, |_| false);
        assert_eq!(found("ERROR"), [0..5, 13..18]);
        assert_eq!(found("rr"), [1..3, 14..16, 21..23]);
        assert!(found("").is_empty() && found("  ").is_empty() && found("warning").is_empty());
        // Two places never share a letter.
        assert_eq!(find(&screen(&["aaaaa"]), "aa", |_| false), [0..2, 2..4]);
    }

    #[test]
    fn a_place_goes_on_only_in_a_line_that_goes_on() {
        let frame = screen(&["cargo test", "s --all", "s"]);
        assert_eq!(find(&frame, "tests", |row| row == 0), one(6..11));
        assert!(find(&frame, "tests", |_| false).is_empty());
        // The last row has nothing behind it, whatever the host says.
        assert_eq!(find(&frame, "all", |_| true), one(14..17));
    }

    #[test]
    fn a_wide_letter_counts_once_and_is_marked_whole() {
        let frame = screen(&["a漢_字_b"]);
        assert_eq!(find(&frame, "漢字", |_| false), one(1..5));
        assert_eq!(find(&frame, "字b", |_| false), one(3..6));
    }

    #[test]
    fn concealed_words_are_not_found() {
        let mut frame = screen(&["key secret"]);
        for cell in &mut frame.rows[0][4..] {
            cell.style.flags |= CellStyle::HIDDEN;
        }
        assert!(find(&frame, "secret", |_| false).is_empty());
        assert_eq!(find(&frame, "key", |_| false), one(0..3));
    }

    #[test]
    fn marks_change_colors_and_no_words() {
        let mut frame = screen(&["one one"]);
        frame.rows[0][4].style.flags = CellStyle::INVERSE | CellStyle::BOLD;
        let places = find(&frame, "one", |_| false);
        let shown = marked(&frame, places.into_iter().zip([false, true]));
        let words = |frame: &Frame| -> String {
            frame.rows[0]
                .iter()
                .map(|cell| cell.text.as_str())
                .collect()
        };
        assert_eq!(words(&shown), words(&frame));
        assert_eq!(shown.rows[0][0].background, PLACE);
        assert_eq!(shown.rows[0][4].background, HERE);
        assert_eq!(shown.rows[0][4].style.flags, CellStyle::BOLD);
        assert_eq!(shown.rows[0][3], frame.rows[0][3]);
    }
}
