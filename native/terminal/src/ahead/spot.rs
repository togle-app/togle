//! Where typed letters show up: the input box of an agent program, or the row
//! of the cursor. How a box is told from other text follows the host's
//! cli/prompt.
use super::words::{BREAK, FILL, WRAP, Words, starts_row};
use std::{iter, ops::Range};
use togle_session::{Cell, CellStyle, ColorSource, Frame, Rgb};
use unicode_width::UnicodeWidthStr as _;

/// The place of the cursor on a real screen, with the words around it.
#[derive(Clone, Debug)]
pub(super) struct Spot {
    /// The columns and rows of the screen.
    pub size: (usize, usize),
    pub row: usize,
    /// None while the program hides its cursor, as many do while they draw.
    pub col: Option<usize>,
    /// The cursor is a cell in inverse video that the program draws itself.
    pub drawn: bool,
    pub area: Area,
    pub words: Words,
    /// The same without gray words after the cursor. A shell can suggest the
    /// rest of a command that way, or give an option this color.
    pub bare: Option<Words>,
    /// The same with the other rows of a line that goes on behind the edge of
    /// the screen. The cursor can also wait on the last letter of a full row.
    pub long: Vec<Words>,
    /// The row of the cursor, as it is on the screen.
    pub cells: Vec<Cell>,
    /// In a box, the column after the row above, and how long the first word
    /// of the row below is. Zero where there is none.
    pub above: usize,
    pub below: usize,
    /// Nothing stands below this row.
    pub last: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Area {
    Row,
    Box(Place),
}

/// The input box of an agent program.
#[derive(Clone, Debug)]
pub(super) struct Place {
    /// The first row of the message, and the one after its last.
    pub top: usize,
    pub bottom: usize,
    /// The columns where its letters start and where they end. A line can edge
    /// the box behind them.
    pub left: usize,
    pub right: usize,
    /// The column of the mark in front of its first row.
    pub mark: usize,
    /// So many rows above it move along with it, such as the edge.
    pub head: usize,
    /// Nothing near it says that the program asks something first.
    pub sure: bool,
    /// A sign-in prompt can appear below the ordinary input box.
    private: bool,
    /// Whether the keys of vim type letters now. Only some boxes say so.
    pub inserts: Option<bool>,
    /// It is Claude Code's or Codex'. A first `!` opens a shell in it, and a
    /// first `?` the help.
    pub opens: bool,
    /// The message is a command for that shell.
    pub shell: bool,
    /// Only a suggestion stands in it.
    pub hint: bool,
    /// A typed letter, where it doesn't look like the empty cells.
    pub letter: Option<Cell>,
    /// Some of its rows are out of sight.
    pub cut: bool,
}

/// A status line of the person's own can add a row or two under the box.
const FOOT: usize = 3;
/// Claude Code lists its helper agents under that.
const HELPERS: usize = 24;
/// A program asks something in this many of its last rows.
const ASKED: usize = 10;

pub(super) fn blank(cell: &Cell) -> bool {
    cell.text.chars().all(char::is_whitespace)
}

pub(super) fn faint(cell: &Cell) -> bool {
    cell.style.has(CellStyle::FAINT)
}

/// The look of words that a program suggests behind the cursor.
fn gray(cell: &Cell) -> bool {
    let Rgb(red, green, blue) = cell.foreground;
    faint(cell)
        || match cell.style.foreground {
            ColorSource::Palette(color) => matches!(color, 8 | 236..=250),
            ColorSource::Direct => red == green && green == blue && (64..200).contains(&red),
            ColorSource::Default => false,
        }
}

/// The column after the last letter that is not faint.
pub(super) fn end(row: &[Cell]) -> usize {
    let solid = |cell: &Cell| !blank(cell) && !faint(cell);
    row.iter().rposition(solid).map_or(0, |x| x + 1)
}

fn line(row: &[Cell]) -> String {
    let words = row.iter().map(|cell| match cell.text.as_str() {
        "" => " ",
        text => text,
    });
    words.collect::<String>().trim().to_lowercase()
}

/// Credential prompts can echo the first character, or leave an agent's
/// usual box in place. Ordinary prose about passwords is still editable.
fn credential_prompt(text: &str) -> bool {
    let text = text.trim_start_matches(['❯', '›', '»', '!', '$', ' ', '>']);
    // The label comes before the colon. A shell prompt such as
    // "PS C:\work>" can have commands mentioning a password after it.
    let label = match text.split_once(':') {
        Some((label, _)) => label,
        None if ["enter ", "paste ", "type ", "provide ", "input "]
            .iter()
            .any(|start| text.starts_with(start)) =>
        {
            text
        }
        None => return false,
    };
    [
        "passw",
        "passphrase",
        "passcode",
        "access token",
        "api token",
        "api key",
        "api_key",
        "private key",
        "secret",
        "one-time",
        "verification code",
        "auth code",
    ]
    .iter()
    .any(|word| label.contains(word))
        || label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| matches!(word, "pin" | "otp" | "2fa" | "mfa" | "token"))
}

/// Whether a command on these rows can have switched the echo off. The prompt
/// of the shell looks the same after it.
pub(super) fn mutes<'a>(mut rows: impl Iterator<Item = &'a Vec<Cell>>) -> bool {
    rows.any(|row| line(row).contains("stty"))
}

/// The last row that has something in it.
pub(super) fn last_row(rows: &[Vec<Cell>]) -> Option<usize> {
    rows.iter()
        .rposition(|row| row.iter().any(|cell| !blank(cell)))
}

/// A row of a numbered list that has the mark of the choice.
fn listed(row: &str) -> bool {
    let choice = row
        .trim_start_matches(['│', '┃', '╎', ' '])
        .strip_prefix(['❯', '›', '»', '>']);
    choice.is_some_and(|choice| {
        let mut letters = choice.trim_start().chars();
        letters.next().is_some_and(|letter| letter.is_ascii_digit())
            && matches!(letters.next(), Some('.' | ')'))
    })
}

/// Whether the last rows ask for a choice, a permission or a sign-in. The
/// host's cli/prompt looks for the same words.
pub(super) fn asks(rows: &[Vec<Cell>]) -> bool {
    const WORDS: [&str; 20] = [
        "do you trust",
        "do you want to",
        "yes, proceed",
        "allow once",
        "allow this",
        "approve this",
        "confirm to continue",
        "select an option",
        "enter to confirm",
        "enter to continue",
        "enter to select",
        "enter to submit answer",
        "esc to cancel",
        "esc to deny",
        "esc to reject",
        "choose a login",
        "sign in with",
        "enter the code",
        "(y/n)",
        "[y/n]",
    ];
    let end = last_row(rows).map_or(0, |last| last + 1);
    rows[end.saturating_sub(ASKED)..end].iter().any(|row| {
        let row = line(row);
        listed(&row) || WORDS.iter().any(|words| row.contains(words))
    })
}

/// How long the line is that edges a box. It can carry a title.
fn edge(row: &[Cell]) -> Option<usize> {
    let from = row.iter().position(|cell| !blank(cell))?;
    if row[from].text != "─" {
        return None;
    }
    let to = row.iter().rposition(|cell| !blank(cell))?;
    let length = to + 1 - from;
    (length >= 8 && row[to].text == "─").then_some(length)
}

fn rule(row: &[Cell]) -> bool {
    edge(row).is_some() && row.iter().all(|cell| blank(cell) || cell.text == "─")
}

fn shows(row: &[Cell], text: &str) -> bool {
    row.iter().any(|cell| cell.text == text)
}

/// The first letter of a row and its column.
fn mark(row: &[Cell]) -> Option<(usize, &str)> {
    let start = row.iter().position(|cell| !blank(cell))?;
    Some((start, &row[start].text))
}

/// Whether these cells are only a suggestion. The cursor can cover its first
/// letter.
fn hint(cells: &[Cell]) -> bool {
    let mut letters = cells.iter().filter(|cell| !blank(cell));
    match letters.next() {
        Some(first) if first.style.has(CellStyle::INVERSE) => letters.next().is_some_and(faint),
        first => first.is_some_and(faint),
    }
}

/// These words near a box say that it takes a choice and no message.
fn chooses(row: &str) -> bool {
    const WORDS: [&str; 4] = ["enter to ", "enter submit", "esc to cancel", "f fork"];
    WORDS.iter().any(|words| row.contains(words))
}

impl Place {
    pub fn find(rows: &[Vec<Cell>], cursor: Option<(usize, usize)>) -> Option<Self> {
        let last = last_row(rows)?;
        let around = cursor.and_then(|at| {
            let framed = Self::framed(rows, at);
            framed.or_else(|| Self::open(rows, last, at))
        });
        around
            .or_else(|| Self::edged(rows, last))
            .or_else(|| Self::hermes(rows, last, cursor))
    }

    /// The letters of a row can stand in these cells.
    pub fn inside<'a>(&self, row: &'a [Cell]) -> &'a [Cell] {
        &row[..self.right.min(row.len())]
    }

    /// The rows of the message.
    pub fn rows(&self) -> Range<usize> {
        self.top..self.bottom
    }

    /// Whether a letter in this cell belongs to the message.
    pub fn holds(&self, (x, y): (usize, usize)) -> bool {
        self.rows().contains(&y) && x >= self.left
    }

    /// ╭──────────╮
    /// │ ❯ words  │
    /// ╰── state ─╯
    fn framed(rows: &[Vec<Cell>], (x, y): (usize, usize)) -> Option<Self> {
        let is = |x: usize, y: usize, signs: &str| {
            let cell = rows.get(y).and_then(|row| row.get(x));
            cell.is_some_and(|cell| !cell.text.is_empty() && signs.contains(&cell.text))
        };
        const SIDES: &str = "│┃║";
        let from = (0..x).rev().find(|&x| is(x, y, SIDES))?;
        let right = (x..rows.get(y)?.len()).find(|&x| is(x, y, SIDES))?;
        let edged = |y: &usize| is(from, *y, SIDES) && is(right, *y, SIDES);
        let top = (0..=y).rev().take_while(edged).last()?;
        let bottom = (y..rows.len()).take_while(edged).last()? + 1;
        let above = top.checked_sub(1)?;
        let closed = is(from, above, "╭┌┏╔") && is(right, above, "╮┐┓╗");
        if !closed || !is(from, bottom, "╰└┗╚") || !is(right, bottom, "╯┘┛╝") {
            return None;
        }
        let (start, sign) = mark(&rows[top][from + 1..right])?;
        let mark = from + 1 + start;
        let left = mark + 2;
        // A bar shows that some of the rows are out of sight.
        let bar = (top..bottom).any(|y| is(right - 1, y, "█▐▌▓▒░┃"));
        let right = right - usize::from(bar);
        if !matches!(sign, "❯" | "›" | "»" | ">") || x < left {
            return None;
        }
        let near = rows[above..].iter().take(bottom + 1 + FOOT - above);
        let near: Vec<String> = near.map(|row| line(row)).collect();
        let foot = &near[bottom - above..];
        Some(Self {
            top,
            bottom,
            left,
            right,
            mark,
            head: 1,
            sure: !near.iter().any(|row| chooses(row)) && !listed(&near[1]),
            private: foot
                .iter()
                .chain(&near[..1])
                .any(|row| credential_prompt(row)),
            inserts: None,
            opens: false,
            shell: false,
            hint: false,
            letter: None,
            cut: bar,
        })
    }

    /// A box without lines: a bold mark between blank rows, above the state
    /// of the program. The host's cli/prompt has the same rule.
    ///
    /// › words
    ///
    ///   gpt-5.4 · D:\plan
    fn open(rows: &[Vec<Cell>], last: usize, (x, y): (usize, usize)) -> Option<Self> {
        let foot = &rows[last.saturating_sub(1)..=last];
        let mut bottom = rows.len().checked_sub(3)?;
        let empty = |y: usize| rows[y].iter().all(blank);
        let indented = |y: usize| rows[y].iter().take(2).all(blank);
        let marked = |y: usize| rows[y].first().is_some_and(|cell| cell.text == "›");
        while bottom > y && bottom + 5 > rows.len() && indented(bottom) && !empty(bottom) {
            bottom -= 1;
        }
        if y >= bottom || x < 2 || !empty(bottom) || foot.iter().any(|row| chooses(&line(row))) {
            return None;
        }
        let state = indented(bottom + 1) && line(&rows[bottom + 1]).contains(" · ")
            || line(&rows[rows.len() - 1]).ends_with("? for shortcuts");
        let mut above = (0..=y).rev().take_while(|&y| indented(y) || marked(y));
        let top = above.find(|&y| marked(y)).filter(|_| state)?;
        let bold = rows[top][0].style.has(CellStyle::BOLD);
        if top == 0 || !empty(top - 1) || !bold || listed(&line(&rows[top])) {
            return None;
        }
        // Its rows can have a color of their own, with a blank one above.
        let color = |y: usize| rows[y][0].background;
        let head = color(top - 1) == color(top) && (top == 1 || color(top - 2) != color(top));
        let foot = &rows[bottom..=last.max(bottom)];
        Some(Self {
            top,
            bottom,
            left: 2,
            right: rows[top].len(),
            mark: 0,
            head: usize::from(head),
            sure: true,
            private: foot.iter().any(|row| credential_prompt(&line(row))),
            inserts: None,
            opens: true,
            shell: false,
            hint: hint(&rows[top][2..]),
            letter: None,
            cut: false,
        })
    }

    /// ──────────
    /// ❯ words
    /// ──────────
    ///   ⏵⏵ accept edits on (shift+tab to cycle)
    fn edged(rows: &[Vec<Cell>], last: usize) -> Option<Self> {
        let bottom = (last.saturating_sub(FOOT + HELPERS)..=last)
            .rev()
            .find(|&y| rule(&rows[y]) || edge(&rows[y]).is_some() && shows(&rows[y], "↓"))?;
        let above = (0..bottom).rev().find(|&y| edge(&rows[y]).is_some())?;
        let top = above + 1;
        if top == bottom || edge(&rows[above]) != edge(&rows[bottom]) {
            return None;
        }
        let from = rows[above].iter().position(|cell| !blank(cell))?;
        let up = |cell: &Cell| cell.text == "↑" && faint(cell);
        let cut = shows(&rows[above], "↑")
            || shows(&rows[bottom], "↓")
            || rows[top]
                .iter()
                .rev()
                .find(|cell| !blank(cell))
                .is_some_and(up);
        let (start, mark) = mark(&rows[top]).unwrap_or_default();
        let left = match mark {
            "❯" | "›" | "»" | "!" => start + 2,
            _ if cut => from + 2,
            _ => return None,
        };
        if left >= rows[top].len() {
            return None;
        }
        let foot: Vec<String> = rows[bottom + 1..=last]
            .iter()
            .map(|row| line(row))
            .collect();
        let near = foot.iter().take(FOOT).chain(foot.iter().rev().take(2));
        let asks = near.clone().any(|line| chooses(line));
        // Claude Code names its mode under the box. Without a word from it
        // this can be a list or a page of its own.
        let modes = ["⏵", "⏸", "? for ", "! for ", "esc to interrupt", "-- "];
        let named = |line: &String| modes.iter().any(|mode| line.starts_with(mode));
        let named = foot.is_empty() || matches!(mark, "›" | "»") || near.clone().any(named);
        let inserts = near.clone().find_map(|line| match line {
            line if line.starts_with("-- ") => Some(line.starts_with("-- insert")),
            line if mark != "❯" && line.ends_with(" normal") => Some(false),
            line if mark != "❯" && line.ends_with(" insert") => Some(true),
            _ => None,
        });
        Some(Self {
            top,
            bottom,
            left,
            right: rows[top].len(),
            mark: left - 2,
            head: 1,
            sure: named && !asks,
            private: foot.iter().any(|line| credential_prompt(line)),
            inserts,
            opens: true,
            shell: mark == "!",
            hint: hint(&rows[top][left..]),
            letter: None,
            cut,
        })
    }

    ///  ─ ready │ gpt-5.4 │ 18s │ 1 session
    ///  ❯ words
    fn hermes(rows: &[Vec<Cell>], last: usize, cursor: Option<(usize, usize)>) -> Option<Self> {
        let state =
            |row: &Vec<Cell>| mark(row).is_some_and(|(_, mark)| mark == "─") && shows(row, "│");
        let above = rows[..last].iter().rposition(state)?;
        let row = &rows[above + 1];
        let (start, mark) = mark(row)?;
        let left = start + 2;
        if !matches!(mark, "❯" | "$") || left >= row.len() {
            return None;
        }
        // It writes a suggestion in the color of the state above. The cursor
        // can cover the first letter.
        let color = |cell: &Cell| cell.foreground;
        let quiet = rows[above].iter().find(|cell| cell.text == "│").map(color);
        let mut words = row[left..].iter().filter(|cell| !blank(cell)).skip(1);
        let letter = Some(&row[start]).filter(|cell| cell.text == "❯");
        let letter = letter.cloned().map(|mut letter| {
            letter.style.flags = 0;
            letter
        });
        // A new row can be empty below the last word.
        let last = cursor.map_or(last, |(_, y)| last.max(y).min(rows.len() - 1));
        Some(Self {
            top: above + 1,
            bottom: last + 1,
            left,
            right: row.len(),
            mark: start,
            head: 1,
            sure: true,
            private: false,
            inserts: None,
            opens: false,
            shell: false,
            hint: cursor.is_none() && words.next().map(color) == quiet,
            letter,
            cut: false,
        })
    }

    /// The only cell in inverse video. Claude Code hides the real cursor.
    fn drawn(&self, rows: &[Vec<Cell>]) -> Option<(usize, usize)> {
        let mut found = (self.top..self.bottom).flat_map(|y| {
            let inverse = |cell: &Cell| cell.style.has(CellStyle::INVERSE);
            let row = self.inside(&rows[y]).iter().enumerate().skip(self.left);
            row.filter(move |(_, cell)| inverse(cell))
                .map(move |(x, _)| (x, y))
        });
        let cursor = found.next()?;
        found.next().is_none().then_some(cursor)
    }
}

/// The letters in these cells, with a blank for each empty one.
pub(super) fn letters(cells: &[Cell]) -> Vec<char> {
    let mut letters = Vec::with_capacity(cells.len());
    let mut x = 0;
    while let Some(cell) = cells.get(x) {
        if blank(cell) || faint(cell) {
            letters.push(' ');
        } else {
            letters.extend(cell.text.chars());
        }
        // The second half of a wide letter is a cell of its own.
        x += cell.text.width().clamp(1, 2);
    }
    letters
}

/// How long the first word is, from the first column of the box.
fn word(row: &[Cell], left: usize) -> usize {
    let letters = row.iter().skip(left);
    letters
        .take_while(|cell| !blank(cell) && !faint(cell))
        .count()
}

/// Why this row of a message starts below the other one.
fn starts(above: &[Cell], row: &[Cell], left: usize) -> char {
    match end(above) {
        end if end + 1 >= above.len() => FILL,
        end if end + 1 + word(row, left).max(1) + 2 > above.len() => WRAP,
        _ => BREAK,
    }
}

impl Words {
    /// The same with the rows around it that belong to the same line. A row
    /// with a letter in its last cell goes on in the next one.
    fn long(&self, rows: &[Vec<Cell>], y: usize, x: usize) -> Vec<Self> {
        const MOST: usize = 12;
        let goes_on = |y: &usize| rows[*y].last().is_some_and(|cell| !cell.text.is_empty());
        let above = (0..y).rev().take_while(goes_on).take(MOST).count();
        let below = (y..rows.len() - 1).take_while(goes_on).take(MOST).count();
        if above + below == 0 {
            return Vec::new();
        }
        let mut words = Self::default();
        for row in &rows[y - above..y] {
            words.before.extend(letters(row));
            words.before.push(FILL);
        }
        words.before.extend(&self.before);
        if below == 0 {
            words.after.clone_from(&self.after);
            return vec![words];
        }
        let rest = letters(&rows[y][x..]);
        let mut waits = words.clone();
        waits.before.extend(&rest);
        words.after.extend(&rest);
        for row in &rows[y + 1..=y + below] {
            words.after.push(FILL);
            words.after.extend(letters(&row[..end(row)]));
        }
        words.after.reverse();
        let alone = rest.len() == 1 && rows[y + 1].iter().all(blank);
        [Some(words), alone.then_some(waits)]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The same without gray words in the row after the cursor.
    fn bare(&self, rest: &[Cell]) -> Option<Self> {
        let words = rest.iter().filter(|cell| !blank(cell) && !faint(cell));
        let count = words.clone().take_while(|cell| gray(cell)).count();
        (count > 0 && words.count() == count).then(|| {
            let mut bare = self.clone();
            // They are the nearest ones, and those are at the end.
            let rows = self.after.iter().rposition(|letter| starts_row(*letter));
            bare.after.truncate(rows.map_or(0, |at| at + 1));
            bare.passed = bare.passed.min(bare.after.len());
            bare
        })
    }
}

impl Spot {
    /// None when nothing on this screen says where a letter goes.
    pub fn read(frame: &Frame) -> Option<Self> {
        let cursor = frame.cursor.map(|(x, y)| (usize::from(x), usize::from(y)));
        if let Some(place) = Place::find(&frame.rows, cursor) {
            let inside = |(x, y): (usize, usize)| {
                (place.top..place.bottom).contains(&y)
                    && (place.left..frame.rows[y].len()).contains(&x)
            };
            if cursor.is_none_or(inside) {
                return Some(Self::boxed(&frame.rows, place, cursor));
            }
        }
        let (x, y) = cursor?;
        Self::row(&frame.rows, y, Some(x))
    }

    fn boxed(rows: &[Vec<Cell>], place: Place, cursor: Option<(usize, usize)>) -> Self {
        let drawn = place.drawn(rows).filter(|_| cursor.is_none());
        // Hermes hides the cursor while the placeholder fills an empty
        // input box. The chevron marks where the first letter replaces it.
        let at = cursor
            .or(drawn)
            .or_else(|| (place.hint && place.letter.is_some()).then_some((place.left, place.top)));
        let last = place.bottom - 1;
        let used = |y: usize| end(place.inside(&rows[y])).max(place.left);
        let (x, y) = at.unwrap_or_else(|| (used(last), last));
        let mut words = Words::default();
        for row in place.top..place.bottom {
            let cells = place.inside(&rows[row]);
            let above = rows[..row].last().filter(|_| row > place.top);
            let above = above.map(|above| place.inside(above));
            let start = above.map(|above| starts(above, cells, place.left));
            let from = place.left;
            let to = if place.hint {
                from
            } else {
                end(cells).max(from)
            };
            let side = if row > y {
                &mut words.after
            } else {
                &mut words.before
            };
            side.extend(start);
            if row == y {
                words.before.extend(letters(&cells[from..x]));
                words.after.extend(letters(&cells[x..to.max(x)]));
            } else {
                side.extend(letters(&cells[from..to]));
            }
        }
        words.after.reverse();
        words.typed = words.before.len();
        words.passed = words.after.len();
        words.shell = place.shell;
        // Nobody types gray words into a box. They say what can come next.
        let words = words
            .bare(&place.inside(&rows[y])[x.min(place.right)..])
            .unwrap_or(words);
        let mut spot = Self {
            size: (rows[0].len(), rows.len()),
            row: y,
            col: at.map(|(x, _)| x),
            drawn: drawn.is_some(),
            area: Area::Box(place),
            words,
            bare: None,
            long: Vec::new(),
            cells: Vec::new(),
            above: 0,
            below: 0,
            last: true,
        };
        spot.stand(rows, y);
        spot
    }

    /// Any program: what stands in the row of the cursor.
    pub fn row(rows: &[Vec<Cell>], y: usize, cursor: Option<usize>) -> Option<Self> {
        let cells = rows.get(y)?;
        let last = end(cells);
        let x = cursor.unwrap_or(last);
        if x > cells.len() || cursor == Some(cells.len()) {
            return None;
        }
        let rest = &cells[x..last.max(x)];
        let mut words = Words {
            before: letters(&cells[..x]),
            after: letters(rest),
            ..Default::default()
        };
        words.after.reverse();
        let bare = words.bare(rest);
        let long = cursor.map_or_else(Vec::new, |x| words.long(rows, y, x));
        Some(Self {
            size: (cells.len(), rows.len()),
            row: y,
            col: cursor,
            drawn: false,
            area: Area::Row,
            words,
            bare,
            long,
            cells: cells.clone(),
            above: 0,
            below: 0,
            last: last_row(rows).is_none_or(|last| last <= y),
        })
    }

    /// The rows of a line of a shell, which breaks at the edge of the screen.
    pub fn line(&self, rows: &[Vec<Cell>], words: &Words) -> Option<Place> {
        let starts = |letters: &[char]| letters.iter().filter(|c| starts_row(**c)).count();
        let top = self.row.checked_sub(starts(&words.before))?;
        let bottom = self.row + starts(&words.after) + 1;
        // An editor has something below.
        let alone = self.place().is_none() && last_row(rows).is_none_or(|last| last < bottom);
        // A shell can write each word in a color of its own.
        let letter = self.cells[..self.col?].last();
        let letter = letter.filter(|cell| words.typed > 0 && !blank(cell));
        alone.then(|| Place {
            top,
            bottom,
            left: 0,
            right: self.size.0,
            mark: 0,
            head: 0,
            sure: false,
            private: false,
            inserts: None,
            opens: false,
            shell: false,
            hint: false,
            letter: letter.cloned(),
            cut: false,
        })
    }

    pub fn place(&self) -> Option<&Place> {
        match &self.area {
            Area::Box(place) => Some(place),
            Area::Row => None,
        }
    }

    /// The cells of this row that belong to the words.
    fn inside<'a>(&self, row: &'a [Cell]) -> &'a [Cell] {
        match &self.area {
            Area::Box(place) => place.inside(row),
            Area::Row => row,
        }
    }

    pub fn private(&self, rows: &[Vec<Cell>]) -> bool {
        let private = |cells: &[Cell]| {
            cells.iter().any(|cell| cell.style.has(CellStyle::HIDDEN))
                || credential_prompt(&line(cells))
        };
        self.place().is_some_and(|place| {
            place.private || (self.row != place.top && private(&rows[place.top]))
        }) || private(&self.cells)
    }

    /// These words the way this screen has them. None when it has others.
    pub fn shows(&self, words: &Words, cut: bool) -> Option<Words> {
        if self.col.is_none() {
            return words.fit_all(&self.words).then(|| words.clone());
        }
        let mut real = iter::once(&self.words).chain(&self.bare).chain(&self.long);
        real.find(|real| words.fit(real, cut))
            .map(|real| words.seen(real))
    }

    /// The same screen as if the program had hidden its cursor.
    pub fn loose(&self) -> Self {
        Self {
            col: None,
            words: self.words.clone().whole(),
            bare: None,
            long: Vec::new(),
            ..self.clone()
        }
    }

    /// Whether letters in this row may prove that the program shows them.
    pub fn secret(&self) -> bool {
        let words: String = self.words.before.iter().collect::<String>().to_lowercase();
        let asks = [
            "passw",
            "passphrase",
            "passcode",
            "(y/n)",
            "[y/n]",
            "(yes/no)",
            "[yes/no]",
        ];
        // What a program that runs in a shell does with keys is not known yet
        // when it has said nothing. An editor has something below.
        let silent = words.trim().is_empty() && self.last;
        self.place().is_none() && (silent || asks.iter().any(|ask| words.contains(ask)))
    }

    /// The cells of a shell prompt with nothing behind it. Many programs have
    /// a bare `$` or `>`, so only one with a name or a folder counts.
    pub fn prompt(&self) -> Option<&[Cell]> {
        let known = self.place().is_none() && self.last && !self.secret();
        let col = self.col.filter(|_| known)?;
        let (prompt, rest) = (self.cells.get(..col)?, self.cells.get(col..)?);
        let mark = prompt.iter().rfind(|cell| !blank(cell))?;
        let named = |cell: &&Cell| cell.text.chars().any(char::is_alphanumeric);
        (matches!(mark.text.as_str(), "$" | "%" | "#" | ">" | "❯")
            && prompt.iter().filter(named).count() >= 3
            && rest.iter().all(blank))
        .then_some(prompt)
    }

    fn stand(&mut self, rows: &[Vec<Cell>], y: usize) {
        self.row = y;
        self.cells = rows[y].clone();
        if let Area::Box(place) = &self.area {
            self.above = if y > place.top {
                end(place.inside(&rows[y - 1]))
            } else {
                0
            };
            self.below = if y + 1 < place.bottom {
                word(place.inside(&rows[y + 1]), place.left)
            } else {
                0
            };
        }
    }

    /// Puts the cursor behind these words when the program hides its own.
    /// False when that can't be told.
    pub fn point(&mut self, rows: &[Vec<Cell>], words: &Words) -> bool {
        let (from, area) = match &self.area {
            Area::Box(place) => (place.left, place.top..place.bottom),
            Area::Row => (0, self.row..self.row + 1),
        };
        let (mut letters, blanks) = words.length();
        let (mut x, mut y) = (from, area.start);
        if let Some(row) = words.new_row() {
            // No letter tells where it is. A full box shows its last rows.
            y = (area.start + row).min(area.end - 1);
            if words.after.is_empty() && end(self.inside(&rows[y])) > from {
                return false;
            }
            letters = 0;
        }
        while letters > 0 {
            let row = rows.get(y).filter(|_| area.contains(&y));
            let Some(row) = row.map(|row| self.inside(row)) else {
                return false;
            };
            let Some(cell) = row.get(x) else {
                (x, y) = (from, y + 1);
                continue;
            };
            if !blank(cell) && !faint(cell) {
                letters = letters.saturating_sub(cell.text.chars().count());
            }
            x += cell.text.width().clamp(1, 2);
        }
        x += blanks;
        if x >= self.size.0 {
            return false;
        }
        self.stand(rows, y);
        self.col = Some(x);
        true
    }
}
