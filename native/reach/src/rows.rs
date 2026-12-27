//! The screen of a terminal as the text of its rows. A host sends only the
//! rows that changed since a screen that its viewer confirmed. Both sides use
//! this file. No clock, socket or thread lives here.
use anyhow::{Context, Result, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use flate2::read::DeflateDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::VecDeque, fmt::Write as _, io::Read as _, sync::Arc};
use togle_session::{TerminalLink, TerminalMarks};

/// A viewer that can rebuild its screens says so when it opens a terminal. A
/// host that sends changes answers with the same number.
pub const CHANGES: u64 = 1;
/// The screens that each side keeps. Ten can be on their way after the one
/// that the viewer confirmed.
const SCREENS: usize = 12;
/// The text of all of them together.
const KEPT: usize = 3 * 512 * 1024;
/// What fits one message, and what a viewer unpacks.
const MESSAGE: usize = 48_000;
const TEXT: usize = 384 * 1024;
const UNFIT: &str = "The change belongs to a different screen";

/// The text of one screen. Each row begins and ends without a style, so it
/// looks the same after any other row. No row has a line break.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rows {
    cols: u16,
    rows: Vec<Arc<str>>,
    /// The cursor, its shape, and how the program takes a paste.
    end: String,
}

impl Rows {
    pub fn new(cols: u16, rows: Vec<String>, end: String) -> Self {
        Self {
            cols,
            rows: rows.into_iter().map(Arc::from).collect(),
            end,
        }
    }

    /// All of it, as a terminal takes it.
    pub fn text(&self) -> String {
        let mut text = String::from("\x1b[0m\x1b[?25l\x1b[2J");
        for (at, row) in self.rows.iter().enumerate() {
            // The erase above already painted the empty ones.
            if !row.is_empty() {
                let _ = write!(text, "\x1b[{};1H{row}", at + 1);
            }
        }
        text.push_str("\x1b[0m");
        text.push_str(&self.end);
        text
    }

    fn size(&self) -> (u16, usize) {
        (self.cols, self.rows.len())
    }

    /// Finds a mistake in what a viewer put together. The secure channel
    /// already keeps everyone else from changing it.
    fn sum(&self) -> String {
        let mut sum = Sha256::new();
        sum.update(self.cols.to_be_bytes());
        sum.update((self.rows.len() as u64).to_be_bytes());
        for row in &self.rows {
            sum.update(row.as_bytes());
            sum.update(b"\n");
        }
        sum.update(self.end.as_bytes());
        URL_SAFE_NO_PAD.encode(&sum.finalize()[..12])
    }

    /// The row that is at this place after the program printed `lines` more.
    fn after(&self, lines: u16, at: usize) -> Option<&Arc<str>> {
        self.rows.get(at + usize::from(lines))
    }

    /// Which rows are not what `old` shows after so many more lines.
    fn changed(&self, old: &Self, lines: u16) -> Vec<u16> {
        let rows = self.rows.iter().enumerate();
        let new = rows.filter(|(at, row)| match old.after(lines, *at) {
            Some(old) => old != *row,
            None => !row.is_empty(),
        });
        new.map(|(at, _)| at as u16).collect()
    }

    fn bytes(&self) -> usize {
        self.rows.iter().map(|row| row.len() + 1).sum()
    }

    fn bytes_of(&self, rows: &[u16]) -> usize {
        let rows = rows.iter().map(|at| &self.rows[usize::from(*at)]);
        rows.map(|row| row.len() + 1).sum()
    }
}

/// A screen with all that a change has to keep.
#[derive(Clone, Debug)]
pub struct Shown {
    pub number: u64,
    /// How many lines ever scrolled out above it.
    pub scrolled: u64,
    pub rows: Rows,
    pub marks: TerminalMarks,
}

/// What a frame says about its rows. Without a base they are all in it.
#[derive(Default, Serialize, Deserialize)]
struct About {
    /// The number of the screen that stays except for `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<u64>,
    /// How many lines the program printed since then.
    #[serde(default, skip_serializing_if = "none")]
    lines: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    at: Vec<u16>,
    /// Links and wrapped rows only moved with those lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    marks: bool,
    sum: String,
}

fn none(lines: &u16) -> bool {
    *lines == 0
}

impl Shown {
    /// How many lines the program printed between `old` and this one, if both
    /// can still show the same ones.
    fn lines(&self, old: &Self) -> u16 {
        let lines = self.scrolled.checked_sub(old.scrolled);
        let lines = lines.and_then(|lines| u16::try_from(lines).ok());
        let fits = lines.filter(|lines| usize::from(*lines) < self.rows.rows.len());
        fits.unwrap_or_default()
    }

    fn whole(&self) -> (About, String) {
        let about = About {
            sum: self.rows.sum(),
            ..About::default()
        };
        let rows = self.rows.rows.iter();
        (about, joined(rows, &self.rows.end))
    }

    /// Only what changed since `base`, unless that saves too little.
    fn since(&self, base: &Self) -> Option<(About, String)> {
        let rows = &self.rows;
        if rows.size() != base.rows.size() {
            return None;
        }
        // A program can also draw all rows again at their old places.
        let moves = [0, self.lines(base)];
        let moves = moves.map(|lines| (rows.changed(&base.rows, lines), lines));
        let (at, lines) = moves.into_iter().min_by_key(|(at, _)| rows.bytes_of(at))?;
        if rows.bytes_of(&at) * 2 > rows.bytes() {
            return None;
        }
        let text = at.iter().map(|at| &rows.rows[usize::from(*at)]);
        let text = joined(text, &rows.end);
        let about = About {
            base: Some(base.number),
            lines,
            at,
            marks: moved(&base.marks, lines) == self.marks,
            sum: rows.sum(),
        };
        Some((about, text))
    }
}

fn joined<'a>(rows: impl Iterator<Item = &'a Arc<str>>, end: &str) -> String {
    let mut text = String::new();
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    text + end
}

/// The marks after the program printed so many lines.
fn moved(marks: &TerminalMarks, lines: u16) -> TerminalMarks {
    let links = marks.links.iter().filter_map(|link| {
        Some(TerminalLink {
            row: link.row.checked_sub(lines)?,
            ..link.clone()
        })
    });
    let wrapped = marks.wrapped.iter();
    TerminalMarks {
        links: links.collect(),
        wrapped: wrapped.filter_map(|row| row.checked_sub(lines)).collect(),
    }
}

/// The last screens, oldest first. Rows that stay from one to the next are in
/// memory only once.
#[derive(Default)]
struct Shelf(VecDeque<Shown>);

impl Shelf {
    fn get(&self, number: u64) -> Option<&Shown> {
        self.0.iter().find(|shown| shown.number == number)
    }

    /// Nobody goes on from an earlier one any more.
    fn begin(&mut self, number: u64) {
        self.0.retain(|shown| shown.number >= number);
    }

    fn push(&mut self, mut new: Shown) {
        self.0.retain(|shown| shown.number != new.number);
        if let Some(last) = self.0.back() {
            let lines = new.lines(last);
            for (at, row) in new.rows.rows.iter_mut().enumerate() {
                if let Some(old) = last.rows.after(lines, at).filter(|old| *old == row) {
                    *row = Arc::clone(old);
                }
            }
        }
        self.0.push_back(new);
        while self.0.len() > SCREENS || (self.0.len() > 1 && self.bytes() > KEPT) {
            self.0.pop_front();
        }
    }

    fn bytes(&self) -> usize {
        let first = self.0.front().map_or(0, |shown| shown.rows.bytes());
        let pairs = self.0.iter().zip(self.0.iter().skip(1));
        let more = pairs.map(|(old, new)| {
            let at = new.rows.changed(&old.rows, new.lines(old));
            new.rows.bytes_of(&at)
        });
        first + more.sum::<usize>()
    }
}

/// What a host sent to one view. Each view begins with an empty one. So the
/// host never goes on from a screen of an earlier view, channel or start,
/// even if that had the same number.
#[derive(Default)]
pub struct Sent {
    shelf: Shelf,
    /// The last screen that the viewer confirmed.
    base: Option<u64>,
}

impl Sent {
    /// The viewer has this screen.
    pub fn confirmed(&mut self, screen: u64) {
        let newer = self.base.is_none_or(|base| base < screen);
        if newer && self.shelf.get(screen).is_some() {
            self.base = Some(screen);
            self.shelf.begin(screen);
        }
    }

    /// The next screen goes out whole.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What the frame of this screen says about its rows, and their text.
    pub fn next(&self, new: &Shown) -> (Value, String) {
        let base = self.base.and_then(|base| self.shelf.get(base));
        let change = base.and_then(|base| new.since(base));
        let (about, text) = change.unwrap_or_else(|| new.whole());
        (json!(about), text)
    }

    /// This screen goes out now.
    pub fn keep(&mut self, new: Shown) {
        self.shelf.push(new);
    }
}

/// The complete screens that a viewer has, from the one on which its host
/// builds.
#[derive(Default)]
pub struct Screens(Shelf);

impl Screens {
    /// The answer to "open" with the whole text of its screen. Without screens
    /// if this host sends no changes.
    pub fn opened(frame: &Value) -> Result<(Cow<'_, Value>, Option<Self>)> {
        if frame["changes"] != CHANGES {
            return Ok((Cow::Borrowed(frame), None));
        }
        let mut screens = Self::default();
        let whole = match frame["rows"].is_null() {
            true => None,
            false => screens.take(frame)?,
        };
        let frame = whole.map_or(Cow::Borrowed(frame), Cow::Owned);
        Ok((frame, Some(screens)))
    }

    /// The frame with the whole text of its screen. None for one from before
    /// the last screen. Fails if the result isn't exactly what the host shows,
    /// and then nothing here changes.
    pub fn take(&mut self, frame: &Value) -> Result<Option<Value>> {
        let number = frame["next"].as_u64().context(UNFIT)?;
        if self.0.0.back().is_some_and(|last| last.number > number) {
            return Ok(None);
        }
        let about = About::deserialize(&frame["rows"]).context(UNFIT)?;
        let side = |name: &str| {
            let side = frame["size"][name].as_u64();
            let side = side.filter(|side| (2..=500).contains(side));
            side.map(|side| side as u16).context(UNFIT)
        };
        let (cols, height) = (side("cols")?, usize::from(side("rows")?));
        let text = unpacked(frame)?;
        let mut words = text.split('\n');
        let base = match about.base {
            Some(base) => Some(self.0.get(base).context(UNFIT)?),
            None => None,
        };
        let rows: Vec<Arc<str>> = if let Some(base) = base {
            ensure!(base.rows.size() == (cols, height), UNFIT);
            let old = (0..height).map(|at| base.rows.after(about.lines, at).cloned());
            let mut rows: Vec<_> = old.map(Option::unwrap_or_default).collect();
            let mut least = 0;
            for at in about.at.iter().map(|at| usize::from(*at)) {
                ensure!(at >= least && at < height, UNFIT);
                rows[at] = words.next().context(UNFIT)?.into();
                least = at + 1;
            }
            rows
        } else {
            words.by_ref().take(height).map(Arc::from).collect()
        };
        let end = words.next().context(UNFIT)?.to_owned();
        ensure!(rows.len() == height && words.next().is_none(), UNFIT);
        let rows = Rows { cols, rows, end };
        ensure!(rows.sum() == about.sum, UNFIT);
        let whole = rows.text();
        ensure!(whole.len() <= TEXT, UNFIT);

        let mut shown = without(frame, &["rows", "compressed"]);
        let marks = match base.filter(|_| about.marks) {
            Some(base) => {
                let marks = moved(&base.marks, about.lines);
                shown.insert("links".into(), json!(marks.links));
                shown.insert("wrapped".into(), json!(marks.wrapped));
                marks
            }
            // Strange ones are only missing, as in every other screen.
            None => TerminalMarks {
                links: Vec::deserialize(&frame["links"]).unwrap_or_default(),
                wrapped: Vec::deserialize(&frame["wrapped"]).unwrap_or_default(),
            },
        };
        shown.insert("data".into(), Value::String(whole));
        if let Some(base) = about.base {
            self.0.begin(base);
        }
        self.0.push(Shown {
            number,
            scrolled: frame["scrolled"].as_u64().unwrap_or_default(),
            rows,
            marks,
        });
        Ok(Some(Value::Object(shown)))
    }
}

/// What a frame says without these and without its text.
pub(crate) fn without(frame: &Value, names: &[&str]) -> Map<String, Value> {
    let all = frame.as_object().into_iter().flatten();
    let rest = all.filter(|(name, _)| *name != "data" && !names.contains(&name.as_str()));
    rest.map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

fn unpacked(frame: &Value) -> Result<Cow<'_, str>> {
    let data = frame["data"].as_str().context(UNFIT)?;
    if frame["compressed"] != true {
        ensure!(data.len() <= TEXT, UNFIT);
        return Ok(Cow::Borrowed(data));
    }
    ensure!(data.len() <= MESSAGE, UNFIT);
    let data = STANDARD.decode(data)?;
    let mut text = String::new();
    DeflateDecoder::new(data.as_slice())
        .take((TEXT + 1) as u64)
        .read_to_string(&mut text)?;
    ensure!(text.len() <= TEXT, UNFIT);
    Ok(Cow::Owned(text))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const END: &str = "\x1b[3;1H\x1b[?25h\x1b[1 q";

    pub(crate) fn shown(number: u64, scrolled: u64, rows: &[&str]) -> Shown {
        let rows = rows.iter().map(|row| row.to_string()).collect();
        Shown {
            number,
            scrolled,
            rows: Rows::new(80, rows, END.into()),
            marks: TerminalMarks::default(),
        }
    }

    /// The frame of this screen, and the host then has it on its shelf.
    pub(crate) fn frame(sent: &mut Sent, new: &Shown) -> Value {
        let (about, text) = sent.next(new);
        let mut frame = json!({"lease": "a", "next": new.number, "end": new.number,
            "reset": true, "scrolled": new.scrolled, "rows": about, "data": text,
            "size": {"cols": new.rows.cols, "rows": new.rows.rows.len()}});
        if frame["rows"]["marks"] != true {
            frame["wrapped"] = json!(new.marks.wrapped);
            frame["links"] = json!(new.marks.links);
        }
        sent.keep(new.clone());
        frame
    }

    /// The same numbers in every run.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % sides as u64) as usize
        }

        fn row(&mut self) -> String {
            let words = [
                "",
                "$ ls",
                "\x1b[0;1;38;5;2mok\x1b[0m",
                "雪 x\u{301}",
                "fn main() {",
            ];
            let more = "-".repeat(self.roll(40));
            format!("{}{more}{}", words[self.roll(5)], self.roll(1_000))
        }
    }

    #[test]
    fn a_change_shows_exactly_the_whole_screen_or_nothing_new() {
        let mut dice = Dice(0x2545_f491_4f6c_dd1d);
        let mut host = Sent::default();
        let mut viewer = Screens::default();
        let mut now = shown(1, 0, &[""; 24]);
        let mut texts = BTreeMap::new();
        // Frames to the viewer, and numbers that it confirms, on their way.
        let (mut frames, mut confirms) = (VecDeque::new(), VecDeque::new());
        let (mut changes, mut unfit, mut seen) = (0, 0, 0);
        for step in 2..6_000 {
            now.number = step;
            let height = now.rows.rows.len();
            match dice.roll(40) {
                // The window has a new size.
                0 => {
                    let height = 10 + dice.roll(30);
                    now.rows.cols = 60 + dice.roll(40) as u16;
                    now.rows.rows.resize(height, "".into());
                    now.marks = TerminalMarks::default();
                }
                // Another program draws everything.
                1 => now
                    .rows
                    .rows
                    .iter_mut()
                    .for_each(|row| *row = dice.row().into()),
                2..=9 => {
                    let lines = 1 + dice.roll(4);
                    now.scrolled += lines as u64;
                    now.rows.rows.drain(..lines);
                    let new = (0..lines).map(|_| dice.row().into());
                    now.rows.rows.extend(new);
                    now.marks = moved(&now.marks, lines as u16);
                }
                10..=12 => {
                    let row = dice.roll(height) as u16;
                    now.marks.wrapped = vec![row];
                    now.marks.links = vec![TerminalLink {
                        row,
                        from: 1,
                        to: 4,
                        url: format!("https://example.test/{step}"),
                    }];
                }
                _ => {
                    let row = dice.roll(height);
                    now.rows.rows[row] = dice.row().into();
                    now.rows.end = format!("\x1b[{};1H\x1b[?25h", row + 1);
                }
            }
            let mut next = frame(&mut host, &now);
            texts.insert(step, (now.rows.text(), now.marks.clone()));
            let broken = dice.roll(60) == 0;
            if broken {
                next["data"] = json!(format!("{}x", next["data"].as_str().unwrap()));
            }
            let next = (next, broken);
            // Some get lost, some come twice, and some overtake others.
            match dice.roll(12) {
                0 => {}
                1 => frames.extend([next.clone(), next]),
                2 => frames.push_front(next),
                _ => frames.push_back(next),
            }
            while frames.len() > dice.roll(4) {
                let (next, broken): (Value, bool) = frames.pop_front().unwrap();
                let number = next["next"].as_u64().unwrap();
                match viewer.take(&next) {
                    Ok(None) => assert!(number < seen),
                    Ok(Some(whole)) => {
                        let (text, marks) = &texts[&number];
                        assert_eq!(whole["data"].as_str(), Some(text.as_str()));
                        assert_eq!(whole["wrapped"], json!(marks.wrapped));
                        assert_eq!(whole["links"], json!(marks.links));
                        assert!(whole["rows"].is_null() && number >= seen && !broken);
                        seen = number;
                        confirms.push_back(number);
                        changes += usize::from(!next["rows"]["base"].is_null());
                    }
                    Err(_) => {
                        // Only this needs a whole screen, never a lost message.
                        assert!(broken, "{next}");
                        host.clear();
                        unfit += 1;
                    }
                }
            }
            while confirms.len() > dice.roll(5) {
                host.confirmed(confirms.pop_front().unwrap());
            }
        }
        assert!(changes > 3_000 && unfit > 50, "{changes}, {unfit}");
        host.clear();
        now.number += 1;
        let last = viewer.take(&frame(&mut host, &now)).unwrap().unwrap();
        assert_eq!(last["data"], json!(now.rows.text()));
    }

    #[test]
    fn a_letter_sends_its_row_and_printing_sends_the_new_lines() {
        let words: Vec<_> = (0..30).map(|at| format!("line {at} of a log")).collect();
        let words: Vec<_> = words.iter().map(String::as_str).collect();
        let mut host = Sent::default();
        let mut viewer = Screens::default();
        let mut first = shown(1, 0, &words[..20]);
        first.marks.wrapped = vec![1, 8];
        let whole = frame(&mut host, &first);
        assert!(whole["rows"]["base"].is_null());
        assert_eq!(whole["data"].as_str().unwrap().lines().count(), 21);
        viewer.take(&whole).unwrap().unwrap();

        // Nobody confirmed the first one, so the host can't build on it.
        let whole = frame(&mut host, &shown(2, 0, &words[..20]));
        assert!(whole["rows"]["base"].is_null());
        host.confirmed(1);
        let mut typed = words[..20].to_vec();
        typed[19] = "$ l";
        let mut third = shown(3, 0, &typed);
        third.marks.wrapped = vec![1, 8];
        let change = frame(&mut host, &third);
        assert_eq!(change["data"], format!("$ l\n{END}"));
        assert_eq!(change["rows"]["at"], json!([19]));
        assert_eq!(
            (&change["rows"]["base"], &change["rows"]["marks"]),
            (&json!(1), &json!(true))
        );
        assert!(change["wrapped"].is_null());
        let shows = viewer.take(&change).unwrap().unwrap();
        assert_eq!(shows["data"], third.rows.text());
        assert_eq!(shows["wrapped"], json!([1, 8]));

        host.confirmed(3);
        // Three lines came after the prompt. The rest moved up.
        let mut printed = typed[3..].to_vec();
        printed.extend(["one", "two", "three"]);
        let mut fourth = shown(4, 3, &printed);
        fourth.marks.wrapped = vec![5];
        let change = frame(&mut host, &fourth);
        assert_eq!(change["data"], format!("one\ntwo\nthree\n{END}"));
        assert_eq!(change["rows"]["lines"], 3);
        let shows = viewer.take(&change).unwrap().unwrap();
        assert_eq!(shows["data"], fourth.rows.text());
        assert_eq!(shows["wrapped"], json!([5]));

        // A box at the bottom stays there while the lines above it move.
        host.confirmed(4);
        let mut moves = printed[2..].to_vec();
        moves.insert(17, "four");
        moves.insert(18, "five");
        moves[19] = "three";
        let change = frame(&mut host, &shown(5, 5, &moves));
        assert!(change["rows"]["at"].as_array().unwrap().len() <= 3);
        // Another program has the whole screen, and later gives it back.
        host.confirmed(5);
        let other = shown(6, 5, &["~"; 20]);
        assert!(frame(&mut host, &other)["rows"]["base"].is_null());
        let back = frame(&mut host, &shown(7, 5, &moves));
        assert_eq!(
            (&back["rows"]["base"], &back["data"]),
            (&json!(5), &json!(END))
        );
    }

    #[test]
    fn a_screen_that_is_not_exactly_right_changes_nothing() {
        let mut host = Sent::default();
        let mut viewer = Screens::default();
        let first = shown(1, 0, &["one", "two", "three", "four"]);
        viewer.take(&frame(&mut host, &first)).unwrap().unwrap();
        host.confirmed(1);
        let second = shown(2, 0, &["one", "2", "three", "four"]);
        let right = frame(&mut host, &second);
        assert_eq!(right["rows"]["base"], 1);
        for (path, wrong) in [
            ("/data", json!("3\n\x1b[3;1H\x1b[?25h\x1b[1 q")),
            ("/data", json!("2\n\x1b[4;1H\x1b[?25h\x1b[1 q")),
            ("/data", json!("2")),
            ("/data", json!(format!("2\nmore\n{END}"))),
            ("/data", json!(7)),
            ("/size/cols", json!(81)),
            ("/size/rows", json!(5)),
            ("/size/rows", json!(90_000)),
            ("/rows/at", json!([2])),
            ("/rows/at", json!([4])),
            ("/rows/at", json!([])),
            ("/rows/base", json!(9)),
            ("/rows/base", Value::Null),
            ("/rows/sum", json!("")),
            ("/rows", json!("later")),
            ("/next", Value::Null),
        ] {
            let mut frame = right.clone();
            *frame.pointer_mut(path).unwrap() = wrong;
            assert!(viewer.take(&frame).is_err(), "{path}: {frame}");
        }
        let mut moved = right.clone();
        moved["rows"]["lines"] = json!(1);
        assert!(viewer.take(&moved).is_err());
        let mut twice = right.clone();
        twice["rows"]["at"] = json!([1, 1]);
        twice["data"] = json!(format!("2\n2\n{END}"));
        assert!(viewer.take(&twice).is_err());
        let shows = viewer.take(&right).unwrap().unwrap();
        assert_eq!(shows["data"], second.rows.text());
        // It can come again, and an earlier one says nothing new.
        host.clear();
        let again = viewer.take(&frame(&mut host, &second)).unwrap().unwrap();
        assert_eq!(again["data"], second.rows.text());
        assert!(viewer.take(&frame(&mut host, &first)).unwrap().is_none());
    }

    #[test]
    fn a_new_view_never_goes_on_from_a_screen_of_an_earlier_one() {
        let first = shown(1, 0, &["the first shell", "", ""]);
        let other = shown(1, 0, &["another shell", "", ""]);
        let second = shown(2, 0, &["the first shell", "$ ls", ""]);
        let (mut host, mut viewer) = (Sent::default(), Screens::default());
        viewer.take(&frame(&mut host, &first)).unwrap().unwrap();
        host.confirmed(1);
        let change = frame(&mut host, &second);
        assert_eq!(change["rows"]["base"], 1);
        // The numbers begin again with each start of the host.
        assert!(Screens::default().take(&change).is_err());
        let mut viewer = Screens::default();
        viewer
            .take(&frame(&mut Sent::default(), &other))
            .unwrap()
            .unwrap();
        assert!(viewer.take(&change).is_err());
        // Its new view of the terminal has no base, whatever the device says.
        let mut host = Sent::default();
        host.confirmed(1);
        assert!(frame(&mut host, &second)["rows"]["base"].is_null());
    }

    #[test]
    fn a_viewer_that_confirms_nothing_has_a_limit_on_both_sides() {
        let row = |step: u64, at: usize| format!("{step}-{at}-{}", "x".repeat(900));
        let (mut host, mut viewer) = (Sent::default(), Screens::default());
        for step in 1..60 {
            let rows: Vec<_> = (0..200).map(|at| row(step, at)).collect();
            let rows: Vec<_> = rows.iter().map(String::as_str).collect();
            let whole = frame(&mut host, &shown(step, 0, &rows));
            assert!(whole["rows"]["base"].is_null());
            viewer.take(&whole).unwrap().unwrap();
            for shelf in [&host.shelf, &viewer.0] {
                assert!(shelf.bytes() <= KEPT && shelf.0.len() <= SCREENS);
                assert_eq!(shelf.0.back().unwrap().number, step);
            }
        }
        // One that is gone here is no base any more.
        host.confirmed(2);
        assert_eq!(host.base, None);
        host.confirmed(59);
        assert_eq!((host.base, host.shelf.0.len()), (Some(59), 1));

        // Equal rows count once, so small changes never reach the limit.
        let rows: Vec<_> = (0..300).map(|at| row(0, at)).collect();
        let mut rows: Vec<_> = rows.iter().map(String::as_str).collect();
        let (mut host, mut viewer) = (Sent::default(), Screens::default());
        viewer
            .take(&frame(&mut host, &shown(1, 0, &rows)))
            .unwrap()
            .unwrap();
        host.confirmed(1);
        for step in 2..=11 {
            rows[step] = "changed";
            let change = frame(&mut host, &shown(step as u64, 0, &rows));
            assert_eq!(change["rows"]["base"], 1);
            viewer.take(&change).unwrap().unwrap();
        }
        assert_eq!((host.shelf.0.len(), viewer.0.0.len()), (11, 11));
        assert!(host.shelf.bytes() < 300 * 1_000);
        // Whatever the host still builds on is still here.
        let next = shown(12, 0, &rows);
        assert!(viewer.take(&frame(&mut host, &next)).unwrap().is_some());
    }

    #[test]
    fn a_host_that_sends_no_changes_shows_its_screens_as_before() {
        let old = json!({"lease": "a", "next": 4, "end": 4, "reset": true, "data": "$ "});
        let (frame, screens) = Screens::opened(&old).unwrap();
        assert!(matches!(frame, Cow::Borrowed(_)) && screens.is_none());
        let first = shown(4, 0, &["$ ", ""]);
        let mut new = frame_of_open(&first);
        let (frame, screens) = Screens::opened(&new).unwrap();
        assert_eq!(frame["data"], first.rows.text());
        assert_eq!(screens.unwrap().0.0.len(), 1);
        new["rows"]["sum"] = json!("wrong");
        assert!(Screens::opened(&new).is_err());
    }

    fn frame_of_open(first: &Shown) -> Value {
        let mut open = frame(&mut Sent::default(), first);
        open["changes"] = json!(CHANGES);
        open
    }
}
