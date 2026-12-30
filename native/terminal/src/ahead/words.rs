//! The words around the cursor, and what each key makes of them.
use super::{
    keys::Key,
    spot::{Area, Place},
};
use std::iter;
use unicode_width::UnicodeWidthChar as _;

/// Starts a row of its own.
pub(super) const BREAK: char = '\n';
/// Starts a row because the next word had no room in the one above. The blank
/// between them is out of sight.
pub(super) const WRAP: char = '\u{b}';
/// Starts a row because a letter took the last place in the one above.
pub(super) const FILL: char = '\u{c}';

#[derive(Clone, Debug, Default)]
pub(super) struct Words {
    pub before: Vec<char>,
    /// The letter next to the cursor is the last one.
    pub after: Vec<char>,
    /// How many letters right before the cursor someone typed, as far as this
    /// is known. The others can be the prompt of a shell.
    pub typed: usize,
    /// The same for the letters right after it.
    pub passed: usize,
    /// They are a command for a shell, in the box of an agent.
    pub shell: bool,
}

/// What is known about the words after a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Known,
    /// Most likely these. Only a real screen can say so.
    Likely,
    Unknown,
}

pub(super) fn blank(letter: char) -> bool {
    letter.is_whitespace()
}

pub(super) fn starts_row(letter: char) -> bool {
    matches!(letter, BREAK | WRAP | FILL)
}

impl Words {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty()
    }

    pub fn press(&mut self, key: Key, area: &Area) -> Effect {
        let place = match area {
            Area::Box(place) => Some(place),
            Area::Row => None,
        };
        let one = |letter: Option<&char>| letter.is_some_and(|c| c.width().is_some_and(|w| w > 0));
        match key {
            Key::Still => {}
            Key::Mode if place.is_some_and(|place| place.opens) => {}
            // They open a shell or the help when they are the first letter.
            Key::Letter(letter @ ('!' | '?'))
                if self.is_empty() && !self.shell && place.is_some_and(|place| place.opens) =>
            {
                self.shell = letter == '!';
                return if self.shell {
                    Effect::Likely
                } else {
                    Effect::Unknown
                };
            }
            // In a box it stays at the end of the full row above, out of sight.
            Key::Letter(' ') if place.is_some() && self.before.last() == Some(&FILL) => {
                self.before.pop();
                self.before.push(WRAP);
            }
            Key::Letter(letter) | Key::Wide(letter) => {
                self.before.push(letter);
                self.typed += 1;
            }
            // There is nothing to delete, except the shell itself.
            Key::Back if self.before.is_empty() && place.is_some() && !self.shell => {}
            Key::Back if self.is_empty() && self.shell => {
                self.shell = false;
                return Effect::Likely;
            }
            // The cursor goes back up to the end of the row above.
            Key::Back if self.typed > 0 && self.before.last().is_some_and(|c| starts_row(*c)) => {
                self.typed -= 1;
                if self.before.pop() == Some(FILL) {
                    return self.press(key, area);
                }
            }
            // With more rows some programs only empty the last one.
            Key::BackLine if place.is_some_and(|place| self.one_row(place)) => {
                self.before.clear();
                self.typed = 0;
            }
            Key::BackWord if place.is_some() && self.word(false).is_some() => {
                let count = self.word(false).unwrap_or(0);
                self.before.truncate(self.before.len() - count);
                self.typed = self.typed.saturating_sub(count);
            }
            Key::WordLeft if place.is_some() && self.word(false).is_some() => {
                let count = self.word(false).unwrap_or(0);
                self.go_left(count);
            }
            Key::WordRight if place.is_some() && self.word(true).is_some() => {
                let count = self.word(true).unwrap_or(0);
                self.go_right(count);
            }
            Key::Start if place.is_some_and(|place| !place.cut) && !self.is_empty() => {
                let line = self.before.iter().rev().take_while(|c| **c != BREAK);
                self.go_left(line.count());
            }
            Key::Finish if place.is_some_and(|place| !place.cut) && !self.is_empty() => {
                let line = self.after.iter().rev().take_while(|c| **c != BREAK);
                self.go_right(line.count());
            }
            Key::Back if self.typed > 0 && one(self.before.last()) => {
                self.before.pop();
                self.typed -= 1;
            }
            // Only erase a character known to be input, never a suggestion
            // or a character from the next row.
            Key::Delete
                if self.passed > 0
                    && self.after.last().is_some_and(|c| c.width() == Some(1))
                    && self
                        .after
                        .iter()
                        .rev()
                        .nth(1)
                        .is_none_or(|c| c.width() != Some(0)) =>
            {
                self.after.pop();
                self.passed -= 1;
            }
            // Home and End mean different things in a shell, a wrapped
            // message and an editor. Only a complete single input row has
            // unambiguous edges.
            Key::Home | Key::End
                if place.is_some_and(|place| place.sure && self.one_row(place))
                    && !self.is_empty()
                    && self
                        .before
                        .iter()
                        .chain(&self.after)
                        .all(|c| c.width() == Some(1)) =>
            {
                if key == Key::Home {
                    self.after.extend(self.before.drain(..).rev());
                } else {
                    self.before.extend(self.after.drain(..).rev());
                }
                self.typed = self.before.len();
                self.passed = self.after.len();
            }
            // The start of a message holds the cursor. In an empty box this
            // key can open another page.
            Key::Left if self.before.is_empty() && !self.after.is_empty() && place.is_some() => {}
            // The blank between two rows is out of sight.
            Key::Left if self.typed > 1 && self.before.last().is_some_and(|c| starts_row(*c)) => {
                let fill = self.before.last() == Some(&FILL);
                self.go_left(1 + usize::from(fill));
            }
            Key::Right if self.passed > 1 && self.after.last().is_some_and(|c| starts_row(*c)) => {
                let fill = self.after.last() == Some(&FILL);
                self.go_right(1 + usize::from(fill));
            }
            Key::Left if self.typed > 0 && one(self.before.last()) => {
                self.after.extend(self.before.pop());
                self.typed -= 1;
                self.passed += 1;
            }
            Key::Right if self.passed > 0 && one(self.after.last()) => {
                self.before.extend(self.after.pop());
                self.typed += 1;
                self.passed -= 1;
            }
            Key::Break if place.is_some() => {
                self.before.push(BREAK);
                self.typed += 1;
            }
            // A message leaves its box. The programs read a backslash before
            // Enter as a new row.
            Key::Enter
                if place.is_some() && !self.is_empty() && self.before.last() != Some(&'\\') =>
            {
                *self = Self::default();
                return Effect::Likely;
            }
            _ => return Effect::Unknown,
        }
        Effect::Known
    }

    /// Whether they stand in one row, whatever is still on its way.
    fn one_row(&self, place: &Place) -> bool {
        let mut letters = self.before.iter().chain(&self.after);
        let room = place.right - place.left;
        !place.cut
            && self.before.len() + self.after.len() + 3 < room
            && letters.all(|letter| !starts_row(*letter))
    }

    /// Whether Enter surely sends this message. A word with a sign in front
    /// can open a list, and Enter chooses from it.
    pub fn leaves(&self) -> bool {
        const SIGNS: [char; 6] = ['/', '@', '$', '#', '!', '?'];
        let signed = |letter: Option<&char>| letter.is_some_and(|c| SIGNS.contains(c));
        let word = self.before.iter().rev().take_while(|c| !blank(**c));
        let mut all = self.before.iter().chain(self.after.iter().rev());
        let first = all.find(|letter| !blank(**letter));
        !self.shell && first.is_some() && !signed(first) && !signed(word.last())
    }

    fn go_left(&mut self, count: usize) {
        let from = self.before.len().saturating_sub(count);
        self.passed += self.before.len() - from;
        self.after.extend(self.before.drain(from..).rev());
        self.typed = self.typed.min(from);
    }

    fn go_right(&mut self, count: usize) {
        let from = self.after.len().saturating_sub(count);
        self.typed += self.after.len() - from;
        self.before.extend(self.after.drain(from..).rev());
        self.passed = self.passed.min(from);
    }

    /// How many letters the word next to the cursor has, with the blanks
    /// between them. Programs only agree on words without other signs.
    fn word(&self, right: bool) -> Option<usize> {
        let near = if right { &self.after } else { &self.before };
        let space = |letter: &&char| blank(**letter) && **letter != BREAK;
        let blanks = near.iter().rev().take_while(space).count();
        let word = near.iter().rev().skip(blanks);
        let letters = word.clone().take_while(|c| c.is_alphanumeric()).count();
        let next = word.clone().nth(letters);
        let whole = next.is_none_or(|next| blank(*next) && *next != FILL);
        (letters > 0 && whole).then_some(blanks + letters)
    }

    /// The blanks right before the cursor, and what stands before those.
    fn gap(&self) -> (usize, Option<char>) {
        let gap = |letter: &&char| blank(**letter) && !starts_row(**letter);
        let blanks = self.before.iter().rev().take_while(gap).count();
        let next = self.before.len() - blanks;
        (blanks, next.checked_sub(1).map(|at| self.before[at]))
    }

    /// How many letters and then blanks stand before the cursor.
    pub fn length(&self) -> (usize, usize) {
        let letters = self.before.iter().filter(|letter| !blank(**letter));
        (letters.count(), self.gap().0)
    }

    /// Whether they start in a row above the cursor.
    pub fn has_rows(&self) -> bool {
        self.before.iter().any(|letter| starts_row(*letter))
    }

    /// The number of the cursor's row when it has no letter before the cursor.
    pub fn new_row(&self) -> Option<usize> {
        let starts = |letter: &&char| starts_row(**letter);
        let rows = self.before.iter().filter(starts).count();
        self.gap().1.is_some_and(starts_row).then_some(rows)
    }

    /// Whether a screen that shows `seen` can be the one with these words.
    /// Programs break rows at blanks, so only the blanks at the cursor count.
    /// `cut` allows that one of them goes on out of sight.
    pub fn fit(&self, seen: &Self, cut: bool) -> bool {
        let (blanks, start) = self.gap();
        let (shown, first) = seen.gap();
        let row = |start: Option<char>| start.is_none_or(starts_row);
        let gap = match (start, first) {
            _ if blanks == shown && row(start) == row(first) => true,
            // The blank behind a full row can be out of sight, or not.
            (Some(WRAP | FILL), Some(WRAP | FILL)) => {
                let unseen = |start| usize::from(start == Some(WRAP));
                blanks + unseen(start) == shown + unseen(first)
            }
            // The cursor went on to the next row, or back up from it.
            (_, Some(WRAP)) => shown == 0 && blanks > 0 && !row(start),
            (_, Some(FILL)) => shown <= blanks && !row(start),
            (Some(WRAP), _) => blanks == 0 && shown == 1 && !row(first),
            (Some(FILL), _) => blanks == 0 && shown == 0 && !row(first),
            _ => false,
        };
        gap && self.shell == seen.shell
            && same(self.before.iter().rev(), seen.before.iter().rev(), cut)
            && same(self.after.iter().rev(), seen.after.iter().rev(), cut)
    }

    /// The same without a cursor: `seen` has all of its words before it. An
    /// empty row at the end is there only if someone asked for it.
    pub fn fit_all(&self, seen: &Self) -> bool {
        let words = self.after.iter().chain(self.before.iter().rev());
        let real = seen.before.iter().rev();
        let mut blanks = words.clone().take_while(|letter| blank(**letter));
        let mut shown = real.clone().take_while(|letter| blank(**letter));
        self.shell == seen.shell
            && blanks.any(|letter| *letter == BREAK) == shown.any(|letter| *letter == BREAK)
            && same(words, real, false)
    }

    /// How many letters stand after the cursor in its row.
    pub fn rest(&self) -> usize {
        let row = self.after.iter().rev();
        row.take_while(|letter| !starts_row(**letter)).count()
    }

    /// The words of a real screen, of which the same ones are typed.
    pub fn seen(&self, seen: &Self) -> Self {
        let mut words = Self {
            typed: self.typed.max(seen.typed).min(seen.before.len()),
            passed: self.passed.max(seen.passed).min(seen.after.len()),
            ..seen.clone()
        };
        starts_as(&mut words.before, &self.before);
        starts_as(&mut words.after, &self.after);
        // Nobody sees the blanks at the end.
        let space = |letter: &&char| matches!(**letter, ' ' | WRAP);
        let blanks = |letters: &[char]| letters.iter().take_while(space).count();
        let more = blanks(&self.after).saturating_sub(blanks(&words.after));
        words.after.splice(0..0, iter::repeat_n(' ', more));
        words.passed = words.passed.max(self.passed).min(words.after.len());
        words
    }

    /// The next letter belongs to a word that fills the row above to its end.
    pub fn splits(&self) -> bool {
        self.before.last() == Some(&FILL)
    }

    /// A mark that belongs to the letter before it. Programs don't agree how
    /// much room such a letter takes.
    pub fn marked(&self) -> bool {
        let mut near = self.before.last().into_iter().chain(self.after.last());
        near.any(|letter| letter.width() == Some(0))
    }

    /// The same with the cursor behind all of them.
    pub fn whole(mut self) -> Self {
        self.before.extend(self.after.drain(..).rev());
        self.typed = self.before.len();
        self.passed = 0;
        self
    }

    /// Whether these letters stand right before the cursor.
    pub fn ends_with_reversed(&self, letters: impl Iterator<Item = char>) -> bool {
        let solid = |letter: &char| !blank(*letter);
        let mut before = self.before.iter().rev().copied().filter(solid);
        letters
            .filter(solid)
            .all(|letter| before.next() == Some(letter))
    }

    pub fn equal(&self, other: &Self) -> bool {
        self.before == other.before && self.after == other.after && self.shell == other.shell
    }
}

/// The screen doesn't show whether a row starts because of a blank, a break or
/// a full row. The same letters `known` before can tell.
fn starts_as(letters: &mut [char], known: &[char]) {
    let (mut end, mut known) = (letters.len(), known);
    // From one run of blanks to the next, away from the cursor.
    while end > 0 {
        let gap = letters[..end].iter().rev().take_while(|c| blank(**c));
        let from = end - gap.count();
        let typed = known.iter().rev().take_while(|c| blank(**c)).count();
        let (rest, typed) = known.split_at(known.len() - typed);
        let count = |letters: &[char], what: fn(char) -> bool| {
            letters.iter().filter(|letter| what(**letter)).count()
        };
        let space = |letter| blank(letter) && !matches!(letter, BREAK | FILL);
        let mut breaks = count(typed, |letter| letter == BREAK);
        let shown = count(&letters[from..end], |c| blank(c) && !starts_row(c));
        let unseen = count(typed, space) > shown;
        for letter in letters[from..end].iter_mut().rev() {
            if starts_row(*letter) {
                *letter = match (breaks, unseen) {
                    (0, true) => WRAP,
                    (0, false) => FILL,
                    _ => BREAK,
                };
                breaks = breaks.saturating_sub(1);
            }
        }
        let same = letters[..from].iter().rev().zip(rest.iter().rev());
        let word = same.take_while(|(a, b)| a == b && !blank(**a)).count();
        if word == 0 {
            // The rest is out of sight.
            return;
        }
        (end, known) = (from - word, &rest[..rest.len() - word]);
    }
}

/// Enough letters to know a place by when the rest is out of sight.
const CUT: usize = 40;

fn same<'a>(
    a: impl Iterator<Item = &'a char>,
    b: impl Iterator<Item = &'a char>,
    cut: bool,
) -> bool {
    let mut a = a.filter(|letter| !blank(**letter));
    let mut b = b.filter(|letter| !blank(**letter));
    let mut count = 0;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if a == b => count += 1,
            (None, _) | (_, None) => return cut && count >= CUT,
            _ => return false,
        }
    }
}
