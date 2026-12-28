//! Follows the rows where a person began to type a command. A shell doesn't
//! say where the output of a command starts, and the rows move while more
//! comes after them.
use super::{
    Handle, OK, Raw, Terminal, check,
    marks::{Place, Point},
    read,
};
use anyhow::Result;
use std::{collections::VecDeque, ffi::c_int, ptr};

const DATA_CURSOR_X: c_int = 3;
const DATA_CURSOR_Y: c_int = 4;
/// Counts from the oldest line that is left.
const SCREEN: c_int = 2;
/// Commands without an output can stand between the last one and now.
const LINES: usize = 12;

#[derive(Default)]
pub(super) struct Followed {
    lines: VecDeque<Line>,
    count: u64,
}

struct Line {
    row: Handle,
    number: u64,
    prompt: String,
    cancelled: bool,
}

/// A row where someone began to type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begun {
    /// The first one is 1.
    pub number: u64,
    /// Counts from the oldest line that is left.
    pub row: u32,
    /// The words that stood in front of the cursor.
    pub prompt: String,
    /// The user interrupted this draft before submitting it.
    pub cancelled: bool,
}

impl Terminal {
    /// The row of the cursor, counted from the oldest line that is left, and
    /// its column. A program that fills the screen has no such row.
    pub fn cursor_line(&self) -> Result<Option<(u32, u16)>> {
        if self.fills_screen()? {
            return Ok(None);
        }
        let get = self.api.ghostty_terminal_get;
        let (x, y) = unsafe {
            (
                read::<u16>(get, self.terminal.0, DATA_CURSOR_X, None)?,
                read::<u16>(get, self.terminal.0, DATA_CURSOR_Y, None)?,
            )
        };
        Ok(Some((self.kept()? as u32 + u32::from(y), x)))
    }

    /// Someone begins to type in the row of the cursor, behind `prompt`.
    pub fn begin_line(&mut self, prompt: String) -> Result<()> {
        let Some((row, _)) = self.cursor_line()? else {
            return Ok(());
        };
        let mut raw: Raw = ptr::null_mut();
        let place = Point::new(SCREEN, 0, row);
        check(unsafe {
            (self.api.ghostty_terminal_grid_ref_track)(self.terminal.0, place, &mut raw)
        })?;
        self.begun.count += 1;
        if self.begun.lines.len() == LINES {
            self.begun.lines.pop_front();
        }
        self.begun.lines.push_back(Line {
            row: Handle(raw, self.api.ghostty_tracked_grid_ref_free),
            number: self.begun.count,
            prompt,
            cancelled: false,
        });
        Ok(())
    }

    /// Some shells leave the abandoned words visible without printing ^C.
    /// Keep the row as a boundary for the preceding command's output.
    pub fn cancel_line(&mut self) -> Result<()> {
        let Some((row, _)) = self.cursor_line()? else {
            return Ok(());
        };
        if let Some(line) = self.begun.lines.back_mut() {
            let point = self.api.ghostty_tracked_grid_ref_point;
            let mut place = Place::default();
            if unsafe { point(line.row.0, SCREEN, &mut place) } == OK && place.y == row {
                line.cancelled = true;
            }
        }
        Ok(())
    }

    /// Where those rows are now, the latest one last. A row that Ghostty has
    /// forgotten can name another one, so compare the words in front.
    pub fn begun(&self) -> Vec<Begun> {
        let point = self.api.ghostty_tracked_grid_ref_point;
        let lines = self.begun.lines.iter().filter_map(|line| {
            let mut place = Place::default();
            let found = unsafe { point(line.row.0, SCREEN, &mut place) } == OK;
            found.then(|| Begun {
                number: line.number,
                row: place.y,
                prompt: line.prompt.clone(),
                cancelled: line.cancelled,
            })
        });
        lines.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_row_is_found_again_after_it_scrolled_and_after_the_columns_changed() {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return;
        };
        let mut terminal = unsafe { Terminal::load(Path::new(&library), 40, 8) }.unwrap();
        terminal.write(b"hello\r\nPS> ");
        assert_eq!(terminal.cursor_line().unwrap(), Some((1, 4)));
        terminal.begin_line("PS> ".into()).unwrap();
        terminal.write(b"first\r\n");
        let words = |terminal: &mut Terminal, row: u32| {
            let back = (terminal.kept().unwrap() as u32).saturating_sub(row);
            let (frame, back, _) = terminal.history(back).unwrap();
            let top = terminal.kept().unwrap() as u32 - back;
            let row = &frame.rows[(row - top) as usize];
            let row = row.iter().map(|cell| cell.text.as_str());
            row.collect::<String>().trim_end().to_owned()
        };
        for line in 0..300 {
            terminal.write(format!("{line}\r\n").as_bytes());
        }
        let begun = terminal.begun();
        assert_eq!((begun.len(), begun[0].number, begun[0].row), (1, 1, 1));
        assert_eq!(words(&mut terminal, begun[0].row), "PS> first");
        terminal.resize(60, 12).unwrap();
        terminal.write(b"PS> ");
        terminal.begin_line("PS> ".into()).unwrap();
        terminal.write(b"second\r\n");
        let begun = terminal.begun();
        assert_eq!(words(&mut terminal, begun[0].row), "PS> first");
        assert_eq!(words(&mut terminal, begun[1].row), "PS> second");
        // The oldest lines go. What the row says then is no prompt any more.
        for line in 0..12_000 {
            terminal.write(format!("{line}\r\n").as_bytes());
        }
        for begun in terminal.begun() {
            assert!(!words(&mut terminal, begun.row).starts_with("PS>"));
        }
        terminal.write(b"\x1b[?1049h");
        assert_eq!(terminal.cursor_line().unwrap(), None);
        terminal.begin_line(String::new()).unwrap();
        terminal.write(b"\x1b[?1049l");
        assert!(terminal.begun().iter().all(|line| line.number < 3));
        for _ in 0..30 {
            terminal.begin_line("$ ".into()).unwrap();
        }
        assert_eq!(terminal.begun().len(), LINES);
        assert_eq!(terminal.begun().last().unwrap().number, 32);
    }
}
