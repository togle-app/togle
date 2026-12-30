//! Owns a terminal through the libghostty-vt 1.1.0 C interface.

mod begun;
mod cursor;
mod marks;
mod passed;
mod style;
use anyhow::{Context, Result, ensure};
use libloading::Library;
use std::ffi::{c_int, c_void};
use std::path::Path;
use std::ptr;
use std::sync::Arc;

pub use begun::Begun;
pub use togle_session::{Cell, Frame, Rgb, ScreenView};

type Raw = *mut c_void;
type Get = unsafe extern "C" fn(Raw, c_int, Raw) -> c_int;
type New = unsafe extern "C" fn(*const c_void, *mut Raw) -> c_int;
type Free = unsafe extern "C" fn(Raw);

const OK: c_int = 0;
const OUT_OF_SPACE: c_int = -3;
const NO_VALUE: c_int = -4;
const OPT_USERDATA: c_int = 1;
const OPT_WRITE_PTY: c_int = 2;
const OPT_SCROLLBACK_BYTES: c_int = 28;
const OPT_SCROLLBACK_LINES: c_int = 29;
const DATA_SCROLLBAR: c_int = 9;
const SCROLL_BOTTOM: c_int = 1;
const SCROLL_DELTA: c_int = 2;
const MAX_REPLY_BYTES: usize = 16 * 1024;
/// How many lines stay above the live screen. Ghostty keeps only a few
/// hundred when nobody asks for more.
const LINES: usize = 5_000;
/// Enough for so many lines of a very wide terminal.
const LINE_BYTES: usize = 24 * 1024 * 1024;
/// Tallest spare terminal allowed for Step 3 turns.
pub const MAX_SPARE_ROWS: u16 = 1650;
/// The most cells of one. An agent fills so many in a tenth of a second.
pub const SPARE_CELLS: u32 = 400_000;
/// Lean scrollback for the transient spare terminal used during turns.
const SPARE_LINES: usize = 2_000;
/// Empties the screen that a program draws on, and the lines above it.
const WIPE: &[u8] = b"\x1b[0m\x1b[H\x1b[2J\x1b[3J";
const SPARE_LINE_BYTES: usize = 4 * 1024 * 1024;
/// Minimal scrollback for the raw query-answering terminal.
const RAW_LINES: usize = 64;
const RAW_LINE_BYTES: usize = 256 * 1024;

const STATE_COLS: c_int = 1;
const STATE_ROWS: c_int = 2;
const STATE_ROW_ITERATOR: c_int = 4;
const STATE_BACKGROUND: c_int = 5;
const STATE_FOREGROUND: c_int = 6;
const STATE_CURSOR_VISIBLE: c_int = 11;
const STATE_CURSOR_IN_VIEW: c_int = 14;
const STATE_CURSOR_X: c_int = 15;
const STATE_CURSOR_Y: c_int = 16;
const ROW_CELLS: c_int = 3;
const ROW_SELECTION: c_int = 4;
const CELL_BACKGROUND: c_int = 5;
const CELL_FOREGROUND: c_int = 6;
const CELL_TEXT: c_int = 9;

macro_rules! ghostty_api {
    ($($symbol:ident: $signature:ty),+ $(,)?) => {
        struct Api {
            $($symbol: $signature,)+
            _library: Library,
        }
        impl Api {
            unsafe fn from_library(library: Library) -> Result<Self> {
                Ok(Self {
                    $($symbol: *unsafe { library.get(concat!(stringify!($symbol), "\0").as_bytes()) }
                        .context(stringify!($symbol))?,)+
                    _library: library,
                })
            }
        }
    };
}

ghostty_api! {
    ghostty_build_info: unsafe extern "C" fn(c_int, Raw) -> c_int,
    ghostty_terminal_new: unsafe extern "C" fn(*const c_void, *mut Raw, u16, u16) -> c_int,
    ghostty_terminal_free: Free,
    ghostty_snapshot_encode_buf: unsafe extern "C" fn(Raw, *mut u8, usize, *mut usize) -> c_int,
    ghostty_snapshot_decoder_new_buf:
        unsafe extern "C" fn(*const c_void, *mut Raw, *const u8, usize) -> c_int,
    ghostty_snapshot_decoder_decode: unsafe extern "C" fn(Raw, *mut Raw) -> c_int,
    ghostty_snapshot_decoder_free: Free,
    ghostty_terminal_vt_write: unsafe extern "C" fn(Raw, *const u8, usize),
    ghostty_terminal_set: unsafe extern "C" fn(Raw, c_int, *const c_void) -> c_int,
    ghostty_terminal_get: Get,
    ghostty_terminal_resize: unsafe extern "C" fn(Raw, u16, u16, u32, u32) -> c_int,
    ghostty_terminal_scroll_viewport: unsafe extern "C" fn(Raw, ScrollViewport) -> c_int,
    ghostty_render_state_new: New,
    ghostty_render_state_free: Free,
    ghostty_render_state_update: unsafe extern "C" fn(Raw, Raw) -> c_int,
    ghostty_render_state_get: Get,
    ghostty_render_state_row_iterator_new: New,
    ghostty_render_state_row_iterator_free: Free,
    ghostty_render_state_row_iterator_next: unsafe extern "C" fn(Raw) -> bool,
    ghostty_render_state_row_get: Get,
    ghostty_render_state_row_cells_new: New,
    ghostty_render_state_row_cells_free: Free,
    ghostty_render_state_row_cells_next: unsafe extern "C" fn(Raw) -> bool,
    ghostty_render_state_row_cells_get: Get,
    ghostty_terminal_grid_ref: unsafe extern "C" fn(Raw, marks::Point, *mut marks::GridRef) -> c_int,
    ghostty_terminal_grid_ref_track: unsafe extern "C" fn(Raw, marks::Point, *mut Raw) -> c_int,
    ghostty_tracked_grid_ref_free: Free,
    ghostty_tracked_grid_ref_point: unsafe extern "C" fn(Raw, c_int, *mut marks::Place) -> c_int,
    ghostty_grid_ref_row: unsafe extern "C" fn(*const marks::GridRef, *mut u64) -> c_int,
    ghostty_grid_ref_cell: unsafe extern "C" fn(*const marks::GridRef, *mut u64) -> c_int,
    ghostty_grid_ref_hyperlink_uri: unsafe extern "C" fn(*const marks::GridRef, *mut u8, usize, *mut usize) -> c_int,
    ghostty_row_get: unsafe extern "C" fn(u64, c_int, Raw) -> c_int,
    ghostty_cell_get: unsafe extern "C" fn(u64, c_int, Raw) -> c_int,
}

struct Handle(Raw, Free);

impl Handle {
    fn new(create: New, free: Free) -> Result<Self> {
        let mut raw = ptr::null_mut();
        check(unsafe { create(ptr::null(), &mut raw) })?;
        Ok(Self(raw, free))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) };
    }
}

#[repr(C)]
struct GhosttyBuffer {
    ptr: *mut u8,
    cap: usize,
    len: usize,
}

/// A loaded and version-checked library. A remote screen is a complete
/// snapshot. Reuse the library without carrying parser state, escape
/// fragments, scrollback or replies over to the next snapshot.
#[derive(Clone)]
pub struct Engine(Arc<Api>);

impl Engine {
    pub fn terminal(&self, cols: u16, rows: u16) -> Result<Terminal> {
        Terminal::from_api(self.0.clone(), cols, rows)
    }

    /// A transient terminal allowed up to 1,650 rows (at most SPARE_CELLS) with
    /// lean scrollback for per-device tall turn captures.
    pub fn spare_terminal(&self, cols: u16, rows: u16) -> Result<Terminal> {
        Terminal::from_api_limited(
            self.0.clone(),
            cols,
            rows,
            MAX_SPARE_ROWS,
            SPARE_LINES,
            SPARE_LINE_BYTES,
        )
    }

    /// A minimal terminal that only tracks modes/cursor to answer program queries
    /// for the exact current PTY size.
    pub fn raw_terminal(&self, cols: u16, rows: u16) -> Result<Terminal> {
        Terminal::from_api_limited(
            self.0.clone(),
            cols,
            rows,
            MAX_SPARE_ROWS,
            RAW_LINES,
            RAW_LINE_BYTES,
        )
    }
}

pub struct Terminal {
    passed: passed::Passed,
    begun: begun::Followed,
    cells: Handle,
    rows: Handle,
    state: Handle,
    terminal: Handle,
    api: Arc<Api>,
    replies: Option<Box<Replies>>,
}

#[derive(Default)]
struct Replies {
    bytes: Vec<u8>,
}

#[repr(C)]
union ScrollValue {
    delta: isize,
    _padding: [u64; 2],
}

#[repr(C)]
struct ScrollViewport {
    tag: c_int,
    value: ScrollValue,
}

#[repr(C)]
#[derive(Default)]
struct Scrollbar {
    total: u64,
    offset: u64,
    len: u64,
}

/// GhosttyRenderStateRowSelection in libghostty-vt 1.1.0. Its two
/// endpoints are inclusive. An inverted range represents no selection.
#[repr(C)]
struct RowSelection {
    size: usize,
    start: u16,
    end: u16,
}

impl Default for RowSelection {
    fn default() -> Self {
        Self {
            size: size_of::<Self>(),
            start: 1,
            end: 0,
        }
    }
}

impl Terminal {
    /// # Safety
    ///
    /// The path must identify the trusted libghostty-vt release for this platform.
    pub unsafe fn load(path: &Path, cols: u16, rows: u16) -> Result<Self> {
        let library = unsafe { Library::new(path.canonicalize()?) }
            .with_context(|| format!("Load Ghostty at {}", path.display()))?;
        Self::from_library(library, cols, rows)
    }

    #[cfg(target_os = "android")]
    pub fn load_packaged(cols: u16, rows: u16) -> Result<Self> {
        // Android searches this application's own packaged native libraries.
        let library =
            unsafe { Library::new("libghostty-vt.so") }.context("Load packaged Ghostty engine")?;
        Self::from_library(library, cols, rows)
    }

    fn from_library(library: Library, cols: u16, rows: u16) -> Result<Self> {
        let api = unsafe { Api::from_library(library)? };
        let mut version = [0usize; 3];
        for (i, part) in version.iter_mut().enumerate() {
            check(unsafe {
                (api.ghostty_build_info)(6 + i as c_int, (part as *mut usize).cast())
            })?;
        }
        ensure!(
            version == [1, 1, 0],
            "Expected libghostty-vt 1.1.0, got {version:?}"
        );
        Self::from_api(Arc::new(api), cols, rows)
    }

    pub fn engine(&self) -> Engine {
        Engine(self.api.clone())
    }

    fn from_api(api: Arc<Api>, cols: u16, rows: u16) -> Result<Self> {
        Self::from_api_limited(api, cols, rows, 500, LINES, LINE_BYTES)
    }

    fn from_api_limited(
        api: Arc<Api>,
        cols: u16,
        rows: u16,
        max_rows: u16,
        scrollback_lines: usize,
        scrollback_bytes: usize,
    ) -> Result<Self> {
        ensure!(
            (1..=500).contains(&cols)
                && (1..=max_rows).contains(&rows)
                && (max_rows <= 500 || u32::from(cols) * u32::from(rows) <= SPARE_CELLS),
            "Invalid viewport"
        );
        let mut raw = ptr::null_mut();
        check(unsafe { (api.ghostty_terminal_new)(ptr::null(), &mut raw, cols, rows) })?;
        let terminal = Handle(raw, api.ghostty_terminal_free);
        for (option, most) in [
            (OPT_SCROLLBACK_BYTES, scrollback_bytes),
            (OPT_SCROLLBACK_LINES, scrollback_lines),
        ] {
            check(unsafe {
                (api.ghostty_terminal_set)(terminal.0, option, (&raw const most).cast())
            })?;
        }
        let state = Handle::new(api.ghostty_render_state_new, api.ghostty_render_state_free)?;
        let rows = Handle::new(
            api.ghostty_render_state_row_iterator_new,
            api.ghostty_render_state_row_iterator_free,
        )?;
        let cells = Handle::new(
            api.ghostty_render_state_row_cells_new,
            api.ghostty_render_state_row_cells_free,
        )?;
        Ok(Self {
            passed: Default::default(),
            begun: Default::default(),
            cells,
            rows,
            state,
            terminal,
            api,
            replies: None,
        })
    }

    pub fn enable_replies(&mut self) -> Result<()> {
        if self.replies.is_none() {
            let mut replies = Box::<Replies>::default();
            let set = self.api.ghostty_terminal_set;
            let userdata = (&raw mut *replies).cast::<c_void>();
            // The Box remains in Terminal and outlives both the callback and the C handle.
            check(unsafe { set(self.terminal.0, OPT_USERDATA, userdata) })?;
            self.replies = Some(replies);
            check(unsafe {
                set(
                    self.terminal.0,
                    OPT_WRITE_PTY,
                    receive_reply as *const c_void,
                )
            })?;
        }
        Ok(())
    }

    pub fn save(&self) -> Result<Vec<u8>> {
        let mut size = 0usize;
        let query = unsafe {
            (self.api.ghostty_snapshot_encode_buf)(self.terminal.0, ptr::null_mut(), 0, &mut size)
        };
        ensure!(
            query == OK || query == OUT_OF_SPACE,
            "Ghostty snapshot size query returned {query}"
        );
        let mut bytes = vec![0u8; size.max(1)];
        check(unsafe {
            (self.api.ghostty_snapshot_encode_buf)(
                self.terminal.0,
                bytes.as_mut_ptr(),
                bytes.len(),
                &mut size,
            )
        })?;
        bytes.truncate(size);
        Ok(bytes)
    }

    pub fn restore(&mut self, bytes: &[u8]) -> Result<()> {
        self.load_saved(bytes, LINE_BYTES, LINES)
    }

    /// An empty spare terminal that knows all that the program set in this one:
    /// its own screen, the mouse, whole pastes, the keys. A program sets these
    /// things once and does not repeat them with each drawing.
    pub fn blank_spare(&self, cols: u16, rows: u16) -> Result<Terminal> {
        let mut blank = self.engine().spare_terminal(cols, rows)?;
        blank.load_saved(&self.save()?, SPARE_LINE_BYTES, SPARE_LINES)?;
        blank.resize(cols, rows)?;
        blank.write(WIPE);
        Ok(blank)
    }

    /// The same for the screen of a program that fills it. What stood there
    /// before the program, with the lines above it, stays below.
    pub fn blank_screen(&self) -> Result<Terminal> {
        let mut blank = self.engine().terminal(80, 24)?;
        blank.restore(&self.save()?)?;
        blank.write(WIPE);
        Ok(blank)
    }

    fn load_saved(&mut self, bytes: &[u8], most_bytes: usize, most_lines: usize) -> Result<()> {
        let (mut decoder, mut raw): (Raw, Raw) = (ptr::null_mut(), ptr::null_mut());
        check(unsafe {
            (self.api.ghostty_snapshot_decoder_new_buf)(
                ptr::null(),
                &mut decoder,
                bytes.as_ptr(),
                bytes.len(),
            )
        })?;
        let done = check(unsafe { (self.api.ghostty_snapshot_decoder_decode)(decoder, &mut raw) });
        unsafe { (self.api.ghostty_snapshot_decoder_free)(decoder) };
        done?;
        let terminal = Handle(raw, self.api.ghostty_terminal_free);
        let set = self.api.ghostty_terminal_set;
        for (option, most) in [
            (OPT_SCROLLBACK_BYTES, most_bytes),
            (OPT_SCROLLBACK_LINES, most_lines),
        ] {
            check(unsafe { set(terminal.0, option, (&raw const most).cast()) })?;
        }
        let state = Handle::new(
            self.api.ghostty_render_state_new,
            self.api.ghostty_render_state_free,
        )?;
        let had_replies = self.replies.is_some();
        self.state = state;
        self.passed = Default::default();
        self.begun = Default::default();
        self.terminal = terminal;
        self.replies = None;
        if had_replies {
            self.enable_replies()?;
        }
        Ok(())
    }

    pub fn take_replies(&mut self) -> Vec<u8> {
        self.replies
            .as_mut()
            .map_or_else(Vec::new, |replies| std::mem::take(&mut replies.bytes))
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        check(unsafe { (self.api.ghostty_terminal_resize)(self.terminal.0, cols, rows, 9, 19) })
    }

    pub fn write(&mut self, bytes: &[u8]) {
        unsafe {
            (self.api.ghostty_terminal_vt_write)(self.terminal.0, bytes.as_ptr(), bytes.len())
        };
    }

    /// The live screen with what else a window needs to know.
    pub fn screen(&mut self) -> Result<(Frame, ScreenView)> {
        let frame = self.frame()?;
        let view = self.view(&frame)?;
        Ok((frame, view))
    }

    /// As `screen`, but up to so many rows further back.
    pub fn history(&mut self, rows_back: u32) -> Result<(Frame, u32, ScreenView)> {
        let scroll = self.api.ghostty_terminal_scroll_viewport;
        // The renderer begins and ends an individual snapshot at the live viewport.
        check(unsafe {
            scroll(
                self.terminal.0,
                ScrollViewport {
                    tag: SCROLL_DELTA,
                    value: ScrollValue {
                        delta: -(rows_back.min(50_000) as isize),
                    },
                },
            )
        })?;
        let snapshot = self.screen().and_then(|(frame, view)| {
            let scrollbar: Scrollbar = unsafe {
                read(
                    self.api.ghostty_terminal_get,
                    self.terminal.0,
                    DATA_SCROLLBAR,
                    None,
                )?
            };
            let actual = scrollbar
                .total
                .saturating_sub(scrollbar.len)
                .saturating_sub(scrollbar.offset);
            Ok((frame, actual.min(u64::from(rows_back)) as u32, view))
        });
        check(unsafe {
            scroll(
                self.terminal.0,
                ScrollViewport {
                    tag: SCROLL_BOTTOM,
                    value: ScrollValue { _padding: [0; 2] },
                },
            )
        })?;
        snapshot
    }

    pub fn frame(&mut self) -> Result<Frame> {
        let api = &self.api;
        let state = self.state.0;
        check(unsafe { (api.ghostty_render_state_update)(state, self.terminal.0) })?;
        let get = api.ghostty_render_state_get;
        let cols = usize::from(unsafe { read::<u16>(get, state, STATE_COLS, None)? });
        let height = usize::from(unsafe { read::<u16>(get, state, STATE_ROWS, None)? });
        let background = unsafe { read::<Rgb>(get, state, STATE_BACKGROUND, None)? };
        let foreground = unsafe { read::<Rgb>(get, state, STATE_FOREGROUND, None)? };
        let visible = unsafe {
            read::<bool>(get, state, STATE_CURSOR_VISIBLE, None)?
                && read::<bool>(get, state, STATE_CURSOR_IN_VIEW, None)?
        };
        let cursor = if visible {
            Some(unsafe {
                (
                    read(get, state, STATE_CURSOR_X, None)?,
                    read(get, state, STATE_CURSOR_Y, None)?,
                )
            })
        } else {
            None
        };
        let mut rows = self.rows.0;
        let mut cells = self.cells.0;
        check(unsafe { get(state, STATE_ROW_ITERATOR, (&raw mut rows).cast()) })?;
        let mut frame = Frame {
            rows: Vec::with_capacity(height),
            background,
            cursor,
        };
        while unsafe { (api.ghostty_render_state_row_iterator_next)(rows) } {
            check(unsafe {
                (api.ghostty_render_state_row_get)(rows, ROW_CELLS, (&raw mut cells).cast())
            })?;
            let selection = unsafe {
                read(
                    api.ghostty_render_state_row_get,
                    rows,
                    ROW_SELECTION,
                    Some(RowSelection::default()),
                )?
            };
            let selected = usize::from(selection.start)..=usize::from(selection.end);
            let mut row = Vec::with_capacity(cols);
            while unsafe { (api.ghostty_render_state_row_cells_next)(cells) } {
                let get = api.ghostty_render_state_row_cells_get;
                let (ink, paper, style) =
                    unsafe { style::attributes(get, cells, foreground, background)? };
                row.push(Cell {
                    style,
                    text: if style.has(togle_session::CellStyle::HIDDEN) {
                        String::new()
                    } else {
                        read_text(get, cells)?
                    },
                    foreground: ink,
                    background: paper,
                    selected: selected.contains(&row.len()),
                });
            }
            frame.rows.push(row);
        }
        Ok(frame)
    }
}

unsafe extern "C" fn receive_reply(_terminal: Raw, userdata: Raw, bytes: *const u8, len: usize) {
    if bytes.is_null() || userdata.is_null() || len == 0 || len > MAX_REPLY_BYTES {
        return;
    }
    // The engine calls this synchronously with the callback's live userdata.
    let replies = unsafe { &mut *userdata.cast::<Replies>() };
    if replies.bytes.len() + len <= MAX_REPLY_BYTES {
        replies
            .bytes
            .extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }
}

// Each call site pairs the documented field number with its C output type.
unsafe fn read<T: Default>(get: Get, from: Raw, field: c_int, fallback: Option<T>) -> Result<T> {
    let mut value = T::default();
    match unsafe { get(from, field, (&raw mut value).cast()) } {
        OK => Ok(value),
        NO_VALUE if fallback.is_some() => Ok(fallback.unwrap()),
        code => Err(anyhow::anyhow!("Ghostty field {field} returned {code}")),
    }
}

fn read_text(get: Get, cells: Raw) -> Result<String> {
    let mut short = [0u8; 32];
    let mut buffer = GhosttyBuffer {
        ptr: short.as_mut_ptr(),
        cap: short.len(),
        len: 0,
    };
    let result = unsafe { get(cells, CELL_TEXT, (&raw mut buffer).cast()) };
    if result == OUT_OF_SPACE {
        ensure!(
            buffer.len <= 4096,
            "Cell grapheme exceeds the drawing limit"
        );
        let mut long = vec![0; buffer.len];
        buffer.ptr = long.as_mut_ptr();
        buffer.cap = long.len();
        check(unsafe { get(cells, CELL_TEXT, (&raw mut buffer).cast()) })?;
        long.truncate(buffer.len);
        return Ok(String::from_utf8(long)?);
    }
    check(result)?;
    Ok(std::str::from_utf8(&short[..buffer.len])?.to_owned())
}

fn check(code: c_int) -> Result<()> {
    ensure!(code == OK, "Ghostty returned {code}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spare_terminal_bounds_full_screen_and_snapshot_roundtrip() -> Result<()> {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let mut first = unsafe { Terminal::load(Path::new(&library), 80, 24) }?;
        let engine = first.engine();

        // Standard terminal keeps 500-row cap.
        assert!(engine.terminal(46, 501).is_err());

        // Spare terminal allows up to 1,650 rows within SPARE_CELLS.
        let mut tall = engine.spare_terminal(46, 1650)?;
        assert_eq!(tall.frame()?.rows.len(), 1650);
        let mut wide = engine.spare_terminal(190, 1650)?;
        assert_eq!(wide.frame()?.rows.len(), 1650);
        assert!(engine.spare_terminal(300, 1650).is_err());
        assert!(engine.spare_terminal(10, 1651).is_err());

        // Full-screen mode detection.
        assert!(!first.full_screen()?);
        first.write(b"\x1b[?1049h");
        assert!(first.full_screen()?);
        first.write(b"\x1b[?1049l");
        assert!(!first.full_screen()?);

        // Save/restore round-trip preserves screen text and cursor.
        let mut src = engine.spare_terminal(40, 12)?;
        src.write(b"\x1b[2;5HSNAPSHOT OK\x1b[4;10H");
        let saved = src.save()?;
        let mut dst = engine.terminal(40, 12)?;
        dst.restore(&saved)?;
        let frame = dst.frame()?;
        assert_eq!(frame.cursor, Some((9, 3)));
        let line: String = frame.rows[1]
            .iter()
            .map(|c| if c.text.is_empty() { " " } else { &c.text })
            .collect();
        assert!(line.contains("SNAPSHOT OK"), "{line:?}");
        Ok(())
    }
}
