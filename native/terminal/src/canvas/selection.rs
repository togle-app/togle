//! The cells a person marked. They stay on their words while the program goes
//! on printing, and the words can be copied after they scrolled away.
use super::row_text;
use crate::Frame;
use egui::{Event, PointerButton, Pos2, Response};

struct MouseDrag {
    origin: Pos2,
    extend: bool,
    marking: bool,
}

#[derive(Default)]
pub struct Selection {
    pub(super) cells: Option<(usize, usize)>,
    /// All the words, once some of them left the screen.
    gone: Option<String>,
    /// The last primary click in this pane. A single click also anchors Shift.
    click: Option<(usize, u8)>,
    /// Only a press on this grid can start marking, even across split panes.
    mouse: Option<MouseDrag>,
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
        self.click = None;
    }

    /// A path, an option or a word, including any part of it across a soft wrap.
    pub fn word(&mut self, frame: &Frame, at: usize, continues: impl Fn(usize) -> bool) {
        let cols = frame.rows.first().map_or(0, Vec::len);
        if at >= cols * frame.rows.len() {
            return self.clear();
        }
        let kind = |index: usize| {
            let row = &frame.rows[index / cols];
            let x = index % cols;
            let x = if super::wide_tail(row, x) { x - 1 } else { x };
            let ch = row
                .get(x)
                .and_then(|c| c.text.chars().next())
                .unwrap_or(' ');
            if ch.is_whitespace() {
                ' '
            } else if ch.is_alphanumeric() || r"_./\-~:@+".contains(ch) {
                'a'
            } else {
                ch
            }
        };
        let target = kind(at);
        let (mut first, mut last) = (at, at);
        while first > 0
            && (!first.is_multiple_of(cols) || continues(first / cols - 1))
            && kind(first - 1) == target
        {
            first -= 1;
        }
        while last + 1 < cols * frame.rows.len()
            && (!(last + 1).is_multiple_of(cols) || continues(last / cols))
            && kind(last + 1) == target
        {
            last += 1;
        }
        self.start(first, last);
    }

    pub(super) fn begin(&mut self, at: usize, extend: bool) {
        let mut anchor = at;
        if extend {
            if let Some((first, last)) = self.cells {
                // Keep the entire double- or triple-clicked span when extending left.
                anchor = if self.click.is_some() && at < first {
                    last
                } else {
                    first
                };
            } else if let Some((old, _)) = self.click {
                anchor = old;
            }
        }
        self.start(anchor, at);
    }

    /// egui counts clicks across the whole window, even in different widgets.
    /// Only count repeats on the same part of this terminal.
    pub(super) fn click(
        &mut self,
        frame: &Frame,
        at: usize,
        continues: impl Fn(usize) -> bool,
        repeated: bool,
    ) {
        let cols = frame.rows[0].len();
        let count = match self.click {
            Some((old, n)) if repeated && old / cols == at / cols && old.abs_diff(at) <= 1 => n + 1,
            _ => 1,
        };
        match count {
            2 => self.word(frame, at, continues),
            3 => {
                let (mut first, mut last) = (at / cols, at / cols);
                while first > 0 && continues(first - 1) {
                    first -= 1;
                }
                while last + 1 < frame.rows.len() && continues(last) {
                    last += 1;
                }
                self.start(first * cols, (last + 1) * cols - 1);
            }
            _ => self.clear(),
        }
        self.click = Some((at, if count > 3 { 1 } else { count }));
    }

    pub(super) fn end_at(&mut self, last: usize) {
        if let Some((_, end)) = &mut self.cells {
            *end = last;
        }
    }

    /// Programs receive completed clicks. The window owns mouse drags, even
    /// over a link or while an application is reporting mouse events. Keep the
    /// press until release: egui forgets its origin when motion and release
    /// arrive together, and can miss the entire drag between two repaints.
    pub(super) fn mouse_drag(
        &mut self,
        response: &Response,
        index: &impl Fn(Pos2) -> (usize, bool),
    ) -> bool {
        use PointerButton::Primary;
        let Some((position, released)) = response.ctx.input(|input| {
            let pointer = &input.pointer;
            if !response.enabled()
                || !input.focused
                || !(pointer.primary_down() || pointer.primary_released())
                || input.key_pressed(egui::Key::Escape)
                || input
                    .events
                    .iter()
                    .any(|e| matches!(e, Event::Touch { .. }))
            {
                self.mouse = None;
                return None;
            }
            let released = !pointer.primary_down();
            let mut end = pointer.interact_pos();
            for event in &input.events {
                match event {
                    Event::PointerButton {
                        pos,
                        button: Primary,
                        pressed: true,
                        modifiers,
                    } => {
                        let owned = response.is_pointer_button_down_on()
                            || (released && response.contains_pointer());
                        self.mouse =
                            (owned && response.interact_rect.contains(*pos) && index(*pos).1)
                                .then_some(MouseDrag {
                                    origin: *pos,
                                    extend: modifiers.shift,
                                    marking: false,
                                });
                    }
                    Event::PointerButton {
                        pos,
                        button: Primary,
                        pressed: false,
                        ..
                    } if released => {
                        end = Some(*pos);
                    }
                    _ => {}
                }
            }
            Some((end, released))
        }) else {
            return false;
        };
        let Some(mut drag) = self.mouse.take() else {
            return false;
        };
        if let Some(point) = position {
            if !drag.marking
                && (response.dragged_by(Primary)
                    || drag.origin.distance(point)
                        > response.ctx.options(|o| o.input_options.max_click_dist))
            {
                response.request_focus();
                self.begin(index(drag.origin).0, drag.extend);
                drag.marking = true;
            }
            if drag.marking {
                self.end_at(index(point).0);
            }
        }
        let marked = drag.marking;
        if !released {
            self.mouse = Some(drag);
        }
        marked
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
        if self.cells.is_none() && self.click.is_none() && self.mouse.is_none() {
            return;
        }
        let cols = before.rows.first().map_or(0, Vec::len);
        let same_size = before.rows.len() == after.rows.len()
            && after.rows.first().is_some_and(|row| row.len() == cols);
        if cols == 0 || !same_size {
            // The program laid its lines out anew.
            return self.clear();
        }
        let Some((a, b)) = self.cells else {
            return;
        };
        let (first, last) = (a.min(b) / cols, a.max(b) / cols);
        let moved = scrolled(before, after, first, last);
        if moved == Some(0) {
            return;
        }
        self.click = None;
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
    // A cursor or color change never moves a selection. Skip allocation and
    // search in this case, while still respecting concealed characters.
    let unchanged = before.rows.iter().zip(&after.rows).all(|(a, b)| {
        a.len() == b.len() && (0..a.len()).all(|x| super::cell_text(a, x) == super::cell_text(b, x))
    });
    if unchanged {
        return Some(0);
    }
    // Index each distinct line once. A matching pair votes for its offset
    // instead of comparing every line again at every possible scroll.
    let count = before.rows.len();
    let mut positions = std::collections::HashMap::<String, Vec<usize>>::with_capacity(count);
    let mut text = String::new();
    let read = |row: &[crate::Cell], text: &mut String| {
        text.clear();
        for x in 0..row.len() {
            text.push_str(super::cell_text(row, x));
        }
        text.truncate(text.trim_end().len());
    };
    for (y, row) in after.rows.iter().enumerate() {
        read(row, &mut text);
        if let Some(rows) = positions.get_mut(text.as_str()) {
            rows.push(y);
        } else {
            positions.insert(text.clone(), vec![y]);
        }
    }
    let mut offsets = vec![(0usize, 0usize); 2 * count - 1];
    let mut blank = positions.len() == 1 && positions.contains_key("");
    for (y, row) in before.rows.iter().enumerate() {
        read(row, &mut text);
        let selected = (first..=last).contains(&y);
        let visible = !text.is_empty();
        blank &= !visible;
        if !visible && !selected {
            continue;
        }
        if let Some(rows) = positions.get(text.as_str()) {
            for &new in rows {
                let (kept, marked) = &mut offsets[count - 1 + y - new];
                *kept += usize::from(visible);
                *marked += usize::from(selected);
            }
        }
    }
    if blank {
        return Some(0);
    }
    // Prefer a perfect match of the visible portion of the selection, then
    // the largest number of unchanged lines, then the smallest displacement.
    let count = count as isize;
    offsets
        .into_iter()
        .enumerate()
        .filter(|(_, (kept, _))| *kept > 0)
        .map(|(i, (kept, marked))| {
            let up = i as isize + 1 - count;
            let overlap = (last as isize + 1).min(count + up) - (first as isize).max(up);
            (
                overlap > 0 && marked as isize == overlap,
                kept,
                count - up.abs(),
                up,
            )
        })
        .max()
        .map(|(_, _, _, up)| up)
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
    fn indexed_scroll_matches_all_offsets_including_repeats_and_clipped_selections() {
        let pages = (0..27)
            .map(|mut n| {
                let rows = [(); 3].map(|_| {
                    let text = ["", "a", "b"][n % 3];
                    n /= 3;
                    text
                });
                (rows, screen(&rows))
            })
            .collect::<Vec<_>>();
        for (old, before) in &pages {
            for (new, after) in &pages {
                for first in 0..3 {
                    for last in first..3 {
                        // Independent brute-force ranking, including a selection
                        // that extends beyond the top or bottom of the frame.
                        let best = (-2isize..=2)
                            .filter_map(|up| {
                                let visible = |y: usize| new.get(y.checked_add_signed(-up)?);
                                let kept = (0..3)
                                    .filter(|&y| !old[y].is_empty() && visible(y) == Some(&old[y]))
                                    .count();
                                let same = (first..=last)
                                    .all(|y| visible(y).is_none_or(|row| *row == old[y]));
                                let overlap = (first..=last).any(|y| visible(y).is_some());
                                (kept > 0).then_some((same && overlap, kept, -up.abs(), up))
                            })
                            .max();
                        let expected = if old == new {
                            Some(0)
                        } else {
                            best.map(|score| score.3)
                        };
                        assert_eq!(
                            scrolled(before, after, first, last),
                            expected,
                            "{old:?} -> {new:?} at {first}..={last}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn words_include_wide_characters_and_respect_real_line_breaks() {
        let mut frame = screen(&["x=中 1234", "word:4, "]);
        frame.rows[0][4].text = "e\u{301}".into();
        let mut selection = Selection::default();
        // Press on the empty second column of a wide glyph.
        selection.word(&frame, 3, NONE);
        assert_eq!(selection.cells, Some((2, 7)));
        assert_eq!(selection.text(&frame, NONE), "中e\u{301}234");
        selection.word(&frame, 10, NONE);
        assert_eq!(selection.text(&frame, NONE), "word:4");
        selection.word(&frame, 10, |row| row == 0);
        assert_eq!(
            selection.text(&frame, |row| row == 0),
            "中e\u{301}234word:4"
        );
        selection.word(&frame, usize::MAX, NONE);
        assert!(selection.is_empty());
    }

    #[test]
    fn extension_to_the_left_includes_the_original_word() {
        let frame = screen(&["one two"]);
        let mut selection = Selection::default();
        selection.click(&frame, 5, NONE, false);
        selection.click(&frame, 5, NONE, true);
        selection.begin(0, true);
        assert_eq!(selection.text(&frame, NONE), "one two");
    }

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
