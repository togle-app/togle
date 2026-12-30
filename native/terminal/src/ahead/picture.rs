//! The row of the cursor with the guessed letters in it.
use super::{
    flow::Sheet,
    keys::Key,
    spot::{Spot, blank, end, faint},
    words::Words,
};
use togle_session::{Cell, CellStyle};
use unicode_width::UnicodeWidthStr as _;

#[derive(Clone, Debug)]
pub(super) struct Picture {
    pub row: usize,
    pub col: usize,
    pub cells: Vec<Cell>,
    drawn: bool,
    boxed: bool,
    /// The first column that can have a typed letter, and the last one that
    /// has room for one in every program.
    left: usize,
    last: usize,
    /// The column after the last one of the box.
    right: usize,
    /// How many cells after the cursor move along with it.
    tail: usize,
    /// How a typed letter and an empty cell look here.
    letter: Cell,
    empty: Cell,
    /// A suggestion stands in the box. The first letter takes its place.
    hint: bool,
    above: usize,
    below: usize,
    /// The first letter of the row pulls down the word that ends above it.
    splits: bool,
}

/// More blanks than people type in a row. What stands after them is not part
/// of a command, but for example the time that some shells show on the right.
const APART: usize = 4;

pub(super) fn plain(cell: &Cell) -> Cell {
    let mut plain = cell.clone();
    plain.style.flags &= !(CellStyle::INVERSE | CellStyle::FAINT);
    plain.text.clear();
    plain.selected = false;
    plain
}

impl Picture {
    /// None when the program has text after the cursor and it can't be told
    /// how much of it a new letter pushes on.
    pub fn new(spot: &Spot, words: &Words) -> Option<Self> {
        let col = spot.col?;
        // A letter with a mark has a place of its own in every program.
        let marked = |cell: &Cell| cell.text.chars().nth(1).is_some();
        let near = col.saturating_sub(2)..(col + 1).min(spot.cells.len());
        if spot.cells[near].iter().any(marked) {
            return None;
        }
        let mut cells = spot.cells.clone();
        let place = spot.place();
        let cols = place.map_or(cells.len(), |place| place.right.min(cells.len()));
        let hint = place.is_some_and(|place| place.hint);
        let tail = match place {
            Some(_) if hint || words.rest() == 0 => 0,
            Some(_) => end(&cells[..cols]).saturating_sub(col),
            None => tail(&cells[col..], words)?,
        };
        let under = cells.get_mut(col)?;
        if spot.drawn {
            under.style.flags &= !CellStyle::INVERSE;
        }
        // Spaces inside a placeholder are styled like its text. Use the
        // trailing empty cell so no suggestion color survives the first key.
        let inside = &cells[..cols];
        let empty = if hint {
            inside.last()
        } else {
            inside[(col + tail).min(cols)..]
                .iter()
                .find(|cell| blank(cell))
        };
        let empty = plain(empty.or(inside.last())?);
        // A shell can write each word in a color of its own.
        let before = cells[..col]
            .last()
            .filter(|cell| words.typed > 0 && !blank(cell));
        let letter = match place {
            Some(place) => place.letter.as_ref(),
            None => before,
        };
        let letter = letter.map_or_else(|| empty.clone(), plain);
        Some(Self {
            row: spot.row,
            col,
            drawn: spot.drawn,
            boxed: place.is_some(),
            left: place.map_or(0, |place| place.left),
            last: cols.checked_sub(if place.is_some() { 4 } else { 2 })?,
            right: cols,
            tail,
            letter,
            empty,
            hint,
            above: spot.above,
            below: spot.below,
            splits: words.splits(),
            cells,
        })
    }

    /// Puts one more key into the row. False when its place can't be told.
    pub fn press(&mut self, key: Key) -> bool {
        match key {
            Key::Still | Key::Mode => true,
            Key::Letter(letter) => self.insert(letter),
            // The start of a message holds the cursor.
            Key::Back | Key::Left if self.boxed && self.above == 0 && self.col == self.left => true,
            Key::Back => self.delete(),
            Key::Delete
                if self.tail > 0 && self.narrow(self.col) && !(self.boxed && self.moves()) =>
            {
                self.cells.remove(self.col);
                self.tail -= 1;
                self.cells.insert(self.col + self.tail, self.empty.clone());
                true
            }
            Key::Home if self.boxed && self.col >= self.left => {
                self.tail += self.col - self.left;
                self.col = self.left;
                true
            }
            Key::End if self.boxed && self.col + self.tail < self.cells.len() => {
                self.col += self.tail;
                self.tail = 0;
                true
            }
            Key::Left if self.col > self.left && self.narrow(self.col - 1) => {
                self.col -= 1;
                self.tail += 1;
                true
            }
            Key::Right if self.tail > 0 && self.narrow(self.col) => {
                self.col += 1;
                self.tail -= 1;
                true
            }
            _ => false,
        }
    }

    /// Whether a letter in this cell is one cell wide.
    fn narrow(&self, x: usize) -> bool {
        let wide = |x: usize| self.cells[x].text.width() > 1;
        let half = x > 0 && wide(x - 1) && self.cells[x].text.is_empty();
        !wide(x) && !half
    }

    fn insert(&mut self, letter: char) -> bool {
        let free = self.col + self.tail;
        let space = letter.is_whitespace();
        // A blank at the end of a row, or in its first word, can move a word.
        if free + usize::from(space) > self.last
            || self.splits && self.col == self.left
            || self.hint && self.below > 0
            || space && self.above > 0 && self.col < self.left + self.word().max(1)
        {
            return false;
        }
        if self.hint {
            self.clear(self.left);
            self.hint = false;
        } else if self.tail == 0 && self.cells[free].text.chars().ne([letter]) {
            // A suggestion stays as long as someone types the same.
            self.clear(free);
        }
        if self.tail == 0 {
            self.cells[free].text.clear();
        }
        if !blank(&self.cells[free]) {
            return false;
        }
        self.cells.remove(free);
        let mut cell = self.letter.clone();
        cell.text.push(letter);
        self.cells.insert(self.col, cell);
        self.col += 1;
        true
    }

    /// Empties the cells up to the next wide gap.
    fn clear(&mut self, from: usize) {
        let mut gap = 0;
        for cell in &mut self.cells[from..self.right] {
            gap = if blank(cell) { gap + 1 } else { 0 };
            if gap >= APART {
                break;
            }
            if self.hint || !blank(cell) || faint(cell) {
                *cell = self.empty.clone();
            }
        }
    }

    fn delete(&mut self) -> bool {
        if self.col == self.left || !self.narrow(self.col - 1) || self.boxed && self.moves() {
            return false;
        }
        if self.tail == 0 {
            self.clear(self.col);
        }
        self.cells.remove(self.col - 1);
        self.cells
            .insert(self.col - 1 + self.tail, self.empty.clone());
        self.col -= 1;
        true
    }

    /// How long the first word of the row is.
    fn word(&self) -> usize {
        let letters = self.cells[self.left..].iter();
        letters.take_while(|cell| !blank(cell)).count()
    }

    /// Whether a word can go up a row when this one loses a letter. A word
    /// that had room there before stands in its row for another reason.
    fn moves(&self) -> bool {
        let cols = self.right;
        let goes = |used: usize, word: usize, shorter: usize| {
            used + 1 + word + 2 > cols && used + word + 1 < cols + shorter
        };
        let word = self.word();
        self.above > 0 && self.col <= self.left + word && goes(self.above, word, 1)
            || self.below > 0 && goes(self.col + self.tail, self.below, 1)
    }

    /// The row on the screen. A program can draw its cursor itself.
    pub fn finish(mut self) -> Sheet {
        if self.drawn
            && let Some(cell) = self.cells.get_mut(self.col)
        {
            cell.style.flags |= CellStyle::INVERSE;
            if cell.text.is_empty() {
                cell.text.push(' ');
            }
        }
        Sheet {
            rows: vec![(self.row, self.cells)],
            cursor: (self.col, self.row),
        }
    }
}

/// How many cells after the cursor belong to the command of a shell.
fn tail(rest: &[Cell], words: &Words) -> Option<usize> {
    let narrow = |cell: &Cell| cell.text.width() <= 1;
    if words.passed > 0 {
        let cells = rest.get(..words.passed)?;
        return cells.iter().all(narrow).then_some(words.passed);
    }
    let rest = &rest[..end(rest)];
    let gap = rest.iter().take_while(|cell| blank(cell)).count();
    if words.after.is_empty() || gap >= APART {
        return Some(0);
    }
    let apart = rest.windows(2).any(|pair| pair.iter().all(blank));
    (!apart && rest.iter().all(narrow)).then_some(rest.len())
}
