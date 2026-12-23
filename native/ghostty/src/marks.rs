//! What the screen says besides its letters: the links that a program set,
//! the rows that go on below, and whether a paste arrives as one piece.
use super::{OK, OUT_OF_SPACE, Raw, Terminal, check, read};
use anyhow::Result;
use std::{ffi::c_int, ptr};
use togle_session::{ScreenView, TerminalLink, TerminalMarks};

const DATA_ROWS: c_int = 2;
const DATA_COLS: c_int = 1;
const DATA_SCROLLBACK_ROWS: c_int = 15;
const DATA_MODE: c_int = 37;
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
#[derive(Clone, Copy)]
struct Place {
    x: u16,
    y: u32,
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

#[repr(C)]
pub(super) struct GridRef {
    node: Raw,
    x: u16,
    y: u16,
}

impl Terminal {
    /// The program takes a paste as one piece.
    pub fn pastes(&self) -> Result<bool> {
        let mut mode = Mode {
            mode: BRACKETED_PASTE,
            value: false,
        };
        let get = self.api.ghostty_terminal_get;
        check(unsafe { get(self.terminal.0, DATA_MODE, (&raw mut mode).cast()) })?;
        Ok(mode.value)
    }

    fn at(&self, x: u16, y: u16) -> Option<GridRef> {
        let mut found = GridRef {
            node: ptr::null_mut(),
            x: 0,
            y: 0,
        };
        let point = Point {
            tag: VIEWPORT,
            value: PointValue {
                place: Place { x, y: y.into() },
            },
        };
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
    pub(super) fn view(&self) -> Result<ScreenView> {
        let get = self.api.ghostty_terminal_get;
        let size = |field| unsafe { read::<u16>(get, self.terminal.0, field, None) };
        let (cols, rows) = (size(DATA_COLS)?, size(DATA_ROWS)?);
        let mut marks = TerminalMarks::default();
        for y in 0..rows {
            if self.row(y, ROW_WRAPS) {
                marks.wrapped.push(y);
            }
            if !self.row(y, ROW_HAS_LINKS) {
                continue;
            }
            for x in 0..cols {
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
            scrolled: unsafe { read::<u64>(get, self.terminal.0, DATA_SCROLLBACK_ROWS, None)? },
            marks,
            packed: None,
        })
    }
}
