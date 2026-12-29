//! Fits the lines of a terminal into a narrow view, without resizing the
//! program behind it. Words stay whole. What only fills a line, such as the
//! rest of a rule or the color behind a changed line, gets no row of its own.
use super::{Frame, Selection, row_text};
use crate::{Cell, Rgb};
use std::iter::successors;
use togle_session::{CellStyle, ColorSource, TerminalLink, TerminalMarks};
use unicode_width::UnicodeWidthChar;

/// What programs draw as wide as their own window.
const RULES: &str = "─━═╌╍┄┅┈┉▀▄▁▔";
/// The rows of a table or of a box begin with one of these. They break at the
/// same place, so that their columns stay in line.
const EDGES: &str = "│┃║|";

pub struct Reflow {
    pub frame: Frame,
    /// Where each row comes from.
    pub(super) parts: Vec<Part>,
    /// The source row index that produced each reflowed row.
    source_rows: Vec<u16>,
}

/// One row of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Part {
    /// The cell of the line that it begins with.
    pub start: usize,
    /// How many cells of the line are in it. The others are blank.
    pub shown: usize,
    /// The line goes on in the next row.
    pub continued: bool,
}

/// What a line has in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Content {
    /// The first cell of each word, and the one after its last.
    words: Vec<(u16, u16)>,
    /// The cells up to the end of what fills the line after its last word.
    end: usize,
}

fn blank(cell: &Cell) -> bool {
    cell.text.is_empty() || cell.text == " "
}

/// An inverse space can be the program's own cursor. Its paper comes from
/// the foreground, even when the underlying background is the default.
fn paper(cell: &Cell) -> (ColorSource, Rgb, bool) {
    if cell.style.has(CellStyle::INVERSE) {
        (cell.style.foreground, cell.foreground, true)
    } else {
        (cell.style.background, cell.background, false)
    }
}

/// Its letter takes two cells. The second one has no text.
fn wide(cell: &Cell) -> bool {
    let letter = cell.text.chars().next();
    letter.is_some_and(|letter| letter.width() == Some(2))
}

impl Content {
    pub fn of(line: &[Cell], background: Rgb) -> Self {
        let last = line.iter().rposition(|cell| {
            cell.selected
                || paper(cell) != (ColorSource::Default, background, false)
                || !blank(cell)
        });
        let Some(last) = last else {
            return Self::default();
        };
        let (end, last) = (last + 1, &line[last]);
        let same = |cell: &&Cell| {
            let even = (paper(cell), cell.selected) == (paper(last), last.selected);
            even && (cell.text == last.text || blank(cell) && blank(last))
        };
        let run = line[..end].iter().rev().take_while(same).count();
        // One colored cell alone can be the cursor that a program draws.
        let fills = run > 1 && (blank(last) || RULES.contains(&last.text));
        let filled = if fills { end - run } else { end };
        Self {
            words: words(&line[..filled], background),
            end,
        }
    }

    /// The cursor shows wherever it is.
    fn hold(&mut self, cell: usize) {
        self.end = self.end.max(cell + 1);
        let cell = cell as u16;
        let next = self.words.partition_point(|word| word.1 <= cell);
        if self.words.get(next).is_none_or(|word| word.0 > cell) {
            self.words.insert(next, (cell, cell + 1));
        }
    }

    /// The cell that each row begins with, in a view of this width.
    fn starts(&self, columns: usize) -> impl Iterator<Item = usize> {
        let columns = columns.max(1);
        successors(Some(0), move |start| {
            let edge = start + columns;
            let next = self
                .words
                .partition_point(|word| usize::from(word.1) <= edge);
            let word = usize::from(self.words.get(next)?.0);
            // A word that would leave most of the row empty breaks at its edge.
            Some(if word > start + columns / 2 {
                word
            } else {
                edge
            })
        })
    }

    pub fn rows(&self, columns: usize) -> usize {
        self.starts(columns).count()
    }

    pub fn parts(&self, columns: usize) -> Vec<Part> {
        let mut starts = self.starts(columns).peekable();
        let mut parts = Vec::new();
        while let Some(start) = starts.next() {
            let next = starts.peek().copied();
            let end = next.unwrap_or(self.end).min(start + columns);
            parts.push(Part {
                start,
                shown: end.saturating_sub(start),
                continued: next.is_some(),
            });
        }
        parts
    }
}

fn words(line: &[Cell], background: Rgb) -> Vec<(u16, u16)> {
    let mut words: Vec<(usize, usize)> = Vec::new();
    // A letter can go on with the word before it.
    let mut open = false;
    let mut x = 0;
    while let Some(cell) = line.get(x) {
        let before = words.last().map(|word| paper(&line[word.1 - 1]));
        let plain =
            paper(cell) == (ColorSource::Default, background, false) || Some(paper(cell)) == before;
        if plain && !cell.selected && blank(cell) {
            open = false;
            x += 1;
            continue;
        }
        let double = wide(cell) && line.get(x + 1).is_some_and(|next| next.text.is_empty());
        let end = x + 1 + usize::from(double);
        match words.last_mut().filter(|_| open && !double) {
            Some(word) => word.1 = end,
            None => words.push((x, end)),
        }
        open = !double;
        x = end;
    }
    if let (Some(first), Some(last)) = (words.first(), words.last())
        && EDGES.contains(&line[first.0].text)
    {
        words = vec![(first.0, last.1)];
    }
    let short = |cell: usize| cell.min(u16::MAX.into()) as u16;
    let words = words.into_iter();
    words.map(|(from, to)| (short(from), short(to))).collect()
}

impl Part {
    /// Its cells of the line, and blank ones up to the edge of the view.
    pub fn cells(&self, line: &[Cell], columns: usize, background: Rgb) -> Vec<Cell> {
        let end = (self.start + self.shown).min(line.len());
        let mut cells = line.get(self.start..end).unwrap_or_default().to_vec();
        // The color behind a line goes on to the edge.
        let last = if self.continued {
            cells.last()
        } else {
            line.last()
        };
        let blank = match last {
            Some(last) if last.style.has(CellStyle::INVERSE) => Cell {
                style: CellStyle {
                    foreground: last.style.foreground,
                    background: last.style.background,
                    flags: CellStyle::INVERSE,
                },
                text: String::new(),
                foreground: last.foreground,
                background: last.background,
                selected: false,
            },
            Some(last) => Cell {
                style: CellStyle {
                    foreground: ColorSource::Default,
                    background: last.style.background,
                    flags: 0,
                },
                text: String::new(),
                foreground: Rgb::default(),
                background: last.background,
                selected: false,
            },
            None => Cell {
                style: Default::default(),
                text: String::new(),
                foreground: Rgb::default(),
                background,
                selected: false,
            },
        };
        cells.resize(columns, blank);
        cells
    }
}

impl Reflow {
    pub(super) fn empty(background: Rgb) -> Self {
        Self {
            frame: Frame {
                rows: Vec::new(),
                background,
                cursor: None,
            },
            parts: Vec::new(),
            source_rows: Vec::new(),
        }
    }

    /// Ends with the last line that has something in it, so that blank ones
    /// do not push the prompt out of a view of the end.
    pub fn fit(source: &Frame, columns: usize) -> Self {
        Self::fit_lines(
            source.rows.iter().map(Vec::as_slice),
            source.background,
            source.cursor,
            columns,
        )
    }

    /// Reflow either a whole screen or just the line being edited.
    pub(super) fn fit_lines<'a>(
        lines: impl Iterator<Item = &'a [Cell]>,
        background: Rgb,
        cursor: Option<(u16, u16)>,
        columns: usize,
    ) -> Self {
        let columns = columns.max(1);
        let mut view = Self::empty(background);
        let mut used = 1;
        for (y, line) in lines.enumerate() {
            let mut content = Content::of(line, background);
            let cursor = cursor.filter(|(_, row)| usize::from(*row) == y);
            let cursor = cursor.map(|(x, _)| usize::from(x));
            if let Some(x) = cursor {
                content.hold(x);
            }
            for part in content.parts(columns) {
                if let Some(x) = cursor.and_then(|x| x.checked_sub(part.start)) {
                    view.frame.cursor = Some((x as u16, view.parts.len() as u16));
                }
                let cells = part.cells(line, columns, background);
                view.frame.rows.push(cells);
                view.parts.push(part);
                view.source_rows.push(y as u16);
            }
            if content.end != 0 {
                used = view.parts.len();
            }
        }
        view.frame.rows.truncate(used);
        view.parts.truncate(used);
        view.source_rows.truncate(used);
        view
    }

    /// Remaps wrapped rows and link spans from the source grid onto this reflowed grid.
    pub fn marks(&self, source: &TerminalMarks) -> TerminalMarks {
        let mut marks = TerminalMarks::default();
        for (ry, (part, &sy)) in self.parts.iter().zip(&self.source_rows).enumerate() {
            if part.continued || source.wrapped.contains(&sy) {
                marks.wrapped.push(ry as u16);
            }
            let part_end = part.start + part.shown;
            for link in source.links.iter().filter(|link| link.row == sy) {
                let start = usize::from(link.from).max(part.start);
                let end = usize::from(link.to).min(part_end);
                if start < end {
                    marks.links.push(TerminalLink {
                        row: ry as u16,
                        from: (start - part.start) as u16,
                        to: (end - part.start) as u16,
                        url: link.url.clone(),
                    });
                }
            }
        }
        marks
    }

    /// Maps a reflowed cell back to its original source grid coordinate.
    /// Returns `None` for trailing padding cells inserted by wrapping.
    pub fn source_cell(&self, x: usize, y: usize) -> Option<(u16, u16)> {
        let part = self.parts.get(y)?;
        let sy = *self.source_rows.get(y)?;
        if x >= part.shown {
            return None;
        }
        Some(((part.start + x) as u16, sy))
    }

    /// Maps a source grid coordinate to its reflowed `(x, y)` cell.
    pub fn cell_of(&self, source_x: u16, source_y: u16) -> Option<(u16, u16)> {
        let sx = usize::from(source_x);
        let mut matched = None;
        for (ry, (part, &sy)) in self.parts.iter().zip(&self.source_rows).enumerate() {
            if sy != source_y {
                continue;
            }
            if sx >= part.start && sx < part.start + part.shown.max(1) {
                return Some(((sx - part.start) as u16, ry as u16));
            }
            if sx >= part.start {
                matched = Some(((sx - part.start) as u16, ry as u16));
            }
        }
        matched
    }

    /// Returns the first reflowed row produced by `source_y`.
    pub fn row_of_source(&self, source_y: usize) -> Option<usize> {
        self.source_rows
            .iter()
            .position(|&sy| usize::from(sy) == source_y)
    }

    /// The marked words as the program printed them, without the breaks that
    /// this view added.
    pub fn selected_text(&self, selection: &Selection) -> String {
        let columns = self.frame.rows.first().map_or(0, Vec::len);
        let mut text = String::new();
        let mut before: Option<&Part> = None;
        for (y, (row, part)) in self.frame.rows.iter().zip(&self.parts).enumerate() {
            let marked = |x: usize| selection.selected(y * columns + x);
            if !(0..columns).any(marked) {
                continue;
            }
            if before.is_some_and(|before| !before.continued) {
                text.truncate(text.trim_end_matches(' ').len());
                text.push('\n');
            }
            text += &row_text(&row[..part.shown.min(row.len())], marked);
            before = Some(part);
        }
        text.truncate(text.trim_end_matches(' ').len());
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Rgb = Rgb(0, 0, 0);

    fn cell(text: impl Into<String>) -> Cell {
        Cell {
            text: text.into(),
            foreground: Rgb(255, 255, 255),
            background: BLACK,
            selected: false,
            style: Default::default(),
        }
    }

    fn line(words: &str, columns: usize) -> Vec<Cell> {
        let mut line = Vec::new();
        for letter in words.chars() {
            line.push(cell(letter));
            if letter.width() == Some(2) {
                line.push(cell(""));
            }
        }
        line.resize(columns, cell(""));
        line
    }

    fn sample() -> Frame {
        Frame {
            rows: vec![line("", 80); 24],
            cursor: Some((2, 1)),
            background: BLACK,
        }
    }

    fn shown(view: &Reflow) -> Vec<String> {
        let rows = view.frame.rows.iter();
        rows.map(|row| row_text(row, |_| true).trim_end().to_owned())
            .collect()
    }

    fn fitted(words: &str, columns: usize) -> Vec<String> {
        let frame = Frame {
            rows: vec![line(words, 120)],
            cursor: None,
            background: BLACK,
        };
        let view = Reflow::fit(&frame, columns);
        assert!(view.frame.rows.iter().all(|row| row.len() == columns));
        let content = Content::of(&frame.rows[0], frame.background);
        assert_eq!(content.rows(columns), view.parts.len());
        assert_eq!(content.parts(columns), view.parts);
        shown(&view)
    }

    #[test]
    fn idle_cli_prompt_is_not_buried_under_48_wrapped_blank_lines() {
        let mut grid = sample();
        grid.rows[0][0].text = "T".into();
        grid.rows[1][0].text = "❯".into();
        let view = Reflow::fit(&grid, 39);
        assert_eq!(view.frame.rows.len(), 2);
        assert_eq!(view.frame.cursor, Some((2, 1)));
        assert_eq!(view.frame.rows[1][0].text, "❯");
        assert_eq!(grid.rows.len(), 24);
    }

    #[test]
    fn words_stay_whole_and_long_ones_break_at_the_edge() {
        let words = "The cart total is wrong when a coupon is used twice.";
        let rows = ["The cart total is wrong when a coupon", "is used twice."];
        assert_eq!(fitted(words, 38), rows);
        assert_eq!(fitted(words, 37), rows);
        // A path begins beside the words before it.
        let rows = ["● src/menu/lunch/specials/w", "eekday/page.tsx"];
        assert_eq!(
            fitted("● src/menu/lunch/specials/weekday/page.tsx", 27),
            rows
        );
        // Words at the other end of the line follow without blank rows.
        let words = format!("  ? for shortcuts{}12% left", " ".repeat(80));
        assert_eq!(fitted(&words, 40), ["  ? for shortcuts", "12% left"]);
        // Letters of two cells do not break in half.
        assert_eq!(
            fitted("面条和米饭都很好吃", 7),
            ["面条和", "米饭都", "很好吃"]
        );
        assert_eq!(fitted("", 7), [""]);
    }

    #[test]
    fn the_columns_of_a_table_stay_in_line() {
        let rows = [
            "│ Name          │ State      │ Folder",
            "├───────────────┼────────────┼───────",
            "│ Checkout page │ Working    │ shop",
        ];
        for row in rows {
            let (left, right): (String, String) = (
                row.chars().take(20).collect(),
                row.chars().skip(20).collect(),
            );
            let parts = [left.trim_end(), right.trim_end()].map(str::to_owned);
            assert_eq!(fitted(row, 20)[..2], parts, "{row}");
        }
    }

    #[test]
    fn selection_joins_soft_wraps_but_keeps_original_line_breaks() {
        let mut grid = sample();
        grid.rows[0] = line("shell prompt", 80);
        grid.rows[1] = line(">", 80);
        grid.rows[3] = line("!", 80);
        let view = Reflow::fit(&grid, 6);
        assert_eq!(view.frame.cursor, Some((2, 2)));
        let mut selection = Selection::default();
        selection.start(0, 24);
        assert_eq!(view.selected_text(&selection), "shell prompt\n>\n\n!");

        // The room after a word that went to the next row is not in the text.
        grid.rows[0] = line("a shell prompt", 80);
        let view = Reflow::fit(&grid, 10);
        assert_eq!(shown(&view)[..2], ["a shell", "prompt"]);
        selection.start(2, 12);
        assert_eq!(view.selected_text(&selection), "shell pro");
    }

    #[test]
    fn a_changed_line_and_a_rule_take_no_extra_rows() {
        let green = Rgb(20, 60, 30);
        let mut grid = sample();
        grid.rows[0] = line("+ const total = add(price, fee)", 80);
        for cell in &mut grid.rows[0] {
            cell.background = green;
        }
        grid.rows[1] = line(&"─".repeat(80), 80);
        grid.rows[2] = line(&format!("{:>79}", "!"), 80);
        grid.cursor = None;
        let view = Reflow::fit(&grid, 28);
        let rule = "─".repeat(28);
        let rows = ["+ const total = add(price,", "fee)", &rule, "", "!"];
        assert_eq!(shown(&view), rows);
        for row in &view.frame.rows[..2] {
            assert!(row.iter().all(|cell| cell.background == green));
        }
        assert_eq!(view.frame.rows[4][27].background, BLACK);
        // The cursor shows wherever it is.
        grid.cursor = Some((40, 0));
        let view = Reflow::fit(&grid, 28);
        assert_eq!(view.frame.cursor, Some((13, 1)));
        assert_eq!(view.frame.rows.len(), 5);
    }

    #[test]
    fn a_line_goes_on_in_the_next_row_when_its_cursor_leaves_the_edge() {
        let mut grid = sample();
        grid.rows[0] = line("> hello", 80);
        for (cursor, at) in [(6, (6, 0)), (7, (7, 0)), (8, (0, 1))] {
            grid.cursor = Some((cursor, 0));
            let view = Reflow::fit(&grid, 8);
            assert_eq!(view.frame.cursor, Some(at));
        }
    }

    #[test]
    fn an_inverse_cursor_survives_wrapping_without_changing_the_selection() {
        for space in ["", " "] {
            let mut grid = sample();
            grid.cursor = None;
            grid.rows[0] = line("one two", 80);
            grid.rows[0][0].selected = true;
            let cursor = &mut grid.rows[0][7];
            cursor.text = space.into();
            cursor.style.flags = CellStyle::INVERSE | CellStyle::BOLD;
            cursor.foreground = Rgb(71, 153, 201);
            for (width, y, x) in [(80, 0, 7), (7, 1, 3)] {
                let view = Reflow::fit(&grid, width);
                assert_eq!(view.frame.cursor, None);
                assert_eq!(view.frame.rows.len(), y + 1);
                assert!(view.frame.rows[0][0].selected);
                let shown = &view.frame.rows[y][x];
                assert_eq!(shown.text, space);
                assert_eq!(shown.style, grid.rows[0][7].style);
                assert_eq!(shown.foreground, grid.rows[0][7].foreground);
                let mut selection = Selection::default();
                selection.start(0, y * width + x);
                assert_eq!(view.selected_text(&selection), "one two");
            }
        }
    }

    #[test]
    fn an_isolated_inverse_space_is_visible_but_a_full_strip_stays_on_one_row() {
        let mut grid = sample();
        grid.cursor = None;
        grid.rows[2][52].style.flags = CellStyle::INVERSE;
        let view = Reflow::fit(&grid, 30);
        assert_eq!(view.frame.rows.len(), 4);
        assert!(view.frame.rows[3][0].style.has(CellStyle::INVERSE));
        for cell in &mut grid.rows[2] {
            cell.style.flags = CellStyle::INVERSE;
        }
        let view = Reflow::fit(&grid, 30);
        assert_eq!(view.frame.rows.len(), 3);
        assert!(
            view.frame.rows[2]
                .iter()
                .all(|cell| cell.style.has(CellStyle::INVERSE))
        );
    }

    #[test]
    fn the_local_edit_and_the_host_echo_keep_the_same_drawn_cursor() {
        use crate::ahead::Ahead;
        use std::time::Instant;

        let prompt = |words: &str| {
            let rule = line(&"─".repeat(40), 40);
            let mut input = line(&format!("❯ {words}"), 40);
            input[2 + words.len()].style.flags = CellStyle::INVERSE;
            Frame {
                rows: vec![rule.clone(), input, rule],
                cursor: None,
                background: BLACK,
            }
        };
        let now = Instant::now();
        let mut ahead = Ahead::default();
        let before = prompt("one tw");
        ahead.came(&before, Some(0), now);
        ahead.typed(&before, "o", now);
        let edit = ahead.line(&before, now).unwrap();
        let local = Reflow::fit_lines(std::iter::once(edit.cells), BLACK, edit.cursor, 9);
        let after = prompt("one two");
        ahead.came(&after, Some(1), now);
        assert!(ahead.line(&after, now).is_none());
        let host = Reflow::fit(&after, 9);
        assert_eq!(shown(&local), ["❯ one", "two"]);
        assert_eq!(local.parts, host.parts[1..3]);
        assert!(local.frame.rows[1][3].style.has(CellStyle::INVERSE));
        assert!(host.frame.rows[2][3].style.has(CellStyle::INVERSE));
        assert!(host.frame.cursor.is_none() && local.frame.cursor.is_none());
    }

    #[test]
    fn cursor_and_colored_empty_tui_cells_are_visible() {
        let mut grid = sample();
        grid.cursor = Some((62, 2));
        let view = Reflow::fit(&grid, 30);
        assert_eq!(view.frame.cursor, Some((0, 3)));
        assert_eq!(view.frame.rows.len(), 4);
        grid.rows[9][52].background = Rgb(1, 2, 3);
        assert_eq!(Reflow::fit(&grid, 80).frame.rows.len(), 10);
        grid.cursor = None;
        let view = Reflow::fit(&grid, 40);
        assert_eq!(view.frame.rows.len(), 11);
        assert_eq!(view.frame.rows[10][0].background, Rgb(1, 2, 3));
        // A program draws its own cursor behind a word.
        grid.rows[9] = line("one two", 80);
        grid.rows[9][7].background = Rgb(1, 2, 3);
        let view = Reflow::fit(&grid, 7);
        assert_eq!(shown(&view)[9..], ["one", "two"]);
        assert_eq!(view.frame.rows[10][3].background, Rgb(1, 2, 3));
    }

    #[test]
    fn remaps_marks_links_and_coordinates_between_source_and_reflowed_grids() {
        let mut grid = sample();
        grid.rows = vec![line("alpha beta gamma delta", 40)];
        grid.cursor = Some((17, 0));
        let view = Reflow::fit(&grid, 12);
        assert_eq!(shown(&view), ["alpha beta", "gamma delta"]);
        let source_marks = TerminalMarks {
            links: vec![TerminalLink {
                row: 0,
                from: 6,
                to: 16,
                url: "https://example.org".into(),
            }],
            wrapped: vec![0],
        };
        let marks = view.marks(&source_marks);
        assert_eq!(marks.wrapped, vec![0, 1]);
        assert_eq!(
            marks.links,
            vec![
                TerminalLink {
                    row: 0,
                    from: 6,
                    to: 11,
                    url: "https://example.org".into(),
                },
                TerminalLink {
                    row: 1,
                    from: 0,
                    to: 5,
                    url: "https://example.org".into(),
                },
            ]
        );
        // Valid cells map back; trailing padding returns None.
        assert_eq!(view.source_cell(0, 0), Some((0, 0)));
        assert_eq!(view.source_cell(10, 0), Some((10, 0)));
        assert_eq!(view.source_cell(11, 0), None);
        assert_eq!(view.source_cell(0, 1), Some((11, 0)));
        assert_eq!(view.source_cell(10, 1), Some((21, 0)));
        assert_eq!(view.source_cell(11, 1), None);
        // Forward coordinate mapping and first-row lookup.
        assert_eq!(view.cell_of(6, 0), Some((6, 0)));
        assert_eq!(view.cell_of(17, 0), Some((6, 1)));
        assert_eq!(view.row_of_source(0), Some(0));
        assert_eq!(view.row_of_source(1), None);
    }

    #[test]
    fn preserves_direct_background_color_source_on_wrapped_rows() {
        let dark = Rgb(18, 18, 18);
        let mut grid = sample();
        grid.cursor = None;
        grid.rows = vec![line("What do you want next for architecture or dev?", 80)];
        for cell in &mut grid.rows[0] {
            cell.background = dark;
            cell.style.background = ColorSource::Direct;
        }
        let view = Reflow::fit(&grid, 24);
        assert_eq!(view.frame.rows.len(), 2);
        for row in &view.frame.rows {
            assert!(row.iter().all(|cell| {
                cell.background == dark && cell.style.background == ColorSource::Direct
            }));
        }

        // Explicit direct black on a black host also survives wrapping without
        // reverting to ColorSource::Default (which light themes paint yellow).
        grid.rows = vec![line("alpha beta gamma delta", 80)];
        for cell in &mut grid.rows[0] {
            cell.background = BLACK;
            cell.style.background = ColorSource::Direct;
        }
        let view = Reflow::fit(&grid, 12);
        assert_eq!(view.frame.rows.len(), 2);
        for row in &view.frame.rows {
            assert!(row.iter().all(|cell| {
                cell.background == BLACK && cell.style.background == ColorSource::Direct
            }));
        }

        // Plain default-background lines keep ColorSource::Default on padded cells.
        grid.rows = vec![line("alpha beta gamma delta", 80)];
        let view = Reflow::fit(&grid, 12);
        assert_eq!(view.frame.rows.len(), 2);
        for row in &view.frame.rows {
            assert!(
                row.iter()
                    .all(|cell| cell.style.background == ColorSource::Default)
            );
        }
    }
}
