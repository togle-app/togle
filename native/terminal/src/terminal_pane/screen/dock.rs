//! Keeps a primary-screen agent's bottom prompt box pinned at the bottom of
//! the desktop view while scrolling through terminal history or an oversized
//! shared viewport.

use togle_native_terminal::{Cell, Frame};
use togle_session::{TerminalLink, TerminalMarks};

/// Captured bottom prompt dock from the latest live frame.
#[derive(Default)]
pub(super) struct Dock {
    rows: Vec<Vec<Cell>>,
    cols: usize,
    marks: TerminalMarks,
}

fn blank(cell: &Cell) -> bool {
    cell.text.is_empty() || cell.text == " "
}

fn is_rule_char(ch: char) -> bool {
    matches!(ch, '─' | '━' | '═' | '╌' | '╍' | '┄' | '┅')
}

fn cell_char(cell: &Cell) -> Option<char> {
    let mut chars = cell.text.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

fn trimmed_span(row: &[Cell]) -> Option<&[Cell]> {
    let first = row.iter().position(|c| !blank(c))?;
    let last = row.iter().rposition(|c| !blank(c))?;
    Some(&row[first..=last])
}

fn is_top_rule(row: &[Cell]) -> bool {
    let Some(span) = trimmed_span(row) else {
        return false;
    };
    if span.len() < 8 {
        return false;
    }
    let Some(first) = cell_char(&span[0]) else {
        return false;
    };
    let Some(last) = cell_char(&span[span.len() - 1]) else {
        return false;
    };
    let left_ok = is_rule_char(first) || matches!(first, '╭' | '┌' | '┏' | '╔');
    let right_ok = is_rule_char(last) || matches!(last, '╮' | '┐' | '┓' | '╗');
    if !left_ok || !right_ok {
        return false;
    }
    span[1..span.len() - 1]
        .iter()
        .all(|c| blank(c) || cell_char(c).is_some_and(is_rule_char))
}

fn is_bottom_rule(row: &[Cell]) -> bool {
    let Some(span) = trimmed_span(row) else {
        return false;
    };
    if span.len() < 8 {
        return false;
    }
    let Some(first) = cell_char(&span[0]) else {
        return false;
    };
    let Some(last) = cell_char(&span[span.len() - 1]) else {
        return false;
    };
    let left_ok = is_rule_char(first) || matches!(first, '╰' | '└' | '┗' | '╚');
    let right_ok = is_rule_char(last) || matches!(last, '╯' | '┘' | '┛' | '╝');
    if !left_ok || !right_ok {
        return false;
    }
    span[1..span.len() - 1]
        .iter()
        .all(|c| blank(c) || cell_char(c).is_some_and(|ch| is_rule_char(ch) || ch == '↓'))
}

fn is_prompt_row(row: &[Cell]) -> bool {
    let mut iter = row.iter().filter(|c| !blank(c));
    let Some(first) = iter.next() else {
        return false;
    };
    let candidate = if matches!(cell_char(first), Some('│' | '┃' | '║')) {
        match iter.next() {
            Some(next) => next,
            None => return false,
        }
    } else {
        first
    };
    matches!(
        candidate.text.chars().next(),
        Some('>' | '❯' | '›' | '»' | '!')
    )
}

fn is_hermes_status_rule(row: &[Cell]) -> bool {
    let Some(first) = row.iter().find(|c| !blank(c)) else {
        return false;
    };
    first.text == "─" && row.iter().any(|c| c.text == "│")
}

/// Returns the first row of the bottom prompt dock in a live primary-screen
/// frame, if one is detected.
pub(super) fn detect(frame: &Frame) -> Option<usize> {
    let total = frame.rows.len();
    if total < 6 {
        return None;
    }
    let last = frame
        .rows
        .iter()
        .rposition(|row| row.iter().any(|c| !blank(c)))?;

    let fits_guard = |above: usize| {
        let dock_len = last + 1 - above;
        dock_len <= total / 2 && total >= dock_len + 3
    };

    // Pattern 1: AGY / Claude / Grok ruled or boxed prompt dock.
    let max_span = (total / 2).clamp(2, 16);
    for bottom in (last.saturating_sub(4)..=last).rev() {
        if !is_bottom_rule(&frame.rows[bottom]) {
            continue;
        }
        for above in (bottom.saturating_sub(max_span)..bottom).rev() {
            if !is_top_rule(&frame.rows[above]) {
                continue;
            }
            if above + 1 < bottom && is_prompt_row(&frame.rows[above + 1]) && fits_guard(above) {
                return Some(above);
            }
            break;
        }
    }

    // Pattern 2: Hermes single status rule directly above the prompt row.
    for above in (last.saturating_sub(6)..last).rev() {
        if is_hermes_status_rule(&frame.rows[above])
            && is_prompt_row(&frame.rows[above + 1])
            && fits_guard(above)
        {
            return Some(above);
        }
    }

    None
}

impl Dock {
    pub(super) fn capture(&mut self, frame: &Frame, marks: &TerminalMarks) {
        let Some(start) = detect(frame) else {
            self.clear();
            return;
        };
        let last = frame
            .rows
            .iter()
            .rposition(|row| row.iter().any(|c| !blank(c)))
            .unwrap_or(start);
        let cols = frame.rows.first().map_or(0, Vec::len);
        self.rows = frame.rows[start..=last].to_vec();
        self.cols = cols;
        self.marks = TerminalMarks {
            links: marks
                .links
                .iter()
                .filter(|link| {
                    let row = usize::from(link.row);
                    row >= start && row <= last
                })
                .map(|link| TerminalLink {
                    row: link.row - start as u16,
                    from: link.from,
                    to: link.to,
                    url: link.url.clone(),
                })
                .collect(),
            wrapped: marks
                .wrapped
                .iter()
                .copied()
                .filter(|row| {
                    let row = usize::from(*row);
                    row >= start && row < last
                })
                .map(|row| row - start as u16)
                .collect(),
        };
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
        self.cols = 0;
        self.marks = TerminalMarks::default();
    }

    pub(super) fn height(&self) -> usize {
        self.rows.len()
    }

    /// Overlays the captured prompt dock onto the bottom of the visible window
    /// `[vis_top, vis_top + vis_rows)`. Returns the composited frame, marks,
    /// and the frame row index where the dock begins.
    pub(super) fn composite(
        &self,
        frame: &Frame,
        marks: &TerminalMarks,
        vis_top: usize,
        vis_rows: usize,
    ) -> Option<(Frame, TerminalMarks, usize)> {
        if self.rows.is_empty() || vis_rows <= self.rows.len() + 2 {
            return None;
        }
        let cols = frame.rows.first().map_or(0, Vec::len);
        if cols != self.cols {
            return None;
        }
        let dock_start = vis_top + vis_rows - self.rows.len();
        if dock_start + self.rows.len() > frame.rows.len() {
            return None;
        }
        let mut out = frame.clone();
        out.cursor = None;
        for (offset, row) in self.rows.iter().enumerate() {
            out.rows[dock_start + offset].clone_from(row);
        }
        let mut out_marks = TerminalMarks {
            links: marks
                .links
                .iter()
                .filter(|link| usize::from(link.row) < dock_start)
                .cloned()
                .collect(),
            wrapped: marks
                .wrapped
                .iter()
                .copied()
                .filter(|row| usize::from(*row) + 1 < dock_start)
                .collect(),
        };
        let shift = dock_start as u16;
        out_marks.links.extend(self.marks.links.iter().map(|link| {
            TerminalLink {
                row: link.row + shift,
                from: link.from,
                to: link.to,
                url: link.url.clone(),
            }
        }));
        out_marks
            .wrapped
            .extend(self.marks.wrapped.iter().map(|row| row + shift));
        Some((out, out_marks, dock_start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::Rgb;

    fn make_frame(lines: &[&str], cols: usize) -> Frame {
        let blank_cell = Cell {
            text: " ".into(),
            foreground: Rgb(230, 230, 230),
            background: Rgb(20, 20, 20),
            selected: false,
            style: Default::default(),
        };
        let rows = lines
            .iter()
            .map(|line| {
                let mut row = vec![blank_cell.clone(); cols];
                for (i, ch) in line.chars().enumerate().take(cols) {
                    row[i].text = ch.to_string();
                }
                row
            })
            .collect();
        Frame {
            rows,
            background: Rgb(20, 20, 20),
            cursor: Some((2, lines.len().saturating_sub(3) as u16)),
        }
    }

    #[test]
    fn detects_agy_single_and_multiline_prompt_dock() {
        let rule = "─".repeat(40);
        let single = make_frame(
            &[
                "output 1",
                "output 2",
                "output 3",
                "output 4",
                "output 5",
                &rule,
                ">",
                &rule,
                "? for shortcuts",
                "",
            ],
            40,
        );
        assert_eq!(detect(&single), Some(5));

        let multi = make_frame(
            &[
                "output 1",
                "output 2",
                "output 3",
                "output 4",
                "output 5",
                &rule,
                "> first line",
                "  second line",
                &rule,
                "esc to cancel",
            ],
            40,
        );
        assert_eq!(detect(&multi), Some(5));
    }

    #[test]
    fn detects_claude_and_grok_boxed_prompt_docks() {
        let rule = "─".repeat(40);
        let claude = make_frame(
            &[
                "reply 1",
                "reply 2",
                "reply 3",
                "reply 4",
                &rule,
                "❯ ask anything",
                &rule,
                "  shift+tab to cycle",
            ],
            40,
        );
        assert_eq!(detect(&claude), Some(4));

        let top = format!("╭{}╮", "─".repeat(38));
        let bot = format!("╰{}╯", "─".repeat(38));
        let grok = make_frame(
            &[
                "reply 1",
                "reply 2",
                "reply 3",
                "reply 4",
                &top,
                "│ > hello grok",
                &bot,
            ],
            40,
        );
        assert_eq!(detect(&grok), Some(4));
    }

    #[test]
    fn detects_hermes_single_status_rule_dock() {
        let status = "── 12k tokens │ ready ──";
        let frame = make_frame(
            &[
                "line 1",
                "line 2",
                "line 3",
                "line 4",
                status,
                "› next step",
            ],
            40,
        );
        assert_eq!(detect(&frame), Some(4));
    }

    #[test]
    fn rejects_plain_shell_and_tiny_pane() {
        let shell = make_frame(
            &[
                "ls -la",
                "Cargo.toml",
                "src/",
                "README.md",
                "lume@mac repos %",
                "",
            ],
            40,
        );
        assert_eq!(detect(&shell), None);

        let rule = "─".repeat(40);
        let tiny = make_frame(&[&rule, ">", &rule, "esc to cancel"], 40);
        assert_eq!(detect(&tiny), None);
    }

    #[test]
    fn composites_dock_clears_cursor_and_shifts_marks() {
        let rule = "─".repeat(40);
        let live = make_frame(
            &[
                "old 0",
                "old 1",
                "old 2",
                "old 3",
                "old 4",
                &rule,
                "> pinned",
                &rule,
                "https://example.com",
                "",
            ],
            40,
        );
        let live_marks = TerminalMarks {
            links: vec![TerminalLink {
                row: 8,
                from: 0,
                to: 19,
                url: "https://example.com".into(),
            }],
            wrapped: vec![6],
        };
        let mut dock = Dock::default();
        dock.capture(&live, &live_marks);
        assert_eq!(dock.height(), 4);

        let history = make_frame(
            &[
                "hist 0",
                "hist 1",
                "hist 2",
                "hist 3",
                "hist 4",
                "hist 5",
                "hist 6",
                "hist 7",
                "hist 8",
                "hist 9",
            ],
            40,
        );
        let hist_marks = TerminalMarks {
            links: vec![
                TerminalLink {
                    row: 1,
                    from: 0,
                    to: 6,
                    url: "https://keep.example".into(),
                },
                TerminalLink {
                    row: 8,
                    from: 0,
                    to: 6,
                    url: "https://covered.example".into(),
                },
            ],
            wrapped: vec![2, 5, 7],
        };

        let (out, out_marks, start) = dock.composite(&history, &hist_marks, 0, 10).unwrap();
        assert_eq!(start, 6);
        assert_eq!(out.cursor, None);
        let text_of = |row: usize| -> String {
            out.rows[row].iter().map(|c| c.text.as_str()).collect::<String>()
        };
        assert!(text_of(5).starts_with("hist 5"));
        assert!(text_of(6).starts_with("────"));
        assert!(text_of(7).starts_with("> pinned"));
        assert!(text_of(8).starts_with("────"));
        assert!(text_of(9).starts_with("https://example.com"));
        assert_eq!(out_marks.links.len(), 2);
        assert_eq!(out_marks.links[0].row, 1);
        assert_eq!(out_marks.links[0].url, "https://keep.example");
        assert_eq!(out_marks.links[1].row, 9);
        assert_eq!(out_marks.links[1].url, "https://example.com");
        assert_eq!(out_marks.wrapped, vec![2, 7]);
    }
}
