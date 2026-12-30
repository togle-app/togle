//! Where the letters of a message go when it has more than one row.
//!
//! Agents break the rows at blanks. They differ in how many columns stay empty
//! at the right edge, in where the cursor stands behind a full row, and in
//! which way the box grows. Nobody says so, but the real screens show it.
use super::{
    picture::plain,
    spot::{self, Place, Spot, end},
    words::{BREAK, FILL, WRAP, Words, blank, starts_row},
};
use std::cmp::Ordering;
use togle_session::{Cell, CellStyle};
use unicode_width::UnicodeWidthChar as _;

/// How a program breaks the rows of a message, as far as its screens tell.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flow {
    /// So many columns at the right edge stay empty. A word that moved to the
    /// next row can show that there are more of them.
    least: usize,
    /// A letter so close to the edge shows that there are not more.
    most: usize,
    /// How close to the edge the cursor stood.
    cursor: usize,
    /// A word moved to the next row.
    broke: bool,
    /// Rows break at the edge of the screen, also inside a word.
    hard: bool,
    /// Whether the rows below the box make room for it. If not, it covers the
    /// ones above. Kept for a box that grows and for one that gets smaller.
    grows_down: Option<bool>,
    shrinks_up: Option<bool>,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            least: 1,
            most: usize::MAX,
            cursor: usize::MAX,
            broke: false,
            hard: false,
            grows_down: None,
            shrinks_up: None,
        }
    }
}

/// The rows of a screen that typed keys change, and the new cursor.
#[derive(Clone, Debug)]
pub(super) struct Sheet {
    pub rows: Vec<(usize, Vec<Cell>)>,
    pub cursor: At,
}

/// A column and a row.
type At = (usize, usize);

/// The message on the real screen.
struct Real<'a> {
    rows: &'a [Vec<Cell>],
    spot: &'a Spot,
    place: Place,
    /// Its letters and row starts.
    letters: Vec<char>,
    /// Where each of them stands in the message, and the place behind them.
    at: Vec<At>,
    empty: Cell,
}

/// The new message, and how much of it was there before.
struct Next {
    letters: Vec<char>,
    cursor: usize,
    /// So many letters at its start and at its end are the same.
    before: usize,
    after: usize,
}

/// The new places of letters.
struct Laid {
    /// The first row that differs, and its first letter.
    first: usize,
    start: usize,
    /// Of each letter from there on, and the place behind the last one.
    at: Vec<At>,
    /// So many rows are new. Behind them the old ones go on, from `old` on.
    rows: usize,
    old: Option<usize>,
}

fn flat(words: &Words) -> Vec<char> {
    let after = words.after.iter().rev();
    words.before.iter().chain(after).copied().collect()
}

/// The room of a letter. None for a mark that belongs to the one before it.
fn width(letter: char) -> Option<usize> {
    letter.width().filter(|width| *width > 0)
}

impl<'a> Real<'a> {
    /// The place of a message, whatever its words are.
    fn empty(rows: &'a [Vec<Cell>], spot: &'a Spot, place: Place) -> Option<Self> {
        let row = place.inside(rows.get(spot.row)?);
        let rest = &row[end(row).max(place.left).min(row.len())..];
        let empty = rest.iter().find(|cell| !place.hint && spot::blank(cell));
        Some(Self {
            empty: plain(empty.or(row.last())?),
            rows,
            spot,
            place,
            letters: Vec::new(),
            at: vec![(0, 0)],
        })
    }

    /// None when these words are not the ones on the screen.
    fn new(rows: &'a [Vec<Cell>], spot: &'a Spot, words: &Words) -> Option<Self> {
        let place = spot.place().cloned();
        let place = place.or_else(|| spot.line(rows, words))?;
        let real = Self::empty(rows, spot, place)?;
        let place = &real.place;
        if place.hint {
            // The first letter takes the place of a suggestion.
            return Some(real);
        }
        let letters = flat(words);
        let mut at = Vec::with_capacity(letters.len() + 1);
        let (mut x, mut y) = (0, 0);
        for &letter in &letters {
            at.push((x, y));
            if starts_row(letter) {
                (x, y) = (0, y + 1);
                continue;
            }
            let row = rows[place.rows()].get(y)?;
            let cell = place.inside(row).get(place.left + x)?;
            let same = match spot::blank(cell) || spot::faint(cell) {
                true => blank(letter),
                false => cell.text.chars().eq([letter]),
            };
            x += width(letter).filter(|_| same)?;
        }
        at.push((x, y));
        let whole = y + 1 == place.rows().len();
        whole.then_some(Self {
            letters,
            at,
            ..real
        })
    }

    /// The letters that start a row.
    fn starts(&self) -> Vec<usize> {
        let starts = self.letters.iter().enumerate();
        let starts = starts.filter(|(_, letter)| starts_row(**letter));
        [0].into_iter()
            .chain(starts.map(|(at, _)| at + 1))
            .collect()
    }

    /// The same row of the box without words.
    fn row(&self, y: usize) -> Vec<Cell> {
        let place = &self.place;
        let real = (place.top + y).min(place.bottom - 1);
        let mut row = self.rows[real].clone();
        if y > 0 && real == place.top {
            // Only the first row has the mark.
            row[place.mark] = self.empty.clone();
        }
        row[place.left..place.right].fill(self.empty.clone());
        row
    }

    /// The rows of the new message.
    fn write(&self, new: &Next, laid: &Laid) -> Option<Vec<Vec<Cell>>> {
        let place = &self.place;
        let mut message = self.rows[place.rows()][..laid.first].to_vec();
        message.extend((laid.first..laid.first + laid.rows).map(|y| self.row(y)));
        for (at, &(x, y)) in (laid.start..).zip(&laid.at) {
            let sign = new.letters.get(at);
            let Some(&sign) = sign.filter(|sign| !blank(**sign)) else {
                continue;
            };
            let mut cell = match new.old(at, self.letters.len()) {
                Some(old) => {
                    let (x, y) = self.at[old];
                    self.rows[place.top + y][place.left + x].clone()
                }
                None => plain(place.letter.as_ref().unwrap_or(&self.empty)),
            };
            cell.text = sign.into();
            let cells = place.left + x..place.left + x + width(sign)?;
            if cells.end > place.right {
                return None;
            }
            for target in &mut message[laid.first + y][cells] {
                target.clone_from(&cell);
                // A wide letter has an empty second half.
                cell.text.clear();
            }
        }
        let rest = laid.old.map(|old| &self.rows[place.rows()][old..]);
        message.extend_from_slice(rest.unwrap_or_default());
        Some(message)
    }

    /// Puts another message on the screen, with its cursor there.
    fn show(self, flow: &Flow, message: Vec<Vec<Cell>>, (x, y): At) -> Option<Sheet> {
        let (rows, place) = (self.rows, &self.place);
        let count = place.rows().len();
        let more = message.len().saturating_sub(count);
        let fewer = count.saturating_sub(message.len());
        if place.cut && more + fewer > 0 {
            return None;
        }
        let last = spot::last_row(rows)?.max(place.bottom - 1);
        let free = rows.len() - 1 - last;
        let (grows, shrinks) = (flow.grows_down, flow.shrinks_up);
        let down = match more {
            0 => shrinks.or(grows).unwrap_or(free > 2),
            _ => more <= free && grows.or(shrinks).unwrap_or(free > 2),
        };
        let none = rows.iter().find(|row| row.iter().all(spot::blank));
        let none = none.cloned();
        let none = none.unwrap_or_else(|| vec![self.empty.clone(); rows[0].len()]);
        let none = vec![none; fewer];
        let (top, screen) = if down {
            let below = rows[place.bottom..=last].to_vec();
            (place.top, [message, below, none].concat())
        } else if flow.hard {
            // The whole screen goes up.
            (0, [rows.get(more..place.top)?.to_vec(), message].concat())
        } else {
            let head = place.top - place.head;
            let edge = rows[head..place.top].to_vec();
            (head.checked_sub(more)?, [none, edge, message].concat())
        };
        let y = match down {
            true => place.top + y,
            false => place.top + fewer + y - more,
        };
        let x = place.left + x;
        let mut screen: Vec<_> = (top..).zip(screen).collect();
        if self.spot.drawn {
            let cell = screen.iter_mut().find(|(row, _)| *row == y);
            let cell = cell.and_then(|(_, row)| row.get_mut(x))?;
            cell.style.flags |= CellStyle::INVERSE;
            if cell.text.is_empty() {
                cell.text.push(' ');
            }
        }
        screen.retain(|(row, cells)| rows.get(*row).is_some_and(|real| real != cells));
        (x < rows[0].len() && y < rows.len()).then_some(Sheet {
            rows: screen,
            cursor: (x, y),
        })
    }
}

impl Next {
    fn new(old: &[char], words: &Words, hint: bool) -> Self {
        let letters = match hint {
            true => words.before.clone(),
            false => flat(words),
        };
        let same = |(a, b): &(&char, &char)| a == b;
        let before = old.iter().zip(&letters).take_while(same).count();
        let most = old.len().min(letters.len()) - before;
        let after = old.iter().rev().zip(letters.iter().rev()).take(most);
        Self {
            before,
            after: after.take_while(same).count(),
            cursor: words.before.len(),
            letters,
        }
    }

    /// Which letter of the old message this one is.
    fn old(&self, at: usize, count: usize) -> Option<usize> {
        let left = self.letters.len() - at;
        match at < self.before {
            true => Some(at),
            false => (left <= self.after).then(|| count - left),
        }
    }
}

impl Laid {
    /// Where the cursor of the new message stands.
    fn place(&self, real: &Real, new: &Next) -> Option<At> {
        if new.cursor < self.start {
            return Some(real.at[new.cursor]);
        }
        if let Some((x, y)) = self.at.get(new.cursor - self.start) {
            return Some((*x, self.first + y));
        }
        let left = new.letters.len() - new.cursor;
        let (x, y) = real.at[real.letters.len() - left];
        Some((x, y + self.first + self.rows - self.old?))
    }
}

impl Flow {
    /// A command that is longer than the screen is wide. It goes on in the
    /// next row, and the whole screen goes up when there is none.
    pub const SHELL: Self = Self {
        least: 0,
        most: usize::MAX,
        cursor: usize::MAX,
        broke: true,
        hard: true,
        grows_down: Some(true),
        shrinks_up: Some(true),
    };

    fn margin(&self) -> usize {
        self.least.min(self.most)
    }

    /// Whether the cursor can stand behind a full row. If not, it goes to the
    /// next one. Until a row was full, no new one opens for the cursor alone.
    fn hangs(&self) -> bool {
        let known = self.broke || self.most <= self.margin();
        !known || self.cursor <= self.margin()
    }

    /// A real screen with these words shows how far the rows go.
    pub fn learn(&mut self, rows: &[Vec<Cell>], spot: &Spot, words: &Words) {
        let Some(place) = spot.place().filter(|place| !place.hint) else {
            return;
        };
        let room = place.right - place.left;
        let letters = flat(words);
        let mut starts = letters.iter().filter(|letter| starts_row(**letter));
        for y in place.rows() {
            let row = place.inside(&rows[y]);
            let used = end(row).saturating_sub(place.left);
            self.most = self.most.min(room - used);
            if y + 1 == place.bottom || starts.next() != Some(&WRAP) {
                continue;
            }
            let word = place.inside(&rows[y + 1])[place.left..].iter();
            let word: Vec<_> = word.take_while(|cell| !spot::blank(cell)).collect();
            let plain = |cell: &&Cell| cell.text.chars().all(char::is_alphanumeric);
            if !word.is_empty() && word.iter().all(plain) {
                // It had no room in the row above.
                let least = room.saturating_sub(used + word.len());
                self.least = self.least.max(least);
                self.broke = true;
            }
        }
        if let Some(col) = spot.col.filter(|col| *col >= place.left) {
            let left = room.saturating_sub(col - place.left);
            self.cursor = self.cursor.min(left);
        }
    }

    /// The next real screen can have more rows, or fewer.
    pub fn moved(&mut self, old: &Spot, new: &Spot) {
        let (Some(a), Some(b)) = (old.place(), new.place()) else {
            return;
        };
        let known = old.size == new.size && (a.left, a.right) == (b.left, b.right);
        let down = (a.top == b.top) != (a.bottom == b.bottom);
        let down = (known && down).then_some(a.top == b.top);
        match b.rows().len().cmp(&a.rows().len()) {
            Ordering::Greater => self.grows_down = down.or(self.grows_down),
            Ordering::Less => self.shrinks_up = down.or(self.shrinks_up),
            Ordering::Equal => {}
        }
    }

    /// The screen when the message has left its box. The box stays as high as
    /// it is until the program shows the message above it.
    pub fn sent(rows: &[Vec<Cell>], spot: &Spot) -> Option<Sheet> {
        let real = Real::empty(rows, spot, spot.place()?.clone())?;
        let message = (0..real.place.rows().len()).map(|y| real.row(y)).collect();
        real.show(&Self::default(), message, (0, 0))
    }

    /// The screen after some keys. It has the words `from` now, and is about
    /// to have `to`. None when that can't be told.
    pub fn sheet(
        &self,
        rows: &[Vec<Cell>],
        spot: &Spot,
        from: &Words,
        to: &Words,
    ) -> Option<Sheet> {
        let real = Real::new(rows, spot, from).filter(|_| spot.col.is_some())?;
        let new = Next::new(&real.letters, to, real.place.hint);
        let columns = (real.place.right - real.place.left).saturating_sub(self.margin());
        if columns == 0 {
            return None;
        }
        let laid = self.lay(&real, &new, columns)?;
        let mut message = real.write(&new, &laid)?;
        let (mut x, mut y) = laid.place(&real, &new)?;
        let letter = new.letters.get(new.cursor);
        if x >= columns && !self.hangs() && letter.is_none_or(|letter| blank(*letter)) {
            (x, y) = (0, y + 1);
        }
        if message.len() == y {
            message.push(real.row(y));
        }
        if new.letters.last() != Some(&BREAK) && laid.old.is_none() && !self.hangs() {
            // An empty row at the end is there only for the cursor.
            let last = laid.at.iter().rev().nth(1);
            let rows = last.map_or(laid.first, |(_, y)| laid.first + y + 1);
            message.truncate(rows.max(y + 1));
        }
        if spot.drawn {
            let cells = message.iter_mut().flatten();
            cells.for_each(|cell| cell.style.flags &= !CellStyle::INVERSE);
        }
        real.show(self, message, (x, y))
    }

    /// Finds the new places of the letters. Rows with the same letters as
    /// before stay the way they are.
    fn lay(&self, real: &Real, new: &Next, columns: usize) -> Option<Laid> {
        let starts = real.starts();
        let first = self.first(real, new, &starts, columns);
        let start = starts[first];
        // The blank behind a full row counts there, see `flow`.
        let above = start.checked_sub(1);
        let above = above.map(|at| (real.letters[at], real.at[at].0));
        let unseen = above.is_some_and(|(letter, end)| letter == WRAP && end >= columns);
        let (at, rows, old) = self.flow(&new.letters[start..], columns, unseen, |at| {
            let at = Some(start + at).filter(|at| *at >= new.before)?;
            let old = new.old(at, real.letters.len())?;
            starts.iter().position(|start| *start == old)
        })?;
        Some(Laid {
            first,
            start,
            at,
            rows,
            old,
        })
    }

    /// The first row that changes. A word goes back up once it has room there,
    /// and one that filled the row above comes down with its next letter.
    fn first(&self, real: &Real, new: &Next, starts: &[usize], columns: usize) -> usize {
        let old = real.letters[..new.before].iter();
        let row = old.filter(|letter| starts_row(**letter)).count();
        let start = starts[row];
        let word = new.letters[start..].iter();
        let word: Vec<_> = word.take_while(|letter| !blank(**letter)).collect();
        if row == 0 || self.hard || new.before > start + word.len() {
            return row;
        }
        let long: usize = word.iter().filter_map(|letter| width(**letter)).sum();
        let above = match real.letters[start - 1] {
            // Without a word the cursor alone goes there.
            WRAP => {
                let room = columns - usize::from(long == 0 && !self.hangs());
                real.at[start - 1].0 + 1 + long <= room
            }
            FILL => {
                let part = real.letters[..start - 1].iter().rev();
                let part = part.take_while(|letter| !blank(**letter));
                let part: usize = part.filter_map(|letter| width(*letter)).sum();
                part + long <= columns
            }
            _ => false,
        };
        row - usize::from(above)
    }

    /// Breaks these letters into rows. Returns the place of each of them, how
    /// many rows they have, and what `old` says about the rest: the row that
    /// started there before, if everything behind it is still the same.
    fn flow(
        &self,
        letters: &[char],
        columns: usize,
        unseen: bool,
        old: impl Fn(usize) -> Option<usize>,
    ) -> Option<(Vec<At>, usize, Option<usize>)> {
        let mut places = Vec::with_capacity(letters.len() + 1);
        // A blank behind a full row can take the first column of the next one,
        // where nobody sees it.
        let mut unseen = usize::from(unseen && self.hangs());
        let (mut x, mut y, mut at) = (unseen, 0, 0);
        while let Some(&letter) = letters.get(at) {
            let row = y;
            let word = |letter: &char| !blank(*letter) || *letter == FILL;
            let inside = at > 0 && word(&letters[at - 1]);
            let long = letters[at..].iter().take_while(|letter| word(letter));
            let long: usize = long.filter_map(|letter| width(*letter)).sum();
            let seen = !blank(letter) || self.hard && !starts_row(letter);
            let wide = if seen { width(letter)? } else { 0 };
            let moves = !self.hard && !inside && x + long > columns;
            if x > unseen && (x + wide > columns || moves) {
                // It goes to the next row, with the rest of its word.
                (x, y, unseen) = (0, y + 1, 0);
            } else {
                places.push((x - unseen, y));
                at += 1;
                match letter {
                    FILL => {}
                    BREAK => (x, y, unseen) = (0, y + 1, 0),
                    _ if wide > 0 => x += wide,
                    _ if x < columns => x += 1,
                    _ => {
                        unseen = usize::from(self.hangs());
                        (x, y) = (unseen, y + 1);
                    }
                }
            }
            if y > row
                && let Some(old) = old(at)
            {
                return Some((places, y, Some(old)));
            }
        }
        places.push((x - unseen, y));
        Some((places, y + 1, None))
    }
}
