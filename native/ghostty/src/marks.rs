//! What the screen says besides its letters: the links that a program set,
//! the rows that go on below, and whether a paste arrives as one piece.
use super::{Frame, OK, OUT_OF_SPACE, Raw, Terminal, check, read};
use anyhow::Result;
use std::{ffi::c_int, ptr};
use togle_session::{CellStyle, ScreenView, TerminalLink, TerminalMarks, Wheel};

const DATA_ACTIVE_SCREEN: c_int = 6;
const DATA_MOUSE_TRACKING: c_int = 11;
/// Arrow keys, the cursor, the mouse in its three amounts and three spellings,
/// the focus, the wheel as arrow keys, and whole pastes.
const SETTINGS: [u16; 13] = [
    1, 25, 66, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1015, 1016, 2004,
];
const DATA_MODE: c_int = 37;
const ALTERNATE_SCREEN: c_int = 1;
const CURSOR_KEYS: u16 = 1;
const MOUSE_IN_DIGITS: u16 = 1006;
const ALTERNATE_SCROLL: u16 = 1007;
const BRACKETED_PASTE: u16 = 2004;
const VIEWPORT: c_int = 1;
const ROW_WRAPS: c_int = 1;
const ROW_HAS_LINKS: c_int = 5;
const CELL_HAS_LINK: c_int = 7;
/// More than a screen shows. The rest stays plain words.
const LINKS: usize = 200;
const ADDRESS: usize = 2048;

#[repr(C)]
#[derive(Default)]
struct Mode {
    mode: u16,
    value: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Place {
    x: u16,
    pub(super) y: u32,
}

#[repr(C)]
pub(super) union PointValue {
    place: Place,
    _padding: [u64; 2],
}

#[repr(C)]
pub(super) struct Point {
    tag: c_int,
    value: PointValue,
}

impl Point {
    pub(super) fn new(tag: c_int, x: u16, y: u32) -> Self {
        Self {
            tag,
            value: PointValue {
                place: Place { x, y },
            },
        }
    }
}

#[repr(C)]
pub(super) struct GridRef {
    node: Raw,
    x: u16,
    y: u16,
}

impl Terminal {
    fn mode(&self, mode: u16) -> Result<bool> {
        let mut mode = Mode { mode, value: false };
        let get = self.api.ghostty_terminal_get;
        check(unsafe { get(self.terminal.0, DATA_MODE, (&raw mut mode).cast()) })?;
        Ok(mode.value)
    }

    /// Takes over what a program can set for its keys, its mouse and its pastes.
    /// The words on the screen and the lines above it stay.
    pub fn take_settings(&mut self, from: &Self) -> Result<()> {
        // Switching one kind of mouse off also ends the others. So that goes first.
        for (on, end) in [(false, 'l'), (true, 'h')] {
            for mode in SETTINGS {
                if from.mode(mode)? == on && self.mode(mode)? != on {
                    self.write(format!("\x1b[?{mode}{end}").as_bytes());
                }
            }
        }
        Ok(())
    }

    /// The program draws on the alternate screen, which has no history.
    pub fn full_screen(&self) -> Result<bool> {
        Ok(self.mode(1049)? || self.mode(1047)? || self.mode(47)?)
    }

    /// The program takes a paste as one piece.
    pub fn pastes(&self) -> Result<bool> {
        self.mode(BRACKETED_PASTE)
    }

    /// Who takes the wheel: the program, or the lines above it.
    pub fn wheel(&self) -> Result<Wheel> {
        let get = self.api.ghostty_terminal_get;
        if unsafe { read::<bool>(get, self.terminal.0, DATA_MOUSE_TRACKING, None)? } {
            return Ok(if self.mode(MOUSE_IN_DIGITS)? {
                Wheel::Mouse
            } else {
                Wheel::MouseBytes
            });
        }
        let screen = unsafe { read::<c_int>(get, self.terminal.0, DATA_ACTIVE_SCREEN, None)? };
        if screen != ALTERNATE_SCREEN || !self.mode(ALTERNATE_SCROLL)? {
            return Ok(Wheel::History);
        }
        Ok(if self.mode(CURSOR_KEYS)? {
            Wheel::Keypad
        } else {
            Wheel::Arrows
        })
    }

    fn at(&self, x: u16, y: u16) -> Option<GridRef> {
        let mut found = GridRef {
            node: ptr::null_mut(),
            x: 0,
            y: 0,
        };
        let point = Point::new(VIEWPORT, x, y.into());
        let code =
            unsafe { (self.api.ghostty_terminal_grid_ref)(self.terminal.0, point, &mut found) };
        (code == OK).then_some(found)
    }

    fn row(&self, y: u16, field: c_int) -> bool {
        let mut raw = 0;
        let mut set = false;
        self.at(0, y).is_some_and(|at| unsafe {
            (self.api.ghostty_grid_ref_row)(&at, &mut raw) == OK
                && (self.api.ghostty_row_get)(raw, field, (&raw mut set).cast()) == OK
        }) && set
    }

    /// The address that the program set on this cell.
    fn address(&self, x: u16, y: u16) -> Option<String> {
        let at = self.at(x, y)?;
        let (mut raw, mut linked) = (0, false);
        let has = unsafe {
            (self.api.ghostty_grid_ref_cell)(&at, &mut raw) == OK
                && (self.api.ghostty_cell_get)(raw, CELL_HAS_LINK, (&raw mut linked).cast()) == OK
        };
        if !has || !linked {
            return None;
        }
        let read = self.api.ghostty_grid_ref_hyperlink_uri;
        let mut bytes = vec![0; 256];
        let mut len = 0;
        let mut code = unsafe { read(&at, bytes.as_mut_ptr(), bytes.len(), &mut len) };
        if code == OUT_OF_SPACE && len <= ADDRESS {
            bytes.resize(len, 0);
            code = unsafe { read(&at, bytes.as_mut_ptr(), bytes.len(), &mut len) };
        }
        if code != OK || len == 0 {
            return None;
        }
        bytes.truncate(len);
        String::from_utf8(bytes).ok()
    }

    /// Reads the rows in view. Call it before the view moves again.
    pub(super) fn view(&mut self, frame: &Frame) -> Result<ScreenView> {
        let mut marks = TerminalMarks::default();
        for (y, row) in frame.rows.iter().enumerate() {
            let y = y as u16;
            if self.row(y, ROW_WRAPS) {
                marks.wrapped.push(y);
            }
            if !self.row(y, ROW_HAS_LINKS) {
                continue;
            }
            for (x, cell) in row.iter().enumerate() {
                // Concealed text can carry an OSC 8 address of its own.
                // Skip its URI entirely and split links across hidden gaps.
                if cell.style.has(CellStyle::HIDDEN) {
                    continue;
                }
                let x = x as u16;
                let Some(url) = self.address(x, y) else {
                    continue;
                };
                let full = marks.links.len() == LINKS;
                match marks.links.last_mut() {
                    Some(link) if link.row == y && link.to == x && link.url == url => link.to += 1,
                    _ if full => break,
                    _ => marks.links.push(TerminalLink {
                        row: y,
                        from: x,
                        to: x + 1,
                        url,
                    }),
                }
            }
        }
        Ok(ScreenView {
            pastes: self.pastes()?,
            scrolled: self.passed()?,
            wheel: self.wheel()?,
            cursor: self.cursor_shape()?,
            marks,
            drawing: None,
            clicks: None,
            fills: self.full_screen()?,
            packed: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn concealed_cells_never_send_their_links() -> Result<()> {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let mut terminal = unsafe { Terminal::load(Path::new(&library), 30, 4) }?;
        terminal.write(b"\x1b]8;;https://private.test\x1b\\\x1b[8mX\x1b[28m\x1b]8;;\x1b\\");
        terminal.write(b"\x1b]8;;https://public.test\x1b\\A\x1b[8mX\x1b[28mB\x1b]8;;\x1b\\");
        let (frame, view) = terminal.screen()?;
        for x in [0, 2] {
            assert!(frame.rows[0][x].style.has(CellStyle::HIDDEN));
            assert!(frame.rows[0][x].text.is_empty());
        }
        let links = view.marks.links;
        assert_eq!(links.len(), 2);
        for (link, x) in links.iter().zip([1, 3]) {
            assert_eq!(link.url, "https://public.test");
            assert_eq!((link.row, link.from, link.to), (0, x, x + 1));
        }
        Ok(())
    }
}
