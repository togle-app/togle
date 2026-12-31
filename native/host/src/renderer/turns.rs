//! Step 3: give every viewing device with a different size a turn to be drawn
//! by the program itself, into a transient spare terminal, without disturbing
//! the main terminal or delivering keys at a non-main size.

mod live;

use super::{ChangeNotify, Gate, Picture, Render, filled_rows, looks_same};
use crate::shell;
use anyhow::Result;
use std::collections::{BTreeMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use togle_native_ghostty::{Engine, MAX_SPARE_ROWS, SPARE_CELLS, Terminal};
use togle_session::{
    Cell, Frame, NEW_DRAWING, Rgb, SHARED_LINES, Screen, ScreenView, TerminalMarks, Wheel,
};

pub(crate) type PtyResize = Arc<dyn Fn(u16, u16) -> Result<()> + Send + Sync>;
pub(crate) type HeldNotify = Arc<dyn Fn(&[u8]) + Send + Sync>;

const MAX_DEFERRED_KEYS: usize = 128;
const DEFAULT_SILENT: Duration = Duration::from_millis(1000);
const DEFAULT_UNTYPED: Duration = Duration::from_millis(1500);
const DRAW_QUIET: Duration = Duration::from_millis(30);
/// The same for a live picture that is as full as the last one.
const DRAW_LIVE_QUIET: Duration = Duration::from_millis(5);
/// If the program does not mark its end, the last rows get this long to come.
const DRAW_LIVE_LEAST: Duration = Duration::from_millis(15);
/// The same for a program that draws in two steps, such as Agy.
const DRAW_STEPS_QUIET: Duration = Duration::from_millis(90);
/// So many bytes for the size before are more than a small change.
const LEFTOVER: usize = 1000;
const DRAW_CLOSE_WAIT: Duration = Duration::from_millis(120);
/// A program that does not say when its drawing ends gets more time for it.
const DRAW_UNMARKED_WAIT: Duration = Duration::from_millis(400);
/// A program that clears the screen for each drawing does so this soon.
const DRAW_CLEAR_WAIT: Duration = Duration::from_millis(400);
const DRAW_OPEN_WAIT: Duration = Duration::from_millis(100);
const DRAW_MAX: Duration = Duration::from_millis(1500);
/// A program begins its drawing so soon, or it draws nothing for a new size.
const DRAW_PLAIN: Duration = Duration::from_millis(400);
/// It can miss a size. Then it sees the same one once more.
const DRAW_AGAIN: Duration = Duration::from_millis(100);
/// While keys wait, nobody waits longer than this for it to begin.
const DRAW_HURRY: Duration = Duration::from_millis(150);
const DRAW_MIN_FILL_MS: u64 = 1200;
const WHEEL_MAX_WAIT_MS: u64 = 400;
const WHEEL_BUSY_MS: u64 = 120;
const WHEEL_MIN_WAIT_MS: u64 = 60;
const WHEEL_QUIET_MS: u64 = 35;
/// So many empty rows in one piece are no part of a conversation.
const GAP: usize = 10;
/// A drawing of this age is still new.
const NEW_FOR: Duration = Duration::from_millis(500);
/// Whoever comes with a new size waits so long at most for a picture of their
/// own. Until then they see nothing, or what they had before. This is less than
/// anybody waits for an answer.
const FIRST: Duration = Duration::from_millis(300);
/// Someone who typed so lately comes before someone who reads.
const READER_UNTYPED: Duration = Duration::from_millis(300);
/// So many people can wait for a drawing at once.
const WAITING: usize = 32;
/// What a program writes so soon after a turn is its answer to that turn.
const ANSWERS: Duration = Duration::from_millis(700);
/// A program that never rests for long gives a turn at most this part of its
/// time.
const PART: u32 = 6;
const CALM: Duration = Duration::from_secs(5);
/// How many drawings stay for their readers, and how long after the last look.
const READ: usize = 4;
const READ_FOR: Duration = Duration::from_secs(10 * 60);
/// The number of the first row on the screen, in every drawing. The rows above
/// count down from it, so each keeps its distance from the end.
const END: u64 = 1_000_000;
/// A program that fills the screen and never answered so often will not.
const NEVER: u32 = 6;
/// More notches than any conversation on a tall screen has rows.
const WHEEL_ALL: usize = 2000;
const MAX_STRING_ESC: usize = 64 * 1024;

/// Tall spare height for a given column count, capped at 1,650 rows and SPARE_CELLS.
pub(crate) fn tall_rows(cols: u16, normal_rows: u16) -> u16 {
    ((SPARE_CELLS / u32::from(cols.max(1))).min(u32::from(MAX_SPARE_ROWS)) as u16).max(normal_rows)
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
    /// Turns only for someone who begins to read.
    pub read: usize,
    /// Turns only for the live pictures, while the program goes on.
    pub live: usize,
    pub main_touched: usize,
    pub notches: usize,
    pub muted: bool,
    pub switching: bool,
}

/// Complete styled drawing captured from a tall spare terminal (scrollback + live rows).
#[derive(Clone, Debug, Default)]
pub(crate) struct TallDrawing {
    /// Without what only repeats the last cell of a row.
    pub rows: Vec<Vec<Cell>>,
    pub marks: TerminalMarks,
    pub background: Rgb,
    pub cursor: Option<(u16, u16)>,
    pub filled: usize,
}

/// A device's own drawings captured by letting the program draw for its size.
#[derive(Clone, Debug)]
pub(crate) struct DeviceDrawing {
    pub size: (u16, u16),
    /// Whoever reads in `tall` says this number, and so stays in it.
    pub id: u64,
    pub revision: u64,
    /// What the main screen showed when the live picture was drawn, and when
    /// `tall` was.
    pub main_revision: u64,
    pub tall_revision: u64,
    pub live_frame: Arc<Frame>,
    pub live_view: ScreenView,
    pub tall: Arc<TallDrawing>,
    /// How many rows of `tall` stand above the picture on the device. None if
    /// the program goes on below the picture, as a pager or an editor does.
    /// Such a program has one place, the same for everyone.
    pub above: Option<usize>,
    /// The program may hide something above, see `Turns::hidden`.
    more: bool,
    /// When `tall` was drawn. None if nobody asked for it yet.
    made: Option<Instant>,
}

impl DeviceDrawing {
    /// One screen of it, so many rows up from its end.
    fn page(&self, seen: Option<u64>, back: u32) -> Screen {
        let above = self.above.unwrap_or(0);
        let back = (back as usize).min(above);
        let mut screen = Screen {
            revision: self.id,
            history_rows: back as u32,
            frame: None,
            view: None,
            kept: Some(above as u64),
            exit_code: None,
        };
        if seen == Some(self.id) {
            return screen;
        }
        let tall = &self.tall;
        let start = above - back;
        let end = (start + usize::from(self.size.1)).min(tall.rows.len());
        let here = |row: u16| (start..end).contains(&usize::from(row));
        let there = |row: u16| row - start as u16;
        let wrapped = tall.marks.wrapped.iter().copied();
        let links = tall.marks.links.iter().filter(|link| here(link.row));
        let marks = TerminalMarks {
            wrapped: wrapped.filter(|row| here(*row)).map(there).collect(),
            links: links
                .cloned()
                .map(|mut link| {
                    link.row = there(link.row);
                    link
                })
                .collect(),
        };
        let wide = |row: &Vec<Cell>| {
            let mut row = row.clone();
            if let Some(last) = row.last().cloned() {
                row.resize(usize::from(self.size.0).max(row.len()), last);
            }
            row
        };
        let cursor = tall.cursor.filter(|(_, y)| back == 0 && here(*y));
        screen.frame = Some(Frame {
            rows: tall.rows[start..end].iter().map(wide).collect(),
            background: tall.background,
            cursor: cursor.map(|(x, y)| (x, there(y))),
        });
        screen.view = Some(ScreenView {
            pastes: self.live_view.pastes,
            scrolled: END,
            wheel: Wheel::History,
            clicks: None,
            drawing: Some(self.id),
            fills: self.live_view.fills,
            cursor: self.live_view.cursor,
            marks,
            packed: None,
        });
        screen
    }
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
    /// The size of the device that the last keys came from. None for the main
    /// screen.
    typist: Option<(u16, u16)>,
    chat_writing: bool,
    /// Someone turned the wheel up in the program itself.
    went_up: bool,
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
            typist: None,
            chat_writing: false,
            went_up: false,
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

    /// The next keys come from a device of this size.
    pub(crate) fn types_on(&mut self, size: Option<(u16, u16)>) {
        self.typist = size;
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
        let up = |report: &[u8]| bytes.windows(report.len()).any(|at| at == report);
        self.went_up |= up(b"\x1b[<64;") || up(b"\x1b[M`");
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

/// Some rows of the earlier picture are still there, at most further up.
fn goes_on(before: &Frame, now: &Frame) -> bool {
    let (before, now) = (all_words(&before.rows), all_words(&now.rows));
    let rows = |up: usize| before.iter().skip(up).zip(&now);
    let same = |up| rows(up).filter(|(a, b)| a.is_some() && a == b).count();
    let filled = now.iter().flatten().count();
    (0..before.len()).any(|up| same(up) >= filled.min(3))
}

/// Most rows are higher or lower than before, and the cursor went along with
/// its own row, as in an editor that scrolled. New output does not do that: the
/// cursor stays with the input then.
fn scrolled(before: &Frame, now: &Frame) -> bool {
    let (Some((_, from)), Some((_, to))) = (before.cursor, now.cursor) else {
        return false;
    };
    let (from, to) = (usize::from(from), usize::from(to));
    let (before, now) = (all_words(&before.rows), all_words(&now.rows));
    if from == to || before.get(from) != now.get(to) {
        return false;
    }
    let same = |one: &[Option<u64>], two: &[Option<u64>]| {
        let rows = one.iter().zip(two);
        rows.filter(|(a, b)| a.is_some() && a == b).count()
    };
    let by = from.abs_diff(to);
    let along = if from > to {
        same(&before[by..], &now)
    } else {
        same(&before, &now[by..])
    };
    along >= same(&before, &now) + 3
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

#[cfg(all(test, unix))]
fn plain_tall(tall: &TallDrawing) -> Vec<String> {
    tall.rows.iter().map(|row| plain_row(row)).collect()
}

type Words = Vec<Option<u64>>;

/// How many empty rows there are in one piece, from the end up.
fn empty_at_end(rows: &[Option<u64>]) -> usize {
    rows.iter().rev().take_while(|row| row.is_none()).count()
}

/// The empty rows that a program draws only because the screen is so tall:
/// some in the largest gap, often above its input, and some at the end. What
/// remains has the height of the device at least. It ends as the picture on
/// the device does, or else keeps one empty row there.
fn spare_rows(
    tall: &[Option<u64>],
    height: usize,
    shown: Option<&[Option<u64>]>,
) -> [std::ops::Range<usize>; 2] {
    let below = shown.map_or(0, empty_at_end);
    let filled = tall.len() - empty_at_end(tall);
    let end = (filled + below).min(tall.len());
    let mut gap = 0..0;
    let mut at = 0;
    while at < filled {
        let count = tall[at..filled].iter().take_while(|row| row.is_none());
        let count = count.count();
        if count > gap.len() {
            gap = at..at + count;
        }
        at += count.max(1);
    }
    if gap.len() <= 8 {
        return [0..0, end..tall.len()];
    }
    let under = &tall[gap.end..filled];
    let keep = shown.and_then(|shown| {
        let end = shown.len() - below;
        let from = end.checked_sub(under.len())?;
        let same = shown[from..end].iter().zip(under);
        let same = same.filter(|(a, b)| a == b).count();
        (same * 2 >= under.len()).then(|| empty_at_end(&shown[..from]))
    });
    let spare = gap.len().saturating_sub(keep.unwrap_or(1));
    let spare = spare.min(end.saturating_sub(height));
    [gap.start..gap.start + spare, end..tall.len()]
}

/// Takes the spare rows out, and moves the marks and the cursor along.
pub(crate) fn close_gap(tall: &mut TallDrawing, height: usize, shown: Option<&Frame>) {
    let shown = shown.map(|shown| all_words(&shown.rows));
    let [gap, end] = spare_rows(&all_words(&tall.rows), height, shown.as_deref());
    let moved = |row: u16| {
        let at = usize::from(row);
        if gap.contains(&at) || at >= end.start {
            return None;
        }
        let up = if at >= gap.end { gap.len() } else { 0 };
        u16::try_from(at - up).ok()
    };
    tall.rows.truncate(end.start);
    tall.rows.drain(gap.clone());
    let marks = std::mem::take(&mut tall.marks);
    tall.marks.wrapped = marks.wrapped.into_iter().filter_map(moved).collect();
    let links = marks.links.into_iter().filter_map(|mut link| {
        link.row = moved(link.row)?;
        Some(link)
    });
    tall.marks.links = links.collect();
    tall.cursor = tall.cursor.and_then(|(x, y)| Some((x, moved(y)?)));
    tall.filled = count_filled_rows(&tall.rows);
}

/// The most empty rows in one piece. A tall screen that is full has none.
fn gap(tall: &TallDrawing) -> usize {
    let (mut most, mut now) = (0, 0);
    for row in &tall.rows {
        now = if row_is_empty(row) { now + 1 } else { 0 };
        most = most.max(now);
    }
    most
}

/// The same number for the same words. None for an empty row.
fn words(row: &[Cell]) -> Option<u64> {
    let blank = |cell: &&Cell| cell.text.trim().is_empty();
    let end = row.len() - row.iter().rev().take_while(blank).count();
    let mut all = std::hash::DefaultHasher::new();
    for cell in &row[..end] {
        let blank = cell.text.trim().is_empty();
        if blank { " " } else { &cell.text }.hash(&mut all);
    }
    (end > 0).then(|| all.finish())
}

/// How a tall drawing begins. This changes when the program moves by a single
/// row, and a spinner further down does not matter.
fn top(tall: &TallDrawing) -> Words {
    all_words(&tall.rows[..tall.rows.len().min(16)])
}

/// Most of these rows are the same. A title can count something.
fn mostly(before: &[Option<u64>], now: &[Option<u64>]) -> bool {
    let same = before.iter().zip(now).filter(|(a, b)| a == b).count();
    same * 4 >= before.len().max(now.len()) * 3
}

/// The first words, wherever they are.
fn first_words(rows: &[Vec<Cell>]) -> Vec<u64> {
    rows.iter().filter_map(|row| words(row)).take(4).collect()
}

/// The main screen still begins with the first words of this picture.
fn begins_as(ctx: &TurnContext<'_>, shown: &Frame) -> bool {
    let now = ctx.live.0.as_ref();
    now.is_some_and(|now| first_words(&now.frame.rows) == first_words(&shown.rows))
}

fn all_words(rows: &[Vec<Cell>]) -> Words {
    rows.iter().map(|row| words(row)).collect()
}

/// Where the picture that a program shows on the device is in its tall drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    /// At the end, below so many rows.
    End(usize),
    /// Further up. Someone went there.
    Within,
    /// The program goes on below its picture, as a pager or an editor does. It
    /// has a place of its own.
    Alone,
}

impl Stands {
    fn of(tall: &[Option<u64>], shown: &[Option<u64>]) -> Self {
        let most = tall.len().saturating_sub(shown.len());
        if most == 0 {
            return Self::End(0);
        }
        let same = |at: usize| {
            let rows = shown.iter().zip(&tall[at..]);
            rows.filter(|(a, b)| a.is_some() && a == b).count()
        };
        // New lines can have come between the two, before or after.
        match (0..tall.len()).map(|at| (same(at), at)).max() {
            Some((rows, at)) if rows >= 3 && at * 2 >= most => Self::End(most),
            Some((rows, at)) if rows >= 3 && at > 0 => Self::Within,
            _ => Self::Alone,
        }
    }

    fn above(self) -> Option<usize> {
        match self {
            Self::End(rows) => Some(rows),
            Self::Within | Self::Alone => None,
        }
    }
}

/// The rows of a drawing without the ones that are there only because it is tall.
fn close_words(tall: &TallDrawing, shown: &[Option<u64>]) -> Words {
    let mut all = all_words(&tall.rows);
    let [gap, end] = spare_rows(&all, shown.len(), Some(shown));
    all.truncate(end.start);
    all.drain(gap);
    all
}

/// The same for a drawing that still has its spare rows.
fn stands(tall: &TallDrawing, shown: &Frame) -> Stands {
    let shown = all_words(&shown.rows);
    Stands::of(&close_words(tall, &shown), &shown)
}

/// The picture on the device is the end of the drawing, and all of it is there.
fn shows_end(tall: &TallDrawing, shown: &Frame) -> bool {
    let shown = all_words(&shown.rows);
    let all = close_words(tall, &shown);
    let end = &all[all.len().saturating_sub(shown.len())..];
    let same = end.iter().zip(&shown);
    let same = same.filter(|(a, b)| a.is_some() && a == b).count();
    let filled = |rows: &[Option<u64>]| rows.iter().flatten().count();
    same * 5 >= filled(end).max(filled(&shown)) * 4
}

/// Every row up to the cell that only repeats after it.
fn short(mut row: Vec<Cell>) -> Vec<Cell> {
    if let Some(last) = row.last() {
        let same = row.iter().rev().take_while(|cell| *cell == last).count();
        row.truncate(row.len() - same + 1);
        row.shrink_to_fit();
    }
    row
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
        rows.extend(frame.rows.into_iter().take(take).map(short));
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
    rows.extend(live_frame.rows.into_iter().map(short));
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

/// How a program begins to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    /// It goes to the first row. Claude Code does so for each small change too.
    Home,
    /// It clears the screen. All agents do so once they have another size.
    Clear,
}

/// `home` says that the command before it went to the first row.
fn draw_start(cmd: &[u8], home: bool) -> Option<Start> {
    match cmd {
        b"\x1b[2J" | b"\x1bc" => Some(Start::Clear),
        b"\x1b[J" | b"\x1b[0J" if home => Some(Start::Clear),
        b"\x1b[H" | b"\x1b[1;1H" => Some(Start::Home),
        _ => None,
    }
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

/// Which picture someone wants.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Want {
    /// The picture that they have. They need no other copy of it.
    pub seen: Option<u64>,
    /// How many rows up from the end.
    pub back: u32,
    /// They look at it. The others only need what it says.
    pub viewer: bool,
    /// The size of their device, if it is not the main one.
    pub size: Option<(u16, u16)>,
    /// Where the rows above come from, as the last picture said it.
    pub drawing: Option<u64>,
}

pub(crate) struct Ask {
    pub want: Want,
    pub reply: SyncSender<Result<super::Snapshot>>,
}

fn takes_clicks(wheel: Wheel) -> bool {
    matches!(wheel, Wheel::Mouse | Wheel::MouseBytes)
}

/// The main screen still shows what it did then.
fn is_now(revision: u64, ctx: &TurnContext<'_>) -> bool {
    revision == *ctx.revision
        || (ctx.live.0.as_ref()).is_some_and(|now| (now.since..=now.revision).contains(&revision))
}

/// Nothing changed on the main screen since this live picture.
fn is_new(drawing: &DeviceDrawing, ctx: &TurnContext<'_>) -> bool {
    is_now(drawing.main_revision, ctx)
}

/// Nothing changed there since the drawing with the rows further up.
fn is_all_new(drawing: &DeviceDrawing, ctx: &TurnContext<'_>) -> bool {
    is_now(drawing.tall_revision, ctx)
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
    /// The last drawings, also for the main size if the program fills the screen.
    drawings: BTreeMap<(u16, u16), DeviceDrawing>,
    /// The ones that someone reads in, and when they last did.
    read: Vec<(Instant, DeviceDrawing)>,
    /// Those who begin to read wait here for a new drawing. A window that gives
    /// up asks again.
    late: Vec<Ask>,
    /// Since when someone looks with a size that has no picture yet, and what
    /// they asked for.
    new: BTreeMap<(u16, u16), Instant>,
    first: Vec<Ask>,
    last_tall_filled: BTreeMap<(u16, u16), usize>,
    /// How the tall drawing for each size began when it hid nothing.
    begins: BTreeMap<(u16, u16), Words>,
    /// The wheel moved something in this program that stays moved. It never
    /// turns there again.
    hands_off: bool,
    /// How often it stood somewhere else after a turn. An editor has to scroll
    /// on a small screen, and it does not scroll back.
    displaced: u32,
    /// It hides older rows on a tall screen. None until someone looked.
    hides: Option<bool>,
    /// It filled the screen when it was asked last.
    filled: bool,
    /// The wheel turned in this turn.
    turned: bool,
    /// Its first words change by themselves, and all of it still fits.
    always_fits: bool,
    /// The picture is the same, but not what stands above it. Viewers only
    /// hear of that with a picture.
    view_changed: bool,
    to: To,
    turn_sync_open: bool,
    saw_sync_output: bool,
    /// It clears the screen when it draws for another size.
    clears: bool,
    /// It drew for another size before.
    answered: bool,
    /// It draws in two steps, and the second one takes a moment.
    steps: bool,
    /// How much it wrote before it began to draw for its new size.
    stray: usize,
    /// The host only learned in this turn that it draws in two steps.
    unsure: bool,
    /// It can still draw for this size later, or once more. `owed` says so of
    /// the size before.
    owes: bool,
    owed: bool,
    /// The last command went to the first row.
    homed: bool,
    /// The spare screen has no words yet.
    empty: bool,
    asked_at: Instant,
    /// The program was at work when this turn began.
    busy: bool,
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
    /// When this turn or the last one began, and when that ended.
    began: Instant,
    last_turn: Option<Instant>,
    /// Someone looks with another size since then.
    new_size: bool,
    /// The program wrote something since then, and not only its answer.
    goes_on: bool,
    /// No turn before this time, because the program just ignored a size.
    not_before: Option<Instant>,
    ignored: u32,
    /// So many turns in a row had no other cause than the one before.
    restless: u32,
    live: live::Live,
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
            began: Instant::now(),
            last_turn: None,
            new_size: false,
            goes_on: false,
            not_before: None,
            ignored: 0,
            restless: 0,
            live: live::Live::new(),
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
            read: Vec::new(),
            late: Vec::new(),
            new: BTreeMap::new(),
            first: Vec::new(),
            last_tall_filled: BTreeMap::new(),
            begins: BTreeMap::new(),
            hands_off: false,
            displaced: 0,
            hides: None,
            filled: false,
            turned: false,
            always_fits: false,
            view_changed: false,
            to: To::Main,
            turn_sync_open: false,
            saw_sync_output: false,
            clears: false,
            answered: false,
            steps: false,
            stray: 0,
            unsure: false,
            owes: false,
            owed: false,
            homed: false,
            empty: true,
            asked_at: Instant::now(),
            busy: false,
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
        self.goes_on |= self.last_turn.is_some_and(|last| now > last + ANSWERS);
        self.live.wrote(now);
        self.raw.write(bytes);
        self.check_the_program();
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
            self.forget_sizes();
        }
        result
    }

    pub(crate) fn set_other_sizes(&mut self, sizes: Vec<(u16, u16)>) {
        if sizes.iter().any(|size| !self.other_sizes.contains(size)) {
            // Someone who looks with a new size does not wait for a rest.
            self.not_before = None;
            self.new_size = true;
            self.live.wrote(Instant::now());
        }
        // Someone alone scrolls in the program itself, as in any terminal.
        self.view_changed |= self.other_sizes.is_empty() != sizes.is_empty();
        for size in sizes.iter().filter(|size| !self.other_sizes.contains(size)) {
            self.new.insert(*size, Instant::now());
        }
        self.other_sizes = sizes;
        self.forget_sizes();
    }

    /// The sizes that the program draws for. The main one is among them if
    /// nobody else could read there: such a program keeps no lines above.
    fn sizes(&self) -> Vec<(u16, u16)> {
        let main = self.fills_the_screen() && !self.other_sizes.is_empty();
        let main = main.then_some(self.main_size);
        let others = self.other_sizes.iter().copied();
        let others = others.filter(|size| *size != self.main_size);
        main.into_iter().chain(others).collect()
    }

    fn forget_sizes(&mut self) {
        let sizes = self.sizes();
        self.drawings.retain(|size, _| sizes.contains(size));
        self.last_tall_filled.retain(|size, _| sizes.contains(size));
        self.begins.retain(|size, _| sizes.contains(size));
        self.new.retain(|size, _| sizes.contains(size));
    }

    /// Until when someone with this size waits for the first picture of their
    /// own. The one of the main screen was made for other columns and rows.
    fn first_until(&self, want: &Want) -> Option<Instant> {
        let size = want.size.filter(|size| {
            want.viewer && *size != self.main_size && want.drawing != Some(SHARED_LINES)
        })?;
        self.is_first(size)
    }

    fn is_first(&self, size: (u16, u16)) -> Option<Instant> {
        let until = *self.new.get(&size)? + FIRST;
        let waits = !self.drawings.contains_key(&size) && self.can_draw_now();
        (waits && Instant::now() < until).then_some(until)
    }

    /// Answers whoever has their first picture now, or waited long enough.
    fn answer_first(&mut self, ctx: &mut TurnContext<'_>) {
        for ask in std::mem::take(&mut self.first) {
            if self.first_until(&ask.want).is_some() {
                self.first.push(ask);
            } else {
                self.answer(ask, true, ctx);
            }
        }
    }

    /// Hands out the picture once more if viewers have to hear of something
    /// besides it.
    pub(super) fn tell_view(&mut self, ctx: &mut TurnContext<'_>) {
        if ctx.gate.holding() || !std::mem::take(&mut self.view_changed) {
            return;
        }
        let mut new = Vec::new();
        for own in self.drawings.values_mut() {
            for revision in [&mut own.main_revision, &mut own.tall_revision] {
                if is_now(*revision, ctx) {
                    new.push(revision);
                }
            }
        }
        *ctx.next_rev = ctx.next_rev.wrapping_add(1);
        *ctx.revision = *ctx.next_rev;
        ctx.live.0 = None;
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        for revision in new {
            *revision = *ctx.revision;
        }
        Gate::notify(ctx.on_change);
    }

    fn fills_the_screen(&self) -> bool {
        self.raw.full_screen().unwrap_or(false)
    }

    /// Another program has the terminal now. Nothing that is known about the
    /// last one counts.
    fn check_the_program(&mut self) {
        if self.filled == self.fills_the_screen() {
            return;
        }
        self.filled = !self.filled;
        (self.hands_off, self.hides, self.always_fits) = (false, None, false);
        (self.clears, self.answered, self.steps) = (false, false, false);
        self.displaced = 0;
        self.drawings.clear();
        let now = Instant::now();
        self.new = self.other_sizes.iter().map(|size| (*size, now)).collect();
    }

    /// The program is one that draws again for each size.
    fn draws(&self) -> bool {
        self.saw_sync_output || self.answered || self.fills_the_screen()
    }

    /// It can draw at any time. No line leaves the screen of a program that
    /// fills it, so none can come twice.
    fn can_draw_now(&self) -> bool {
        self.pty_resize.is_some()
            && self.has_output
            && self.fills_the_screen()
            && !self.keeps_its_size()
            && self.mute != Some(self.current_state())
    }

    /// Another size does harm to this program, so it gets none any more. One
    /// that takes the wheel can come back by itself, and has a second chance.
    fn keeps_its_size(&self) -> bool {
        let wheel = matches!(self.raw.wheel(), Ok(Wheel::Mouse));
        self.displaced > u32::from(wheel)
    }

    /// Whether someone begins to read although the program went on since its
    /// last drawing for them.
    fn wants_new(&self, want: &Want, ctx: &TurnContext<'_>) -> bool {
        let own = self.drawings.get(&want.size.unwrap_or(self.main_size));
        let old = |own: &DeviceDrawing| own.made.is_none_or(|made| made.elapsed() >= NEW_FOR);
        want.viewer
            && want.drawing == Some(NEW_DRAWING)
            && self.can_draw_now()
            && own.is_none_or(|own| own.more || old(own) && !is_all_new(own, ctx))
    }

    /// `held` says that the main screen is not ready for a look right now.
    pub(super) fn ask(&mut self, ask: Ask, held: bool, ctx: &mut TurnContext<'_>) {
        if !held {
            // Nobody else may have looked since the program wrote something.
            let _ = ctx.live.current(ctx.main, *ctx.revision);
        }
        if self.first_until(&ask.want).is_some() && self.first.len() < WAITING {
            self.first.push(ask);
        } else if self.wants_new(&ask.want, ctx) && self.late.len() < WAITING {
            self.late.push(ask);
        } else {
            self.answer(ask, held, ctx);
        }
    }

    pub(super) fn is_asked(&self) -> bool {
        !self.late.is_empty()
    }

    /// Answers whoever has their drawing now. The others stay at the end if
    /// there will be none.
    fn answer_late(&mut self, all: bool, ctx: &mut TurnContext<'_>) {
        self.answer_first(ctx);
        for ask in std::mem::take(&mut self.late) {
            if all || !self.wants_new(&ask.want, ctx) {
                self.answer(ask, true, ctx);
            } else {
                self.late.push(ask);
            }
        }
    }

    fn answer(&mut self, ask: Ask, held: bool, ctx: &mut TurnContext<'_>) {
        let snapshot = match self.page(&ask.want, ctx) {
            Some(page) => Ok(super::Snapshot::owned(page)),
            None => {
                let picture = self.picture(&ask.want, held, ctx);
                picture.map(|picture| self.with_above(picture, &ask.want, ctx))
            }
        };
        let _ = ask.reply.send(snapshot);
    }

    /// A screen of the drawing that someone reads in. None at the end, and for
    /// the lines above the main screen.
    fn page(&mut self, want: &Want, ctx: &TurnContext<'_>) -> Option<Screen> {
        if !want.viewer || want.drawing == Some(SHARED_LINES) {
            return None;
        }
        // An older viewer doesn't say what it reads in. And rows from before the
        // last words would only confuse someone who goes up from them.
        if want.back == 0 && want.drawing.is_none() || self.wants_new(want, ctx) {
            return None;
        }
        self.read.retain(|(at, _)| at.elapsed() < READ_FOR);
        let known = self.read.iter().map(|(_, own)| own);
        let mut known = known.chain(self.drawings.values());
        let named = known.rfind(|own| want.drawing == Some(own.id));
        let named = named.cloned().or_else(|| {
            let own = (self.drawings).get(&want.size.unwrap_or(self.main_size))?;
            (self.fills_the_screen() || is_all_new(own, ctx)).then(|| own.clone())
        });
        let own = named.filter(|own| own.above.is_some_and(|rows| rows > 0))?;
        self.read.retain(|(_, old)| old.id != own.id);
        if self.read.len() >= READ {
            self.read.remove(0);
        }
        let page = own.page(want.seen, want.back);
        self.read.push((Instant::now(), own));
        Some(page)
    }

    /// The live picture: the own one of a device, or the main screen.
    fn picture(
        &self,
        want: &Want,
        held: bool,
        ctx: &mut TurnContext<'_>,
    ) -> Result<super::Snapshot> {
        let own = want.size.filter(|size| {
            want.viewer && *size != self.main_size && want.drawing != Some(SHARED_LINES)
        });
        let own = own.and_then(|size| self.drawings.get(&size));
        if let Some(own) = own.filter(|own| is_new(own, ctx) || self.keeps(own)) {
            let same = want.seen == Some(own.revision);
            return Ok(super::Snapshot {
                live: (!same).then(|| Arc::clone(&own.live_frame)),
                screen: Screen {
                    revision: own.revision,
                    history_rows: 0,
                    frame: None,
                    view: (!same).then(|| own.live_view.clone()),
                    kept: Some(0),
                    exit_code: None,
                },
            });
        }
        // A program that fills the screen has no lines above it.
        let fills = want.viewer && self.fills_the_screen();
        let back = if fills { 0 } else { want.back };
        if back == 0
            && held
            && let Some(visible) = ctx.live.0.as_ref()
        {
            if want.seen != Some(visible.revision) {
                return Ok(visible.render(want.seen, want.viewer));
            }
            return Ok(super::Snapshot::owned(Screen {
                revision: visible.revision,
                history_rows: 0,
                frame: None,
                view: None,
                kept: visible.kept,
                exit_code: None,
            }));
        }
        (ctx.live).snapshot(ctx.main, *ctx.revision, want.seen, back, want.viewer)
    }

    /// Says what stands above the picture. Whoever has rows of their own there
    /// scrolls in them, and never moves the program: it has only one place, and
    /// everyone would move along.
    fn with_above(
        &self,
        mut snapshot: super::Snapshot,
        want: &Want,
        ctx: &TurnContext<'_>,
    ) -> super::Snapshot {
        let size = want.size.unwrap_or(self.main_size);
        let main = size == self.main_size;
        let fills = self.fills_the_screen();
        if !want.viewer || main && (!fills || self.other_sizes.is_empty()) {
            return snapshot;
        }
        let own = self.drawings.get(&size);
        let new = own.is_some_and(|own| is_all_new(own, ctx));
        let screen = &mut snapshot.screen;
        if !fills && (!new || want.drawing == Some(SHARED_LINES)) {
            // While it works, a device shows the main screen and its lines.
            if let Some(view) = &mut screen.view {
                view.drawing = Some(SHARED_LINES);
            }
            return snapshot;
        }
        // Without a drawing nobody knows yet whether there is something. If all
        // of it fitted, there is, once the first words on the screen are others.
        let rows = own.map_or(Some(0), |own| own.above);
        let begins = |own: &DeviceDrawing| begins_as(ctx, &own.live_frame);
        let fits = main && rows == Some(0) && (self.always_fits || own.is_some_and(begins));
        let more = own.is_some_and(|own| own.more) || !new && !fits;
        let (kept, drawing) = match (rows, own) {
            (Some(rows), _) if more && self.can_draw_now() => (rows.max(1), NEW_DRAWING),
            (Some(rows), Some(own)) if rows > 0 => (rows, own.id),
            _ if main => return snapshot,
            _ => {
                // The arrow keys move a pager from every device. A report of
                // the mouse would say a place on another picture.
                screen.kept = Some(0);
                if let Some(view) = &mut screen.view {
                    view.scrolled = 0;
                    view.wheel = match self.raw.wheel() {
                        Ok(keys @ (Wheel::Arrows | Wheel::Keypad)) => keys,
                        _ => Wheel::History,
                    };
                }
                return snapshot;
            }
        };
        screen.kept = Some(kept as u64);
        if let Some(view) = &mut screen.view {
            view.scrolled = END;
            // This is the picture of the program itself, so a click still finds
            // its place there. On another size it would not.
            view.clicks = Some(view.wheel).filter(|wheel| main && takes_clicks(*wheel));
            view.wheel = Wheel::History;
            view.drawing = Some(drawing);
        }
        snapshot
    }

    #[cfg(all(test, unix))]
    pub(crate) fn device_drawing(&self, size: (u16, u16)) -> Option<DeviceDrawing> {
        self.drawings.get(&size).cloned()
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
        if self.keeps_its_size() {
            return false;
        }
        if self.mute == Some(self.current_state()) {
            return false;
        }
        self.sizes().iter().any(|size| {
            let own = self.drawings.get(size);
            own.is_none_or(|own| own.main_revision != revision || own.tall_revision != revision)
        })
    }

    /// Earliest time to wake for a Step 3 turn, or `None` if no turn is needed.
    pub(crate) fn deadline(&self, revision: u64, gate_holding: bool) -> Option<Instant> {
        if !self.late.is_empty() && !gate_holding {
            return Some(Instant::now());
        }
        let first = self.first.iter().map(|ask| self.first_until(&ask.want));
        let first = first.map(|until| until.unwrap_or_else(Instant::now)).min();
        if gate_holding || !(self.repair || self.needs_turn(revision)) {
            return first;
        }
        let silent_at = self.last_output + self.timings.silent;
        let rests_at = silent_at.max(self.calm_at().unwrap_or(silent_at));
        let turn = self.turn_input.lock().unwrap().next_turn(
            Instant::now(),
            rests_at,
            self.timings.untyped,
            self.not_before,
        );
        let turns = turn.into_iter().chain(self.live_at(revision));
        turns.chain(first).min()
    }

    /// Someone typed or looks with another size since the last turn.
    fn has_reason(&self) -> bool {
        let typed = self.turn_input.lock().unwrap().last_typed();
        self.new_size || self.last_turn.is_none_or(|last| typed > last)
    }

    /// A turn can cause the next one, and a clock never rests. Without another
    /// reason the program has some time for itself first.
    fn calm_at(&self) -> Option<Instant> {
        let last = self
            .last_turn
            .filter(|_| !self.has_reason() && !self.repair)?;
        if self.goes_on || self.restless < 3 {
            let took = last.saturating_duration_since(self.began);
            return Some(last + (took * (PART - 1)).min(CALM));
        }
        Some(last + Duration::from_secs(10) * (self.restless - 2))
    }

    fn is_hurry(&self) -> bool {
        let input = self.turn_input.lock().unwrap();
        // Whoever types on a device waits for the picture there. It comes first,
        // and right after it their next keys.
        let waits = self.live.drawing && input.typist.is_some() && !input.chat_writing;
        input.is_hurry() && !waits || self.pending_main_resize.is_some()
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
                self.stray += bytes.len();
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
        let mut home = self.homed.then_some(0);
        while i < all.len() {
            if all[i] != 0x1b {
                self.empty &= self.to != To::Spare || all[i] <= b' ';
                i += 1;
                continue;
            }
            let Some(len) = command_len(&all[i..]) else {
                break;
            };
            let cmd = &all[i..i + len];
            let start = draw_start(cmd, home == Some(i));
            if start == Some(Start::Home) {
                home = Some(i + len);
            }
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
            } else if start.is_some_and(|start| self.begins(start)) {
                if i > from {
                    self.give(&all[from..i]);
                }
                from = i;
                if told < i {
                    self.raw.write(&all[told..i]);
                    told = i;
                }
                if self.stray >= LEFTOVER && !self.busy && !self.steps && !self.owed {
                    // The last drawing went on after the host had taken it.
                    (self.steps, self.unsure) = (true, true);
                }
                let (cols, rows) = self.pty_size;
                let blank = self.blank(ctx.main);
                if let Ok(spare) = blank.or_else(|_| self.engine.spare_terminal(cols, rows)) {
                    self.spare = Some(spare);
                    self.to = To::Spare;
                    self.empty = true;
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
        self.homed = home == Some(i);
        self.pend = all[i..].to_vec();
    }

    /// Whether this is the start of the drawing for the size that the program
    /// just got. A small change in between can look like one.
    fn begins(&mut self, start: Start) -> bool {
        let clears = self.clears || self.busy;
        match (start, self.to) {
            (_, To::Main) => false,
            (Start::Clear, to) => {
                self.clears = true;
                to == To::Nobody || !self.empty
            }
            (Start::Home, To::Spare) => false,
            (Start::Home, To::Nobody) => !clears || self.asked_at.elapsed() >= DRAW_CLEAR_WAIT,
        }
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
            Render::Snapshot(ask) => self.ask(ask, true, ctx),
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
        self.answer_late(false, ctx);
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
    /// Returns `None` if it did not `begin` in time. A plain text program never
    /// does. `need` is how many rows were filled before.
    fn draw_in(
        &mut self,
        size: (u16, u16),
        need: usize,
        begin: Duration,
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
        self.homed = false;
        self.stray = 0;
        let started = Instant::now();
        self.asked_at = started;
        if self.set_pty_size(size).is_err() {
            return None;
        }
        // What it still owes for the last size can come first.
        self.owed = std::mem::take(&mut self.owes);
        // These only have to be as full as the last one was.
        let known = self.live.drawing || size == self.main_size;
        let (quiet, wait) = if self.owed || self.steps && !known {
            (DRAW_STEPS_QUIET, DRAW_STEPS_QUIET * 3)
        } else if self.live.drawing {
            (DRAW_LIVE_QUIET, DRAW_CLOSE_WAIT)
        } else if self.saw_sync_output || known {
            (DRAW_QUIET, DRAW_CLOSE_WAIT)
        } else {
            (DRAW_QUIET, DRAW_UNMARKED_WAIT)
        };
        let mut closed: Option<Instant> = None;
        let mut looked: Option<(Instant, TallDrawing)> = None;
        while !self.disconnected && started.elapsed() < DRAW_MAX {
            self.poll_queue(Duration::from_millis(2), ctx);
            if !self.begun {
                let waited = started.elapsed();
                if waited >= DRAW_AGAIN && !self.owes && size.1 > 1 {
                    let _ = self.set_pty_size((size.0, size.1 - 1));
                    let _ = self.set_pty_size(size);
                    self.owes = true;
                }
                // No key cuts short the way back to the main size.
                let hurry = self.is_hurry() && size != self.main_size;
                let begin = if hurry { begin.min(DRAW_HURRY) } else { begin };
                if waited >= begin {
                    self.owes = true;
                    return None;
                }
                continue;
            }
            if self.turn_sync_open {
                closed = None;
                continue;
            }
            // Some programs mark the end of a drawing. The others are quiet then.
            let since = closed.get_or_insert_with(Instant::now).elapsed();
            let still = self.last_output.elapsed();
            let marked = self.saw_sync_output && !self.steps;
            let hurry = self.is_hurry() && !self.owed;
            let quiet = if hurry { DRAW_LIVE_QUIET } else { quiet };
            let least = if marked {
                Duration::ZERO
            } else {
                DRAW_LIVE_LEAST
            };
            if still < quiet && since < wait || since < least {
                continue;
            }
            if looked
                .as_ref()
                .is_none_or(|(at, _)| *at != self.last_output)
            {
                let now = self.spare.as_mut().and_then(|spare| read_tall(spare).ok());
                looked = now.map(|now| (self.last_output, now));
            }
            let Some((_, now)) = &looked else {
                continue;
            };
            // With fewer rows than before, the last ones can still be missing.
            let need = need.min(usize::from(size.1));
            let quiet = if hurry { DRAW_QUIET } else { DRAW_STEPS_QUIET };
            let whole = marked || still >= quiet || since >= DRAW_UNMARKED_WAIT;
            if now.filled >= need
                || now.filled * 2 >= need && whole
                || started.elapsed() > Duration::from_millis(DRAW_MIN_FILL_MS)
            {
                self.answered = true;
                return looked.map(|(_, now)| now);
            }
        }
        // It did not finish. The devices keep the picture that they have then.
        self.owes = true;
        if self.begun
            && !self.live.drawing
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

    /// Turns the wheel of the program, waits, and reads its tall screen.
    fn turn_wheel(
        &mut self,
        up: bool,
        notches: usize,
        (cols, rows): (u16, u16),
        ctx: &mut TurnContext<'_>,
    ) -> Option<TallDrawing> {
        let button = if up { 64 } else { 65 };
        let (col, row) = ((cols / 2).max(1), (rows / 2).max(1));
        let turn = format!("\x1b[<{button};{col};{row}M");
        if !self.send_wheel(turn.repeat(notches).into_bytes(), ctx.input) {
            return None;
        }
        self.turned = true;
        self.stats.notches += notches;
        let at = Instant::now();
        self.last_output = at;
        // A program at work never rests.
        let most = if self.busy {
            WHEEL_BUSY_MS
        } else {
            WHEEL_MAX_WAIT_MS
        };
        while !self.disconnected
            && at.elapsed() < Duration::from_millis(most)
            && (at.elapsed() < Duration::from_millis(WHEEL_MIN_WAIT_MS)
                || self.last_output.elapsed() < Duration::from_millis(WHEEL_QUIET_MS)
                || self.turn_sync_open)
        {
            self.poll_queue(Duration::from_millis(2), ctx);
        }
        read_tall(self.spare.as_mut()?).ok()
    }

    fn takes_the_wheel(&self) -> bool {
        self.fills_the_screen() && !self.hands_off && matches!(self.raw.wheel(), Ok(Wheel::Mouse))
    }

    /// Turns the wheel down until the program stays where it is.
    fn go_to_end(
        &mut self,
        size: (u16, u16),
        seen: TallDrawing,
        ctx: &mut TurnContext<'_>,
    ) -> TallDrawing {
        let mut end = seen;
        // While it works, it moves by itself.
        for _ in 0..if self.busy { 1 } else { 4 } {
            if self.is_hurry() {
                break;
            }
            let Some(now) = self.turn_wheel(false, WHEEL_ALL, size, ctx) else {
                break;
            };
            let moved = top(&now) != top(&end);
            end = now;
            if !moved {
                self.turn_input.lock().unwrap().went_up = false;
                break;
            }
        }
        end
    }

    /// Grok shows only the last message on a tall screen, and leaves the rest
    /// empty. Each notch of the wheel brings back one row of what came before.
    /// The main screen changes a little then, so this waits for someone who goes
    /// up.
    fn hidden(
        &mut self,
        size: (u16, u16),
        seen: &TallDrawing,
        ctx: &mut TurnContext<'_>,
    ) -> Option<TallDrawing> {
        let (end, room) = (top(seen), gap(seen));
        let (mut best, mut up) = (None, 0);
        if self.is_hurry() {
            return None;
        }
        // The first notch tells whether there is something.
        for notches in [1, room - 1] {
            if self.is_hurry() {
                break;
            }
            let Some(now) = self.turn_wheel(true, notches, size, ctx) else {
                break;
            };
            up += notches;
            let moved = top(&now) != best.as_ref().map_or_else(|| end.clone(), top);
            if notches == 1 {
                self.hides = Some(moved || self.hides == Some(true));
            }
            if !moved {
                break;
            }
            best = Some(now);
        }
        // It takes as many notches down, also when nothing moved. Grok would
        // not follow its own end otherwise.
        for _ in 0..3 {
            let now = self.turn_wheel(false, up, size, ctx);
            if now.is_none_or(|now| top(&now) == end) {
                break;
            }
        }
        best
    }

    fn most(&self) -> Duration {
        if self.draws() { DRAW_MAX } else { DRAW_PLAIN }
    }

    /// Lets the program draw all that it can on a tall screen for this size.
    /// `shown` is what it showed at the same width before. The wheel never
    /// moves a program that has a place of its own. Tells also whether it moved,
    /// and whether there may be more. `reads` says that someone goes up.
    fn draw_tall(
        &mut self,
        size: (u16, u16),
        shown: Option<&Frame>,
        reads: bool,
        ctx: &mut TurnContext<'_>,
    ) -> Option<(TallDrawing, bool, bool)> {
        let (cols, rows) = size;
        let high = (cols, tall_rows(cols, rows));
        // It has at least the rows that everyone sees on the main screen.
        let now = ctx.live.0.as_ref();
        let now = now.map_or(0, |now| filled_rows(&now.frame));
        let need = self.last_tall_filled.get(&size).filter(|_| !self.clears);
        let need = need.copied().unwrap_or(now);
        let mut tall = self.draw_in(high, need, self.most(), ctx)?;
        self.last_tall_filled.insert(size, tall.filled);
        if !self.takes_the_wheel() {
            return Some((tall, false, false));
        }
        let main = shown.is_some();
        let stands = shown.map_or(Stands::End(0), |shown| stands(&tall, shown));
        let moved = stands != Stands::Alone && self.turn_input.lock().unwrap().went_up;
        if moved {
            tall = self.go_to_end(high, tall, ctx);
        }
        // There is room, but the first rows are not the ones from before.
        let known = self.begins.get(&size);
        let others = known.is_none_or(|known| !mostly(known, &top(&tall)));
        let others = others && gap(&tall) >= GAP;
        let known = self.drawings.get(&self.main_size);
        let known = known.is_some_and(|main| main.more) || self.hides == Some(true);
        let ends = moved || stands.above().is_some();
        let mut more = others && if main { ends } else { known };
        if more && (reads || self.hides.is_none()) {
            let all = self.hidden(high, &tall, ctx);
            // It has to end as before.
            let ends = |all: &TallDrawing| {
                moved || shown.is_none_or(|shown| self::stands(all, shown).above().is_some())
            };
            tall = all.filter(ends).unwrap_or(tall);
            more = false;
        }
        if !more {
            self.begins.insert(size, top(&tall));
        }
        Some((tall, moved, more))
    }

    /// Lets the program draw for one size, and keeps that. `whole` also takes
    /// the picture for the device itself. None if the program did not answer,
    /// and false if there was no time for all of it.
    fn draw_for(
        &mut self,
        size: (u16, u16),
        whole: bool,
        ctx: &mut TurnContext<'_>,
    ) -> Option<bool> {
        let now = ctx.live.0.as_ref();
        let Some((shown, view)) = now.map(|now| (Arc::clone(&now.frame), now.view.clone())) else {
            return Some(false);
        };
        let main = size == self.main_size;
        // What goes on below the picture there does so on every other size.
        let known = self.drawings.get(&self.main_size);
        let place = !main && known.is_some_and(|main| main.above.is_none());
        let ends = known.is_some_and(|main| main.above.is_some());
        let (mut tall, moved, more) = if place {
            (TallDrawing::default(), false, false)
        } else {
            self.draw_tall(size, main.then_some(&*shown), !whole, ctx)?
        };
        if self.is_hurry() || self.disconnected {
            return Some(false);
        }
        let height = usize::from(size.1);
        let (live_frame, live_view) = if main {
            (shown, view)
        } else if whole {
            self.draw_in(size, 0, self.most(), ctx)?;
            // The end of the tall drawing is known. Half a picture differs from it.
            let began = Instant::now();
            while ends && began.elapsed() < DRAW_STEPS_QUIET && !self.is_hurry() {
                let now = self.spare.as_mut().and_then(|spare| spare.frame().ok());
                if now.is_some_and(|now| shows_end(&tall, &now)) {
                    break;
                }
                self.poll_queue(Duration::from_millis(5), ctx);
            }
            let Some((frame, view)) = self.spare.as_mut().and_then(|s| s.screen().ok()) else {
                return Some(false);
            };
            (Arc::new(frame), view)
        } else {
            // It waits until the program rests, and nobody sees it before.
            let (rows, background, cursor) = (Vec::new(), tall.background, None);
            let none = Frame {
                rows,
                background,
                cursor,
            };
            (Arc::new(none), view)
        };
        // Someone went up on the picture that everyone had until now.
        let shows = (main || whole) && !moved;
        // Someone goes up from the picture that they have now.
        let has = self.drawings.get(&size).filter(|own| is_new(own, ctx));
        let has = has.map(|own| Arc::clone(&own.live_frame));
        let shown = shows.then_some(&live_frame).or(has.as_ref());
        close_gap(&mut tall, height, shown.map(|shown| &**shown));
        let mut above = Some(tall.rows.len().saturating_sub(height));
        if place {
            above = None;
        } else if self.fills_the_screen() && shows {
            above = Stands::of(&all_words(&tall.rows), &all_words(&live_frame.rows)).above();
        }
        if main {
            let before = self.drawings.get(&size).filter(|own| own.above == Some(0));
            let changes = before.is_some_and(|before| !begins_as(ctx, &before.live_frame));
            self.always_fits = above == Some(0) && (self.always_fits || changes);
        }
        *ctx.next_rev = ctx.next_rev.wrapping_add(1);
        let (id, made, tall) = (*ctx.next_rev, Some(Instant::now()), Arc::new(tall));
        if let Some(own) = self.drawings.get_mut(&size).filter(|_| !whole && !main) {
            (own.id, own.tall, own.above, own.made) = (id, tall, above, made);
            (own.more, own.tall_revision) = (more, *ctx.revision);
        } else {
            let mut new = DeviceDrawing {
                size,
                id,
                revision: id,
                // Nothing is ever as new as this.
                main_revision: if main || whole {
                    *ctx.revision
                } else {
                    u64::MAX
                },
                tall_revision: *ctx.revision,
                live_frame,
                live_view,
                tall,
                above,
                more,
                made,
            };
            if !main && whole && ends && above.is_none() {
                // Grok and Agy can stay at the first row when a tall screen gets
                // small. The PC shows the end, so the device does too.
                new.above = Some(new.tall.rows.len().saturating_sub(height));
                let end = new.page(None, 0);
                if let (Some(frame), Some(view)) = (end.frame, end.view) {
                    new.live_frame = Arc::new(frame);
                    new.live_view.marks = view.marks;
                }
            }
            self.drawings.insert(size, new);
        }
        self.answer_late(false, ctx);
        Some(true)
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
        let most = self.most();
        let target = self.main_size;
        let mut new = self.draw_in(target, need, DRAW_PLAIN, ctx);
        if new.is_none() && self.missed && target.1 > 1 && !self.disconnected {
            // A program that drew for others must draw here too. When it was
            // busy, it noticed no change, and it can miss a size. Show it one.
            let _ = self.draw_in((target.0, target.1 - 1), 0, most, ctx);
            new = self.draw_in(target, need, most, ctx);
        }

        if new.is_some() {
            self.keep_its_end(old.as_ref(), ctx);
        }

        self.to = To::Main;

        if let Some((cols, rows)) = self.pending_main_resize.take() {
            let _ = self.resize_main(cols, rows, ctx, true);
            self.repair = self.missed;
            return;
        }

        if new.is_none() {
            if self.missed && self.draws() {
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
        if old.as_ref().is_some_and(|old| looks_same(old, &now_frame)) {
            let _ = ctx.main.take_settings(&self.raw);
            ctx.main.write(&tail);
            return;
        }

        if old.as_ref().is_some_and(|old| scrolled(old, &now_frame)) {
            self.displaced += 1;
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

    /// Grok and Agy can stay at the first row when a tall screen gets small.
    /// Everyone would be thrown there. `before` was on the main screen.
    fn keep_its_end(&mut self, before: Option<&Frame>, ctx: &mut TurnContext<'_>) {
        let size = self.main_size;
        let main = self.drawings.get(&size);
        let Some(main) = main.filter(|main| main.above.is_some()) else {
            return;
        };
        let Some(now) = self.spare.as_mut().and_then(|spare| spare.frame().ok()) else {
            return;
        };
        let there = if is_new(main, ctx) {
            stands(&main.tall, &now).above().is_some()
        } else {
            before.is_none_or(|before| goes_on(before, &now))
        };
        if !there
            && self.takes_the_wheel()
            && let Some(seen) = self.spare.as_mut().and_then(|s| read_tall(s).ok())
        {
            self.go_to_end(size, seen, ctx);
        }
    }

    /// The program is not at its end any more, although the wheel turned as
    /// often down as up. Then it means something else to it.
    fn check_the_wheel(&mut self, ctx: &mut TurnContext<'_>) {
        let main = self.drawings.get(&self.main_size);
        let main = main.filter(|main| main.above.is_some() && main.made >= Some(self.began));
        if let Some(main) = main.filter(|_| self.turned)
            && let Some(now) = main_picture(ctx.main)
        {
            self.hands_off |= stands(&main.tall, &now).above().is_none();
        }
    }

    /// The program ignored a size. It gets another chance, later each time.
    fn wait_longer(&mut self) {
        self.ignored = (self.ignored + 1).min(6);
        self.not_before = Some(Instant::now() + Duration::from_secs(2) * self.ignored);
    }

    /// The main screen shows the same as after the last turn, so all drawings
    /// are right again. Who saw a copy meanwhile hears of it.
    fn still_right(&mut self, ctx: &mut TurnContext<'_>) {
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        for own in self.drawings.values_mut() {
            if !is_new(own, ctx) {
                *ctx.next_rev = ctx.next_rev.wrapping_add(1);
                own.revision = *ctx.next_rev;
                self.view_changed = true;
            }
            (own.main_revision, own.tall_revision) = (*ctx.revision, *ctx.revision);
        }
        self.live.behind = None;
        self.tell_view(ctx);
    }

    /// The program drew nothing for a size.
    fn no_answer(&mut self) {
        if self.answered || self.draws() && self.ignored < NEVER {
            self.wait_longer();
        } else {
            self.mute = Some(self.current_state());
            self.stats.muted = true;
        }
    }

    /// Every size has a drawing.
    fn has_all(&self) -> bool {
        let sizes = self.sizes();
        sizes.iter().all(|size| self.drawings.contains_key(size))
    }

    /// Lets the program draw for the others, once it rests and nobody types. If
    /// someone begins to read, it draws at once, but only for them.
    pub(super) fn maybe_run_turn(&mut self, ctx: &mut TurnContext<'_>) {
        self.answer_late(false, ctx);
        if ctx.gate.holding() {
            return;
        }
        self.check_the_program();
        let now = Instant::now();
        let rests = now.saturating_duration_since(self.last_output) >= self.timings.silent
            && self.not_before.is_none_or(|wait| now >= wait)
            && self.calm_at().is_none_or(|calm| now >= calm);
        let due = rests && (self.repair || self.needs_turn(*ctx.revision));
        // Someone who sees nothing yet needs the live picture first. The rows
        // further up take the program much longer.
        let mut others = self.other_sizes.iter();
        if others.any(|size| self.is_first(*size).is_some())
            && self.live_at(*ctx.revision).is_some_and(|at| now >= at)
        {
            self.draw_live(ctx);
            return;
        }
        let sizes = self.late.iter().map(|ask| ask.want.size);
        let mut asked: Vec<_> = sizes.map(|size| size.unwrap_or(self.main_size)).collect();
        if asked.is_empty() {
            if !due {
                if self.live_at(*ctx.revision).is_some_and(|at| now >= at) {
                    self.draw_live(ctx);
                }
                return;
            }
            // A live picture can be from a moment in between.
            let whole = |own: &DeviceDrawing| own.main_revision == own.tall_revision;
            if !self.repair
                && self.has_all()
                && (self.drawings.values()).all(|own| whole(own) || is_new(own, ctx))
                && let Some(picture) = main_picture(ctx.main)
                && (self.seen.as_ref()).is_some_and(|seen| looks_same(seen, &picture))
            {
                self.still_right(ctx);
                return;
            }
        }
        let untyped = if due {
            self.timings.untyped
        } else {
            self.timings.untyped.min(READER_UNTYPED)
        };
        let begun = (self.turn_input.lock().unwrap()).try_begin_turn(now, untyped);
        if begun.is_err() {
            self.answer_late(true, ctx);
            return;
        }

        self.log.clear();
        self.missed = self.repair;
        self.busy = !due;
        self.turned = false;
        let caused = self.last_turn.is_some() && !self.goes_on && !self.has_reason();
        self.began = now;
        if self.repair {
            self.back(ctx);
            if self.repair {
                self.wait_longer();
            }
            self.answer_late(true, ctx);
        } else if due {
            self.run_turn(caused, ctx);
        } else {
            asked.sort_unstable();
            asked.dedup();
            self.draw_for_readers(asked, ctx);
        }
    }

    /// The main size again, unless the program has it.
    fn end_turn(&mut self, ctx: &mut TurnContext<'_>) {
        if self.pty_size != self.main_size || self.to != To::Main {
            self.back(ctx);
        } else {
            self.turn_input.lock().unwrap().finish_turn(ctx.input);
        }
        if self.keeps_its_size() {
            self.drawings.clear();
        }
        self.live.ended = Instant::now();
    }

    /// The program is at work. It draws only the rows further up, and only for
    /// these sizes. The next step of its spinner would make a live picture old.
    fn draw_for_readers(&mut self, sizes: Vec<(u16, u16)>, ctx: &mut TurnContext<'_>) {
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        self.stats.read += 1;
        for size in sizes {
            if self.is_hurry() || self.disconnected {
                break;
            }
            if self.draw_for(size, false, ctx).is_none() {
                if !self.is_hurry() {
                    self.no_answer();
                }
                break;
            }
        }
        self.end_turn(ctx);
        self.check_the_wheel(ctx);
        self.live.wrote(Instant::now());
        self.seen = None;
        self.view_changed = true;
        self.tell_view(ctx);
        self.answer_late(false, ctx);
    }

    /// One turn over every size that someone looks with.
    /// `caused` says that only the last one made it necessary.
    fn run_turn(&mut self, caused: bool, ctx: &mut TurnContext<'_>) {
        // Snapshot current live frame on `main` before switching away so readers
        // see a consistent picture throughout the turn.
        let _ = ctx.live.current(ctx.main, *ctx.revision);
        let start_revision = *ctx.revision;
        let state = self.current_state();
        (self.new_size, self.goes_on) = (false, false);
        let (mut answered, mut all) = (true, true);
        for size in self.sizes() {
            if self.is_hurry() || self.disconnected {
                all = false;
                break;
            }
            match self.draw_for(size, true, ctx) {
                Some(done) => all &= done,
                None if self.is_hurry() => all = false,
                None => {
                    self.no_answer();
                    answered = false;
                    break;
                }
            }
        }
        if answered && self.mute != Some(state) {
            self.stats.muted = false;
        }
        self.stats.rounds += 1;
        self.end_turn(ctx);
        if answered {
            self.ignored = 0;
            self.not_before = None;
        }
        self.last_turn = Some(Instant::now());
        self.check_the_wheel(ctx);
        // After three that caused each other, it rests longer and longer.
        self.restless = if caused && all {
            (self.restless + 1).min(8)
        } else {
            0
        };
        let after = main_picture(ctx.main);
        // Only a complete turn makes the next one needless.
        self.seen = after.filter(|_| answered && all && !self.repair);
        for own in self.drawings.values_mut() {
            for revision in [&mut own.main_revision, &mut own.tall_revision] {
                if *revision == start_revision {
                    *revision = *ctx.revision;
                }
            }
        }
        if all && answered {
            self.live.behind = None;
        }
        if std::mem::take(&mut self.unsure) {
            // Some of these drawings are only half of the picture.
            for own in self.drawings.values_mut() {
                (own.main_revision, own.tall_revision) = (u64::MAX, u64::MAX);
            }
            (self.seen, self.new_size) = (None, true);
        }
        self.view_changed = true;
        self.tell_view(ctx);
        self.answer_late(false, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use anyhow::Context as _;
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
        assert_eq!(tall_rows(190, 45), 1650);
        assert_eq!(tall_rows(400, 100), 1000);
        assert_eq!(tall_rows(500, 900), 900);
        for (c, r) in [(46, 28), (105, 30), (190, 45), (500, 900)] {
            let tr = tall_rows(c, r);
            assert!(tr <= MAX_SPARE_ROWS);
            assert!(u32::from(c) * u32::from(tr) <= SPARE_CELLS || tr == r);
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
        close_gap(&mut tall, 6, None);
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
    for i in range(max(1, 63 - r), 61):
        out.append(f"LINE {i:03d}\r\n")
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
        settles(&process, &[(105, 30), (46, 28)])?;
        let mac = process
            .device_drawing((105, 30))?
            .expect("mac drawing captured");
        let phone = process
            .device_drawing((46, 28))?
            .expect("phone drawing captured");
        assert_eq!(mac.live_frame.rows.len(), 30);
        assert!(plain_rows(&mac.live_frame)[0].contains("HDR 105x30"));
        let mac_tall = plain_tall(&mac.tall).join("\n");
        assert!(mac_tall.contains("HDR 105x1650"), "{mac_tall}");
        assert!(mac_tall.contains("LINE 001"), "{mac_tall}");
        assert_eq!(phone.live_frame.rows.len(), 28);
        assert!(plain_rows(&phone.live_frame)[0].contains("HDR 46x28"));
        let phone_tall = plain_tall(&phone.tall).join("\n");
        assert!(phone_tall.contains("HDR 46x1650"), "{phone_tall}");
        assert!(phone_tall.contains("LINE 001"), "{phone_tall}");

        // Main screen was never touched and stays 190x45.
        let stats = process.turn_stats()?;
        assert!(stats.rounds >= 1);
        assert_eq!(stats.main_touched, 0, "main touched: {stats:?}");
        assert!(frame_text(&process).contains("HDR 190x45"));
        let _ = process.stop();
        Ok(())
    }

    /// Waits until the program drew for all of these sizes, and rests.
    #[cfg(unix)]
    fn settles(process: &crate::process::Process, sizes: &[(u16, u16)]) -> Result<()> {
        let start = Instant::now();
        loop {
            let mut done = !process.turn_stats()?.switching;
            for size in sizes {
                let own = process.device_drawing(*size)?;
                let whole = |own: DeviceDrawing| {
                    own.main_revision != u64::MAX && own.tall_revision != u64::MAX
                };
                done &= own.is_some_and(whole);
            }
            if done {
                return Ok(());
            }
            let waits = start.elapsed();
            anyhow::ensure!(waits < Duration::from_secs(10), "no drawing for {sizes:?}");
            thread::sleep(Duration::from_millis(15));
        }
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
        assert!(stats.live <= 6, "{stats:?}");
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
            .replace("HDR {c}x{r}", "HDR")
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
        while !frame_text(&process).contains("HDR") {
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
        settles(&process, &[(46, 28)])?;
        let after = view(None)?;
        assert!(after.pastes, "a paste on the PC");
        let phone = process.device_drawing((46, 28))?.expect("a drawing");
        assert!(phone.live_view.pastes, "a paste on the phone");
        // All of it fits on the PC, so the program still has the wheel there.
        let start = Instant::now();
        while view(None)?.wheel != before.wheel {
            let waits = start.elapsed();
            assert!(
                waits < Duration::from_secs(5),
                "who has the wheel on the PC"
            );
            thread::sleep(Duration::from_millis(15));
        }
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

    /// An agent that fills the screen. It writes as Claude Code does: a small
    /// change begins at the first row, and only another size clears the screen.
    /// `W` starts and stops its work.
    #[cfg(unix)]
    const AGENT: &str = r#"
import fcntl, os, select, struct, sys, termios, time, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
marks, misses, slow, stays, every, hides, titled = False, 0, 0, False, 5, 0, False
tall = 0
harm, mark, twice, rest, echoes = False, 0, False, None, False
OPTIONS
lines = [f"LINE {n:04d}" for n in range(1, count + 1)]
up, first, spin, works, since, next_step = 0, 0, 0, False, None, 0
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8))
    return c, r
def say(words):
    words = words.encode()
    while words:
        words = words[os.write(1, words):]
def rows():
    global first
    room = at[1] - 3
    first = max(0, len(lines) - up - room)
    if harm:
        # Each notch goes one line up, whichever way it turned.
        first = max(0, first - mark)
    if hides and room > len(lines) - hides:
        # As Grok: only the last lines, until the wheel brings the others.
        first = max(0, hides - up)
    page = lines[first:first + room]
    if titled:
        page = [f"title {len(lines)}"] + page[1:]
    return page + [""] * (room - len(page)) + [f"WORKS {spin}", "> INPUT", "hints"]
def draw():
    global at, up, face, rest
    if stays and size()[1] < at[1]:
        up = max(0, len(lines) - first - size()[1] + 3)
    at = size()
    if at[1] > 300:
        # As the real ones: so many rows take it a while.
        time.sleep(tall)
    face = rows()
    if twice:
        # As Agy: the first rows at once, and the others a little later.
        face = [row if y < 20 else "" for y, row in enumerate(face)]
        rest = time.time() + 0.05
    if echoes:
        rest = time.time() + 0.06
    words = "\x1b[2J\x1b[H" + "\r\n".join(face)
    say(f"\x1b[?2026h{words}\x1b[?2026l" if marks else words)
def change():
    global face
    new = rows()
    news = [(y, row) for y, row in enumerate(new) if face[y] != row]
    face = new
    say("\x1b[H" + "".join(f"\x1b[{y + 1};1H{row}\x1b[K" for y, row in news))
def step():
    global spin, next_step
    next_step = time.time() + 0.02
    spin += 1
    if spin % every == 0:
        lines.append(f"LINE {len(lines) + 1:04d}")
    change()
at = known = size()
say("\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?2004h")
draw()
while True:
    if rest and (time.time() >= rest or size() != known):
        rest = None
        spin += echoes
        change()
    if size() != known:
        known = size()
        if misses > 0:
            misses -= 1
        else:
            since = time.time()
            if works:
                step()
    if since is not None and time.time() - since >= slow:
        since = None
        draw()
    if works and since is None and time.time() >= next_step:
        step()
    if select.select([fd], [], [], 0.003)[0]:
        data = os.read(fd, 65536)
        if not data:
            break
        if b"W" in data:
            works = not works
        if b"X" in data:
            misses += 1
        turned = data.count(b"\x1b[<64;") - data.count(b"\x1b[<65;")
        mark += data.count(b"\x1b[<6") if harm else 0
        if turned:
            most = hides or max(0, len(lines) - at[1] + 3)
            up = min(max(0, up + (1 if hides else 3) * turned), most)
            change()
        if b"T" in data:
            lines[-1] = "LINE 9999"
            change()
        if b"N" in data:
            lines.append(f"LINE {len(lines) + 1:04d}")
            change()
"#;

    /// Starts it on a PC, and waits for the first screen.
    #[cfg(unix)]
    fn agent(count: usize, options: &str) -> Result<crate::process::Process> {
        let script = AGENT.replace("OPTIONS", &format!("count = {count}\n{options}"));
        let timings = TurnTimings {
            silent: Duration::from_millis(200),
            untyped: Duration::from_millis(80),
        };
        let process = spawn_python(&script, timings)?;
        process.resize(190, 45)?;
        let start = Instant::now();
        // The size came before or after its first look.
        loop {
            let want = Want::default();
            let mut screen = process.screen_read().unwrap().show(want, true)?;
            let rows = plain_rows(&screen.picture()?.context("a picture")?);
            if rows.get(43).is_some_and(|row| row == "> INPUT") {
                break;
            }
            let waits = start.elapsed();
            anyhow::ensure!(waits < Duration::from_secs(5), "no first screen");
            thread::sleep(Duration::from_millis(15));
        }
        Ok(process)
    }

    #[cfg(unix)]
    fn numbers(frame: &Frame) -> Vec<u32> {
        let number = |row: String| row.strip_prefix("LINE ")?.parse().ok();
        plain_rows(frame).into_iter().filter_map(number).collect()
    }

    /// The numbers of the lines on this picture from top to bottom, and what
    /// it says about the ones above.
    #[cfg(unix)]
    fn look(
        process: &crate::process::Process,
        size: Option<(u16, u16)>,
        back: u32,
        drawing: Option<u64>,
    ) -> Result<(Screen, Vec<u32>)> {
        let want = Want {
            back,
            size,
            drawing,
            ..Want::default()
        };
        let mut screen = process.screen_read().unwrap().show(want, true)?;
        let frame = screen.picture()?.context("a picture")?;
        Ok((screen, numbers(&frame)))
    }

    /// How wide the live picture is on this device, and its lines.
    #[cfg(unix)]
    fn live(
        process: &crate::process::Process,
        size: Option<(u16, u16)>,
    ) -> Result<(usize, Vec<u32>)> {
        let want = Want {
            size,
            ..Want::default()
        };
        let mut screen = process.screen_read().unwrap().show(want, true)?;
        let frame = screen.picture()?.context("a picture")?;
        Ok((frame.rows[0].len(), numbers(&frame)))
    }

    /// No line is missing, and none comes twice.
    #[cfg(unix)]
    fn in_order(lines: &[u32]) -> bool {
        lines.windows(2).all(|two| two[0] + 1 == two[1])
    }

    #[cfg(unix)]
    fn has_library() -> bool {
        std::env::var_os("TOGLE_GHOSTTY_VT").is_some()
    }

    #[cfg(unix)]
    #[test]
    fn the_pc_reads_further_up_alone_while_a_phone_looks_too() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(400, "")?;
        let (alone, _) = look(&process, None, 0, None)?;
        assert_eq!(alone.view.as_ref().unwrap().wheel, Wheel::Mouse);
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        for (size, rows) in [(None, 45), (Some((46, 28)), 28)] {
            let (end, lines) = look(&process, size, 0, None)?;
            let view = end.view.unwrap();
            assert_eq!((view.wheel, lines.last()), (Wheel::History, Some(&400)));
            // A click finds its place only on the picture of the program.
            assert_eq!(view.clicks, size.is_none().then_some(Wheel::Mouse));
            assert_eq!(end.kept, Some(400 + 3 - rows));
            let (page, lines) = look(&process, size, 100, view.drawing)?;
            assert_eq!(page.history_rows, 100);
            assert_eq!(lines.last(), Some(&303), "{size:?}");
            assert!(in_order(&lines) && lines.len() == rows as usize);
            let (page, lines) = look(&process, size, 9999, view.drawing)?;
            assert_eq!(
                (page.history_rows, lines[0]),
                (page.kept.unwrap() as u32, 1)
            );
        }
        // Someone alone scrolls in the program, as in any terminal.
        process.set_other_sizes(Vec::new());
        let (alone, _) = look(&process, None, 0, None)?;
        assert_eq!(alone.view.unwrap().wheel, Wheel::Mouse);
        assert_eq!(alone.kept, Some(0));
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn two_devices_of_the_same_size_read_alone_too() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(400, "")?;
        process.set_other_sizes(vec![(190, 45)]);
        settles(&process, &[(190, 45)])?;
        for size in [None, Some((190, 45))] {
            let (end, _) = look(&process, size, 0, None)?;
            let view = end.view.unwrap();
            assert_eq!(view.wheel, Wheel::History);
            let (_, lines) = look(&process, size, 100, view.drawing)?;
            assert_eq!(lines.last(), Some(&303), "{size:?}");
        }
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_page_stands_still_while_the_agent_works() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(400, "slow = 0.05")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        process.send(b"W".to_vec())?;
        thread::sleep(Duration::from_millis(600));
        for size in [None, Some((46, 28))] {
            let (end, now) = look(&process, size, 0, None)?;
            // It went on since the last drawing. Whoever goes up gets a new one.
            assert_eq!(end.view.unwrap().drawing, Some(NEW_DRAWING));
            let (page, first) = look(&process, size, 10, Some(NEW_DRAWING))?;
            let view = page.view.unwrap();
            assert!(togle_session::stands_still(view.drawing) && view.drawing != Some(NEW_DRAWING));
            assert_eq!(page.history_rows, 10);
            let rows = size.map_or(45, |(_, rows): (u16, u16)| rows.into());
            assert!(
                in_order(&first) && first.len() == rows,
                "{size:?}: {first:?}"
            );
            // Ten rows up from what everyone sees now, and not from before.
            let last = first.last().unwrap() + 7;
            assert!(
                (now.last().unwrap()..=&(last + 1)).contains(&&last),
                "{now:?} {first:?}"
            );
            thread::sleep(Duration::from_millis(1200));
            // Someone else goes up later, and reads in a later one.
            let (_, other) = look(&process, size, 10, Some(NEW_DRAWING))?;
            assert!(other.last() > first.last(), "{first:?} {other:?}");
            let (_, later) = look(&process, size, 10, view.drawing)?;
            assert_eq!(later, first, "{size:?}");
            let (_, further) = look(&process, size, 13, view.drawing)?;
            assert_eq!(further[0], first[0] - 3);
            // The main screen went on, with every line at its place.
            let (_, main) = look(&process, None, 0, None)?;
            assert!(main.last() > now.last() && in_order(&main), "{main:?}");
        }
        let _ = process.stop();
        Ok(())
    }

    /// Its lines fill the tall screen too, so a small change with a new line has
    /// all rows. It sends one more for the old size before it draws for the new
    /// one.
    #[cfg(unix)]
    #[test]
    fn nobody_sees_half_a_picture_while_someone_reads_and_the_agent_works() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(1700, "slow, every = 0.06, 1")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        process.send(b"W".to_vec())?;
        thread::sleep(Duration::from_millis(300));
        let phone = Some((46, 28));
        let reader = process.screen_read().unwrap();
        let want = Want {
            back: 10,
            size: phone,
            drawing: Some(NEW_DRAWING),
            ..Want::default()
        };
        // Someone on the phone goes up again and again.
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ends = Arc::clone(&done);
        let reads = thread::spawn(move || -> Result<()> {
            for _ in 0..4 {
                reader.show(want, true)?;
                thread::sleep(NEW_FOR * 2);
            }
            ends.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        });
        let mut pictures = 0;
        while !done.load(std::sync::atomic::Ordering::Relaxed) {
            for size in [None, phone] {
                let want = Want {
                    size,
                    ..Want::default()
                };
                let mut screen = process.screen_read().unwrap().show(want, true)?;
                let frame = screen.picture()?.context("a picture")?;
                let rows = plain_rows(&frame);
                let text = rows.join("\n");
                assert!(rows.contains(&"> INPUT".to_owned()), "{size:?}\n{text}");
                let lines = rows.iter().filter_map(|row| row.strip_prefix("LINE "));
                let lines: Vec<u32> = lines.map(|line| line.parse().unwrap()).collect();
                // The phone has a picture of its own all the time.
                let (cols, count) = size.map_or((190, 42), |size| (usize::from(size.0), 25));
                assert_eq!((frame.rows[0].len(), lines.len()), (cols, count), "{text}");
                assert!(in_order(&lines), "{size:?}\n{text}");
                pictures += 1;
            }
        }
        reads.join().unwrap()?;
        let stats = process.turn_stats()?;
        assert!(stats.read >= 3 && stats.live >= 3, "{stats:?}");
        assert!(pictures > 100, "{pictures}");
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_that_marks_nothing_and_misses_a_size_is_asked_again() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "misses = 1")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28)])?;
        let (end, lines) = look(&process, Some((46, 28)), 0, None)?;
        assert_eq!((end.kept, lines.len()), (Some(75), 25));
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn whoever_went_up_alone_is_back_at_the_end_once_others_look() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(400, "")?;
        process.send(b"\x1b[<64;9;9M".repeat(60))?;
        let start = Instant::now();
        while look(&process, None, 0, None)?.1.last() != Some(&220) {
            assert!(start.elapsed() < Duration::from_secs(5), "never went up");
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        for size in [None, Some((46, 28))] {
            let (_, lines) = look(&process, size, 0, None)?;
            assert_eq!(lines.last(), Some(&400), "{size:?}");
        }
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn an_agent_that_draws_in_two_steps_gets_the_time_for_both() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(400, "marks, twice = True, True")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        for (size, rows) in [(None, 42), (Some((46, 28)), 25)] {
            let (end, lines) = look(&process, size, 0, None)?;
            assert_eq!((lines.len(), lines.last()), (rows, Some(&400)), "{size:?}");
            let drawing = end.view.unwrap().drawing;
            let (_, lines) = look(&process, size, 9999, drawing)?;
            assert!(lines[0] == 1 && in_order(&lines), "{size:?} {lines:?}");
        }
        let _ = process.stop();
        Ok(())
    }

    /// An agent often rests for a moment between two steps. The phone has its
    /// own picture again soon after each of them.
    #[cfg(unix)]
    #[test]
    fn an_agent_with_many_short_rests_does_not_wait_longer_each_time() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        let phone = Some((46, 28));
        for step in 101..108 {
            // Later than any answer to the last turn.
            thread::sleep(ANSWERS + Duration::from_millis(100));
            process.send(b"N".to_vec())?;
            let start = Instant::now();
            loop {
                let (mut own, lines) = look(&process, phone, 0, None)?;
                let still = own.view.take().unwrap().drawing != Some(NEW_DRAWING);
                if still && lines.last() == Some(&step) {
                    break;
                }
                let waits = start.elapsed();
                assert!(waits < Duration::from_secs(4), "a copy of the PC at {step}");
                thread::sleep(Duration::from_millis(15));
            }
        }
        let _ = process.stop();
        Ok(())
    }

    /// Each notch means something else to this program, whichever way it goes.
    #[cfg(unix)]
    #[test]
    fn the_wheel_never_turns_again_where_it_does_harm() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(400, "harm = True")?;
        process.send(b"\x1b[<64;9;9M".to_vec())?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        let (_, lines) = look(&process, None, 0, None)?;
        assert_ne!(lines.last(), Some(&400));
        let notches = process.turn_stats()?.notches;
        assert!(notches > 0);
        let rounds = process.turn_stats()?.rounds;
        // It goes up once more, and works for a moment.
        process.send(b"\x1b[<64;9;9MW".to_vec())?;
        thread::sleep(Duration::from_millis(100));
        process.send(b"W".to_vec())?;
        let start = Instant::now();
        while process.turn_stats()?.rounds == rounds {
            assert!(start.elapsed() < Duration::from_secs(5), "no other turn");
            thread::sleep(Duration::from_millis(15));
        }
        settles(&process, &[(46, 28)])?;
        assert_eq!(process.turn_stats()?.notches, notches);
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_stays_at_its_first_row_comes_back_to_its_end() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        // Agy did so once in the lab after a tall screen.
        let mut process = agent(400, "stays = True")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        let (_, lines) = look(&process, None, 0, None)?;
        assert_eq!(lines.last(), Some(&400));
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn lines_that_an_agent_hides_on_a_tall_screen_are_there_too() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        // The last message begins at line 380. Grok shows only that.
        let mut process = agent(400, "hides = 379")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        for size in [None, Some((46, 28))] {
            let (end, lines) = look(&process, size, 0, None)?;
            assert_eq!((lines[0], lines.last()), (380, Some(&400)), "{size:?}");
            let drawing = end.view.unwrap().drawing;
            let (_, lines) = look(&process, size, 9999, drawing)?;
            assert_eq!(lines[0], 1, "{size:?}");
            assert!(in_order(&lines));
            // The PC is where it was.
            let (_, lines) = look(&process, None, 0, None)?;
            assert_eq!(lines.last(), Some(&400));
        }
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_title_that_counts_hides_nothing() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "titled = True")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        let phone = Some((46, 28));
        for last in [100, 101] {
            // Nobody has to wait for a new drawing here.
            let start = Instant::now();
            loop {
                let (end, lines) = look(&process, phone, 0, None)?;
                let still = end.view.unwrap().drawing != Some(NEW_DRAWING);
                if still && lines.last() == Some(&last) && end.kept == Some(last as u64 - 25) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(5), "waits at {last}");
                thread::sleep(Duration::from_millis(15));
            }
            process.send(b"N".to_vec())?;
        }
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_device_is_at_the_end_when_the_pc_is() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        // Grok and Agy stay at the first row when a tall screen gets small.
        for count in [400, 40] {
            let mut process = agent(count, "stays = True")?;
            process.set_other_sizes(vec![(46, 28)]);
            settles(&process, &[(46, 28), (190, 45)])?;
            for size in [Some((46, 28)), None] {
                let (_, lines) = look(&process, size, 0, None)?;
                assert_eq!(lines.last(), Some(&(count as u32)), "{size:?}");
            }
            let _ = process.stop();
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_new_word_is_on_the_phone_before_the_pc_asks_for_it() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        let phone = Some((46, 28));
        let (own, _) = look(&process, phone, 0, None)?;
        // The program rests again after this, and nobody else looks.
        process.send(b"T".to_vec())?;
        thread::sleep(Duration::from_millis(60));
        let want = Want {
            seen: Some(own.revision),
            size: phone,
            ..Want::default()
        };
        let start = Instant::now();
        let now = loop {
            let mut screen = process.screen_read().unwrap().show(want, true)?;
            if let Some(now) = screen.picture()? {
                break now;
            }
            anyhow::ensure!(
                start.elapsed() < Duration::from_secs(1),
                "the phone heard of nothing new"
            );
            thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(now.rows[0].len(), 46);
        assert!(plain_rows(&now).contains(&"LINE 9999".to_owned()));
        let _ = process.stop();
        Ok(())
    }

    /// What each device shows while the agent works: always its own layout, with
    /// every line at its place, and nearly as new as on the PC.
    #[cfg(unix)]
    #[test]
    fn every_device_keeps_its_own_layout_while_the_agent_works() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        for options in ["marks = True", ""] {
            let mut process = agent(100, options)?;
            let sizes = [(190, 45), (105, 30), (46, 28)];
            process.set_other_sizes(sizes[1..].to_vec());
            settles(&process, &sizes)?;
            let before = process.turn_stats()?;
            process.send(b"W".to_vec())?;
            let start = Instant::now();
            let mut seen: BTreeMap<(u16, u16), Vec<u32>> = BTreeMap::new();
            while start.elapsed() < Duration::from_millis(2500) {
                for size in sizes {
                    let own = Some(size).filter(|size| *size != sizes[0]);
                    let (cols, lines) = live(&process, own)?;
                    let rows = usize::from(size.1) - 3;
                    assert_eq!((cols, lines.len()), (usize::from(size.0), rows));
                    assert!(in_order(&lines), "{lines:?}");
                    let last = *lines.last().unwrap();
                    let seen = seen.entry(size).or_default();
                    assert!(seen.last().is_none_or(|before| *before <= last), "{seen:?}");
                    if seen.last() != Some(&last) {
                        seen.push(last);
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            let pc = *seen[&sizes[0]].last().unwrap();
            for size in &sizes[1..] {
                // It writes ten lines a second.
                let own = &seen[size];
                assert!(own.len() >= 4 && own.last().unwrap() + 15 >= pc, "{seen:?}");
            }
            // It only drew live pictures, and had most of the time for itself.
            let now = process.turn_stats()?;
            assert_eq!((now.rounds, now.read), (before.rounds, 0), "{now:?}");
            let turns = now.live - before.live;
            assert!((4..=20).contains(&turns), "{now:?}");
            let _ = process.stop();
        }
        Ok(())
    }

    /// Every turn changes its picture, so every turn asks for another one.
    #[cfg(unix)]
    #[test]
    fn an_agent_that_changes_after_every_turn_gets_fewer_and_fewer() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "marks = True; echoes = True")?;
        process.set_other_sizes(vec![(46, 28)]);
        thread::sleep(Duration::from_secs(4));
        let stats = process.turn_stats()?;
        assert!(stats.live + stats.rounds <= 14, "{stats:?}");
        thread::sleep(Duration::from_secs(4));
        let later = process.turn_stats()?;
        let more = later.live + later.rounds - stats.live - stats.rounds;
        assert!(more <= 5, "{stats:?} {later:?}");
        let _ = process.stop();
        Ok(())
    }

    /// The phone joins while the agent works, and its owner goes up at once.
    #[cfg(unix)]
    #[test]
    fn a_device_that_joins_during_the_work_can_go_up_at_once() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "marks = True")?;
        process.send(b"W".to_vec())?;
        thread::sleep(Duration::from_millis(300));
        let phone = Some((46, 28));
        process.set_other_sizes(vec![(46, 28)]);
        let start = Instant::now();
        while live(&process, phone)?.0 != 46 {
            assert!(start.elapsed() < Duration::from_secs(1), "no picture");
            thread::sleep(Duration::from_millis(5));
        }
        let (now, _) = look(&process, phone, 0, None)?;
        let drawing = now.view.unwrap().drawing;
        assert_eq!(drawing, Some(NEW_DRAWING));
        let (page, lines) = look(&process, phone, 10, drawing)?;
        assert_eq!((page.history_rows, lines.len()), (10, 28));
        assert!(page.kept > Some(60) && in_order(&lines), "{lines:?}");
        assert!(page.view.unwrap().fills);
        let _ = process.stop();
        Ok(())
    }

    /// The picture of another screen would be too wide or cut off. Nobody gets
    /// it, not even for a moment.
    #[cfg(unix)]
    #[test]
    fn whoever_comes_sees_only_a_picture_of_their_own() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        for works in [false, true] {
            let mut process = agent(100, "marks = True\ntall = 0.25")?;
            thread::sleep(Duration::from_millis(400));
            if works {
                process.send(b"W".to_vec())?;
                thread::sleep(Duration::from_millis(100));
            }
            for size in [(46, 28), (105, 30), (89, 32), (47, 28)] {
                // The first one comes while everything rests. Later someone
                // types on the PC.
                if size.0 != 46 {
                    process.send(b"N".to_vec())?;
                }
                process.set_other_sizes(vec![size]);
                let start = Instant::now();
                let (cols, lines) = live(&process, Some(size))?;
                let waits = start.elapsed();
                assert_eq!(cols, usize::from(size.0), "{works} {waits:?}");
                assert!(!lines.is_empty() && in_order(&lines), "{lines:?}");
            }
            let _ = process.stop();
        }
        Ok(())
    }

    /// A shell starts an agent while a phone looks. The first screen of the
    /// agent was made for the PC, and the phone waits for its own.
    #[cfg(unix)]
    #[test]
    fn nobody_sees_the_first_screen_that_was_made_for_the_pc() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let script = AGENT.replace(
            "OPTIONS",
            r#"count = 100
marks = True
print("shell", flush=True)
sys.stdin.buffer.raw.read(1)"#,
        );
        let mut process = spawn_python(&script, TurnTimings::default())?;
        process.resize(190, 45)?;
        let phone = Some((46, 28));
        process.set_other_sizes(vec![(46, 28)]);
        let start = Instant::now();
        while plain_rows(&live_frame(&process, phone)?)[0] != "shell" {
            anyhow::ensure!(start.elapsed() < Duration::from_secs(5), "no shell");
            thread::sleep(Duration::from_millis(10));
        }
        // It looks for a while already.
        thread::sleep(FIRST + Duration::from_millis(100));
        process.send(b"g".to_vec())?;
        let start = Instant::now();
        loop {
            let want = Want {
                size: phone,
                ..Want::default()
            };
            let mut screen = process.screen_read().unwrap().show(want, true)?;
            let frame = screen.picture()?.context("a picture")?;
            if screen.view.unwrap().fills {
                assert_eq!(frame.rows[0].len(), 46, "{:?}", start.elapsed());
                if !numbers(&frame).is_empty() {
                    break;
                }
            }
            anyhow::ensure!(start.elapsed() < Duration::from_secs(5), "no agent");
        }
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    fn live_frame(process: &crate::process::Process, size: Option<(u16, u16)>) -> Result<Frame> {
        let want = Want {
            size,
            ..Want::default()
        };
        let mut screen = process.screen_read().unwrap().show(want, true)?;
        screen.picture()?.context("a picture")
    }

    /// Nobody waits long for a program that never draws again. The picture says
    /// that its rows belong together as they are.
    #[cfg(unix)]
    #[test]
    fn a_program_that_ignores_the_new_size_holds_nobody_up() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "misses = 99")?;
        process.set_other_sizes(vec![(46, 28)]);
        let start = Instant::now();
        let (screen, _) = look(&process, Some((46, 28)), 0, None)?;
        let waits = start.elapsed();
        assert!(waits < FIRST * 5, "{waits:?}");
        let view = screen.view.unwrap();
        assert!(view.fills);
        let again = Instant::now();
        assert_eq!(live(&process, Some((46, 28)))?.0, 190);
        assert!(again.elapsed() < FIRST * 5);
        let _ = process.stop();
        Ok(())
    }

    /// How long it takes until the phone shows a line that this device adds.
    #[cfg(unix)]
    fn typed_line(process: &crate::process::Process, on: Option<(u16, u16)>) -> Result<Duration> {
        let phone = Some((46, 28));
        settles(process, &[(46, 28), (190, 45)])?;
        thread::sleep(Duration::from_millis(400));
        let (_, before) = live(process, phone)?;
        process.types_on(on);
        process.send(b"N".to_vec())?;
        let start = Instant::now();
        loop {
            let (cols, now) = live(process, phone)?;
            assert_eq!(cols, 46);
            if now.last() > before.last() {
                return Ok(start.elapsed());
            }
            let waits = start.elapsed();
            anyhow::ensure!(waits < Duration::from_secs(3), "no new line");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[cfg(unix)]
    #[test]
    fn whoever_types_on_a_device_sees_it_there_at_once() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "marks = True")?;
        process.set_other_sizes(vec![(46, 28)]);
        // Nobody holds up the one who types on the PC.
        let waits = typed_line(&process, None)?;
        assert!(waits >= READER_UNTYPED, "{waits:?}");
        let tries: Result<Vec<_>> = (0..3)
            .map(|_| typed_line(&process, Some((46, 28))))
            .collect();
        let best = tries?.into_iter().min().unwrap();
        assert!(best < READER_UNTYPED, "{best:?}");
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_size_that_the_agent_misses_holds_nobody_up() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let mut process = agent(100, "marks = True")?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        thread::sleep(Duration::from_millis(300));
        let last = live(&process, None)?.1.last().unwrap() + 2;
        process.types_on(Some((46, 28)));
        process.send(b"XN".to_vec())?;
        thread::sleep(Duration::from_millis(60));
        // The phone gets no picture now, and someone types on the PC.
        process.types_on(None);
        process.send(b"N".to_vec())?;
        let start = Instant::now();
        while live(&process, None)?.1.last() != Some(&last) {
            assert!(start.elapsed() < Duration::from_secs(1), "the PC waits");
            thread::sleep(Duration::from_millis(5));
        }
        // It is asked again soon, and the phone never sees the PC's picture.
        loop {
            let (cols, lines) = live(&process, Some((46, 28)))?;
            assert_eq!(cols, 46);
            if lines.last() == Some(&last) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(2), "the phone waits");
            thread::sleep(Duration::from_millis(5));
        }
        let _ = process.stop();
        Ok(())
    }

    #[test]
    fn only_an_editor_takes_its_cursor_along() {
        let frame = |first: usize, input: bool, cursor: u16| {
            let mut rows: Vec<_> = (first..first + 12)
                .map(|n| row(&format!("line {n}")))
                .collect();
            if input {
                rows.push(row("> what next"));
            }
            Frame {
                rows,
                background: Rgb::default(),
                cursor: Some((3, cursor)),
            }
        };
        // Line 10 stood in the tenth row, and stands in the fourth now.
        assert!(scrolled(&frame(1, false, 9), &frame(7, false, 3)));
        assert!(scrolled(&frame(7, false, 3), &frame(1, false, 9)));
        assert!(!scrolled(&frame(1, false, 9), &frame(1, false, 9)));
        // The cursor went to another line, and nothing else moved.
        assert!(!scrolled(&frame(1, false, 9), &frame(1, false, 3)));
        // An agent wrote six lines above its input.
        assert!(!scrolled(&frame(1, true, 12), &frame(7, true, 12)));
        let mut hidden = frame(7, false, 3);
        hidden.cursor = None;
        assert!(!scrolled(&frame(1, false, 9), &hidden));
    }

    /// It has to scroll when its cursor has no room on a small screen, and it
    /// does not scroll back.
    #[cfg(unix)]
    #[test]
    fn an_editor_loses_its_place_once_and_never_again() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, select, struct, sys, termios, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
known, top, cursor = None, 0, 0
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8))
    return c, r
def draw():
    global top
    room = known[1] - 1
    top = min(max(top, cursor - room + 1), cursor)
    rows = [f"LINE {n:04d}" for n in range(top + 1, top + room + 1)] + ["file"]
    sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(rows) + f"\x1b[{cursor - top + 1};1H")
    sys.stdout.flush()
sys.stdout.write("\x1b[?1049h")
while True:
    if size() != known:
        known = size()
        draw()
    if select.select([fd], [], [], 0.01)[0]:
        data = os.read(fd, 1024)
        if not data:
            break
        cursor = 40 if b"D" in data else 0
        draw()
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(script, timings)?;
        process.resize(190, 45)?;
        let start = Instant::now();
        while look(&process, None, 0, None)?.1.len() != 44 {
            assert!(start.elapsed() < Duration::from_secs(5), "no first screen");
            thread::sleep(Duration::from_millis(15));
        }
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        let first = |size| -> Result<u32> { Ok(live(&process, size)?.1[0]) };
        assert_eq!((first(None)?, first(Some((46, 28)))?), (1, 1));
        // The phone has no room for line 41, so the editor scrolls for everyone.
        process.send(b"D".to_vec())?;
        let start = Instant::now();
        while first(None)? == 1 {
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "it never scrolled"
            );
            thread::sleep(Duration::from_millis(10));
        }
        // It does so only once. The phone sees the PC's picture from now on.
        for _ in 0..2 {
            process.send(b"U".to_vec())?;
            thread::sleep(Duration::from_millis(500));
            process.send(b"D".to_vec())?;
            thread::sleep(Duration::from_millis(700));
            assert_eq!((first(None)?, first(Some((46, 28)))?), (1, 1));
        }
        assert_eq!(live(&process, Some((46, 28)))?.0, 190);
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_pager_keeps_the_wheel_and_moves_for_everyone() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        let script = r#"
import fcntl, os, select, struct, sys, termios, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
known = None
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8))
    return c, r
sys.stdout.write("\x1b[?1049h")
while True:
    if size() != known:
        known = size()
        rows = [f"LINE {n:04d}" for n in range(100, 99 + known[1])] + [":"]
        sys.stdout.write("\x1b[H\x1b[2J" + "\r\n".join(rows))
        sys.stdout.flush()
    if select.select([fd], [], [], 0.01)[0] and not os.read(fd, 1024):
        break
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(80),
            untyped: Duration::from_millis(80),
        };
        let mut process = spawn_python(script, timings)?;
        process.resize(190, 45)?;
        let start = Instant::now();
        while look(&process, None, 0, None)?.1.len() != 44 {
            assert!(start.elapsed() < Duration::from_secs(5), "no first screen");
            thread::sleep(Duration::from_millis(15));
        }
        let (alone, _) = look(&process, None, 0, None)?;
        let wheel = alone.view.unwrap().wheel;
        assert!(matches!(wheel, Wheel::Arrows | Wheel::Keypad), "{wheel:?}");
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28), (190, 45)])?;
        for (size, rows) in [(None, 44), (Some((46, 28)), 27)] {
            let (page, lines) = look(&process, size, 0, None)?;
            assert_eq!((page.kept, page.view.unwrap().wheel), (Some(0), wheel));
            assert_eq!((lines[0], lines.len()), (100, rows), "{size:?}");
        }
        let _ = process.stop();
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_device_has_the_lines_of_the_pc_while_a_program_below_them_works() -> Result<()> {
        if !has_library() {
            return Ok(());
        }
        // It has no screen of its own. Its lines go up into the terminal.
        let script = r#"
import fcntl, os, select, struct, sys, termios, time, tty
fd = sys.stdin.fileno()
tty.setraw(fd)
known, works, count = None, False, 80
def size():
    r, c, _, _ = struct.unpack("HHHH", fcntl.ioctl(fd, termios.TIOCGWINSZ, b"\0" * 8))
    return c, r
def say(words):
    sys.stdout.write(f"\x1b[?2026h{words}\x1b[?2026l")
    sys.stdout.flush()
while True:
    if size() != known:
        known = size()
        say("\x1b[2J\x1b[3J\x1b[H" + "".join(f"LINE {n:04d}\r\n" for n in range(1, count + 1)) + "> INPUT")
    if works:
        count += 1
        say(f"\r\x1b[KLINE {count:04d}\r\n> INPUT")
    if select.select([fd], [], [], 0.02)[0]:
        if not os.read(fd, 1024):
            break
        works = not works
"#;
        let timings = TurnTimings {
            silent: Duration::from_millis(200),
            untyped: Duration::from_millis(80),
        };
        let phone = Some((46, 28));
        let mut process = spawn_python(script, timings)?;
        process.resize(190, 45)?;
        process.set_other_sizes(vec![(46, 28)]);
        settles(&process, &[(46, 28)])?;
        let (rests, lines) = look(&process, phone, 0, None)?;
        assert_eq!((lines.len(), lines.last()), (27, Some(&80)));
        let own = rests.view.unwrap().drawing;
        assert!(own.is_some_and(|own| own != NEW_DRAWING && own != SHARED_LINES));
        process.send(b"W".to_vec())?;
        thread::sleep(Duration::from_millis(500));
        let (works, _) = look(&process, phone, 0, None)?;
        assert_eq!(works.view.unwrap().drawing, Some(SHARED_LINES));
        let (page, lines) = look(&process, phone, 40, Some(SHARED_LINES))?;
        assert!(page.history_rows == 40 && in_order(&lines), "{lines:?}");
        assert!(lines.last() > Some(&50) && lines.len() == 45, "{lines:?}");
        // Whoever read in the drawing before still does.
        let (_, before) = look(&process, phone, 10, own)?;
        assert_eq!(before.last(), Some(&71));
        let _ = process.stop();
        Ok(())
    }

    #[test]
    fn a_picture_is_the_end_of_a_chat_and_the_start_of_a_pager() {
        let tall = |rows: &[&str]| TallDrawing {
            rows: rows.iter().map(|text| row(text)).collect(),
            ..TallDrawing::default()
        };
        let shown = |rows: &[&str]| Frame {
            rows: rows.iter().map(|text| row(text)).collect(),
            background: Rgb::default(),
            cursor: None,
        };
        let all = ["a", "b", "c", "d", "e", "f", "g", "", "> input", "hints"];
        let above = |rows: &[&str]| stands(&tall(&all), &shown(rows)).above();
        assert_eq!(above(&["f", "g", "", "> input", "hints"]), Some(5));
        // Something came between the two pictures.
        assert_eq!(above(&["d", "e", "f", "g", "", "> new"]), Some(4));
        assert_eq!(above(&["g", "", "> input", "hints", "new"]), Some(5));
        assert_eq!(above(&["a", "b", "c", "d", "hints"]), None);
        // Nothing of it is the same, or all of it fits.
        assert_eq!(above(&["1", "2", "3", "4", "5"]), None);
        assert_eq!(above(&all), Some(0));
    }

    #[test]
    fn a_page_has_whole_rows_and_only_its_own_links() {
        let wide = |text: &str| {
            let mut row = row(text);
            row.resize(8, cell(" "));
            row
        };
        let link = |row| TerminalLink {
            row,
            from: 0,
            to: 1,
            url: format!("https://{row}.test"),
        };
        let rows: Vec<_> = ["a", "", "ccc", "dddddddd", "e", "f"].map(wide).into();
        let tall = TallDrawing {
            rows: rows.iter().cloned().map(short).collect(),
            marks: TerminalMarks {
                wrapped: vec![0, 2, 5],
                links: vec![link(0), link(3), link(5)],
            },
            cursor: Some((1, 5)),
            ..TallDrawing::default()
        };
        let short: Vec<_> = tall.rows.iter().map(Vec::len).collect();
        assert_eq!(short, [2, 1, 4, 1, 2, 2]);
        let own = DeviceDrawing {
            size: (8, 3),
            id: 7,
            revision: 7,
            main_revision: 1,
            tall_revision: 1,
            live_frame: Arc::new(Frame {
                rows: Vec::new(),
                background: Rgb::default(),
                cursor: None,
            }),
            live_view: ScreenView::default(),
            tall: Arc::new(tall),
            above: Some(3),
            more: false,
            made: None,
        };
        let page = own.page(None, 1);
        let (frame, view) = (page.frame.unwrap(), page.view.unwrap());
        assert_eq!(frame.rows, rows[2..5]);
        assert_eq!((view.marks.wrapped, frame.cursor), (vec![0], None));
        assert_eq!(view.marks.links[0].row, 1);
        assert_eq!((page.history_rows, page.kept), (1, Some(3)));
        let end = own.page(None, 0).frame.unwrap();
        assert_eq!((end.cursor, &end.rows[..]), (Some((1, 2)), &rows[3..6]));
        assert_eq!(own.page(None, 99).history_rows, 3);
        assert!(own.page(Some(7), 1).frame.is_none());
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
        settles(&process, &[(46, 28)])?;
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
                "{name}: rounds={} main_touched={} main_lost_target={} notches={} muted={} key_seen={}",
                stats.rounds,
                stats.main_touched,
                main_changed,
                stats.notches,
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
    fn three_devices_view_native_live_and_paginated_tall_also_while_it_writes() -> Result<()> {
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
    for i in range(max(1, 123 - r), 121):
        out.append(f"V{ver[0]} ITEM {i:03d}\r\n")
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
        settles(&process, &[(105, 30), (46, 28)])?;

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
        assert!(mac_top.contains("V1 HDR 105x1650"), "{mac_top}");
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
        assert!(phone_mid.contains("V1 ITEM 070"), "{phone_mid}");
        let phone_ansi = crate::terminal_ansi::ansi(&phone_page_frame)?;
        assert!(
            phone_ansi.len() < 48_000,
            "phone page ansi too big: {}",
            phone_ansi.len()
        );

        // Legacy unpacked viewer (None size) still sees main (cropped to 150x32).
        let legacy = reader.viewer(None, 0, false)?;
        let legacy_text = plain_rows(legacy.frame.as_ref().unwrap()).join("\n");
        assert!(legacy_text.contains("V1 ITEM 120"), "{legacy_text}");

        // When the program writes new output (V2), the phone keeps its own V1 picture
        // until its own V2 picture is there. It never sees the one of the PC.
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
        let mut phone_now = reader.viewer_for(Some((46, 28)), Some(phone_rev), 0, true)?;
        if let Some(frame) = phone_now.picture()? {
            let hdr = &plain_rows(&frame)[0];
            assert!(hdr.contains("V2 HDR 46x28"), "unexpected header: {hdr}");
        }
        let wait_v2 = Instant::now();
        let mut phone_v2_rev = None;
        while wait_v2.elapsed() < Duration::from_secs(5) {
            let mut p = reader.viewer_for(Some((46, 28)), None, 0, true)?;
            let rev = p.revision;
            let hdr = plain_rows(&p.picture()?.expect("a picture"))[0].clone();
            assert!(hdr.contains("HDR 46x28"), "unexpected header: {hdr}");
            if hdr.contains("V2") {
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
