//! Counts the lines that ever scrolled out above the live screen. Ghostty
//! forgets the oldest ones, a few hundred at a time, so the lines that it still
//! has cannot number themselves. It follows one row for us through all of that.
use super::{Handle, OK, Raw, Terminal, check, marks::Place, marks::Point, read};
use anyhow::Result;
use std::{ffi::c_int, ptr};

const DATA_ROWS: c_int = 2;
const DATA_ACTIVE_SCREEN: c_int = 6;
const DATA_SCROLLBACK_ROWS: c_int = 15;
const ALTERNATE_SCREEN: c_int = 1;
/// Counts from the oldest line that is left.
const SCREEN: c_int = 2;

#[derive(Default)]
pub(super) struct Passed {
    /// The last line above the live screen, when it was read last.
    mark: Option<Mark>,
    /// The lines that Ghostty has forgotten.
    gone: u64,
    scrolled: u64,
}

struct Mark {
    row: Handle,
    /// The number of its line. The first one ever is zero.
    line: u64,
}

impl Terminal {
    /// A program such as an editor put its own screen in front of the lines.
    pub(super) fn fills_screen(&self) -> Result<bool> {
        let get = self.api.ghostty_terminal_get;
        let screen = unsafe { read::<c_int>(get, self.terminal.0, DATA_ACTIVE_SCREEN, None)? };
        Ok(screen == ALTERNATE_SCREEN)
    }

    /// How many lines above the live screen can still be read.
    pub fn kept(&self) -> Result<u64> {
        let get = self.api.ghostty_terminal_get;
        unsafe { read(get, self.terminal.0, DATA_SCROLLBACK_ROWS, None) }
    }

    /// How many lines ever scrolled out. A line keeps its number until the
    /// columns change. Lines that someone cleared never lend theirs to others.
    pub(super) fn passed(&mut self) -> Result<u64> {
        if self.fills_screen()? {
            // The lines wait behind it.
            return Ok(self.passed.scrolled);
        }
        let kept = self.kept()?;
        if let Some(mark) = self.passed.mark.take() {
            let mut place = Place::default();
            let point = self.api.ghostty_tracked_grid_ref_point;
            let found = unsafe { point(mark.row.0, SCREEN, &mut place) } == OK;
            let gone = mark.line.saturating_sub(place.y.into());
            self.passed.gone = if found && (place.y > 0 || gone <= self.passed.gone) {
                gone.max(self.passed.gone)
            } else {
                // Cleared, or so much came since that nothing older is left.
                let get = self.api.ghostty_terminal_get;
                let rows: u16 = unsafe { read(get, self.terminal.0, DATA_ROWS, None)? };
                mark.line + 1 + u64::from(rows)
            };
        }
        self.passed.scrolled = self.passed.gone + kept;
        if let Some(last) = kept.checked_sub(1) {
            let mut row: Raw = ptr::null_mut();
            let last = Point::new(SCREEN, 0, last as u32);
            check(unsafe {
                (self.api.ghostty_terminal_grid_ref_track)(self.terminal.0, last, &mut row)
            })?;
            self.passed.mark = Some(Mark {
                row: Handle(row, self.api.ghostty_tracked_grid_ref_free),
                line: self.passed.scrolled - 1,
            });
        }
        Ok(self.passed.scrolled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn terminal(cols: u16, rows: u16) -> Option<Terminal> {
        let library = std::env::var_os("TOGLE_GHOSTTY_VT")?;
        Some(unsafe { Terminal::load(Path::new(&library), cols, rows) }.unwrap())
    }

    fn words(frame: &crate::Frame, row: usize) -> String {
        let row = frame.rows[row].iter().map(|cell| cell.text.as_str());
        row.collect::<String>().trim_end().to_owned()
    }

    /// Every line says its own number.
    fn print(terminal: &mut Terminal, lines: std::ops::Range<u32>) {
        for line in lines {
            terminal.write(format!("{line}\r\n").as_bytes());
        }
    }

    #[test]
    fn a_line_keeps_its_number_while_the_oldest_ones_go() {
        let Some(mut terminal) = terminal(120, 32) else {
            return;
        };
        let mut most = 0;
        // Uneven steps, up to more than a whole screen at a time.
        let steps = [7, 1, 90, 31, 33, 400, 12];
        let mut printed = 0;
        while printed < 24_000 {
            for step in steps {
                print(&mut terminal, printed..printed + step);
                printed += step;
                let back = terminal.kept().unwrap().min(40) as u32;
                let (frame, back, view) = terminal.history(back).unwrap();
                let first = view.scrolled - u64::from(back);
                assert_eq!(words(&frame, 0), first.to_string());
                // The live screen ends with the cursor on an empty row.
                assert_eq!(view.scrolled, u64::from(printed.saturating_sub(31)));
            }
            most = most.max(terminal.kept().unwrap());
        }
        let kept = terminal.kept().unwrap();
        assert!(kept < u64::from(printed), "the oldest ones are gone");
        assert!((4_500..5_500).contains(&most), "{most}");
        let (frame, back, view) = terminal.history(50_000).unwrap();
        assert_eq!(u64::from(back), kept);
        assert_eq!(words(&frame, 0), (view.scrolled - kept).to_string());
    }

    #[test]
    fn cleared_lines_and_a_full_screen_program_do_not_lend_their_numbers() {
        let Some(mut terminal) = terminal(40, 8) else {
            return;
        };
        let scrolled = |terminal: &mut Terminal| terminal.screen().unwrap().1.scrolled;
        print(&mut terminal, 0..100);
        assert_eq!(scrolled(&mut terminal), 93);
        terminal.write(b"\x1b[?1049h");
        print(&mut terminal, 0..50);
        assert_eq!(scrolled(&mut terminal), 93);
        assert_eq!(terminal.kept().unwrap(), 0);
        terminal.write(b"\x1b[?1049l");
        assert_eq!(scrolled(&mut terminal), 93);
        assert_eq!(terminal.kept().unwrap(), 93);
        // What a shell sends for `clear`, and a few lines right after it.
        for after in [0, 20] {
            let before = scrolled(&mut terminal);
            terminal.write(b"\x1b[H\x1b[2J\x1b[3J");
            print(&mut terminal, 0..after);
            let now = scrolled(&mut terminal);
            let kept = terminal.kept().unwrap();
            assert!(now - kept >= before, "{before} {now} {kept}");
            print(&mut terminal, 0..30);
        }
    }

    #[test]
    fn a_taller_window_takes_lines_back_under_their_numbers() {
        let Some(mut terminal) = terminal(40, 8) else {
            return;
        };
        print(&mut terminal, 0..100);
        for rows in [8, 20, 5, 12] {
            terminal.resize(40, rows).unwrap();
            let (frame, view) = terminal.screen().unwrap();
            assert_eq!(words(&frame, 0), view.scrolled.to_string(), "{rows} rows");
        }
    }
}
