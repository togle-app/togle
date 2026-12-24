//! The lines above the live screen that this device has read, each one under
//! the number that the host gave it.
use super::super::reflow::{Content, Part};
use crate::{Cell, Frame};
use std::{collections::BTreeMap, ops::Range};
use togle_session::{PackedFrame, TerminalLink, TerminalMarks};

/// Far more than someone reads at once. The ones farthest away go first.
pub(super) const MOST: usize = 4_000;

struct Line {
    row: PackedFrame,
    content: Content,
    links: Vec<TerminalLink>,
    wrapped: bool,
    /// The host sent it after it left the live screen. Until then it is what
    /// the live screen said there last.
    sure: bool,
}

#[derive(Default)]
pub(super) struct Lines {
    lines: BTreeMap<u64, Line>,
}

impl Lines {
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Takes the rows that begin with this number, up to a limit. Returns
    /// whether one of them is news.
    pub fn add(
        &mut self,
        first: u64,
        frame: Frame,
        marks: TerminalMarks,
        limit: u64,
        sure: bool,
    ) -> bool {
        if first >= limit {
            return false;
        }
        let mut news = false;
        let Frame {
            rows, background, ..
        } = frame;
        let mut links = BTreeMap::<u16, Vec<TerminalLink>>::new();
        for link in marks.links {
            links.entry(link.row).or_default().push(link);
        }
        for (number, row) in (first..limit).zip(rows) {
            let known = self.lines.get(&number);
            if known.is_some_and(|line| line.sure || !sure) {
                continue;
            }
            news = true;
            let content = Content::of(&row, background);
            let row = PackedFrame::pack(&Frame {
                rows: vec![row],
                background,
                cursor: None,
            });
            let index = (number - first) as u16;
            let line = Line {
                row,
                content,
                links: links.remove(&index).unwrap_or_default(),
                wrapped: marks.wrapped.contains(&index),
                sure,
            };
            self.lines.insert(number, line);
        }
        news
    }

    /// How many rows a line takes at this width.
    pub fn rows(&self, number: u64, columns: usize) -> Option<usize> {
        let line = self.lines.get(&number)?;
        Some(line.content.rows(columns))
    }

    pub fn parts(&self, number: u64, columns: usize) -> Vec<Part> {
        let line = self.lines.get(&number);
        line.map_or_else(Vec::new, |line| line.content.parts(columns))
    }

    pub fn has(&self, number: u64) -> bool {
        self.lines.contains_key(&number)
    }

    pub fn cells(&self, number: u64) -> Option<Vec<Cell>> {
        let line = self.lines.get(&number)?;
        line.row.clone().unpack().ok()?.rows.pop()
    }

    pub fn wrapped(&self, number: u64) -> bool {
        self.lines.get(&number).is_some_and(|line| line.wrapped)
    }

    pub fn links(&self, number: u64) -> &[TerminalLink] {
        self.lines.get(&number).map_or(&[], |line| &line.links)
    }

    pub fn before(&self, number: u64) -> Option<u64> {
        self.lines
            .range(..number)
            .next_back()
            .map(|(line, _)| *line)
    }

    pub fn after(&self, number: u64) -> Option<u64> {
        self.lines.range(number + 1..).next().map(|(line, _)| *line)
    }

    /// The line nearest to the ones in view that is not here. With `sure`,
    /// also one that the host has not confirmed.
    pub fn wanted(&self, all: Range<u64>, view: Range<u64>, sure: bool) -> Option<u64> {
        let wants = |number: &u64| {
            let line = self.lines.get(number);
            all.contains(number) && line.is_none_or(|line| sure && !line.sure)
        };
        let far = all.end.saturating_sub(view.end);
        let far = far.max(view.start.saturating_sub(all.start));
        let around = (1..=far).flat_map(|step| {
            let above = view.start.checked_sub(step);
            above.into_iter().chain([view.end + step - 1])
        });
        view.clone().chain(around).find(wants)
    }

    /// Lets go of the lines that nobody can come back to: from `end` on they
    /// are on the live screen, and the host has none before `oldest`. Those
    /// around the reader stay.
    pub fn trim(&mut self, view: Range<u64>, oldest: u64, end: u64) {
        self.lines
            .retain(|number, _| *number < end && (*number >= oldest || view.contains(number)));
        while self.lines.len() > MOST
            && let Some((first, _)) = self.lines.first_key_value()
            && let Some((last, _)) = self.lines.last_key_value()
        {
            if view.start.saturating_sub(*first) > last.saturating_sub(view.end) {
                self.lines.pop_first();
            } else {
                self.lines.pop_last();
            }
        }
    }

    /// Keeps the last ones for later. The host may have changed them by then.
    pub fn rest(&mut self, most: usize) {
        while self.lines.len() > most {
            self.lines.pop_first();
        }
        for line in self.lines.values_mut() {
            line.sure = false;
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lines.len()
    }
}
