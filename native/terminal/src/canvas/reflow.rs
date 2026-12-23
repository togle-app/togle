//! Reflow a host grid into a narrow view without resizing the running CLI.
//! Trailing grid padding must not push the prompt above a bottom-anchored view.
use super::{Frame, Selection};

pub struct Reflow {
    pub frame: Frame,
    continued: Vec<bool>,
}

impl Reflow {
    pub fn fit(source: &Frame, columns: usize) -> Self {
        let columns = columns.max(1);
        let mut rows = Vec::new();
        let mut continued = Vec::new();
        let mut cursor = None;
        let mut used = 1;
        for (line, row) in source.rows.iter().enumerate() {
            let caret = source
                .cursor
                .filter(|(_, y)| usize::from(*y) == line)
                .map(|(x, _)| usize::from(x));
            let mut end = row
                .iter()
                .rposition(|cell| {
                    cell.selected
                        || cell.background != source.background
                        || !(cell.text.is_empty() || cell.text == " ")
                })
                .map_or(0, |i| i + 1);
            if let Some(x) = caret {
                end = end.max(x + 1);
                cursor = Some(((x % columns) as u16, (rows.len() + x / columns) as u16));
            }
            // Keep at least one row per original line up to the last meaningful one.
            // Full chunks retain spaces between characters and make selection indexing stable.
            let chunks = end.div_ceil(columns).max(1);
            for (i, chunk) in row.chunks(columns).take(chunks).enumerate() {
                rows.push(chunk.to_vec());
                continued.push(i + 1 < chunks);
            }
            if end != 0 {
                used = rows.len();
            }
        }
        rows.truncate(used);
        continued.truncate(used);
        Self {
            frame: Frame {
                rows,
                cursor,
                background: source.background,
            },
            continued,
        }
    }

    pub fn selected_text(&self, selection: &Selection) -> String {
        selection.text(&self.frame, |row| self.continued[row])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cell, Rgb};

    fn sample() -> Frame {
        let cell = Cell {
            text: " ".into(),
            foreground: Rgb(255, 255, 255),
            background: Rgb::default(),
            selected: false,
            style: Default::default(),
        };
        Frame {
            rows: vec![vec![cell; 80]; 24],
            cursor: Some((2, 1)),
            background: Rgb::default(),
        }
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
    fn selection_joins_soft_wraps_but_keeps_original_line_breaks() {
        let mut grid = sample();
        for (i, c) in "shell prompt".chars().enumerate() {
            grid.rows[0][i].text = c.to_string();
        }
        grid.rows[1][0].text = ">".into();
        grid.rows[3][0].text = "!".into();
        let view = Reflow::fit(&grid, 6);
        assert_eq!(view.frame.cursor, Some((2, 2)));
        let mut selection = Selection::default();
        selection.start(0, 24);
        assert_eq!(view.selected_text(&selection), "shell prompt\n>\n\n!");
    }

    #[test]
    fn cursor_and_colored_empty_tui_cells_are_visible() {
        let mut grid = sample();
        grid.cursor = Some((62, 2));
        let view = Reflow::fit(&grid, 30);
        assert_eq!(view.frame.cursor, Some((2, 4)));
        assert_eq!(view.frame.rows.len(), 5);
        grid.rows[9][52].background = Rgb(1, 2, 3);
        assert_eq!(Reflow::fit(&grid, 80).frame.rows.len(), 10);
        grid.cursor = None;
        let view = Reflow::fit(&grid, 40);
        assert_eq!(view.frame.rows.len(), 11);
        assert_eq!(view.frame.rows[10][12].background, Rgb(1, 2, 3));
    }
}
