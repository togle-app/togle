//! A small window of real, numbered rows for moving back and forth while
//! the host is fetching another page. Never fill in a line we haven't seen.
use super::Pane;
use std::{collections::VecDeque, mem::size_of_val};
use togle_session::{Frame, ScreenView, TerminalMarks};

/// Relative to the same live screen, per connection. Work with decoded rows
/// so moving the scrollbar doesn't have to reload a terminal emulator.
#[derive(Default)]
pub(super) struct Pages(VecDeque<(u32, Frame, TerminalMarks)>);

impl Pages {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn remember(&mut self, back: u32, frame: &Frame, marks: &TerminalMarks) {
        // The history request itself works for screens of any size.
        let cells = frame.rows.iter().flatten();
        let bytes = cells
            .map(|cell| size_of_val(cell) + cell.text.len())
            .sum::<usize>();
        let links = marks
            .links
            .iter()
            .map(|link| size_of_val(link) + link.url.len());
        if bytes + links.sum::<usize>() > 768 * 1024 {
            self.clear();
            return;
        }
        self.0.retain(|(at, ..)| *at != back);
        self.0.truncate(3);
        self.0.push_front((back, frame.clone(), marks.clone()));
    }

    fn page(&self, back: u32) -> Option<(Frame, TerminalMarks)> {
        let (_, newest, _) = self.0.front()?;
        let mut rows = Vec::with_capacity(newest.rows.len());
        let mut marks = TerminalMarks::default();
        for y in 0..newest.rows.len() {
            let (cells, source, from) = self.0.iter().find_map(|(at, frame, marks)| {
                let from = (*at + y as u32).checked_sub(back)?;
                Some((frame.rows.get(from as usize)?, marks, from as u16))
            })?;
            rows.push(cells.clone());
            if source.wrapped.contains(&from) {
                marks.wrapped.push(y as u16);
            }
            for link in source.links.iter().filter(|link| link.row == from) {
                let mut link = link.clone();
                link.row = y as u16;
                marks.links.push(link);
            }
        }
        Some((
            Frame {
                rows,
                background: newest.background,
                cursor: None,
            },
            marks,
        ))
    }
}

impl Pane {
    /// The host can change unscrolled rows without advancing the line
    /// counter. A pushed change discards these pages, even at the same size.
    pub(super) fn remember_page(&mut self, back: u32, frame: &Frame, view: &ScreenView) {
        if !self.live.on || back == 0 {
            self.live.pages.clear();
            return;
        }
        if let Some(previous) = &self.screen.frame {
            let same = view.scrolled == self.screen.view.scrolled
                && frame.background == previous.background
                && frame.rows.len() == previous.rows.len()
                && frame.rows.first().map(Vec::len) == previous.rows.first().map(Vec::len);
            if !same {
                self.live.pages.clear();
            } else if self.history == 0 && !self.live.stale {
                self.live
                    .pages
                    .remember(0, previous, &self.screen.view.marks);
            }
        }
        self.live.pages.remember(back, frame, &view.marks);
    }

    /// The request still goes to the host. If its whole viewport is already
    /// here, show it immediately, including the correct wraps and link rows.
    pub(super) fn show_known(&mut self, back: u32) {
        if back > 0
            && back != self.history
            && u64::from(back) <= self.above
            && let Some((frame, marks)) = self.live.pages.page(back)
        {
            let view = ScreenView {
                marks,
                ..self.screen.view.clone()
            };
            self.screen.set(frame, view);
            self.history = back;
            self.screen.pointer = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{Cell, Rgb, TerminalLink};

    fn page(text: &str, wrapped: u16) -> (Frame, ScreenView) {
        let rows = text
            .chars()
            .map(|ch| {
                vec![Cell {
                    text: ch.to_string(),
                    foreground: Rgb(240, 240, 240),
                    background: Rgb::default(),
                    style: Default::default(),
                    selected: false,
                }]
            })
            .collect();
        let link = TerminalLink {
            row: wrapped,
            from: 0,
            to: 1,
            url: format!("https://example.org/{text}"),
        };
        let marks = TerminalMarks {
            links: vec![link],
            wrapped: vec![wrapped],
        };
        let frame = Frame {
            rows,
            background: Rgb::default(),
            cursor: None,
        };
        let view = ScreenView {
            scrolled: 100,
            marks,
            ..Default::default()
        };
        (frame, view)
    }

    #[test]
    fn reverse_scrolling_uses_real_rows_and_remaps_links_without_a_round_trip() {
        let mut pane = Pane {
            above: 100,
            ..Pane::default()
        };
        pane.live.on = true;
        let (frame, view) = page("defg", 1);
        pane.screen.set(frame, view);
        let (frame, view) = page("abcd", 2);
        pane.remember_page(3, &frame, &view);
        pane.screen.set(frame, view);
        pane.history = 3;
        pane.move_by(-2);
        assert_eq!((pane.scroll, pane.history), (Some(1), 1));
        let rows = &pane.screen.frame.as_ref().unwrap().rows;
        let text: String = rows.iter().map(|line| line[0].text.as_str()).collect();
        assert_eq!(text, "cdef");
        let marks = &pane.screen.view.marks;
        assert_eq!(marks.wrapped, [0, 2]);
        assert_eq!((marks.links[0].row, marks.links[1].row), (0, 2));
        assert!(marks.links[1].url.ends_with("defg"));
        // No placeholder text and no stale pages on a new connection.
        pane.seek(8);
        assert_eq!((pane.position(), pane.history), (8, 1));
        pane.live.close();
        assert!(pane.live.pages.page(1).is_none());
    }

    #[test]
    fn a_different_width_or_scroll_epoch_starts_a_new_set_of_rows() {
        for resized in [false, true] {
            let mut pane = Pane::default();
            pane.live.on = true;
            let (frame, view) = page("defg", 1);
            pane.screen.set(frame, view);
            let (mut frame, mut view) = page("abcd", 2);
            if resized {
                for row in &mut frame.rows {
                    row.push(row[0].clone());
                }
            } else {
                view.scrolled += 1;
            }
            pane.remember_page(3, &frame, &view);
            assert!(pane.live.pages.page(1).is_none());
        }
    }
}
