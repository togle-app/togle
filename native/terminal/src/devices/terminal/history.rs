//! A small window of real, numbered rows for moving back and forth while
//! the host is fetching another page. Never fill in a line we haven't seen.
use super::Pane;
use std::{collections::VecDeque, mem::size_of_val};
use togle_session::{Cell, Frame, Rgb, ScreenView, TerminalMarks};

/// Relative to the same live screen, per connection. Work with decoded rows
/// so moving the scrollbar doesn't have to reload a terminal emulator.
#[derive(Default)]
pub(super) struct Pages {
    pages: VecDeque<Page>,
    /// How many lines the program had printed when their places were counted.
    printed: u64,
    /// The drawing that they are from.
    drawing: Option<u64>,
    look: Look,
}

/// Only pages with the same columns, rows and background fit together.
type Look = (usize, usize, Rgb);

struct Page {
    /// How far back its first row is. A row at zero or below is on the live
    /// screen, and the program can still change it.
    back: u32,
    rows: Vec<Vec<Cell>>,
    marks: TerminalMarks,
}

fn look(frame: &Frame) -> Look {
    let cols = frame.rows.first().map_or(0, Vec::len);
    (cols, frame.rows.len(), frame.background)
}

impl Pages {
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// The program changed its screen. Rows that left the screen before stay
    /// as they are, and every new line pushes them further back.
    pub fn pushed(&mut self, (cols, rows): (usize, usize), printed: u64) {
        if (cols, rows) != (self.look.0, self.look.1) {
            self.clear();
        }
        // A page that was asked for can overtake an earlier screen.
        let more = printed.saturating_sub(self.printed);
        let more = u32::try_from(more).unwrap_or(u32::MAX);
        self.printed = self.printed.max(printed);
        self.pages.retain_mut(|page| {
            page.rows.truncate(page.back as usize);
            page.back = page.back.saturating_add(more);
            !page.rows.is_empty() && u64::from(page.back) <= super::BACK
        });
    }

    fn remember(&mut self, back: u32, frame: &Frame, marks: &TerminalMarks, printed: u64) {
        let look = look(frame);
        if look != self.look {
            self.clear();
            self.look = look;
        }
        if printed > self.printed {
            self.pushed((look.0, look.1), printed);
        }
        let more = u32::try_from(self.printed - printed).unwrap_or(u32::MAX);
        let mut rows = frame.rows.clone();
        if more > 0 {
            // The program went on since then.
            rows.truncate(back as usize);
        }
        // The history request itself works for screens of any size.
        let cells = rows.iter().flatten();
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
        let back = back.saturating_add(more);
        self.pages.retain(|page| page.back != back);
        self.pages.truncate(4);
        self.pages.push_front(Page {
            back,
            rows,
            marks: marks.clone(),
        });
    }

    /// How far back every row from this place on is here.
    fn top(&self, from: u32) -> u32 {
        let mut top = from;
        while let Some(next) = (self.pages.iter())
            .filter(|page| page.back > top && page.back <= top + page.rows.len() as u32)
            .map(|page| page.back)
            .max()
        {
            top = next;
        }
        top
    }

    fn page(&self, back: u32) -> Option<(Frame, TerminalMarks)> {
        let (_, height, background) = self.look;
        let mut rows = Vec::with_capacity(height);
        let mut marks = TerminalMarks::default();
        for y in 0..height {
            let (cells, source, from) = self.pages.iter().find_map(|page| {
                let from = (page.back + y as u32).checked_sub(back)?;
                Some((page.rows.get(from as usize)?, &page.marks, from as u16))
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
        let frame = Frame {
            rows,
            background,
            cursor: None,
        };
        (height > 0).then_some((frame, marks))
    }
}

impl Pane {
    /// How many lines came since the rows on the screen were counted, as far
    /// as the pages here know them.
    fn since(&self) -> u32 {
        let more = (self.live.pages.printed).saturating_sub(self.screen.view.scrolled);
        u32::try_from(more).unwrap_or(u32::MAX)
    }

    /// The host can change unscrolled rows without advancing the line
    /// counter. A pushed change discards these rows, even at the same size.
    pub(super) fn remember_page(&mut self, back: u32, frame: &Frame, view: &ScreenView) {
        if !self.live.on {
            return;
        }
        let pages = &mut self.live.pages;
        if pages.drawing != view.drawing {
            pages.clear();
            pages.drawing = view.drawing;
        }
        if back == 0 {
            let (cols, rows, _) = look(frame);
            return pages.pushed((cols, rows), view.scrolled);
        }
        if let Some(previous) = &self.screen.frame
            && self.history == 0
            && !self.live.stale
            && view.scrolled == self.screen.view.scrolled
            && view.drawing == self.screen.view.drawing
        {
            pages.remember(0, previous, &self.screen.view.marks, view.scrolled);
        }
        self.keep_page(back, frame, &view.marks, view.scrolled);
    }

    /// Keeps a page that nobody looks at yet.
    pub(super) fn keep_page(
        &mut self,
        back: u32,
        frame: &Frame,
        marks: &TerminalMarks,
        printed: u64,
    ) {
        self.live.pages.remember(back, frame, marks, printed);
    }

    /// How far back every row is here, counted from the end that shows now.
    pub(super) fn reach(&self) -> u32 {
        let since = self.since();
        let top = self.live.pages.top(self.history.saturating_add(since));
        top.saturating_sub(since)
    }

    /// The page above the rows that are here already, once someone goes there.
    /// Without it, the wheel would wait for the other device at every page.
    pub(super) fn further(&mut self) -> Option<u32> {
        let rows = self.screen.frame.as_ref()?.rows.len() as u32;
        let above = u32::try_from(self.above.unwrap_or(0).min(super::BACK)).ok()?;
        let above = above.saturating_sub(self.since());
        let top = self.reach();
        let next = top.saturating_add(rows).min(above);
        let wants = self.live.up && self.history > 0 && next > top && top < self.history + rows;
        // A host can have fewer rows than it said.
        let line = self.screen.view.scrolled.saturating_sub(next.into());
        (wants && self.live.asked.replace(line) != Some(line)).then_some(next)
    }

    /// The request still goes to the host. If its whole viewport is already
    /// here, show it immediately, including the correct wraps and link rows.
    pub(super) fn show_known(&mut self, back: u32) {
        if back > 0
            && back != self.history
            && self.above.is_none_or(|above| u64::from(back) <= above)
            && let Some((frame, marks)) = (self.live.pages).page(back.saturating_add(self.since()))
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
    use togle_session::TerminalLink;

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
            above: Some(100),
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
