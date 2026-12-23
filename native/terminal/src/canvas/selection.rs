//! The cells a person marked. They stay on their words while the program goes
//! on printing, and the words can be copied after they scrolled away.
use super::row_text;
use crate::Frame;

#[derive(Default)]
pub struct Selection {
    pub(super) cells: Option<(usize, usize)>,
    /// All the words, once some of them left the screen.
    gone: Option<String>,
}

impl Selection {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_none() && self.gone.is_none()
    }

    pub(super) fn start(&mut self, first: usize, last: usize) {
        self.cells = Some((first, last));
        self.gone = None;
    }

    pub(super) fn end_at(&mut self, last: usize) {
        if let Some((_, end)) = &mut self.cells {
            *end = last;
        }
    }

    pub(super) fn selected(&self, index: usize) -> bool {
        self.cells
            .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&index))
    }

    /// `continues` tells which rows go on in the next one.
    pub fn text(&self, frame: &Frame, continues: impl Fn(usize) -> bool) -> String {
        if let Some(words) = &self.gone {
            return words.clone();
        }
        let cols = frame.rows.first().map_or(0, Vec::len);
        let Some((a, b)) = self.cells.filter(|_| cols > 0) else {
            return String::new();
        };
        let last_row = a.max(b) / cols;
        let mut output = String::new();
        for (y, row) in frame.rows.iter().enumerate() {
            if !(a.min(b) / cols..=last_row).contains(&y) {
                continue;
            }
            let line = row_text(row, |x| self.selected(y * cols + x));
            if continues(y) && y < last_row {
                output.push_str(&line);
            } else {
                output.push_str(line.trim_end_matches(' '));
                if y < last_row {
                    output.push('\n');
                }
            }
        }
        output
    }

    /// Moves with its words when `after` takes the place of `before`.
    pub fn follow(&mut self, before: &Frame, after: &Frame, continues: impl Fn(usize) -> bool) {
        let Some((a, b)) = self.cells else {
            return;
        };
        let cols = before.rows.first().map_or(0, Vec::len);
        let same_size = before.rows.len() == after.rows.len()
            && after.rows.first().is_some_and(|row| row.len() == cols);
        if cols == 0 || !same_size {
            // The program laid its lines out anew.
            return self.clear();
        }
        let (first, last) = (a.min(b) / cols, a.max(b) / cols);
        let moved = scrolled(before, after, first, last);
        if moved == Some(0) {
            return;
        }
        let end = (before.rows.len() * cols) as isize;
        let places = moved.map(|up| {
            let up = up * cols as isize;
            (a as isize - up, b as isize - up)
        });
        let whole = places.is_some_and(|(a, b)| a.min(b) >= 0 && a.max(b) < end);
        if !whole {
            // All of the words can still be copied.
            self.gone = Some(self.text(before, continues));
        }
        let seen = places.filter(|(a, b)| *a.max(b) >= 0 && *a.min(b) < end);
        self.cells = seen.map(|(a, b)| {
            let inside = |cell: isize| cell.clamp(0, end - 1) as usize;
            (inside(a), inside(b))
        });
    }
}

/// How many rows the marked ones moved up, or down below zero. None when
/// nothing of the screen is left. A program can keep its foot in place while
/// the rest scrolls, so the marked rows themselves come first.
fn scrolled(before: &Frame, after: &Frame, first: usize, last: usize) -> Option<isize> {
    let read = |frame: &Frame| -> Vec<String> {
        let rows = frame.rows.iter();
        rows.map(|row| row_text(row, |_| true).trim_end().to_owned())
            .collect()
    };
    let (before, after) = (read(before), read(after));
    if before == after {
        return Some(0);
    }
    let count = before.len() as isize;
    let row = |y: usize, up: isize| after.get(usize::try_from(y as isize - up).ok()?);
    let kept = |up: isize| {
        let rows = before.iter().enumerate();
        rows.filter(|(y, text)| !text.is_empty() && row(*y, up) == Some(*text))
            .count()
    };
    // The smallest step wins when several fit as well.
    let best = |steps: &mut dyn Iterator<Item = isize>| {
        let steps = steps.map(|up| (kept(up), up));
        steps.max_by_key(|(rows, up)| (*rows, count - up.abs(), *up))
    };
    let same = |up: isize| (first..=last).all(|y| row(y, up).is_none_or(|text| before[y] == *text));
    let near = 1 + first as isize - count..=last as isize;
    let (rows, up) = best(&mut near.filter(|up| same(*up)))
        .filter(|(rows, _)| *rows > 0)
        .or_else(|| best(&mut (1 - count..count)))?;
    (rows > 0).then_some(up)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Rgb};

    fn screen(rows: &[&str]) -> Frame {
        let cell = |letter: char| Cell {
            text: if letter == ' ' {
                String::new()
            } else {
                letter.into()
            },
            foreground: Rgb(255, 255, 255),
            background: Rgb(0, 0, 0),
            selected: false,
            style: Default::default(),
        };
        let row = |text: &&str| format!("{text:<8}").chars().map(cell).collect();
        Frame {
            rows: rows.iter().map(row).collect(),
            cursor: None,
            background: Rgb(0, 0, 0),
        }
    }

    fn marked(first: usize, last: usize) -> Selection {
        let mut selection = Selection::default();
        selection.start(first, last);
        selection
    }

    const NONE: fn(usize) -> bool = |_| false;

    #[test]
    fn a_selection_moves_with_its_words_and_survives_new_output() {
        let first = screen(&["one", "two", "three", "", ""]);
        let mut selection = marked(8, 16 + 4);
        assert_eq!(selection.text(&first, NONE), "two\nthree");
        // More words below it.
        let second = screen(&["one", "two", "three", "four", "five"]);
        selection.follow(&first, &second, NONE);
        assert_eq!(selection.cells, Some((8, 20)));
        // The screen moves up by one.
        let third = screen(&["two", "three", "four", "five", "six"]);
        selection.follow(&second, &third, NONE);
        assert_eq!(selection.cells, Some((0, 12)));
        assert_eq!(selection.text(&third, NONE), "two\nthree");
        // Half of it is above the screen. All of it is still copied.
        let fourth = screen(&["three", "four", "five", "six", "seven"]);
        selection.follow(&third, &fourth, NONE);
        assert_eq!(selection.cells, Some((0, 4)));
        assert_eq!(selection.text(&fourth, NONE), "two\nthree");
        let fifth = screen(&["five", "six", "seven", "eight", "nine"]);
        selection.follow(&fourth, &fifth, NONE);
        assert_eq!(selection.cells, None);
        assert!(!selection.is_empty());
        assert_eq!(selection.text(&fifth, NONE), "two\nthree");
        selection.clear();
        assert!(selection.is_empty());
    }

    #[test]
    fn a_selection_stays_on_its_words_while_someone_looks_back() {
        let latest = screen(&["three", "four", "five", "six", "seven"]);
        let mut selection = marked(8, 16 + 3);
        let back = screen(&["two", "three", "four", "five", "six"]);
        selection.follow(&latest, &back, NONE);
        assert_eq!(selection.cells, Some((16, 27)));
        assert_eq!(selection.text(&back, NONE), "four\nfive");
        // Half of it is below the screen now.
        let further = screen(&["zero", "one", "two", "three", "four"]);
        selection.follow(&back, &further, NONE);
        assert_eq!(selection.cells, Some((32, 39)));
        assert_eq!(selection.text(&further, NONE), "four\nfive");
    }

    #[test]
    fn a_changing_line_leaves_the_rest_selected_and_a_new_size_does_not() {
        let first = screen(&["output", "output", "- 1s"]);
        let mut selection = marked(8, 13);
        let second = screen(&["output", "output", "- 2s"]);
        selection.follow(&first, &second, NONE);
        assert_eq!(selection.cells, Some((8, 13)));
        // Another program took the whole screen.
        let other = screen(&["editor", "", "~"]);
        selection.follow(&second, &other, NONE);
        assert_eq!(selection.cells, None);
        assert_eq!(selection.text(&other, NONE), "output");

        let mut selection = marked(0, 3);
        selection.follow(&other, &screen(&["editor", ""]), NONE);
        assert!(selection.is_empty());

        // An agent prints above its own prompt.
        let first = screen(&["a", "b", "c", "d", "> draft"]);
        let second = screen(&["c", "d", "e", "f", "> draft"]);
        let mut foot = marked(32, 38);
        foot.follow(&first, &second, NONE);
        assert_eq!(foot.cells, Some((32, 38)));
        let mut above = marked(24, 24);
        above.follow(&first, &second, NONE);
        assert_eq!(above.cells, Some((8, 8)));
    }
}
