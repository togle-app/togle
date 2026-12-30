//! What the terminal of another computer is about to show. A typed letter
//! appears at the cursor at once, and stays when the real screen brings it.
//!
//! Only what is sure to come is shown. The input box of an agent program shows
//! what someone types. Every other program has to show one letter first, and
//! again after each key that can change what typing means. So a password
//! stays hidden. A shell prompt that has shown letters is known again when it
//! comes back after Enter. A message with more rows is laid out here the way
//! its program does it, see `flow`.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_session::{Cell, CellStyle, Frame};

pub mod caret;
mod echo;
mod flow;
mod keys;
mod pace;
mod picture;
#[cfg(test)]
mod replay;
mod spot;
#[cfg(test)]
mod tests;
mod words;
use echo::Echo;
use flow::{Flow, Sheet};
use keys::Key;
use pace::Pace;
use picture::Picture;
use spot::Spot;
use words::{Effect, Words};

/// A busy program has had a key for a while before it shows it.
const BUSY: Duration = Duration::from_millis(400);
/// An agent that works can take longer than a second. Letters in its box go
/// nowhere else.
const WORKS: Duration = Duration::from_millis(1200);
/// A program draws its screen in steps, often without a cursor. Another
/// computer can send a screen from the middle of that.
const DRAWS: Duration = Duration::from_millis(300);
/// The most keys to follow at once.
const MOST: usize = 512;

/// What someone typed, on the screen before the other computer shows it.
#[derive(Default)]
pub struct Ahead {
    /// Keys that no real screen has shown yet, the oldest first.
    open: VecDeque<Open>,
    /// How many bytes were typed so far, and how many of them the program
    /// has surely read.
    sent: u64,
    taken: Option<u64>,
    /// The receipt that came with the pixels. A newer receipt alone can't
    /// tell us that Enter cleared the box.
    shown: Option<u64>,
    /// Goes up with every key that can change what typing means.
    run: u32,
    /// The place of the cursor on the newest real screen that has one.
    base: Option<Spot>,
    /// Since when the newest screens are half drawn. `base` is older.
    torn: Option<Instant>,
    /// An exact run of letters already seen at the end of the input line.
    echo: Option<Echo>,
    /// The actual row during a redraw that temporarily shows a shorter
    /// prefix of those letters.
    shorter: Option<Vec<Cell>>,
    /// Which of the open keys that screen can have. There is more than one
    /// answer as long as it isn't clear.
    ways: Vec<Way>,
    /// The program has shown a letter that was typed in this run.
    proven: Option<u32>,
    /// A guess was wrong. Not even the box of an agent is trusted now.
    doubt: bool,
    /// The end of an Enter that left an empty box behind. Until the program
    /// surely had it, this can be the redraw in front of a question.
    asked: Option<u64>,
    /// The cells of a shell prompt that has shown typed letters.
    prompt: Option<Vec<Cell>>,
    /// All bytes up to the last Enter, if someone typed its line at that
    /// prompt and nothing else was on its way.
    entered: Option<u64>,
    /// This box has the keys of vim.
    vim: bool,
    /// The end of a key that the program has read and not shown, and since
    /// when this is known.
    late: Option<(u64, Instant)>,
    /// Since when the program hides its cursor.
    hidden: Option<Instant>,
    pace: Pace,
    /// How the program breaks the rows of a message.
    flow: Flow,
    /// When the newest screen came.
    came: Option<Instant>,
    picture: Option<Sheet>,
    /// The first key responsible for a visible change in the picture.
    guess: Option<Open>,
    /// When the picture is no longer true without a real screen that says so.
    until: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
struct Open {
    key: Key,
    /// The bytes of all keys up to the end of this one.
    end: u64,
    at: Instant,
    run: u32,
    /// An input box was there when it was typed.
    boxed: bool,
    /// An entire line submitted in one operation can go straight into
    /// history. Never invent an intermediate editor frame in that case.
    wait_for_echo: bool,
}

impl Open {
    /// What this key is at that place. The answer to a question brings the
    /// box back, and doesn't go into it.
    fn key(&self, spot: &Spot) -> Key {
        match spot.place() {
            Some(_) if !self.boxed => Key::Other,
            _ => self.key,
        }
    }
}

/// The real screen shows this many of the open keys, and so these words.
#[derive(Clone, Debug)]
struct Way {
    keys: usize,
    words: Words,
}

/// How far the open keys explain a real screen.
#[derive(Default)]
struct Steps {
    way: Option<Way>,
    /// After this many keys nothing is sure any more, only these words
    /// before it.
    unsure: Option<Way>,
}

impl Ahead {
    /// A recently echoed row can still protect against a brief redraw, even
    /// after the program has shown all keys and no write is outstanding.
    pub fn has_pending_input(&self) -> bool {
        !self.open.is_empty()
    }

    /// Whether an agent with this screen takes a message, or asks something
    /// first. None when the screen doesn't say. An agent also ends a message
    /// with a question of its own, so its box counts before any words.
    pub fn takes_words(frame: &Frame) -> Option<bool> {
        let spot = Spot::read(frame);
        if spot.as_ref().is_some_and(|spot| spot.private(&frame.rows)) {
            return Some(false);
        }
        let place = spot.as_ref().and_then(Spot::place);
        let boxed = place.is_some_and(|place| place.sure && place.inserts != Some(false));
        if boxed {
            return Some(true);
        }
        spot::asks(&frame.rows).then_some(false)
    }

    /// Someone typed this into the program that shows `frame`, the newest real
    /// screen. It is on its way.
    /// `keys` is exactly what goes to the program: text, "\x7f", "\r", escape
    /// sequences, pasted words.
    pub fn typed(&mut self, frame: &Frame, keys: &str, now: Instant) {
        let mut wait_for_echo = false;
        let keys = if self.look(frame, now) {
            // A phone IME or a busy desktop can commit the last word
            // together with Enter. Preserve the rest of the same edit.
            if let Some(text) = keys.strip_suffix('\r')
                && !text.is_empty()
                && !text.ends_with('\\')
                && !text.chars().any(char::is_control)
                && self.base.as_ref().is_some_and(|base| self.trusts(base))
                && !self.open.iter().any(|key| key.run != self.run)
            {
                wait_for_echo = self.open.is_empty()
                    && self.base.as_ref().is_some_and(|base| base.words.is_empty());
                let mut letters = keys::read(text);
                letters.push((Key::Enter, 1));
                letters
            } else {
                keys::read(keys)
            }
        } else {
            // Keep byte receipts aligned without retaining private input.
            vec![(Key::Other, keys.len())]
        };
        let boxed = self
            .base
            .as_ref()
            .is_some_and(|base| base.place().is_some());
        for (key, bytes) in keys {
            // With two lines on their way nobody knows whose prompt comes. A
            // line that was typed while a program ran starts after the next
            // prompt, and can ask for a password there.
            let own = |open: &Open| open.run == self.run && open.key != Key::Other;
            let line = key == Key::Enter && self.beside_prompt() && self.open.iter().all(own);
            self.sent += bytes as u64;
            if self.open.len() == MOST {
                self.forget();
            }
            self.open.push_back(Open {
                key,
                end: self.sent,
                at: now,
                run: self.run,
                boxed,
                wait_for_echo: std::mem::take(&mut wait_for_echo),
            });
            self.run += u32::from(!key.goes_on());
            if key == Key::Enter {
                self.entered = line.then_some(self.sent);
                let rows = self.picture.iter().flat_map(|picture| &picture.rows);
                let rows = rows.map(|(_, cells)| cells);
                if spot::mutes(frame.rows.iter().chain(rows)) {
                    self.prompt = None;
                }
            }
        }
        self.draw(frame, now);
    }

    /// A real screen arrived. `taken` is how many bytes of all `keys` so far
    /// the program has had for at least 80 ms when this screen was read. An
    /// older computer says nothing: None.
    pub fn came(&mut self, frame: &Frame, taken: Option<u64>, now: Instant) {
        // A receipt can precede pixels from an older host. Forgetting it
        // here would restart the timeout every time those pixels arrived.
        // Zero alone acknowledges no key, so a peer that then omits counts
        // still gets the ordinary timeout for uncounted input.
        self.taken = taken.max(self.taken.filter(|&bytes| bytes != 0));
        // Only the count attached to these pixels can confirm Enter.
        self.shown = taken;
        self.came = Some(now);
        self.look(frame, now);
        self.draw(frame, now);
    }

    /// A receipt with no new screen. Start the ordinary timeout, but never
    /// interpret the previous screen as the result of a more recent key.
    pub fn receipt(&mut self, taken: Option<u64>, now: Instant) {
        let Some(read) = taken.filter(|read| Some(*read) > self.taken) else {
            return;
        };
        self.taken = Some(read);
        if let Some(open) = self.guess.filter(|open| open.end <= read)
            && self.late.is_none_or(|(end, _)| end != open.end)
            && let Some(base) = &self.base
        {
            let due = self.due(base, &open, now);
            self.late = Some((open.end, now));
            self.until = Some(self.until.map_or(due, |until| until.min(due)));
        }
    }

    /// The other computer looked again when the program had `taken` bytes for
    /// a while, and `frame` still was its newest screen. The receipt for them
    /// comes after this. A slow program can still be busy with these keys, so
    /// one that nothing shows yet waits for its echo as before.
    pub fn still(&mut self, frame: &Frame, taken: Option<u64>, now: Instant) {
        if self.answered(taken) {
            self.draw(frame, now);
        }
        // Only a prompt that can have all keys counts as a new screen.
        let whole = self.ways.iter().any(|way| way.keys == self.open.len());
        let entered = self.entered == Some(self.sent) && taken >= self.entered;
        if whole && entered && self.at_prompt() {
            self.came(frame, taken, now);
        }
    }

    /// What differs from this screen, the newest real one.
    pub fn edit(&self, frame: &Frame, now: Instant) -> Option<Edit<'_>> {
        let picture = self.picture.as_ref()?;
        let base = self.base.as_ref()?;
        if !self.stands(base, frame) || self.until.is_some_and(|until| now >= until) {
            return None;
        }
        let (col, row) = picture.cursor;
        // An inverse-video caret is already in the predicted cells. During
        // a partial redraw the terminal may also report an earlier column.
        // A cursor on another row belongs to the real screen instead.
        if base.drawn
            && frame
                .cursor
                .is_some_and(|(_, y)| usize::from(y) != base.row)
        {
            return None;
        }
        Some(Edit {
            rows: &picture.rows,
            cursor: (!base.drawn).then_some((col as u16, row as u16)),
        })
    }

    /// Whether this screen still has the row that the letters go into.
    fn stands(&self, base: &Spot, frame: &Frame) -> bool {
        let same = |(a, b): (&Cell, &Cell)| a.text == b.text && !a.style.has(CellStyle::HIDDEN);
        let expected = self.shorter.as_ref().unwrap_or(&base.cells);
        let row = frame.rows.get(base.row);
        frame.rows.len() == base.size.1
            && row.is_some_and(|row| {
                row.len() == expected.len() && row.iter().zip(expected).all(same)
            })
    }

    /// When the picture changes without a new screen, for example because a
    /// guess is given up.
    pub fn changes_in(&self, now: Instant) -> Option<Duration> {
        let until = self.until.filter(|_| self.picture.is_some())?;
        (until > now).then(|| until - now)
    }

    /// Another program, another size, or someone looks back at earlier lines.
    /// The bytes count on, so a new connection needs a new `Ahead`.
    pub fn clear(&mut self) {
        let on_the_way = self.open.back().copied();
        *self = Self {
            sent: self.sent,
            taken: self.taken,
            run: self.run + 1,
            pace: self.pace,
            flow: self.flow,
            ..Self::default()
        };
        // What these keys do is not known any more, only that they come first.
        if let Some(last) = on_the_way {
            self.open.push_back(Open {
                key: Key::Other,
                ..last
            });
        }
    }

    /// Returning from history can send keys before there is a live prompt
    /// to predict against. Count them without storing the key contents.
    pub fn sent_without_preview(&mut self, bytes: usize, now: Instant) {
        self.clear();
        self.sent += bytes as u64;
        self.open.clear();
        self.open.push_back(Open {
            key: Key::Other,
            end: self.sent,
            at: now,
            run: self.run,
            boxed: false,
            wait_for_echo: false,
        });
    }

    /// The local send queue was refused. The host counts bytes it accepted
    /// for delivery, including declined remote writes, but never those
    /// which didn't fit in the local queue.
    pub fn discard_unsent(&mut self, bytes: usize) {
        self.clear();
        self.sent = self.sent.saturating_sub(bytes as u64);
        if let Some(open) = self.open.front_mut() {
            open.end = self.sent;
            if open.end <= self.taken.unwrap_or(0) {
                self.open.clear();
            }
        }
    }
}

/// The screen with what was typed.
#[derive(Clone, Copy, Debug)]
pub struct Edit<'a> {
    /// The rows that differ, each with its number. A message that needs one
    /// more moves the edge of its box too.
    pub rows: &'a [(usize, Vec<Cell>)],
    /// The cursor of the whole screen.
    pub cursor: Option<(u16, u16)>,
}

impl Ahead {
    /// Too many keys at once. The next real screens settle where they went.
    fn forget(&mut self) {
        let last = self.open.back().copied();
        self.open.clear();
        self.open.extend(last.map(|last| Open {
            key: Key::Other,
            ..last
        }));
        self.ways.clear();
        self.late = None;
        self.echo = None;
        self.shorter = None;
    }

    /// How many of the open keys the newest screen must have.
    fn read(&self, now: Instant) -> usize {
        match self.taken {
            Some(taken) => self.open.partition_point(|open| open.end <= taken),
            // A progressing burst can have a longer deadline than a key
            // typed just after it. Always settle keys in their original order.
            None => self
                .open
                .iter()
                .take_while(|open| now >= self.limit(open))
                .count(),
        }
    }

    /// When a key has to be on the screen of a computer that doesn't say what
    /// its program has read.
    fn limit(&self, open: &Open) -> Instant {
        // No screen since then could have it, so none speaks against it.
        let silent = self
            .came
            .is_none_or(|came| came < open.at + self.pace.usual());
        let limit = open.at
            + if silent {
                pace::MOST
            } else {
                self.pace.limit()
            };
        self.echo_limit(open, limit)
    }

    /// Whether the keys surely go into this box, and show up in it.
    fn trusts(&self, spot: &Spot) -> bool {
        let sure = |place: &spot::Place| place.sure && place.inserts.unwrap_or(!self.vim);
        !self.doubts() && spot.place().is_some_and(sure)
    }

    fn doubts(&self) -> bool {
        self.doubt || self.asked.is_some()
    }

    /// The box is still empty, and the program has had Enter for a while. So
    /// it was no redraw in front of a question. A key that the program had as
    /// long and that is not there speaks against it.
    fn answered(&mut self, shown: Option<u64>) -> bool {
        let empty = |base: &Spot| base.place().is_some() && base.words.is_empty();
        let over = self.asked.is_some_and(|end| shown >= Some(end))
            && self.base.as_ref().is_some_and(empty)
            && self.late.is_none()
            && self.open.front().is_none_or(|open| Some(open.end) > shown);
        if over {
            self.asked = None;
        }
        over
    }

    /// The cursor stands at the prompt that has shown letters before.
    fn at_prompt(&self) -> bool {
        let prompt = self.base.as_ref().and_then(Spot::prompt);
        prompt.is_some() && prompt == self.prompt.as_deref()
    }

    /// The cursor stands in the row of that prompt, behind it or in a command.
    /// A long one can have more rows.
    fn beside_prompt(&self) -> bool {
        let Some((base, prompt)) = self.base.as_ref().zip(self.prompt.as_ref()) else {
            return false;
        };
        let start = spot::letters(prompt);
        let mut ways = self.ways.iter();
        let long = |way: &Way| way.words.has_rows() && way.words.before.starts_with(&start);
        base.cells.starts_with(prompt) || ways.any(long)
    }

    /// Whether that prompt is back after Enter and waits for a command. The
    /// screen has to count every key, because one that is still on its way can
    /// start a program that asks for a password.
    fn recalls(&self, frame: &Frame) -> bool {
        self.proven != Some(self.run)
            && !self.doubt
            && self.open.is_empty()
            && self.entered == Some(self.sent)
            && self.shown >= self.entered
            && self.at_prompt()
            && !spot::mutes(frame.rows.iter())
    }

    /// The rows below the old prompt can belong to another program. What stays
    /// is the prompt that showed letters, and what this screen counts.
    fn leave_prompt(&mut self) {
        let (prompt, entered, shown) = (self.prompt.take(), self.entered, self.shown);
        self.clear();
        self.prompt = prompt;
        self.entered = entered;
        self.shown = shown;
    }

    /// A split can move the editor before a burst arrives. Keep only an
    /// active, literal append to the same complete, single-line prompt.
    fn resized_edit(&self, old: &Spot, new: &Spot, now: Instant) -> bool {
        let (Some(a), Some(b)) = (old.place(), new.place()) else {
            return false;
        };
        let Some(echo) = new.words.before.strip_prefix(old.words.before.as_slice()) else {
            return false;
        };
        let complete = |spot: &Spot, place: &spot::Place| {
            self.trusts(spot)
                && spot.col.is_some()
                && spot.words.after.is_empty()
                && place.top + 1 == place.bottom
                && !place.cut
        };
        // Placeholder text is omitted from the editable words. A changed
        // placeholder could be a different question in an otherwise empty box.
        fn label(cells: &[Cell]) -> impl Iterator<Item = &str> {
            cells
                .iter()
                .filter(|cell| !spot::blank(cell))
                .map(|cell| cell.text.as_str())
        }
        self.guess.is_some()
            && self.until.is_none_or(|until| now < until)
            && self.ways.len() == 1
            && complete(old, a)
            && complete(new, b)
            && a.opens == b.opens
            && a.inserts == b.inserts
            && a.shell == b.shell
            && old.cells[a.left - 2].text == new.cells[b.left - 2].text
            && (!b.hint || a.hint && label(&old.cells[a.left..]).eq(label(&new.cells[b.left..])))
            && self
                .open
                .iter()
                .all(|open| matches!(open.key, Key::Letter(_)))
            && echo.len() <= self.open.len()
            && echo
                .iter()
                .zip(&self.open)
                .all(|(&c, open)| open.key == Key::Letter(c))
    }

    /// Finds out how many open keys the screen has. False at a private
    /// prompt, even if a previously trusted box is still on screen.
    fn look(&mut self, frame: &Frame, now: Instant) -> bool {
        self.shorter = None;
        // When a shell starts another program the previous prompt may
        // remain on screen, even with its typed text intact. Once output
        // appears underneath, never apply new keys to that older prompt.
        // A cursor hidden briefly during an ordinary redraw is fine.
        if let Some(old) = &self.base
            && old.place().is_none()
            && old.last
            && frame
                .cursor
                .is_none_or(|(_, row)| usize::from(row) > old.row)
            && let Some((row, below)) = frame
                .rows
                .get(old.row..)
                .and_then(|rows| rows.split_first())
            && row.len() == old.cells.len()
            && row.iter().zip(&old.cells).all(|(a, b)| a.text == b.text)
            && below.iter().flatten().any(|cell| !spot::blank(cell))
        {
            self.leave_prompt();
        }
        let mut next = Spot::read(frame).or_else(|| self.again(frame));
        if next.as_ref().is_some_and(|spot| spot.private(&frame.rows)) {
            self.clear();
            return false;
        }
        let size = (frame.rows.first().map_or(0, Vec::len), frame.rows.len());
        if let Some(old) = &self.base
            && old.size != size
            && next
                .as_ref()
                .is_none_or(|new| !self.resized_edit(old, new, now))
        {
            self.clear();
        }
        let base = self.base.take();
        let read = self.read(now);
        let known = base.as_ref().filter(|_| !self.ways.is_empty());
        if let (Some(old), Some(new)) = (known, &next)
            && self.redrawing(old, new, now)
            && now < *self.torn.get_or_insert(now) + DRAWS
        {
            self.shorter = next.map(|new| new.cells);
            self.base = base;
            return true;
        }
        let mut settled = match (known, &next) {
            (Some(base), Some(next)) => self.settle(base, next, read, now),
            _ => false,
        };
        let mut lagging = None;
        if !settled && self.waits(known.is_some(), next.as_ref(), now) {
            // The cursor is often the last thing that gets to its place.
            let loose = next.filter(|next| next.col.is_some() && !next.words.marked());
            lagging = loose
                .as_ref()
                .filter(|next| next.drawn)
                .and_then(|next| next.col.map(|col| (next.row, col)));
            let loose = loose.map(|next| next.loose());
            next =
                loose.filter(|loose| known.is_some_and(|base| self.settle(base, loose, read, now)));
            if next.is_none() {
                self.base = base;
                return true;
            }
            settled = true;
        } else {
            self.torn = None;
        }
        let Some(mut next) = next else {
            self.ways.clear();
            self.proven = None;
            self.echo = None;
            return false;
        };
        if !settled {
            if known.is_none() {
                self.proven = None;
            }
            self.lost(known, &next, read);
        }
        if let Some(place) = next.place() {
            self.vim |= place.inserts.is_some();
        }
        self.hidden = match next.col {
            Some(_) => None,
            None => self.hidden.or(Some(now)),
        };
        if next.col.is_none()
            && let Some(way) = self.ways.first()
        {
            next.drawn |= frame.cursor.is_none() && base.as_ref().is_some_and(|base| base.drawn);
            if next.point(&frame.rows, &way.words)
                && let Some((row, col)) = lagging
                && row == next.row
            {
                // Move the program's inverse-video cursor along with the
                // prediction. Leaving it on its old letter draws two.
                next.cells[col].style.flags &= !CellStyle::INVERSE;
            }
        }
        // The oldest keys are settled when no way leaves them open.
        let used = self.ways.iter().map(|way| way.keys).min().unwrap_or(0);
        self.echo = known
            .filter(|_| settled && self.ways.len() == 1)
            .and_then(|old| self.confirmed(old, &next, used, now));
        if used > 0 && self.echo.is_some() {
            // A cursor can lag behind a whole series of advancing frames.
            self.torn = None;
            self.hidden = self.hidden.map(|_| now);
        }
        // An empty box may only be the redraw between Enter and a question.
        // Without a receipt for Enter, an answer needs its own echo even
        // when it was typed just after that empty frame arrived.
        let uncounted = |open: &&Open| open.key == Key::Enter && self.shown < Some(open.end);
        let enter = self.open.range(..used).rev().find(uncounted).copied();
        if let Some(enter) = enter
            && (used < self.open.len() || next.words.is_empty())
        {
            self.asked = Some(enter.end);
            self.proven = None;
        }
        if let Some(old) = &base {
            self.flow.moved(old, &next);
        }
        if let [way] = self.ways.as_slice() {
            self.flow.learn(&frame.rows, &next, &way.words);
        }
        self.base = Some(next);
        self.open.drain(..used);
        for way in &mut self.ways {
            way.keys -= used;
        }
        self.answered(self.shown);
        // Enter or Ctrl+C from before this screen can have ended the line. Then
        // this is the next prompt. It looks like the one from before, so the
        // letters of the old line need a new proof. A command can end like a
        // prompt, for example with `>`, but then its letters are in the row.
        let ended = |open: &Open| !open.key.goes_on() && self.came > Some(open.at);
        let bare = |way: &Way| way.words.typed == 0;
        if self
            .base
            .as_ref()
            .is_some_and(|base| base.prompt().is_some())
            && self.ways.iter().any(bare)
            && self.open.iter().any(ended)
        {
            self.proven = None;
        }
        if self.doubt {
            self.prompt = None;
        } else if self.recalls(frame) {
            self.proven = Some(self.run);
            self.asked = None;
        }
        true
    }

    /// Whether to wait for the next screen before this one counts. It fits
    /// nothing that was typed, so it can be half drawn.
    fn waits(&mut self, known: bool, next: Option<&Spot>, now: Instant) -> bool {
        // An empty box is whole. It is there again after a question.
        let whole = next.is_some_and(|next| self.trusts(next) && next.words.is_empty());
        let holds = known && (self.guess.is_some() || self.proven == Some(self.run));
        holds && !whole && now < *self.torn.get_or_insert(now) + DRAWS
    }

    /// The row of the cursor on a screen of a program that hides it to draw.
    fn again(&self, frame: &Frame) -> Option<Spot> {
        let base = self.base.as_ref().filter(|base| base.place().is_none())?;
        let mut rows: Vec<usize> = (0..frame.rows.len()).collect();
        rows.sort_by_key(|row| row.abs_diff(base.row));
        rows.truncate(if self.ways.len() == 1 { rows.len() } else { 1 });
        rows.into_iter().find_map(|row| {
            let spot = Spot::row(&frame.rows, row, None)?;
            let empty = spot
                .words
                .before
                .iter()
                .all(|letter| letter.is_whitespace());
            let mut ways = self.ways.iter().filter(|_| !empty || row == base.row);
            let fits = |way: &Way| self.follow(base, way, &spot, 0).way.is_some();
            ways.any(fits).then_some(spot)
        })
    }

    /// Presses the open keys one by one until the words are the ones on the
    /// real screen. It must have the first `read` keys.
    fn follow(&self, base: &Spot, way: &Way, next: &Spot, read: usize) -> Steps {
        let mut steps = Steps::default();
        let boxed = base.place().is_some() == next.place().is_some();
        let cut = [base, next]
            .iter()
            .any(|spot| spot.place().is_some_and(|place| place.cut));
        let mut words = way.words.clone();
        for keys in way.keys.. {
            let seen = next.shows(&words, cut);
            if let Some(words) = seen.filter(|_| boxed) {
                steps.way = Some(Way { keys, words });
                if keys >= read {
                    break;
                }
            }
            let Some(open) = self.open.get(keys) else {
                break;
            };
            // The same empty box fits both the start of a burst and its
            // submission. A partial receipt cannot choose the latter.
            if steps.way.is_some()
                && open.key == Key::Enter
                && self.taken.is_some()
                && self.shown.is_none_or(|shown| shown < open.end)
            {
                break;
            }
            let effect = words.press(open.key(base), &base.area);
            // Only a shell surely goes on in the next row.
            let full =
                base.place().is_none() && !base.last && words.before.len() + 1 >= base.size.0;
            if (effect != Effect::Known || full) && steps.unsure.is_none() {
                let words = words.clone();
                steps.unsure = Some(Way { keys, words });
            }
            if effect == Effect::Unknown {
                break;
            }
        }
        steps
    }

    /// Whether the last of these keys are letters that the program shows. It
    /// can show a star for one that it hides, and `less` has a prompt of its
    /// own that looks like one of its commands.
    fn proves(&self, base: &Spot, from: usize, to: usize) -> bool {
        // After a prompt change, a later copy of the same letter in the
        // queue can look like the first echo. Do not reveal the text after
        // it until the host confirms that position or the whole run fits.
        // After a mismatch only the very next byte can restore confidence
        // without another receipt. Earlier, unseen input may be its echo.
        let gap = self.doubts()
            && self.taken.is_some_and(|read| {
                self.open
                    .front()
                    .is_some_and(|key| key.end > read.saturating_add(1))
            });
        if base.place().is_none()
            && (from > 0 || gap || self.ways.len() > 1)
            && to > from
            && to < self.open.len()
            && self.taken.is_none_or(|read| read < self.open[to - 1].end)
        {
            return false;
        }
        let typed = self.open.range(from..to).rev();
        let mut letters = typed.map_while(|open| match open.key {
            Key::Letter(letter) => Some(letter),
            Key::Still => Some(' '),
            _ => None,
        });
        letters.any(char::is_alphabetic) && !base.secret()
    }

    /// False when the real screen shows something that these keys don't
    /// explain.
    fn settle(&mut self, base: &Spot, next: &Spot, read: usize, now: Instant) -> bool {
        // Where each way started and leads to, and the ways to a screen that
        // lacks a key that the program has read.
        let mut whole: Vec<(usize, Way)> = Vec::new();
        let mut short: Vec<Way> = Vec::new();
        let mut unsure: Option<usize> = None;
        for way in &self.ways {
            let steps = self.follow(base, way, next, read);
            match steps.way {
                Some(next) if next.keys >= read => whole.push((way.keys, next)),
                other => {
                    short.extend(other);
                    let keys = steps.unsure.map(|way| way.keys);
                    unsure = unsure.into_iter().chain(keys).min();
                }
            }
        }
        if let Some((from, way)) = whole.first() {
            if let Some(open) = self.open.range(*from..way.keys).next() {
                self.pace.took(now.saturating_duration_since(open.at));
            }
            let start = self.ways[0].clone();
            let proof = |(from, way): &&(usize, Way)| self.proves(base, *from, way.keys);
            let proof = whole.iter().find(proof).map(|(_, way)| way.keys);
            self.ways = whole.into_iter().map(|(_, way)| way).collect();
            if let Some(keys) = proof {
                let run = self.open.get(keys - 1).map(|open| open.run);
                if self.proven != run && !self.trusts(base) {
                    self.ways.extend(self.commands(base, &start, next, read));
                }
                self.proven = run;
                self.doubt = false;
                self.asked = None;
                if start.keys == 0
                    && start.words.typed == 0
                    && let Some(prompt) = base.prompt()
                {
                    self.prompt = Some(prompt.to_vec());
                }
            } else if let Some(keys) = unsure {
                // A key whose effect is not known can lead here as well.
                self.ways.extend(self.any(next, read.max(keys + 1)));
            }
            self.ways.sort_by_key(|way| way.keys);
            self.ways.dedup_by_key(|way| way.keys);
            self.late = None;
            return true;
        }
        // The program has read a key and shows nothing of it so far.
        let Some(open) = short
            .iter()
            .map(|way| way.keys)
            .min()
            .map(|keys| self.open[keys])
        else {
            return false;
        };
        let since = self.late.filter(|(end, _)| *end == open.end);
        let since = since.map_or(now, |(_, since)| since);
        self.late = Some((open.end, since));
        let patient = self.taken.is_some()
            || next.col.is_none()
            || (self.guess.is_some()
                && short.len() == 1
                && short[0].keys > 0
                && self.confirmed(base, next, short[0].keys, now).is_some());
        if patient && now < self.due(next, &open, since) {
            self.ways = short;
            return true;
        }
        self.late = None;
        // Nothing comes of it. A message that stays in its box after Enter
        // can still leave it later.
        self.doubt |= open.key(next) != Key::Other || !next.words.is_empty();
        self.proven = None;
        self.ways = self.any(next, read);
        true
    }

    /// When a key that the program has read since then is given up. A redraw
    /// or a progressing echo can keep the rest of a burst alive.
    fn due(&self, spot: &Spot, open: &Open, since: Instant) -> Instant {
        let busy = if self.trusts(spot) { WORKS } else { BUSY };
        let due = match self.taken {
            Some(_) => (since + busy).max(open.at + self.pace.confirmed()),
            None => since + DRAWS,
        };
        self.echo_limit(open, due)
    }

    /// The ways to this screen when the program takes some keys as commands
    /// before it shows letters, as editors do.
    fn commands(&self, base: &Spot, start: &Way, next: &Spot, read: usize) -> Vec<Way> {
        let ways = (start.keys..self.open.len()).filter_map(|from| {
            let start = Way {
                keys: from,
                ..start.clone()
            };
            let way = self.follow(base, &start, next, read).way?;
            (way.keys >= read && self.proves(base, from, way.keys)).then_some(way)
        });
        ways.collect()
    }

    /// The real screen shows something that the open keys don't explain.
    fn lost(&mut self, base: Option<&Spot>, next: &Spot, read: usize) {
        self.late = None;
        let count = self.open.len();
        let (Some(base), Some(way)) = (base, self.ways.first()) else {
            self.ways = self.any(next, read);
            return;
        };
        let first = Way {
            keys: 0,
            ..way.clone()
        };
        let unsure = self
            .ways
            .iter()
            .find_map(|way| self.follow(base, way, next, read).unsure);
        let starts = [Some(first), unsure.clone()].into_iter().flatten();
        let found = starts.flat_map(|start| self.commands(base, &start, next, read));
        let mut found: Vec<Way> = found.collect();
        found.sort_by_key(|way| way.keys);
        found.dedup_by_key(|way| way.keys);
        if let Some(way) = found.first() {
            self.proven = self.open.get(way.keys - 1).map(|open| open.run);
            self.doubt = false;
            self.asked = None;
            self.ways = found;
            return;
        }
        let from = match unsure {
            Some(way) => {
                self.doubt |= match self.open[way.keys].key(base) {
                    // A message that is not gone after Enter can still go
                    // later. Behind a backslash it only starts a new row.
                    Key::Enter => way.words.is_empty() && !next.words.is_empty(),
                    key => key == Key::Chord,
                };
                way.keys + 1
            }
            None => {
                self.doubt |= count > 0;
                self.proven = None;
                0
            }
        };
        self.ways = self.any(next, read.max(from).min(count));
    }

    /// Any number of the open keys can be on this screen, but not less than
    /// `from`.
    fn any(&self, next: &Spot, from: usize) -> Vec<Way> {
        // Without a cursor nobody knows where the next letter goes.
        if next.col.is_none() && !next.words.is_empty() {
            return Vec::new();
        }
        let trusted = self.trusts(next);
        let ways = (from..=self.open.len()).filter(|&keys| {
            if !trusted {
                return true;
            }
            // This box shows every letter. So the last ones have to be there.
            let typed = self.open.range(from..keys).rev();
            let letters = typed.map_while(|open| match open.key(next) {
                // The program can take them for something else.
                Key::Letter('!' | '?') => None,
                Key::Letter(letter) | Key::Wide(letter) => Some(letter),
                _ => None,
            });
            next.words.ends_with_reversed(letters)
        });
        let words = |keys| Way {
            keys,
            words: next.words.clone(),
        };
        ways.map(words).collect()
    }

    /// Whether all ways lead to the same words.
    fn agree(&self, base: &Spot) -> bool {
        let mut ends = self.ways.iter().map(|way| {
            let mut words = way.words.clone();
            let press = |open: &Open| words.press(open.key(base), &base.area);
            let mut effects = self.open.range(way.keys..).map(press);
            let end = effects.position(|effect| effect != Effect::Known);
            (end.map(|end| way.keys + end), words)
        });
        let first = ends.next();
        first.is_some_and(|(end, words)| {
            ends.all(|(other, more)| other == end && words.equal(&more))
        })
    }

    /// Prepares the picture with everything that can be shown now.
    fn draw(&mut self, frame: &Frame, now: Instant) {
        self.picture = None;
        self.guess = None;
        self.until = None;
        let Some(base) = &self.base else {
            return;
        };
        let Some(way) = self.ways.first() else {
            return;
        };
        // Most updates have a single interpretation. Don't simulate a long
        // queue twice, or copy an unchanged row when nothing is pending.
        if (way.keys == self.open.len() && self.hidden.is_none() && self.shorter.is_none())
            || (self.ways.len() > 1 && !self.agree(base))
        {
            return;
        }
        // Up to the first key that can do anything, the words are known.
        let trusted = self.trusts(base);
        let mut words = way.words.clone();
        let mut sent = false;
        let open = self.open.range(way.keys..);
        let known = open.clone().take_while(|open| {
            if sent || open.wait_for_echo || !trusted && self.proven != Some(open.run) {
                return false;
            }
            // A message leaves its box. What comes next waits for the answer.
            let sends = trusted && open.key(base) == Key::Enter && words.leaves();
            match words.press(open.key(base), &base.area) {
                Effect::Known => true,
                Effect::Likely => {
                    sent = sends;
                    sends
                }
                Effect::Unknown => false,
            }
        });
        let known = known.count();
        let mut row = Picture::new(base, &way.words);
        let press = |open: &&Open| row.as_mut().is_some_and(|row| row.press(open.key));
        let mut shown = open.clone().take(known).take_while(press).count();
        // Most letters change only their row.
        let mut picture = row.map(Picture::finish);
        if shown < known {
            let mut words = way.words.clone();
            for open in open.clone().take(known) {
                words.press(open.key(base), &base.area);
            }
            let flow = match base.place() {
                Some(_) => &self.flow,
                None => &Flow::SHELL,
            };
            let sheet = match self.stands(base, frame) {
                true if sent => Flow::sent(&frame.rows, base),
                true => flow.sheet(&frame.rows, base, &way.words, &words),
                false => None,
            };
            if let Some(sheet) = sheet {
                picture = Some(sheet);
                shown = known;
            }
        }
        let Some(picture) = picture else {
            return;
        };
        let mut words = way.words.clone();
        let mut first = None;
        for open in open.take(shown) {
            words.press(open.key(base), &base.area);
            if words.equal(&way.words) {
                // These keys took back what they did.
                first = None;
            } else if first.is_none() {
                first = Some(*open);
            }
        }
        self.guess = first;
        let hint = base.place().is_some_and(|place| place.hint);
        let until = match (first, self.hidden) {
            (Some(open), _) => match (self.taken, self.late) {
                (_, Some((end, since))) if end == open.end => Some(self.due(base, &open, since)),
                (None, _) => Some(self.limit(&open)),
                _ => None,
            },
            (None, _) if self.shorter.is_some() => self.torn.map(|since| since + DRAWS),
            // The cursor would go away for a moment at every letter.
            (None, Some(since)) if !hint && !base.drawn && now < since + DRAWS => {
                Some(since + DRAWS)
            }
            _ => return,
        };
        let torn = self.torn.map(|since| since + DRAWS);
        self.until = until.into_iter().chain(torn).min();
        self.picture = Some(picture);
    }
}
