//! Step 3: give every viewing device with a different size a turn to be drawn
//! by the program itself, into a transient spare terminal, without disturbing
//! the main terminal or delivering keys at a non-main size.

use super::{ChangeNotify, Gate, Picture, Render, filled_rows};
use crate::shell;
use anyhow::Result;
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use togle_native_ghostty::{Engine, MAX_SPARE_ROWS, Terminal};
use togle_session::{Cell, Frame, LARGE_TERMINAL_CELLS, Rgb, ScreenView, TerminalMarks, Wheel};

pub(crate) type PtyResize = Arc<dyn Fn(u16, u16) -> Result<()> + Send + Sync>;
pub(crate) type HeldNotify = Arc<dyn Fn(&[u8]) + Send + Sync>;

const MAX_DEFERRED_KEYS: usize = 128;
const DEFAULT_SILENT: Duration = Duration::from_millis(1000);
const DEFAULT_UNTYPED: Duration = Duration::from_millis(1500);
const DRAW_QUIET: Duration = Duration::from_millis(30);
const DRAW_CLOSE_WAIT: Duration = Duration::from_millis(120);
const DRAW_OPEN_WAIT: Duration = Duration::from_millis(100);
const DRAW_MAX_MS: u64 = 1500;
const DRAW_PLAIN_MS: u64 = 400;
const DRAW_MIN_FILL_MS: u64 = 1200;
const WHEEL_MAX_WAIT_MS: u64 = 400;
const WHEEL_MIN_WAIT_MS: u64 = 60;
const WHEEL_QUIET_MS: u64 = 35;
const WHEEL_MAX_NOTCHES: usize = 3000;
const MAX_STRING_ESC: usize = 64 * 1024;

/// Tall spare height for a given column count, capped at 1,650 rows and 80,000 cells.
pub(crate) fn tall_rows(cols: u16, normal_rows: u16) -> u16 {
    ((LARGE_TERMINAL_CELLS / u32::from(cols.max(1))).min(u32::from(MAX_SPARE_ROWS)) as u16)
        .max(normal_rows)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TurnTimings {
    pub silent: Duration,
    pub untyped: Duration,
}

impl Default for TurnTimings {
    fn default() -> Self {
        Self {
            silent: DEFAULT_SILENT,
            untyped: DEFAULT_UNTYPED,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TurnStats {
    pub rounds: usize,
    pub main_touched: usize,
    pub wheeled: usize,
    pub muted: bool,
    pub switching: bool,
}

/// Complete styled drawing captured from a tall spare terminal (scrollback + live rows).
#[derive(Clone, Debug)]
pub(crate) struct TallDrawing {
    pub rows: Vec<Vec<Cell>>,
    pub marks: TerminalMarks,
    pub background: Rgb,
    pub cursor: Option<(u16, u16)>,
    pub filled: usize,
}

/// A device's own drawings captured by letting the program draw for its size.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct DeviceDrawing {
    pub size: (u16, u16),
    pub revision: u64,
    pub main_revision: u64,
    pub live_frame: Arc<Frame>,
    pub live_view: ScreenView,
    pub tall: Arc<TallDrawing>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeferError {
    Full,
    Disconnected,
}

/// Renderer replies share this channel with keys, but only a flushed key
/// can acknowledge keyboard input. Test screens may take raw bytes directly.
#[derive(Clone)]
pub(crate) enum PtyInput {
    Writer(SyncSender<PtyWrite>),
    #[cfg(test)]
    Screen(SyncSender<Vec<u8>>),
}

pub(crate) struct PtyWrite {
    pub bytes: Vec<u8>,
    pub keyboard: bool,
}

impl PtyInput {
    pub(crate) fn try_send(&self, bytes: Vec<u8>) -> Result<(), TrySendError<Vec<u8>>> {
        self.send_packet(bytes, false)
    }

    fn send_packet(&self, bytes: Vec<u8>, keyboard: bool) -> Result<(), TrySendError<Vec<u8>>> {
        match self {
            Self::Writer(tx) => tx
                .try_send(PtyWrite { bytes, keyboard })
                .map_err(|e| match e {
                    TrySendError::Full(packet) => TrySendError::Full(packet.bytes),
                    TrySendError::Disconnected(packet) => TrySendError::Disconnected(packet.bytes),
                }),
            #[cfg(test)]
            Self::Screen(tx) => tx.try_send(bytes),
        }
    }
}

/// Leaf lock shared between keyboard admission and the renderer thread.
/// Never acquires any other lock while held.
pub(crate) struct TurnInput {
    switching: bool,
    hurry: bool,
    deferred: VecDeque<Vec<u8>>,
    in_flight: usize,
    refill: Option<PtyInput>,
    disconnected: bool,
    last_typed: Instant,
    chat_writing: bool,
}

impl Default for TurnInput {
    fn default() -> Self {
        Self::new()
    }
}

impl TurnInput {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            switching: false,
            hurry: false,
            deferred: VecDeque::new(),
            in_flight: 0,
            refill: None,
            disconnected: false,
            last_typed: now.checked_sub(Duration::from_secs(60)).unwrap_or(now),
            chat_writing: false,
        }
    }

    pub(crate) fn is_switching(&self) -> bool {
        self.switching
    }

    pub(crate) fn is_hurry(&self) -> bool {
        self.hurry || self.chat_writing
    }

    pub(crate) fn last_typed(&self) -> Instant {
        self.last_typed
    }

    pub(crate) fn keys_pending(&self) -> bool {
        self.disconnected || self.in_flight != 0 || !self.deferred.is_empty()
    }

    fn send_keys(&mut self, pty: &PtyInput, bytes: Vec<u8>) -> Result<(), TrySendError<Vec<u8>>> {
        pty.send_packet(bytes, true)?;
        if matches!(pty, PtyInput::Writer(_)) {
            self.in_flight += 1;
        }
        self.last_typed = Instant::now();
        Ok(())
    }

    /// Sends immediately at main size, or queues FIFO and flags `hurry` while a turn runs.
    /// Returns `Ok(true)` if the caller should wake the renderer with `Render::Hurry`.
    pub(crate) fn record_typed_or_defer(
        &mut self,
        bytes: Vec<u8>,
        pty: &PtyInput,
    ) -> Result<bool, DeferError> {
        if self.disconnected {
            return Err(DeferError::Disconnected);
        }
        if !self.switching && self.deferred.is_empty() {
            return match self.send_keys(pty, bytes) {
                Ok(()) => Ok(false),
                Err(TrySendError::Full(_)) => Err(DeferError::Full),
                Err(TrySendError::Disconnected(_)) => Err(DeferError::Disconnected),
            };
        }
        if self.deferred.len() >= MAX_DEFERRED_KEYS {
            return Err(DeferError::Full);
        }
        self.deferred.push_back(bytes);
        self.last_typed = Instant::now();
        self.hurry = self.switching;
        Ok(self.switching)
    }

    /// Marks whether Chat is performing a paste/echo/Enter transaction.
    /// Returns `true` if a turn is running and should be hurried back to main size.
    pub(crate) fn set_chat_writing(&mut self, active: bool) -> bool {
        self.chat_writing = active;
        if active && self.switching {
            self.hurry = true;
            return true;
        }
        false
    }

    /// Marks a Chat paste sent directly at main size.
    pub(crate) fn record_chat_sent(&mut self) {
        self.last_typed = Instant::now();
    }

    /// Requests hurry if a turn is currently running (e.g. from `paste_if_current`).
    pub(crate) fn request_hurry(&mut self) -> bool {
        if self.switching {
            self.hurry = true;
            true
        } else {
            false
        }
    }

    fn next_turn(
        &self,
        now: Instant,
        silent_at: Instant,
        untyped: Duration,
        not_before: Option<Instant>,
    ) -> Option<Instant> {
        if self.disconnected {
            return None;
        }
        // A backed-up writer can outlive the quiet period. Avoid spinning
        // on an expired deadline or shortening a busy program's rest.
        let mut at = silent_at.max(self.last_typed() + untyped);
        if self.keys_pending() || self.chat_writing {
            at = at.max(now + Duration::from_millis(50));
        }
        Some(not_before.map_or(at, |wait| at.max(wait)))
    }

    pub(crate) fn try_begin_turn(
        &mut self,
        now: Instant,
        untyped_wait: Duration,
    ) -> Result<(), Instant> {
        if self.chat_writing || self.keys_pending() {
            return Err(now + Duration::from_millis(50));
        }
        let elapsed = now.saturating_duration_since(self.last_typed);
        if elapsed < untyped_wait {
            return Err(self.last_typed + untyped_wait);
        }
        self.switching = true;
        self.hurry = false;
        Ok(())
    }

    pub(crate) fn finish_turn(&mut self, pty: &PtyInput) {
        self.switching = false;
        self.hurry = false;
        if !self.disconnected {
            self.drain(pty);
        }
    }

    // Called by this session's writer after *any* packet frees capacity.
    // Never retry a write that could already have reached the PTY.
    pub(crate) fn flushed(&mut self, keyboard: bool) {
        if keyboard {
            self.in_flight -= 1;
        }
        if let Some(pty) = self.refill.take() {
            self.drain(&pty);
        }
    }

    pub(crate) fn writer_failed(&mut self) {
        self.disconnected = true;
        self.refill = None;
    }

    fn drain(&mut self, pty: &PtyInput) {
        while let Some(bytes) = self.deferred.pop_front() {
            match self.send_keys(pty, bytes) {
                Ok(()) => {}
                Err(TrySendError::Full(bytes)) => {
                    self.deferred.push_front(bytes);
                    self.refill = Some(pty.clone());
                    break;
                }
                Err(TrySendError::Disconnected(bytes)) => {
                    self.deferred.push_front(bytes);
                    self.writer_failed();
                    break;
                }
            }
        }
    }
}

/// The main screen as everyone sees it. The colors count too, because some
/// programs mark the chosen line of a menu only with them.
fn main_picture(main: &mut Terminal) -> Option<Frame> {
    main.frame().ok()
}

fn row_is_empty(row: &[Cell]) -> bool {
    row.iter().all(|cell| cell.text.trim().is_empty())
}

fn count_filled_rows(rows: &[Vec<Cell>]) -> usize {
    rows.iter().filter(|row| !row_is_empty(row)).count()
}

fn plain_row(row: &[Cell]) -> String {
    row.iter()
        .map(|cell| {
            if cell.text.is_empty() {
                " "
            } else {
                cell.text.as_str()
            }
        })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn plain_rows(frame: &Frame) -> Vec<String> {
    frame.rows.iter().map(|row| plain_row(row)).collect()
}

fn plain_tall(tall: &TallDrawing) -> Vec<String> {
    tall.rows.iter().map(|row| plain_row(row)).collect()
}

/// Remove trailing blank rows and collapse the largest empty gap (above the input box)
/// while keeping enough rows for `height` and remapping marks and cursor positions.
pub(crate) fn close_gap(tall: &mut TallDrawing, height: usize) {
    while tall.rows.last().is_some_and(|row| row_is_empty(row)) {
        tall.rows.pop();
    }
    let len_after_trim = tall.rows.len();
    tall.marks
        .wrapped
        .retain(|&y| usize::from(y) < len_after_trim);
    tall.marks
        .links
        .retain(|link| usize::from(link.row) < len_after_trim);
    if let Some((_, cy)) = tall.cursor
        && usize::from(cy) >= len_after_trim
    {
        tall.cursor = None;
    }

    let mut best = (0usize, 0usize);
    let mut at = 0usize;
    while at < tall.rows.len() {
        let count = tall.rows[at..]
            .iter()
            .take_while(|row| row_is_empty(row))
            .count();
        if count > best.1 {
            best = (at, count);
        }
        at += count.max(1);
    }

    if best.1 > 8 {
        let spare = tall
            .rows
            .len()
            .saturating_sub(height)
            .min(best.1.saturating_sub(1));
        if spare > 0 {
            let cut_start = best.0;
            let cut_end = cut_start + spare;
            tall.rows.drain(cut_start..cut_end);

            let remap_y = |y: u16| -> Option<u16> {
                let yi = usize::from(y);
                if yi < cut_start {
                    Some(y)
                } else if yi >= cut_end {
                    u16::try_from(yi - spare).ok()
                } else {
                    None
                }
            };

            tall.marks.wrapped = tall
                .marks
                .wrapped
                .iter()
                .filter_map(|&y| remap_y(y))
                .collect();
            tall.marks.links = tall
                .marks
                .links
                .iter()
                .filter_map(|link| {
                    let mut next = link.clone();
                    next.row = remap_y(link.row)?;
                    Some(next)
                })
                .collect();
            if let Some((cx, cy)) = tall.cursor {
                tall.cursor = remap_y(cy).map(|ny| (cx, ny));
            }
        }
    }

    tall.filled = count_filled_rows(&tall.rows);
}

fn read_tall(terminal: &mut Terminal) -> Result<TallDrawing> {
    let kept = terminal.kept().unwrap_or(0) as usize;
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut marks = TerminalMarks::default();
    let mut offset = 0usize;

    let mut at = 0usize;
    while at < kept {
        let ask = (kept - at) as u32;
        let (frame, _actual, view) = terminal.history(ask)?;
        let take = frame.rows.len().min(kept - at);
        for &y in &view.marks.wrapped {
            let yi = usize::from(y);
            if yi < take
                && let Ok(mapped) = u16::try_from(offset + yi)
            {
                marks.wrapped.push(mapped);
            }
        }
        for link in view.marks.links {
            let yi = usize::from(link.row);
            if yi < take
                && let Ok(mapped) = u16::try_from(offset + yi)
            {
                let mut shifted = link;
                shifted.row = mapped;
                marks.links.push(shifted);
            }
        }
        rows.extend(frame.rows.into_iter().take(take));
        offset += take;
        if take == 0 {
            break;
        }
        at += take;
    }

    let (live_frame, live_view) = terminal.screen()?;
    for &y in &live_view.marks.wrapped {
        if let Ok(mapped) = u16::try_from(offset + usize::from(y)) {
            marks.wrapped.push(mapped);
        }
    }
    for link in live_view.marks.links {
        if let Ok(mapped) = u16::try_from(offset + usize::from(link.row)) {
            let mut shifted = link;
            shifted.row = mapped;
            marks.links.push(shifted);
        }
    }
    let cursor = live_frame.cursor.and_then(|(x, y)| {
        u16::try_from(offset + usize::from(y))
            .ok()
            .map(|ny| (x, ny))
    });
    let background = live_frame.background;
    rows.extend(live_frame.rows);
    let filled = count_filled_rows(&rows);
    Ok(TallDrawing {
        rows,
        marks,
        background,
        cursor,
        filled,
    })
}

/// Length of the escape sequence starting at `bytes[0] == 0x1b`, or `None` if incomplete.
fn command_len(bytes: &[u8]) -> Option<usize> {
    let second = *bytes.get(1)?;
    match second {
        b'[' => bytes[2..]
            .iter()
            .position(|&c| (0x40..=0x7e).contains(&c))
            .map(|n| n + 3),
        b']' | b'P' | b'_' | b'^' | b'X' => {
            let mut i = 2;
            while i < bytes.len() {
                if bytes[i] == 0x07 {
                    return Some(i + 1);
                }
                if bytes[i] == 0x1b {
                    if i + 1 >= bytes.len() {
                        return None;
                    }
                    if bytes[i + 1] == b'\\' {
                        return Some(i + 2);
                    }
                    i += 1;
                    continue;
                }
                i += 1;
            }
            if bytes.len() > MAX_STRING_ESC {
                Some(bytes.len())
            } else {
                None
            }
        }
        b'(' | b')' | b'#' | b'%' => (bytes.len() >= 3).then_some(3),
        _ => Some(2),
    }
}

/// Detects DEC synchronized output mode 2026 open (`Some(true)`) / close (`Some(false)`).
fn sync_command(cmd: &[u8]) -> Option<bool> {
    if cmd.len() < 5 || !cmd.starts_with(b"\x1b[?") {
        return None;
    }
    let last = *cmd.last()?;
    if last != b'h' && last != b'l' {
        return None;
    }
    let params = &cmd[3..cmd.len() - 1];
    if params.split(|&b| b == b';').any(|p| p == b"2026") {
        Some(last == b'h')
    } else {
        None
    }
}

fn is_draw_start(cmd: &[u8]) -> bool {
    matches!(cmd, b"\x1b[H" | b"\x1b[1;1H" | b"\x1b[2J" | b"\x1bc")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum To {
    Main,
    Nobody,
    Spare,
}

pub(super) struct TurnContext<'a> {
    pub main: &'a mut Terminal,
    pub revision: &'a mut u64,
    pub next_rev: &'a mut u64,
    pub live: &'a mut Picture,
    pub gate: &'a mut Gate,
    pub queue: &'a Receiver<Render>,
    pub input: &'a PtyInput,
    pub on_change: Option<&'a ChangeNotify>,
}

pub(crate) struct Turns {
    engine: Engine,
    raw: Terminal,
    spare: Option<Terminal>,
    pty_resize: Option<PtyResize>,
    on_held_output: Option<HeldNotify>,
    on_main_changed: Option<ChangeNotify>,
    turn_input: Arc<Mutex<TurnInput>>,
    timings: TurnTimings,
    main_size: (u16, u16),
    pty_size: (u16, u16),
    other_sizes: Vec<(u16, u16)>,
    drawings: BTreeMap<(u16, u16), DeviceDrawing>,
    last_tall_filled: BTreeMap<(u16, u16), usize>,
    to: To,
    turn_sync_open: bool,
    saw_sync_output: bool,
    begun: bool,
    pend: Vec<u8>,
    block: Vec<u8>,
    /// All that the program wrote during this turn.
    log: Vec<u8>,
    /// Another screen got a part of it, so the main one does not have it.
    missed: bool,
    /// The main screen still lacks something. The program has to draw it again.
    repair: bool,
    last_output: Instant,
    has_output: bool,
    mute: Option<(bool, bool)>,
    pending_main_resize: Option<(u16, u16)>,
    disconnected: bool,
    pub(crate) stats: TurnStats,
    /// The main screen after the last turn. The same picture needs no new turn.
    seen: Option<Frame>,
    /// No turn before this time. The program just ignored a size, or its turns
    /// change the main screen by themselves.
    not_before: Option<Instant>,
    ignored: u32,
    restless: u32,
}

impl Turns {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        engine: Engine,
        size: (u16, u16),
        pty_resize: Option<PtyResize>,
        on_held_output: Option<HeldNotify>,
        on_main_changed: Option<ChangeNotify>,
        turn_input: Arc<Mutex<TurnInput>>,
        timings: TurnTimings,
    ) -> Result<Self> {
        let mut raw = engine.raw_terminal(size.0, size.1)?;
        raw.enable_replies()?;
        Ok(Self {
            seen: None,
            not_before: None,
            ignored: 0,
            restless: 0,
            engine,
            raw,
            spare: None,
            pty_resize,
            on_held_output,
            on_main_changed,
            turn_input,
            timings,
            main_size: size,
            pty_size: size,
            other_sizes: Vec::new(),
            drawings: BTreeMap::new(),
            last_tall_filled: BTreeMap::new(),
            to: To::Main,
            turn_sync_open: false,
            saw_sync_output: false,
            begun: false,
            pend: Vec::new(),
            block: Vec::new(),
            log: Vec::new(),
            missed: false,
            repair: false,
            last_output: Instant::now(),
            has_output: false,
            mute: None,
            pending_main_resize: None,
            disconnected: false,
            stats: TurnStats::default(),
        })
    }

    pub(crate) fn is_disconnected(&self) -> bool {
        self.disconnected
    }

    pub(crate) fn observe_main_data(&mut self, bytes: &[u8], now: Instant, input: &PtyInput) {
        self.has_output = true;
        self.last_output = now;
        self.raw.write(bytes);
        let replies = self.raw.take_replies();
        if !replies.is_empty() {
            let _ = input.try_send(replies);
        }
        // Track synchronized output mode even during normal operation.
        let mut data = std::mem::take(&mut self.pend);
        data.extend_from_slice(bytes);
        let mut i = 0;
        while i < data.len() {
            if data[i] != 0x1b {
                i += 1;
                continue;
            }
            let Some(len) = command_len(&data[i..]) else {
                break;
            };
            if let Some(open) = sync_command(&data[i..i + len]) {
                self.turn_sync_open = open;
                if open {
                    self.saw_sync_output = true;
                }
            }
            i += len;
        }
        self.pend = data[i..].to_vec();
    }

    pub(super) fn resize_main(
        &mut self,
        cols: u16,
        rows: u16,
        ctx: &mut TurnContext<'_>,
        apply_pty: bool,
    ) -> Result<()> {
        let result = if apply_pty && let Some(resize) = &self.pty_resize {
            resize(cols, rows)
        } else {
            Ok(())
        };
        if result.is_ok() {
            ctx.gate.resize(
                cols,
                rows,
                Instant::now(),
                ctx.main,
                *ctx.revision,
                ctx.live,
            );
            let _ = self.raw.resize(cols, rows);
            self.main_size = (cols, rows);
            self.pty_size = (cols, rows);
            self.pending_main_resize = None;
        }
        result
    }

    pub(crate) fn set_other_sizes(&mut self, sizes: Vec<(u16, u16)>) {
        if sizes.iter().any(|size| !self.other_sizes.contains(size)) {
            // Someone who looks with a new size does not wait for a rest.
            self.not_before = None;
        }
        self.other_sizes = sizes;
        self.drawings.retain(|sz, _| self.other_sizes.contains(sz));
        self.last_tall_filled
            .retain(|sz, _| self.other_sizes.contains(sz));
    }

    #[cfg(all(test, unix))]
    pub(crate) fn device_drawing(&self, size: (u16, u16)) -> Option<DeviceDrawing> {
        self.drawings.get(&size).cloned()
    }

    /// Serves a non-main viewer's own live drawing or paginated tall scrollback
    /// when a fresh drawing exists for `size`. Returns `None` to fall back to `main`.
    pub(super) fn viewer_snapshot(
        &self,
        size: Option<(u16, u16)>,
        seen: Option<u64>,
        history_rows: u32,
        viewer: bool,
        main_revision: u64,
        live: &Picture,
    ) -> Option<Result<super::Snapshot>> {
        if !viewer {
            return None;
        }
        let sz = size?;
        if sz == self.main_size {
            return None;
        }
        let drawing = self.drawings.get(&sz)?;
        let page_h = usize::from(drawing.size.1).clamp(1, 500);
        let total = drawing.tall.rows.len();
        let max_back = total.saturating_sub(page_h) as u64;

        if history_rows == 0 {
            let fresh = drawing.main_revision == main_revision
                || live
                    .0
                    .as_ref()
                    .is_some_and(|v| (v.since..=v.revision).contains(&drawing.main_revision));
            if !fresh {
                return None;
            }
            if seen == Some(drawing.revision) {
                return Some(Ok(super::Snapshot::owned(togle_session::Screen {
                    revision: drawing.revision,
                    history_rows: 0,
                    frame: None,
                    view: None,
                    kept: Some(max_back),
                    exit_code: None,
                })));
            }
            let view = ScreenView {
                wheel: Wheel::History,
                scrolled: max_back,
                ..drawing.live_view.clone()
            };
            return Some(Ok(super::Snapshot {
                live: Some(Arc::clone(&drawing.live_frame)),
                screen: togle_session::Screen {
                    revision: drawing.revision,
                    history_rows: 0,
                    frame: None,
                    view: Some(view),
                    kept: Some(max_back),
                    exit_code: None,
                },
            }));
        }

        if total == 0 {
            return None;
        }
        let h = page_h.min(total);
        let max_back_usize = total.saturating_sub(h);
        let actual = (history_rows as usize).min(max_back_usize);
        let start = max_back_usize - actual;
        let end = start + h;
        let cursor = (actual == 0)
            .then_some(drawing.tall.cursor)
            .flatten()
            .and_then(|(x, y)| {
                let dy = usize::from(y).checked_sub(start)?;
                (dy < h).then_some((x, dy as u16))
            });
        let mut marks = TerminalMarks::default();
        for &y in &drawing.tall.marks.wrapped {
            let yi = usize::from(y);
            if (start..end).contains(&yi) {
                marks.wrapped.push((yi - start) as u16);
            }
        }
        for link in &drawing.tall.marks.links {
            let yi = usize::from(link.row);
            if (start..end).contains(&yi) {
                let mut shifted = link.clone();
                shifted.row = (yi - start) as u16;
                marks.links.push(shifted);
            }
        }
        let frame = Frame {
            rows: drawing.tall.rows[start..end].to_vec(),
            background: drawing.tall.background,
            cursor,
        };
        let view = ScreenView {
            pastes: drawing.live_view.pastes,
            scrolled: max_back_usize as u64,
            wheel: Wheel::History,
            cursor: drawing.live_view.cursor,
            marks,
            packed: None,
        };
        Some(Ok(super::Snapshot::owned(togle_session::Screen {
            revision: drawing.revision,
            history_rows: actual as u32,
            frame: Some(frame),
            view: Some(view),
            kept: Some(max_back_usize as u64),
            exit_code: None,
        })))
    }

    fn current_state(&self) -> (bool, bool) {
        (
            self.raw.full_screen().unwrap_or(false),
            self.saw_sync_output,
        )
    }

    fn needs_turn(&self, revision: u64) -> bool {
        if self.pty_resize.is_none() || self.other_sizes.is_empty() || !self.has_output {
            return false;
        }
        if self.mute == Some(self.current_state()) {
            return false;
        }
        self.other_sizes.iter().any(|sz| {
            self.drawings
                .get(sz)
                .is_none_or(|drawing| drawing.main_revision != revision)
        })
    }

    /// Earliest time to wake for a Step 3 turn, or `None` if no turn is needed.
    pub(crate) fn deadline(&self, revision: u64, gate_holding: bool) -> Option<Instant> {
        if gate_holding || !(self.repair || self.needs_turn(revision)) {
            return None;
        }
        let silent_at = self.last_output + self.timings.silent;
        self.turn_input.lock().unwrap().next_turn(
            Instant::now(),
            silent_at,
            self.timings.untyped,
            self.not_before,
        )
    }

    fn is_hurry(&self) -> bool {
        self.turn_input.lock().unwrap().is_hurry() || self.pending_main_resize.is_some()
    }

    fn give(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        match self.to {
            To::Main => {}
            To::Spare => {
                self.missed = true;
                if let Some(spare) = self.spare.as_mut() {
                    spare.write(bytes);
                }
            }
            To::Nobody => {
                if self.turn_sync_open {
                    self.block.extend_from_slice(bytes);
                }
            }
        }
    }

    /// An empty screen for the next drawing. It knows all that the program has
    /// set so far, because a drawing does not repeat it.
    fn blank(&self, main: &Terminal) -> Result<Terminal> {
        let (cols, rows) = self.pty_size;
        let fills = |terminal: &Terminal| terminal.full_screen().unwrap_or(false);
        if self.pty_size == self.main_size && fills(main) && fills(&self.raw) {
            // This one becomes the main screen. Keep what is below the program.
            let mut blank = main.blank_screen()?;
            blank.take_settings(&self.raw)?;
            return Ok(blank);
        }
        self.raw.blank_spare(cols, rows)
    }

    fn handle_turn_data(&mut self, bytes: &[u8], ctx: &mut TurnContext<'_>) {
        self.last_output = Instant::now();
        self.has_output = true;
        self.log.extend_from_slice(bytes);

        let mut all = std::mem::take(&mut self.pend);
        // The raw terminal has the start of an unfinished command already.
        let mut told = all.len();
        all.extend_from_slice(bytes);
        let (mut i, mut from) = (0usize, 0usize);
        while i < all.len() {
            if all[i] != 0x1b {
                i += 1;
                continue;
            }
            let Some(len) = command_len(&all[i..]) else {
                break;
            };
            let cmd = &all[i..i + len];
            if let Some(open) = sync_command(cmd) {
                if open {
                    if i > from {
                        self.give(&all[from..i]);
                    }
                    from = i;
                    self.turn_sync_open = true;
                    self.saw_sync_output = true;
                    self.block.clear();
                } else {
                    i += len;
                    self.give(&all[from..i]);
                    from = i;
                    self.turn_sync_open = false;
                    self.block.clear();
                    continue;
                }
            } else if self.to == To::Nobody && is_draw_start(cmd) {
                if i > from {
                    self.give(&all[from..i]);
                }
                from = i;
                if told < i {
                    self.raw.write(&all[told..i]);
                    told = i;
                }
                let (cols, rows) = self.pty_size;
                let blank = self.blank(ctx.main);
                if let Ok(spare) = blank.or_else(|_| self.engine.spare_terminal(cols, rows)) {
                    self.spare = Some(spare);
                    self.to = To::Spare;
                    self.begun = true;
                    let block = std::mem::take(&mut self.block);
                    if !block.is_empty()
                        && let Some(s) = self.spare.as_mut()
                    {
                        s.write(&block);
                    }
                }
            }
            i += len;
        }
        if i > from {
            self.give(&all[from..i]);
        }
        self.raw.write(&all[told..]);
        let replies = self.raw.take_replies();
        if !replies.is_empty() {
            let _ = ctx.input.try_send(replies);
        }
        self.pend = all[i..].to_vec();
    }

    fn answer_non_data(&mut self, request: Render, ctx: &mut TurnContext<'_>) {
        match request {
            Render::Data(bytes) => self.handle_turn_data(&bytes, ctx),
            Render::Resize(cols, rows) => {
                // Keep the PTY owned by the active turn; apply on return in back().
                self.main_size = (cols, rows);
                self.pending_main_resize = Some((cols, rows));
            }
            Render::OtherSizes(sizes) => self.set_other_sizes(sizes),
            Render::Hurry => {
                let mut ti = self.turn_input.lock().unwrap();
                ti.hurry = true;
            }
            #[cfg(all(test, unix))]
            Render::DeviceDrawing(size, reply) => {
                let _ = reply.send(self.device_drawing(size));
            }
            #[cfg(all(test, unix))]
            Render::TurnStats(reply) => {
                let mut stats = self.stats;
                stats.switching = self.turn_input.lock().unwrap().is_switching();
                let _ = reply.send(stats);
            }
            // All readers continue reading strictly from `main`.
            Render::Inspect(inspect) => {
                let frame = if ctx.live.0.is_some() {
                    ctx.live.0.as_ref().map(|p| p.frame.as_ref())
                } else {
                    ctx.live
                        .current(ctx.main, *ctx.revision)
                        .ok()
                        .map(|p| p.frame.as_ref())
                };
                inspect(frame);
            }
            Render::Begin => {
                let frame = if ctx.live.0.is_some() {
                    ctx.live.0.as_ref().map(|p| Arc::clone(&p.frame))
                } else {
                    ctx.live
                        .current(ctx.main, *ctx.revision)
                        .ok()
                        .map(|p| Arc::clone(&p.frame))
                };
                if let Some(frame) = frame {
                    let _ = shell::begin(ctx.main, &frame);
                }
            }
            Render::CancelLine => {
                let _ = ctx.main.cancel_line();
            }
            Render::Printed(reply) => {
                let _ = reply.send(shell::read(ctx.main));
            }
            Render::Snapshot(seen, history_rows, viewer, viewer_size, reply) => {
                let snapshot = self
                    .viewer_snapshot(
                        viewer_size,
                        seen,
                        history_rows,
                        viewer,
                        *ctx.revision,
                        ctx.live,
                    )
                    .unwrap_or_else(|| {
                        if history_rows == 0
                            && let Some(visible) = ctx.live.0.as_ref()
                        {
                            if seen == Some(visible.revision) {
                                Ok(super::Snapshot::owned(togle_session::Screen {
                                    revision: visible.revision,
                                    history_rows: 0,
                                    frame: None,
                                    view: None,
                                    kept: visible.kept,
                                    exit_code: None,
                                }))
                            } else {
                                Ok(visible.render(seen, viewer))
                            }
                        } else {
                            ctx.live
                                .snapshot(ctx.main, *ctx.revision, seen, history_rows, viewer)
                        }
                    });
                let _ = reply.send(snapshot);
            }
        }
    }

    fn poll_queue(&mut self, wait: Duration, ctx: &mut TurnContext<'_>) -> bool {
        let mut saw_data = false;
        match ctx.queue.recv_timeout(wait) {
            Ok(request) => {
                if matches!(request, Render::Data(_)) {
                    saw_data = true;
                }
                self.answer_non_data(request, ctx);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                self.disconnected = true;
                return false;
            }
        }
        // Drain all already-queued messages so PTY output never backs up.
        while let Ok(request) = ctx.queue.try_recv() {
            if matches!(request, Render::Data(_)) {
                saw_data = true;
            }
            self.answer_non_data(request, ctx);
        }
        saw_data
    }

    fn set_pty_size(&mut self, size: (u16, u16)) -> Result<()> {
        let _ = self.raw.resize(size.0, size.1);
        if let Some(resize) = &self.pty_resize {
            resize(size.0, size.1)?;
        }
        self.pty_size = size;
        Ok(())
    }

    /// Shows the program `size` and waits until its drawing is finished.
    /// Returns `None` if it drew nothing (plain text program).
    fn draw_in(
        &mut self,
        size: (u16, u16),
        need: usize,
        most_ms: u64,
        ctx: &mut TurnContext<'_>,
    ) -> Option<TallDrawing> {
        let open_wait = Instant::now();
        while self.turn_sync_open && !self.disconnected && open_wait.elapsed() < DRAW_OPEN_WAIT {
            self.poll_queue(Duration::from_millis(2), ctx);
        }
        self.to = To::Nobody;
        self.begun = false;
        self.block.clear();
        self.turn_sync_open = false;
        if self.set_pty_size(size).is_err() {
            return None;
        }
        let started = Instant::now();
        let mut closed: Option<Instant> = None;
        while !self.disconnected && started.elapsed() < Duration::from_millis(most_ms) {
            self.poll_queue(Duration::from_millis(2), ctx);
            if !self.begun || self.turn_sync_open {
                closed = None;
                continue;
            }
            let since = *closed.get_or_insert_with(Instant::now);
            if !self.is_hurry()
                && self.last_output.elapsed() < DRAW_QUIET
                && since.elapsed() < DRAW_CLOSE_WAIT
            {
                continue;
            }
            if let Some(spare) = self.spare.as_mut()
                && let Ok(now) = read_tall(spare)
                && (now.filled * 2 >= need.min(usize::from(size.1))
                    || started.elapsed() > Duration::from_millis(DRAW_MIN_FILL_MS))
            {
                return Some(now);
            }
        }
        if self.begun
            && let Some(spare) = self.spare.as_mut()
        {
            return read_tall(spare).ok();
        }
        None
    }

    fn send_wheel(&mut self, bytes: Vec<u8>, input: &PtyInput) -> bool {
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut pending = bytes;
        loop {
            match input.try_send(pending) {
                Ok(()) => return true,
                Err(TrySendError::Full(returned)) => {
                    if Instant::now() >= deadline {
                        return false;
                    }
                    pending = returned;
                    thread::sleep(Duration::from_millis(1));
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.disconnected = true;
                    return false;
                }
            }
        }
    }

    /// Walks up with mouse wheel when a full-screen program tracks mouse wheel
    /// (so older pages above the tall screen are captured). ALWAYS wheels back down.
    fn older(
        &mut self,
        size: (u16, u16),
        seen: TallDrawing,
        ctx: &mut TurnContext<'_>,
    ) -> TallDrawing {
        if self.is_hurry()
            || !self.raw.full_screen().unwrap_or(false)
            || !matches!(self.raw.wheel(), Ok(Wheel::Mouse))
        {
            return seen;
        }
        let col = (size.0 / 2).max(1);
        let row = (size.1 / 2).max(1);
        let up = format!("\x1b[<64;{col};{row}M");
        let down = format!("\x1b[<65;{col};{row}M");

        let mut old_plain = plain_tall(&seen);
        let mut top = seen;
        let mut total_up = 0usize;
        let mut step = 1usize;
        let mut interrupted = false;

        loop {
            if self.is_hurry() || self.disconnected {
                interrupted = true;
                break;
            }
            let batch = up.repeat(step).into_bytes();
            if !self.send_wheel(batch, ctx.input) {
                interrupted = true;
                break;
            }
            total_up += step;
            let at = Instant::now();
            self.last_output = at;
            while !self.disconnected
                && at.elapsed() < Duration::from_millis(WHEEL_MAX_WAIT_MS)
                && (at.elapsed() < Duration::from_millis(WHEEL_MIN_WAIT_MS)
                    || self.last_output.elapsed() < Duration::from_millis(WHEEL_QUIET_MS)
                    || self.turn_sync_open)
            {
                self.poll_queue(Duration::from_millis(2), ctx);
            }
            let Some(now) = self.spare.as_mut().and_then(|s| read_tall(s).ok()) else {
                break;
            };
            let now_plain = plain_tall(&now);
            if now_plain == old_plain || total_up > WHEEL_MAX_NOTCHES {
                top = now;
                break;
            }
            old_plain = now_plain;
            top = now;
            step = 40;
        }

        // Always turn the wheel back down, even when nothing moved or hurry interrupted.
        let mut down_plain = plain_tall(&top);
        let mut down_total = 0usize;
        let mut down_step = 1usize;
        loop {
            if self.disconnected {
                break;
            }
            let batch = down.repeat(down_step).into_bytes();
            if !self.send_wheel(batch, ctx.input) {
                break;
            }
            down_total += down_step;
            let at = Instant::now();
            self.last_output = at;
            while !self.disconnected
                && at.elapsed() < Duration::from_millis(WHEEL_MAX_WAIT_MS)
                && (at.elapsed() < Duration::from_millis(WHEEL_MIN_WAIT_MS)
                    || self.last_output.elapsed() < Duration::from_millis(WHEEL_QUIET_MS)
                    || self.turn_sync_open)
            {
                self.poll_queue(Duration::from_millis(2), ctx);
            }
            let Some(now) = self.spare.as_mut().and_then(|s| read_tall(s).ok()) else {
                break;
            };
            let now_plain = plain_tall(&now);
            if now_plain == down_plain || down_total > WHEEL_MAX_NOTCHES {
                break;
            }
            down_plain = now_plain;
            down_step = 40;
        }

        if total_up > 1 && !interrupted {
            self.stats.wheeled += 1;
        }
        top
    }

    /// Shows the program the main size again. Afterwards the main screen has
    /// all that the program wrote, or `repair` says that it has not.
    fn back(&mut self, ctx: &mut TurnContext<'_>) {
        self.repair = false;
        self.draw_main(ctx);
        self.to = To::Main;
        self.log = Vec::new();
        self.turn_input.lock().unwrap().finish_turn(ctx.input);
    }

    fn draw_main(&mut self, ctx: &mut TurnContext<'_>) {
        if let Some((cols, rows)) = self.pending_main_resize.take() {
            let _ = self.resize_main(cols, rows, ctx, true);
            self.repair = self.missed;
            return;
        }

        let old = ctx.main.frame().ok();
        let need = old.as_ref().map_or(0, filled_rows);
        let most = if self.saw_sync_output {
            DRAW_MAX_MS
        } else {
            DRAW_PLAIN_MS
        };
        let target = self.main_size;
        let mut new = self.draw_in(target, need, most, ctx);
        if new.is_none() && self.missed && target.1 > 1 && !self.disconnected {
            // A program that drew for others must draw here too. When it was
            // busy, it noticed no change. Show it one.
            let _ = self.draw_in((target.0, target.1 - 1), 0, most, ctx);
            new = self.draw_in(target, need, most, ctx);
        }

        self.to = To::Main;

        if let Some((cols, rows)) = self.pending_main_resize.take() {
            let _ = self.resize_main(cols, rows, ctx, true);
            self.repair = self.missed;
            return;
        }

        if new.is_none() {
            if self.missed && (self.saw_sync_output || self.raw.full_screen().unwrap_or(false)) {
                self.repair = true;
                return;
            }
            // It never drew for another size, so all of this belongs here.
            let log = std::mem::take(&mut self.log);
            if log.is_empty() {
                return;
            }
            let notify = ctx.gate.feed(
                &log,
                Instant::now(),
                ctx.main,
                ctx.revision,
                ctx.next_rev,
                ctx.live,
            );
            if notify {
                Gate::notify(ctx.on_change);
            }
            if let Some(callback) = &self.on_held_output {
                callback(&log);
            }
            return;
        }

        let Some(spare) = self.spare.as_mut() else {
            self.repair = true;
            return;
        };
        let Ok(now_frame) = spare.frame() else {
            self.repair = true;
            return;
        };
        // The start of a command whose end is still on its way.
        let tail = self.pend.clone();
        if old.as_ref() == Some(&now_frame) {
            let _ = ctx.main.take_settings(&self.raw);
            ctx.main.write(&tail);
            return;
        }

        let full_screen = self.raw.full_screen().unwrap_or(false);
        let above = if full_screen {
            0
        } else if let Some(old_frame) = &old {
            let a = plain_rows(old_frame);
            let b = plain_rows(&now_frame);
            let limit = a.len().min(b.len());
            let same = |k: usize| {
                (0..limit - k)
                    .filter(|&y| !b[y].trim().is_empty() && a[y + k] == b[y])
                    .count()
            };
            (0..limit)
                .max_by_key(|&k| (same(k), limit - k))
                .unwrap_or(0)
        } else {
            0
        };

        let restored = if above == 0
            && ctx.main.kept().unwrap_or(0) == 0
            && let Ok(picture) = spare.save()
        {
            ctx.main.restore(&picture).is_ok()
        } else {
            false
        };

        if !restored {
            let styled =
                crate::terminal_ansi::rows(&now_frame).unwrap_or_else(|_| plain_rows(&now_frame));
            let mut seq = b"\x1b[?2026h\x1b[999;1H".to_vec();
            seq.resize(seq.len() + above, b'\n');
            for (y, line) in styled.iter().enumerate() {
                seq.extend_from_slice(format!("\x1b[{};1H\x1b[0m\x1b[2K{line}", y + 1).as_bytes());
            }
            if let Some((cx, cy)) = now_frame.cursor {
                seq.extend_from_slice(format!("\x1b[{};{}H", cy + 1, cx + 1).as_bytes());
            }
            seq.extend_from_slice(b"\x1b[?2026l");
            ctx.main.write(&seq);
            let _ = ctx.main.take_settings(&self.raw);
        }

        ctx.main.write(&tail);
        *ctx.next_rev = ctx.next_rev.wrapping_add(1);
        *ctx.revision = *ctx.next_rev;
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        Gate::notify(ctx.on_change);
        if let Some(callback) = &self.on_main_changed {
            callback();
        }
        self.stats.main_touched += 1;
    }

    /// The program ignored a size. It gets another chance, later each time.
    fn wait_longer(&mut self) {
        self.ignored = (self.ignored + 1).min(6);
        self.not_before = Some(Instant::now() + Duration::from_secs(2) * self.ignored);
    }

    /// Runs one turn over every other active device size if preconditions hold.
    pub(super) fn maybe_run_turn(&mut self, ctx: &mut TurnContext<'_>) {
        if ctx.gate.holding() || !(self.repair || self.needs_turn(*ctx.revision)) {
            return;
        }
        let now = Instant::now();
        if now.saturating_duration_since(self.last_output) < self.timings.silent
            || self.not_before.is_some_and(|wait| now < wait)
        {
            return;
        }
        if !self.repair
            && let Some(picture) = main_picture(ctx.main)
            && self.seen.as_ref() == Some(&picture)
            && self
                .other_sizes
                .iter()
                .all(|size| self.drawings.contains_key(size))
        {
            for drawing in self.drawings.values_mut() {
                drawing.main_revision = *ctx.revision;
            }
            return;
        }
        if self
            .turn_input
            .lock()
            .unwrap()
            .try_begin_turn(now, self.timings.untyped)
            .is_err()
        {
            return;
        }

        self.log.clear();
        self.missed = self.repair;
        if self.repair {
            self.back(ctx);
            if self.repair {
                self.wait_longer();
            }
            return;
        }

        // Snapshot current live frame on `main` before switching away so readers
        // see a consistent picture throughout the turn.
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        let start_revision = *ctx.revision;
        let before = main_picture(ctx.main);
        let state = self.current_state();
        let most = if self.saw_sync_output {
            DRAW_MAX_MS
        } else {
            DRAW_PLAIN_MS
        };
        let sizes = self.other_sizes.clone();
        let mut muted_now = false;
        let mut saved_any = false;

        for size in sizes {
            if self.is_hurry() || self.disconnected {
                break;
            }
            let (cols, rows) = size;
            let tr = tall_rows(cols, rows);
            let prev_need = self.last_tall_filled.get(&size).copied().unwrap_or(0);
            let Some(tall) = self.draw_in((cols, tr), prev_need, most, ctx) else {
                if self.saw_sync_output {
                    self.wait_longer();
                } else {
                    self.mute = Some(state);
                    self.stats.muted = true;
                }
                muted_now = true;
                break;
            };
            if self.is_hurry() || self.disconnected {
                break;
            }
            let mut tall = self.older((cols, tr), tall, ctx);
            self.last_tall_filled.insert(size, tall.filled);
            close_gap(&mut tall, usize::from(rows));
            if self.is_hurry() || self.disconnected {
                break;
            }
            let Some(_) = self.draw_in((cols, rows), 0, most, ctx) else {
                if self.saw_sync_output {
                    self.wait_longer();
                } else {
                    self.mute = Some(state);
                    self.stats.muted = true;
                }
                muted_now = true;
                break;
            };
            let live_pair = self.spare.as_mut().and_then(|s| s.screen().ok());
            if let Some((live_frame, live_view)) = live_pair {
                *ctx.next_rev = ctx.next_rev.wrapping_add(1);
                let drawing_rev = *ctx.next_rev;
                saved_any = true;
                self.drawings.insert(
                    size,
                    DeviceDrawing {
                        size,
                        revision: drawing_rev,
                        main_revision: start_revision,
                        live_frame: Arc::new(live_frame),
                        live_view,
                        tall: Arc::new(tall),
                    },
                );
            }
        }

        if !muted_now && self.mute != Some(state) {
            self.stats.muted = false;
        }
        self.stats.rounds += 1;

        if self.pty_size != self.main_size || self.to != To::Main {
            self.back(ctx);
        } else {
            self.turn_input.lock().unwrap().finish_turn(ctx.input);
        }
        if !muted_now {
            self.ignored = 0;
            self.not_before = None;
        }
        // The turn itself changed the main screen, and nobody typed. After
        // three in a row, rest longer and longer.
        let after = main_picture(ctx.main);
        if !self.is_hurry() && after != before {
            self.restless = (self.restless + 1).min(8);
            if self.restless >= 3 {
                self.not_before =
                    Some(Instant::now() + Duration::from_secs(10) * (self.restless - 2));
            }
        } else {
            self.restless = 0;
        }
        // Only a complete turn makes the next one needless.
        self.seen = after.filter(|_| !muted_now && !self.repair);
        for drawing in self.drawings.values_mut() {
            if drawing.main_revision == start_revision {
                drawing.main_revision = *ctx.revision;
            }
        }
        if saved_any && *ctx.revision == start_revision {
            Gate::notify(ctx.on_change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{CellStyle, TerminalLink};

    fn cell(ch: &str) -> Cell {
        Cell {
            text: ch.into(),
            style: CellStyle::default(),
            foreground: Rgb::default(),
            background: Rgb::default(),
            selected: false,
        }
    }

    fn row(text: &str) -> Vec<Cell> {
        text.chars().map(|c| cell(&c.to_string())).collect()
    }

    #[test]
    fn tall_rows_respects_max_and_cell_budget() {
        assert_eq!(tall_rows(46, 28), 1650);
        assert_eq!(tall_rows(105, 30), 761);
        assert_eq!(tall_rows(190, 45), 421);
        assert_eq!(tall_rows(500, 200), 200);
        for (c, r) in [(46, 28), (105, 30), (190, 45), (500, 200)] {
            let tr = tall_rows(c, r);
            assert!(tr <= MAX_SPARE_ROWS);
            assert!(u32::from(c) * u32::from(tr) <= LARGE_TERMINAL_CELLS || tr == r);
        }
    }

    #[test]
    fn close_gap_trims_trailing_collapses_gap_and_remaps_marks_and_cursor() {
        let mut rows = vec![row("header"), row("line 1")];
        rows.extend(std::iter::repeat_with(|| row("")).take(20));
        rows.push(row("input"));
        rows.push(row(""));
        rows.push(row(""));
        let mut tall = TallDrawing {
            rows,
            marks: TerminalMarks {
                wrapped: vec![1, 22, 23],
                links: vec![
                    TerminalLink {
                        row: 0,
                        from: 0,
                        to: 6,
                        url: "https://top.test".into(),
                    },
                    TerminalLink {
                        row: 10,
                        from: 0,
                        to: 1,
                        url: "https://dropped.test".into(),
                    },
                    TerminalLink {
                        row: 22,
                        from: 0,
                        to: 5,
                        url: "https://bottom.test".into(),
                    },
                ],
            },
            background: Rgb::default(),
            cursor: Some((3, 22)),
            filled: 3,
        };
        close_gap(&mut tall, 6);
        assert_eq!(tall.rows.len(), 6);
        assert_eq!(plain_row(&tall.rows[0]), "header");
        assert_eq!(plain_row(&tall.rows[1]), "line 1");
        assert_eq!(plain_row(&tall.rows[5]), "input");
        assert_eq!(tall.cursor, Some((3, 5)));
        assert_eq!(tall.marks.wrapped, vec![1, 5]);
        assert_eq!(tall.marks.links.len(), 2);
        assert_eq!(tall.marks.links[0].row, 0);
        assert_eq!(tall.marks.links[1].row, 5);
        assert_eq!(tall.filled, 3);
    }

    #[test]
    fn sync_command_and_command_len_handle_split_and_multi_params() {
        assert_eq!(command_len(b"\x1b["), None);
        assert_eq!(command_len(b"\x1b[?2026hrest"), Some(8));
        assert_eq!(sync_command(b"\x1b[?2026h"), Some(true));
        assert_eq!(sync_command(b"\x1b[?1;2026;25l"), Some(false));
        assert_eq!(sync_command(b"\x1b[?25h"), None);
        assert_eq!(command_len(b"\x1b]0;title\x07after"), Some(10));
        assert_eq!(command_len(b"\x1b]0;title\x1b\\after"), Some(11));
        assert_eq!(command_len(b"\x1b(B"), Some(3));
        assert_eq!(command_len(b"\x1b="), Some(2));
    }

    #[test]
    fn busy_program_backoff_and_keyboard_admission_both_constrain_the_next_turn() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let tx = PtyInput::Writer(tx);
        let mut input = TurnInput::new();
        input.record_typed_or_defer(vec![42], &tx).unwrap();
        let now = input.last_typed();
        let retry = now + Duration::from_millis(50);
        let rest = now + Duration::from_secs(10);
        let next = |input: &TurnInput, wait| input.next_turn(now, now, Duration::ZERO, wait);
        assert_eq!(next(&input, None), Some(retry));
        assert_eq!(next(&input, Some(rest)), Some(rest));
        assert!(input.try_begin_turn(rest, Duration::ZERO).is_err());
        input.flushed(rx.try_recv().unwrap().keyboard);
        assert_eq!(next(&input, Some(rest)), Some(rest));
        assert_eq!(next(&input, None), Some(now));
        let quiet = Duration::from_secs(2);
        assert_eq!(
            input.next_turn(now, now, quiet, Some(retry)),
            Some(now + quiet)
        );
        assert_eq!(input.next_turn(now, rest, quiet, None), Some(rest));
        input.set_chat_writing(true);
        assert_eq!(next(&input, None), Some(retry));
        input.writer_failed();
        assert_eq!(next(&input, Some(rest)), None);
    }

    #[test]
    fn viewer_race_accepted_paste_survives_backpressure() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let tx = PtyInput::Writer(tx);
        let mut ti = TurnInput::new();
        ti.try_begin_turn(Instant::now(), Duration::ZERO).unwrap();
        let packets = [b"\x1b[200~".as_slice(), b"draft", b"\x1b[201~", b"next"];
        for bytes in packets {
            assert_eq!(ti.record_typed_or_defer(bytes.to_vec(), &tx), Ok(true));
        }
        ti.finish_turn(&tx);
        assert_eq!(ti.deferred.len(), 3);
        assert_eq!(ti.record_typed_or_defer(b"last".to_vec(), &tx), Ok(false));
        for expected in packets.into_iter().chain([b"last".as_slice()]) {
            let packet = rx.try_recv().unwrap();
            assert!(ti.keys_pending());
            assert_eq!(packet.bytes, expected);
            ti.flushed(packet.keyboard);
        }
        assert!(!ti.keys_pending());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn viewer_race_renderer_reply_frees_space_but_does_not_ack_a_key() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let tx = PtyInput::Writer(tx);
        let mut input = TurnInput::new();
        tx.try_send(b"reply".to_vec()).unwrap();
        input
            .try_begin_turn(Instant::now(), Duration::ZERO)
            .unwrap();
        for _ in 0..MAX_DEFERRED_KEYS {
            input.record_typed_or_defer(vec![1], &tx).unwrap();
        }
        assert_eq!(
            input.record_typed_or_defer(vec![2], &tx),
            Err(DeferError::Full)
        );
        input.finish_turn(&tx);
        assert_eq!(input.deferred.len(), MAX_DEFERRED_KEYS);
        let reply = rx.try_recv().unwrap();
        assert!(!reply.keyboard);
        input.flushed(reply.keyboard);
        assert!(input.keys_pending());
        assert_eq!(input.in_flight, 1);
        assert_eq!(input.deferred.len(), MAX_DEFERRED_KEYS - 1);
        let first = rx.try_recv().unwrap();
        assert!(first.keyboard);
        input.writer_failed();
        assert!(input.keys_pending());
        assert_eq!(
            input.record_typed_or_defer(vec![3], &tx),
            Err(DeferError::Disconnected)
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn turn_input_defers_keys_during_switch_and_drains_in_fifo_order() {
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let tx = PtyInput::Screen(tx);
        let mut ti = TurnInput::new();
        assert_eq!(ti.record_typed_or_defer(b"a".to_vec(), &tx), Ok(false));
        assert_eq!(rx.try_recv().unwrap(), b"a");
        assert!(
            ti.try_begin_turn(Instant::now(), Duration::from_secs(1))
                .is_err()
        );
        assert!(
            ti.try_begin_turn(
                Instant::now() + Duration::from_secs(2),
                Duration::from_secs(1)
            )
            .is_ok()
        );
        assert!(ti.is_switching());
        assert_eq!(ti.record_typed_or_defer(b"b".to_vec(), &tx), Ok(true));
        assert_eq!(ti.record_typed_or_defer(b"c".to_vec(), &tx), Ok(true));
        assert!(ti.is_hurry());
        assert!(rx.try_recv().is_err());
        ti.finish_turn(&tx);
        assert!(!ti.is_switching());
        assert!(!ti.is_hurry());
        assert_eq!(rx.try_recv().unwrap(), b"b");
        assert_eq!(rx.try_recv().unwrap(), b"c");
    }

    #[cfg(unix)]
    fn spawn_python(script: &str, timings: TurnTimings) -> Result<crate::process::Process> {
        crate::process::Line::spawn_for_turn_test(
            99,
            std::path::PathBuf::from("/usr/bin/python3"),
            vec!["-u".into(), "-c".into(), script.into()],
            std::env::temp_dir(),
            timings,
        )
    }

    #[cfg(unix)]
    fn frame_text(process: &crate::process::Process) -> String {
        process
            .screen(None, 0)
            .ok()
            .flatten()
            .and_then(|s| s.frame)
            .map(|f| plain_rows(&f).join("\n"))
            .unwrap_or_default()
    }

    #[cfg(unix)]
    #[test]
    fn scripted_sync_program_turns_keep_main_untouched_and_capture_tall_and_live() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, select, signal, struct, sys, termios, tty
fd = sys.stdin.fileno()
old = termios.tcgetattr(fd)
tty.setraw(fd)
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
def draw():
    c, r = size()
    out = ["\x1b[?2026h\x1b[H\x1b[2J"]
    out.append(f"HDR {c}x{r}\r\n")
    for i in range(1, min(r - 2, 60) + 1):
        out.append(f"LINE {i:03d} AT {c}x{r}\r\n")
    out.append(f"\x1b[{r};1HINPUT>")
    out.append("\x1b[?2026l")
    sys.stdout.write("".join(out))
    sys.stdout.flush()
need = [False]
def on_winch(sig, frm):
    need[0] = True
signal.signal(signal.SIGWINCH, on_winch)
sys.stdout.write("\x1b[?1049h")
draw()
while True:
    if need[0]:
        need[0] = False
        draw()
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        data = os.read(fd, 1024)
        if not data or b"\x04" in data:
            break
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(script, timings)?;
        process.resize(190, 45)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("HDR 190x45") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(frame_text(&process).contains("HDR 190x45"));

        // Single-device: no other sizes means zero turns ever run.
        thread::sleep(Duration::from_millis(200));
        assert_eq!(process.turn_stats()?.rounds, 0);

        // Two other devices: Mac (105x30) and Phone (46x28).
        process.set_other_sizes(vec![(105, 30), (46, 28)]);
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(5) {
            if process.device_drawing((105, 30))?.is_some()
                && process.device_drawing((46, 28))?.is_some()
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let mac = process
            .device_drawing((105, 30))?
            .expect("mac drawing captured");
        let phone = process
            .device_drawing((46, 28))?
            .expect("phone drawing captured");
        assert_eq!(mac.live_frame.rows.len(), 30);
        assert!(plain_rows(&mac.live_frame)[0].contains("HDR 105x30"));
        let mac_tall = plain_tall(&mac.tall).join("\n");
        assert!(mac_tall.contains("LINE 060 AT 105x761"), "{mac_tall}");
        assert_eq!(phone.live_frame.rows.len(), 28);
        assert!(plain_rows(&phone.live_frame)[0].contains("HDR 46x28"));
        let phone_tall = plain_tall(&phone.tall).join("\n");
        assert!(phone_tall.contains("LINE 060 AT 46x1650"), "{phone_tall}");

        // Main screen was never touched and stays 190x45.
        let stats = process.turn_stats()?;
        assert!(stats.rounds >= 1);
        assert_eq!(stats.main_touched, 0, "main touched: {stats:?}");
        assert!(frame_text(&process).contains("HDR 190x45"));
        let _ = process.stop();
        Ok(())
    }

    /// A program that draws again for every size. `AFTER` runs after each
    /// drawing, and `SKIPS` is how many sizes it ignores at first.
    #[cfg(unix)]
    const REDRAWS: &str = r#"
import fcntl, os, select, signal, struct, sys, termios, time, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
draws = 0
skips = SKIPS
mark = ""
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
def say(words):
    sys.stdout.write(words)
    sys.stdout.flush()
def draw():
    global draws
    draws += 1
    c, r = size()
    say(f"\x1b[?2026h\x1b[H\x1b[2JHDR {c}x{r}\r\n{mark}INPUT>\x1b[0m\x1b[?2026l")
need = [False]
def on_winch(sig, frm):
    need[0] = True
signal.signal(signal.SIGWINCH, on_winch)
draw()
while True:
    if need[0]:
        need[0] = False
        if size() != (190, 45) and skips > 0:
            skips -= 1
        else:
            draw()
            if size() == (190, 45):
                time.sleep(0.03)
                AFTER
    r, _, _ = select.select([fd], [], [], 0.01)
    if r:
        if not os.read(fd, 1024):
            break
        mark = "\x1b[7m"
        draw()
"#;

    /// Starts it on a PC while a phone watches, and waits for the first screen.
    #[cfg(unix)]
    fn redraws(after: &str, skips: usize) -> Result<crate::process::Process> {
        let script = REDRAWS
            .replace("AFTER", after)
            .replace("SKIPS", &skips.to_string());
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let process = spawn_python(&script, timings)?;
        process.resize(190, 45)?;
        let start = Instant::now();
        while !frame_text(&process).contains("HDR 190x45") {
            assert!(start.elapsed() < Duration::from_secs(5), "no first screen");
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(46, 28)]);
        Ok(process)
    }

    #[cfg(unix)]
    fn phone_draws(process: &crate::process::Process, limit: Duration) -> Result<bool> {
        let start = Instant::now();
        while start.elapsed() < limit {
            if process.device_drawing((46, 28))?.is_some() {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(20));
        }
        Ok(false)
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_only_moves_its_cursor_after_a_turn_gets_no_other_turn() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        // Codex writes the same words once more after each new size.
        let mut process = redraws(r#"say("\x1b[2;1HINPUT>\x1b[1;1H\x1b[2;7H")"#, 0)?;
        assert!(phone_draws(&process, Duration::from_secs(5))?);
        thread::sleep(Duration::from_secs(2));
        let stats = process.turn_stats()?;
        assert!((1..=2).contains(&stats.rounds), "{stats:?}");
        // The phone still has its own picture, not a copy of the PC.
        let reader = process.screen_read().expect("a reader");
        let mut phone = reader.viewer_for(Some((46, 28)), None, 0, true)?;
        let picture = phone.picture()?.expect("a picture");
        assert!(plain_rows(&picture)[0].contains("HDR 46x28"));
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_changes_its_words_in_every_turn_rests_longer_and_longer() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let mut process = redraws(r#"say(f"\x1b[3;1Hdrawn {draws} times")"#, 0)?;
        assert!(phone_draws(&process, Duration::from_secs(5))?);
        thread::sleep(Duration::from_secs(4));
        let stats = process.turn_stats()?;
        assert!((1..=4).contains(&stats.rounds), "{stats:?}");
        // Someone who turns the phone does not wait for the end of the rest.
        process.set_other_sizes(vec![(100, 11)]);
        let start = Instant::now();
        while process.device_drawing((100, 11))?.is_none() {
            assert!(start.elapsed() < Duration::from_secs(4), "no new picture");
            thread::sleep(Duration::from_millis(20));
        }
        let _ = process.stop();
        Ok(())
    }

    /// What the program told its terminal once, before anyone else looked. Later
    /// drawings do not repeat it.
    #[cfg(unix)]
    fn keeps_its_settings(once: &str, own_screen: bool) -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = REDRAWS
            .replace("AFTER", r#"say(f"\x1b[3;1Hdrawn {draws} times")"#)
            .replace("SKIPS", "0")
            .replace("draw()\nwhile", &format!("say(\"{once}\")\ndraw()\nwhile"));
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(&script, timings)?;
        process.resize(190, 45)?;
        let reader = process.screen_read().expect("a reader");
        let view = |size| -> Result<ScreenView> {
            let screen = reader.viewer_for(size, None, 0, true)?;
            Ok(screen.view.expect("a view"))
        };
        let start = Instant::now();
        while !frame_text(&process).contains("HDR 190x45") {
            assert!(start.elapsed() < Duration::from_secs(5), "no first screen");
            thread::sleep(Duration::from_millis(15));
        }
        let before = view(None)?;
        assert!(before.pastes, "the program asked for whole pastes");
        assert_eq!(before.wheel == Wheel::Mouse, own_screen);
        process.set_other_sizes(vec![(46, 28)]);
        assert!(phone_draws(&process, Duration::from_secs(5))?);
        let start = Instant::now();
        while process.turn_stats()?.main_touched == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "never touched");
            thread::sleep(Duration::from_millis(15));
        }
        let after = view(None)?;
        assert_eq!(after.wheel, before.wheel, "who takes the wheel on the PC");
        assert!(after.pastes, "a paste on the PC");
        let phone = process.device_drawing((46, 28))?.expect("a drawing");
        assert!(phone.live_view.pastes, "a paste on the phone");
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_full_screen_program_keeps_the_wheel_and_whole_pastes() -> Result<()> {
        keeps_its_settings(r"\x1b[?1049h\x1b[?1002h\x1b[?1006h\x1b[?2004h", true)
    }

    #[cfg(unix)]
    #[test]
    fn a_program_with_lines_above_keeps_whole_pastes() -> Result<()> {
        let lines = r"\r\nearlier".repeat(90);
        keeps_its_settings(&format!(r"\x1b[?2004h{lines}"), false)
    }

    #[cfg(unix)]
    #[test]
    fn a_line_that_only_changes_its_color_also_changes_on_the_phone() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let mut process = redraws("pass", 0)?;
        assert!(phone_draws(&process, Duration::from_secs(5))?);
        let marked = |process: &crate::process::Process| -> Result<bool> {
            let drawing = process.device_drawing((46, 28))?;
            Ok(drawing.is_some_and(|drawing| {
                let first = &drawing.live_frame.rows[1][0];
                first.style.has(CellStyle::INVERSE)
            }))
        };
        assert!(!marked(&process)?);
        process.send(b"x".to_vec())?;
        let start = Instant::now();
        while !marked(&process)? {
            assert!(start.elapsed() < Duration::from_secs(5), "the old color");
            thread::sleep(Duration::from_millis(20));
        }
        let _ = process.stop();
        Ok(())
    }

    /// A program that is busy for some seconds, as Claude can be. It notices no
    /// size meanwhile, and writes its reply below the rest without a new picture.
    #[cfg(unix)]
    const BUSY: &str = r#"
import fcntl, os, select, signal, struct, sys, termios, time, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
lines = ["QUESTION"]
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
def say(words):
    sys.stdout.write(words)
    sys.stdout.flush()
def draw():
    text = "".join(f"{line} AT {size()[0]}\r\n" for line in lines)
    say(f"\x1b[?2026h\x1b[H\x1b[2J{text}\x1b[?2026l")
def adds(line):
    lines.append(line)
    say(f"\x1b[?2026h{line} AT {size()[0]}\r\n\x1b[?2026l")
known = None
mode = b""
while True:
    if size() != known:
        known = size()
        if mode == b"before" and known != (190, 45):
            mode = b""
            time.sleep(2.2)
            adds("REPLY")
            time.sleep(4)
            known = size()
        elif mode == b"after" and known == (46, 28):
            mode = b""
            draw()
            time.sleep(0.01)
            adds("REPLY")
            time.sleep(5.5)
            known = size()
        else:
            draw()
    r, _, _ = select.select([fd], [], [], 0.01)
    if r:
        mode = os.read(fd, 1024)
        if not mode:
            break
        adds("WORKING")
"#;

    /// How long the PC waits for the reply of the busy program.
    #[cfg(unix)]
    fn reply_reaches_the_pc(mode: &str) -> Result<Duration> {
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(BUSY, timings)?;
        process.resize(190, 45)?;
        process.set_other_sizes(vec![(46, 28)]);
        assert!(phone_draws(&process, Duration::from_secs(5))?);
        thread::sleep(Duration::from_millis(500));
        process.send(mode.as_bytes().to_vec())?;
        let start = Instant::now();
        while !frame_text(&process).contains("REPLY") {
            let text = frame_text(&process);
            let stats = process.turn_stats();
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "{stats:?}\n{}",
                text.trim_end()
            );
            thread::sleep(Duration::from_millis(20));
        }
        let text = frame_text(&process);
        assert!(text.contains("QUESTION AT 190"), "{text}");
        assert!(text.contains("WORKING AT 190"), "{text}");
        assert_eq!(text.matches("REPLY").count(), 1, "{text}");
        let _ = process.stop();
        Ok(start.elapsed())
    }

    #[cfg(unix)]
    #[test]
    fn a_reply_during_a_size_change_that_nobody_noticed_reaches_the_pc() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let took = reply_reaches_the_pc("before")?;
        assert!(took < Duration::from_secs(4), "{took:?}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_reply_that_only_the_phone_got_reaches_the_pc_too() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let took = reply_reaches_the_pc("after")?;
        assert!(took < Duration::from_secs(12), "{took:?}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_ignored_one_size_is_asked_again() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let mut process = redraws("pass", 1)?;
        assert!(phone_draws(&process, Duration::from_secs(12))?);
        assert!(!process.turn_stats()?.muted);
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn scripted_sync_program_mid_turn_keys_arrive_at_main_size_in_order() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, select, signal, struct, sys, termios, time, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
seen = []
def draw():
    c, r = size()
    tag = ",".join(seen)
    out = f"\x1b[?2026h\x1b[H\x1b[2JSIZE {c}x{r}\r\nKEYS:{tag}\x1b[?2026l"
    sys.stdout.write(out)
    sys.stdout.flush()
need = [False]
def on_winch(sig, frm):
    need[0] = True
signal.signal(signal.SIGWINCH, on_winch)
sys.stdout.write("\x1b[?1049h")
draw()
while True:
    if need[0]:
        need[0] = False
        time.sleep(0.08)
        draw()
    r, _, _ = select.select([fd], [], [], 0.01)
    if r:
        data = os.read(fd, 1024)
        if not data:
            break
        c, rr = size()
        for ch in data.decode("ascii", "ignore"):
            seen.append(f"{ch}@{c}x{rr}")
        draw()
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(60),
            untyped: Duration::from_millis(60),
        };
        let mut process = spawn_python(script, timings)?;
        process.resize(120, 32)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("SIZE 120x32") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(46, 28)]);
        // Send keys across the turn window. Every key must land at 120x32 in order.
        thread::sleep(Duration::from_millis(110));
        process.send(b"a".to_vec())?;
        process.send(b"b".to_vec())?;
        process.send(b"c".to_vec())?;
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(5) {
            if frame_text(&process).contains("KEYS:a@120x32,b@120x32,c@120x32") {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let text = frame_text(&process);
        assert!(
            text.contains("KEYS:a@120x32,b@120x32,c@120x32"),
            "unexpected keys/size: {text}"
        );
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn scripted_wheel_program_captures_older_and_always_wheels_back_down() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, re, select, signal, struct, sys, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
import termios
pos = 1  # 1 = bottom, 0 = top
def draw():
    c, r = size()
    tag = "TOP_OLDER_LINE" if pos == 0 else "BOTTOM_LATEST_LINE"
    sys.stdout.write(f"\x1b[?2026h\x1b[H\x1b[2JPOS={pos} {tag} {c}x{r}\x1b[?2026l")
    sys.stdout.flush()
need = [False]
def on_winch(sig, frm):
    need[0] = True
signal.signal(signal.SIGWINCH, on_winch)
sys.stdout.write("\x1b[?1049h\x1b[?1000h\x1b[?1006h")
draw()
buf = b""
while True:
    if need[0]:
        need[0] = False
        draw()
    r, _, _ = select.select([fd], [], [], 0.02)
    if r:
        data = os.read(fd, 4096)
        if not data:
            break
        buf += data
        changed = False
        while True:
            m = re.search(rb"\x1b\[<(64|65);\d+;\d+M", buf)
            if not m:
                break
            code = m.group(1)
            buf = buf[m.end():]
            if code == b"64" and pos != 0:
                pos = 0
                changed = True
            elif code == b"65" and pos != 1:
                pos = 1
                changed = True
        if changed:
            draw()
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(script, timings)?;
        process.resize(120, 32)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("BOTTOM_LATEST_LINE") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(46, 28)]);
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(5) {
            if process.device_drawing((46, 28))?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let phone = process
            .device_drawing((46, 28))?
            .expect("phone drawing captured");
        let tall_text = plain_tall(&phone.tall).join("\n");
        assert!(tall_text.contains("TOP_OLDER_LINE"), "{tall_text}");
        let main_text = frame_text(&process);
        assert!(
            main_text.contains("BOTTOM_LATEST_LINE"),
            "main did not return to bottom: {main_text}"
        );
        assert!(process.turn_stats()?.wheeled >= 1);
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn plain_program_mutes_after_timeout_and_unmutes_on_alt_screen_switch() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, select, signal, struct, sys, termios, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
alt = [False]
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
def on_winch(sig, frm):
    if alt[0]:
        c, r = size()
        sys.stdout.write(f"\x1b[?2026h\x1b[H\x1b[2JALT {c}x{r}\x1b[?2026l")
        sys.stdout.flush()
    else:
        sys.stdout.write("PLAIN_HELD\r\n")
        sys.stdout.flush()
signal.signal(signal.SIGWINCH, on_winch)
sys.stdout.write("SHELL_READY\r\n")
sys.stdout.flush()
while True:
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        data = os.read(fd, 1024)
        if b"A" in data:
            alt[0] = True
            c, r = size()
            sys.stdout.write(f"\x1b[?1049h\x1b[?2026h\x1b[H\x1b[2JALT {c}x{r}\x1b[?2026l")
            sys.stdout.flush()
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(script, timings)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("SHELL_READY") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(46, 28)]);
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(5) {
            let stats = process.turn_stats()?;
            if stats.muted && !stats.switching {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let stats = process.turn_stats()?;
        assert!(stats.muted && !stats.switching, "stats={stats:?}");
        let plain = frame_text(&process);
        let raw_out = process
            .read(0)
            .map(|o| String::from_utf8_lossy(&o.bytes).into_owned())
            .unwrap_or_default();
        assert!(
            plain.contains("PLAIN_HELD"),
            "missing PLAIN_HELD in frame={plain:?}, raw={raw_out:?}, stats={:?}",
            process.turn_stats()
        );

        // Switching to alt-screen unmutes and succeeds.
        process.send(b"A".to_vec())?;
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(5) {
            if process.device_drawing((46, 28))?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert!(process.device_drawing((46, 28))?.is_some());
        assert!(!process.turn_stats()?.muted);
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn chat_write_blocks_turns_until_released() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = r#"
import fcntl, signal, struct, sys, time, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
def draw():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    sys.stdout.write(f"\x1b[?2026h\x1b[H\x1b[2JCHAT {c}x{r}\x1b[?2026l")
    sys.stdout.flush()
import termios
signal.signal(signal.SIGWINCH, lambda s, f: draw())
sys.stdout.write("\x1b[?1049h")
draw()
time.sleep(10)
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(60),
            untyped: Duration::from_millis(60),
        };
        let mut process = spawn_python(script, timings)?;
        let port = process.agent_port()?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("CHAT 80x24") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        let lease = port.reserve_chat()?;
        process.set_other_sizes(vec![(46, 28)]);
        thread::sleep(Duration::from_millis(250));
        assert_eq!(process.turn_stats()?.rounds, 0);
        drop(lease);
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(4) {
            if process.device_drawing((46, 28))?.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(process.device_drawing((46, 28))?.is_some());
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "Spawns real empty-profile claude/codex/agy/grok against vtlab/stub.py for 30 turns"]
    fn real_agents_survive_thirty_turns_with_complete_tall_and_no_lost_keys() -> Result<()> {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let lab = std::path::Path::new("/Users/lume/agent/terminal-lab/vtlab");
        if !lab.join("stub.py").is_file() {
            eprintln!("vtlab/stub.py missing, skipping");
            return Ok(());
        }
        let home = std::env::var("HOME")?;
        let grok = std::fs::canonicalize(format!("{home}/.grok/bin/grok"))?;
        let bin = std::path::PathBuf::from(format!("{home}/.local/bin"));
        /// Its name, program, arguments and environment.
        type Agent = (
            &'static str,
            std::path::PathBuf,
            Vec<String>,
            Vec<(&'static str, String)>,
        );
        let agents: Vec<Agent> = vec![
            (
                "claude",
                bin.join("claude"),
                vec![
                    "--".into(),
                    "Why is the total wrong when a customer uses a coupon on a cart that already has a discounted line in it, and what would you change first?".into(),
                ],
                vec![
                    ("CLAUDE_CODE_NO_FLICKER", "1".into()),
                    ("DISABLE_AUTOUPDATER", "1".into()),
                    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
                    ("ANTHROPIC_AUTH_TOKEN", "fake".into()),
                ],
            ),
            (
                "codex",
                bin.join("codex"),
                vec![
                    "--no-daemon".into(),
                    "Why is the total wrong when a customer uses a coupon on a cart that already has a discounted line in it, and what would you change first?".into(),
                ],
                vec![],
            ),
            (
                "grok",
                grok,
                vec![
                    "--fullscreen".into(),
                    "Why is the total wrong when a customer uses a coupon on a cart that already has a discounted line in it, and what would you change first?".into(),
                ],
                vec![],
            ),
            (
                "agy",
                bin.join("agy"),
                vec![
                    "--no-server".into(),
                    "-i".into(),
                    "Why is the total wrong when a customer uses a coupon on a cart that already has a discounted line in it, and what would you change first?".into(),
                ],
                vec![
                    ("GEMINI_API_KEY", "fake".into()),
                    ("AGY_CLI_DISABLE_AUTO_UPDATE", "1".into()),
                ],
            ),
        ];

        let mut failures: Vec<String> = Vec::new();
        for (name, program, args, extra_env) in agents {
            if !program.is_file() {
                eprintln!("{name}: binary missing at {}, skipping", program.display());
                continue;
            }
            let tmp = tempfile::tempdir()?;
            let work = tmp.path().join("work");
            std::fs::create_dir_all(&work)?;
            let work = std::fs::canonicalize(&work)?;
            let prof = tmp.path().join("prof");
            std::fs::create_dir_all(prof.join(".codex"))?;
            std::fs::create_dir_all(prof.join("claude"))?;
            std::fs::create_dir_all(prof.join(".grok"))?;
            std::fs::create_dir_all(prof.join(".gemini/antigravity-cli"))?;
            let prof = std::fs::canonicalize(&prof)?;
            let port_file = tmp.path().join("port");
            let mut stub = std::process::Command::new("/usr/bin/python3")
                .arg(lab.join("stub.py"))
                .arg(&port_file)
                .env("DRIP", "0.03")
                .env("STALL", "0:0")
                .stderr(std::process::Stdio::null())
                .spawn()?;
            let wait_port = Instant::now();
            while wait_port.elapsed() < Duration::from_secs(5) {
                if std::fs::read_to_string(&port_file).is_ok_and(|s| !s.trim().is_empty()) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let port = std::fs::read_to_string(&port_file)?.trim().to_owned();
            let url = format!("http://127.0.0.1:{port}");
            let work_s = work.display();
            std::fs::write(
                prof.join(".codex/config.toml"),
                format!(
                    "model = \"fixture\"\nmodel_provider = \"fake\"\ncheck_for_update_on_startup = false\napproval_policy = \"on-request\"\nsandbox_mode = \"read-only\"\nanalytics.enabled = false\nprojects.\"{work_s}\".trust_level = \"trusted\"\n[features]\nplugins = false\n[model_providers.fake]\nname = \"Fake\"\nbase_url = \"{url}/v1\"\nwire_api = \"responses\"\nsupports_websockets = false\nrequest_max_retries = 0\nstream_max_retries = 0\n"
                ),
            )?;
            std::fs::write(
                prof.join("claude/.claude.json"),
                format!(
                    "{{\"theme\":\"dark\",\"hasCompletedOnboarding\":true,\"projects\":{{\"{work_s}\":{{\"hasTrustDialogAccepted\":true}}}}}}"
                ),
            )?;
            std::fs::write(
                prof.join(".grok/config.toml"),
                format!(
                    "[models]\ndefault = \"fixture\"\n[model.fixture]\nmodel = \"fixture\"\nbase_url = \"{url}/v1\"\nname = \"Fixture\"\napi_key = \"fake\"\napi_backend = \"messages\"\ncontext_window = 200000\n"
                ),
            )?;
            std::fs::write(
                prof.join(".gemini/antigravity-cli/settings.json"),
                format!(
                    "{{\"modelProvider\":\"gemini\",\"colorScheme\":\"dark\",\"trustedWorkspaces\":[\"{work_s}\"],\"onboardingComplete\":true,\"altScreenMode\":\"always\"}}"
                ),
            )?;

            // Build env-clean command via /usr/bin/env -i so real HOME/credentials never leak.
            let mut env_args = vec![
                "-i".into(),
                "PATH=/usr/bin:/bin:/usr/sbin:/sbin".into(),
                "LANG=en_US.UTF-8".into(),
                "TERM=xterm-256color".into(),
                "COLORTERM=truecolor".into(),
                format!("HOME={}", prof.display()),
            ];
            match name {
                "claude" => {
                    env_args.push(format!(
                        "CLAUDE_CONFIG_DIR={}",
                        prof.join("claude").display()
                    ));
                    env_args.push(format!("ANTHROPIC_BASE_URL={url}"));
                }
                "codex" => env_args.push(format!("CODEX_HOME={}", prof.join(".codex").display())),
                "grok" => env_args.push(format!("GROK_HOME={}", prof.join(".grok").display())),
                "agy" => env_args.push(format!("GOOGLE_GEMINI_BASE_URL={url}")),
                _ => {}
            }
            for (k, v) in extra_env {
                env_args.push(format!("{k}={v}"));
            }
            env_args.push(program.display().to_string());
            env_args.extend(args);

            let mut process = crate::process::Line::spawn_for_turn_test(
                100,
                std::path::PathBuf::from("/usr/bin/env"),
                env_args,
                work,
                TurnTimings {
                    silent: Duration::from_millis(150),
                    untyped: Duration::from_millis(150),
                },
            )?;
            process.resize(190, 45)?;
            let want = "until you approve the second step";
            let wait = Instant::now();
            while wait.elapsed() < Duration::from_secs(30) {
                let text = frame_text(&process);
                let letters: String = text.chars().filter(|c| c.is_alphabetic()).collect();
                let target: String = want.chars().filter(|c| c.is_alphabetic()).collect();
                if letters.contains(&target) {
                    break;
                }
                thread::sleep(Duration::from_millis(150));
            }
            let base_screen = frame_text(&process);
            let base_letters: String = base_screen.chars().filter(|c| c.is_alphabetic()).collect();
            let target_letters: String = want.chars().filter(|c| c.is_alphabetic()).collect();
            if !base_letters.contains(&target_letters) {
                failures.push(format!(
                    "{name}: never reached expected reply; screen:\n{base_screen}"
                ));
                let _ = process.stop();
                let _ = stub.kill();
                let _ = stub.wait();
                continue;
            }

            // Force 30 turns by toggling other_sizes and waiting for each round.
            let mut mac_first = None;
            let mut phone_first = None;
            let mut main_changed = 0usize;
            for round in 0..30 {
                process.set_other_sizes(if round % 2 == 0 {
                    vec![(105, 30), (46, 28)]
                } else {
                    vec![(46, 28), (105, 30)]
                });
                let before = process.turn_stats()?.rounds;
                let t = Instant::now();
                while t.elapsed() < Duration::from_secs(15) {
                    let stats = process.turn_stats()?;
                    if stats.rounds > before && !stats.switching {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                let now_letters: String = frame_text(&process)
                    .chars()
                    .filter(|c| c.is_alphabetic())
                    .collect();
                if !now_letters.contains(&target_letters) {
                    main_changed += 1;
                }
                if mac_first.is_none() {
                    mac_first = process
                        .device_drawing((105, 30))?
                        .map(|d| plain_tall(&d.tall).join("\n"));
                }
                if phone_first.is_none() {
                    phone_first = process
                        .device_drawing((46, 28))?
                        .map(|d| plain_tall(&d.tall).join("\n"));
                }
                process.set_other_sizes(vec![]);
                let _ = process.turn_stats()?;
                thread::sleep(Duration::from_millis(50));
            }
            let stats = process.turn_stats()?;
            // Test mid-turn key delivery: trigger a turn, send 'q' then 'z', verify "qz" appears, backspace.
            process.set_other_sizes(vec![(105, 30), (46, 28)]);
            let key_wait = Instant::now();
            while key_wait.elapsed() < Duration::from_secs(2) {
                if process.turn_stats()?.switching {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            process.send(b"q".to_vec())?;
            process.send(b"z".to_vec())?;
            let mut key_seen = false;
            let seen_wait = Instant::now();
            while seen_wait.elapsed() < Duration::from_secs(4) {
                if frame_text(&process).contains("qz") {
                    key_seen = true;
                    break;
                }
                thread::sleep(Duration::from_millis(25));
            }
            let _ = process.send(b"\x7f\x7f".to_vec());
            eprintln!(
                "{name}: rounds={} main_touched={} main_lost_target={} wheeled={} muted={} key_seen={}",
                stats.rounds,
                stats.main_touched,
                main_changed,
                stats.wheeled,
                stats.muted,
                key_seen
            );
            if stats.rounds < 30 {
                failures.push(format!("{name}: only ran {} rounds", stats.rounds));
            }
            if main_changed != 0 {
                failures.push(format!("{name}: main conversation changed {main_changed}x"));
            }
            if !key_seen {
                failures.push(format!("{name}: mid-turn keys 'qz' did not appear"));
            }
            match &mac_first {
                Some(m) => {
                    let l: String = m.chars().filter(|c| c.is_alphabetic()).collect();
                    if !l.contains(&target_letters) {
                        failures.push(format!("{name}: mac tall missing reply"));
                    }
                }
                None => failures.push(format!("{name}: mac drawing was never captured")),
            }
            match &phone_first {
                Some(p) => {
                    let l: String = p.chars().filter(|c| c.is_alphabetic()).collect();
                    if !l.contains(&target_letters) {
                        failures.push(format!("{name}: phone tall missing reply"));
                    }
                }
                None => failures.push(format!("{name}: phone drawing was never captured")),
            }
            let _ = process.stop();
            let _ = stub.kill();
            let _ = stub.wait();
        }
        assert!(
            failures.is_empty(),
            "real-agent failures:\n{}",
            failures.join("\n---\n")
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn three_devices_view_native_live_and_paginated_tall_and_fallback_while_writing() -> Result<()>
    {
        if std::env::var_os("TOGLE_GHOSTTY_VT").is_none() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, select, signal, struct, sys, termios, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
ver = [1]
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0"*8))
    return c, r
def draw():
    c, r = size()
    out = ["\x1b[?2026h\x1b[H\x1b[2J"]
    out.append(f"V{ver[0]} HDR {c}x{r}\r\n")
    rows = min(r - 2, 120)
    for i in range(1, rows + 1):
        out.append(f"V{ver[0]} ITEM {i:03d} AT {c}x{r}\r\n")
    out.append(f"\x1b[{r};1HV{ver[0]} INPUT>")
    out.append("\x1b[?2026l")
    sys.stdout.write("".join(out))
    sys.stdout.flush()
need = [False]
signal.signal(signal.SIGWINCH, lambda s, f: need.__setitem__(0, True))
sys.stdout.write("\x1b[?1049h\x1b[?1000h\x1b[?1006h")
draw()
while True:
    if need[0]:
        need[0] = False
        draw()
    r, _, _ = select.select([fd], [], [], 0.03)
    if r:
        data = os.read(fd, 1024)
        if b"N" in data:
            ver[0] += 1
            draw()
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(script, timings)?;
        process.resize(190, 45)?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("V1 HDR 190x45") {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(105, 30), (46, 28)]);
        let wait = Instant::now();
        while wait.elapsed() < Duration::from_secs(5) {
            if process.device_drawing((105, 30))?.is_some()
                && process.device_drawing((46, 28))?.is_some()
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        let reader = process.screen_read().expect("screen_read");
        // PC (main, 190x45) gets main live (packed so it is not cropped to 150x32).
        let mut pc = reader.viewer_for(None, None, 0, true)?;
        let pc_frame = pc.picture()?.expect("pc frame");
        assert_eq!((pc_frame.rows[0].len(), pc_frame.rows.len()), (190, 45));
        assert!(plain_rows(&pc_frame)[0].contains("V1 HDR 190x45"));

        // Mac (105x30) gets its own live drawing with Wheel::History and paginated tall scrollback.
        let mut mac_live = reader.viewer_for(Some((105, 30)), None, 0, true)?;
        assert_eq!(mac_live.view.as_ref().unwrap().wheel, Wheel::History);
        let mac_kept = mac_live.kept.unwrap_or(0);
        let mac_rev = mac_live.revision;
        let mac_frame = mac_live.picture()?.expect("mac frame");
        assert_eq!((mac_frame.rows[0].len(), mac_frame.rows.len()), (105, 30));
        assert!(plain_rows(&mac_frame)[0].contains("V1 HDR 105x30"));
        // Unchanged revision returns empty delta.
        let mut mac_same = reader.viewer_for(Some((105, 30)), Some(mac_rev), 0, true)?;
        assert!(mac_same.picture()?.is_none());
        assert!(mac_kept >= 60, "mac kept={mac_kept}");
        let mut mac_page = reader.viewer_for(Some((105, 30)), None, mac_kept as u32, true)?;
        let mac_page_frame = mac_page.picture()?.expect("mac tall page");
        let mac_top = plain_rows(&mac_page_frame).join("\n");
        assert!(mac_top.contains("V1 HDR 105x761"), "{mac_top}");
        let mac_ansi = crate::terminal_ansi::ansi(&mac_page_frame)?;
        assert!(
            mac_ansi.len() < 48_000,
            "mac page ansi too big: {}",
            mac_ansi.len()
        );

        // Phone (46x28) simultaneously gets its own live drawing and independent scroll position.
        let mut phone_live = reader.viewer_for(Some((46, 28)), None, 0, true)?;
        assert_eq!(phone_live.view.as_ref().unwrap().wheel, Wheel::History);
        let phone_kept = phone_live.kept.unwrap_or(0);
        let phone_rev = phone_live.revision;
        let phone_frame = phone_live.picture()?.expect("phone frame");
        assert_eq!(
            (phone_frame.rows[0].len(), phone_frame.rows.len()),
            (46, 28)
        );
        assert!(plain_rows(&phone_frame)[0].contains("V1 HDR 46x28"));
        assert!(phone_kept >= 60, "phone kept={phone_kept}");
        let mut phone_page = reader.viewer_for(Some((46, 28)), None, 40, true)?;
        let phone_page_frame = phone_page.picture()?.expect("phone tall page");
        let phone_mid = plain_rows(&phone_page_frame).join("\n");
        assert!(phone_mid.contains("AT 46x1650"), "{phone_mid}");
        let phone_ansi = crate::terminal_ansi::ansi(&phone_page_frame)?;
        assert!(
            phone_ansi.len() < 48_000,
            "phone page ansi too big: {}",
            phone_ansi.len()
        );

        // Legacy unpacked viewer (None size) still sees main (cropped to 150x32).
        let legacy = reader.viewer(None, 0, false)?;
        let legacy_text = plain_rows(legacy.frame.as_ref().unwrap()).join("\n");
        assert!(
            legacy_text.contains("V1 ITEM 043 AT 190x45"),
            "{legacy_text}"
        );

        // When program writes new output (V2), non-main live falls back to main (190x45)
        // immediately, then upgrades to fresh V2 native drawings after the next silent turn.
        process.send(b"N".to_vec())?;
        let saw_v2_main = Instant::now();
        while saw_v2_main.elapsed() < Duration::from_secs(3) {
            if frame_text(&process).contains("V2 HDR 190x45") {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let mut pc_v2 = reader.viewer_for(None, None, 0, true)?;
        let pc_v2_rev = pc_v2.revision;
        let pc_v2_frame = pc_v2.picture()?.expect("pc v2 frame");
        assert!(
            plain_rows(&pc_v2_frame)[0].contains("V2 HDR 190x45"),
            "pc did not advance to V2"
        );
        assert!(
            pc_v2_rev > phone_rev.max(mac_rev),
            "shared revision must advance monotonically: pc_v2={pc_v2_rev} mac={mac_rev} phone={phone_rev}"
        );
        let mut phone_fallback = reader.viewer_for(Some((46, 28)), Some(phone_rev), 0, true)?;
        if let Some(fb_frame) = phone_fallback.picture()? {
            let hdr = &plain_rows(&fb_frame)[0];
            assert!(
                hdr.contains("V2 HDR 190x45") || hdr.contains("V2 HDR 46x28"),
                "unexpected fallback header: {hdr}"
            );
        }
        let wait_v2 = Instant::now();
        let mut phone_v2_rev = None;
        while wait_v2.elapsed() < Duration::from_secs(5) {
            let mut p = reader.viewer_for(Some((46, 28)), None, 0, true)?;
            let rev = p.revision;
            if p.picture()?
                .is_some_and(|f| plain_rows(&f)[0].contains("V2 HDR 46x28"))
            {
                phone_v2_rev = Some(rev);
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        let phone_v2_rev = phone_v2_rev.expect("phone did not upgrade to V2 native drawing");
        assert!(
            phone_v2_rev > pc_v2_rev,
            "phone V2 drawing revision must be strictly greater than pc_v2: phone={phone_v2_rev} pc={pc_v2_rev}"
        );
        let _ = process.stop();
        Ok(())
    }
}
