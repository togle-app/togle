//! Plays back what real programs showed for real keys, as if they ran on a
//! computer far away.
//!
//! `recorded/` has only made-up words. Each line is a step: typed keys, or a
//! screen with the rows that changed. A row is a list of words. A pair also
//! has the number of their look, and the first line has all the looks.
use super::{
    Ahead,
    caret::{Caret, Found},
    keys::{self, Key},
    spot::Spot,
    words::Words,
};
use serde_json::Value;
use std::{
    mem,
    time::{Duration, Instant},
};
use togle_session::{Cell, CellStyle, ColorSource, Frame, Rgb};

/// In milliseconds. A key that is on its way shows up before this.
const LATEST: f64 = 1500.;
/// The other computer looks again this long after a key.
const LOOKS: f64 = 81.;

struct Recording {
    name: String,
    /// The empty screen.
    blank: Frame,
    /// With the milliseconds on the clock of the computer with the program.
    steps: Vec<(f64, Step)>,
    /// What the program showed with these screens.
    real: Vec<Seen>,
}

enum Step {
    Keys {
        text: String,
        /// The program shows none of it, for example because it asks for a
        /// password.
        hidden: bool,
    },
    Screen(Change),
}

/// What reaches the person who types, or leaves there.
enum Event {
    /// The step with this number.
    Step(usize),
    /// The other computer looked at this time. It says so only when its screen
    /// was still the one that it sent last.
    Still(f64),
}

struct Change {
    rows: Vec<(usize, Vec<Cell>)>,
    cursor: Option<(u16, u16)>,
}

/// The words in a box or in the row of the cursor.
#[derive(Clone)]
struct Seen {
    at: f64,
    words: Words,
    look: Look,
}

/// The row of the cursor cell by cell, its column, and all rows of the box
/// with their numbers.
type Look = (
    Vec<(String, u16, ColorSource)>,
    Option<usize>,
    Vec<(usize, String)>,
);

/// The way to that computer.
#[derive(Clone, Copy, Debug)]
struct Way {
    /// There and back, in milliseconds.
    delay: f64,
    /// A screen comes at most this often.
    every: f64,
    /// The other computer says how many keys the program has read.
    counts: bool,
}

/// What the person who types sees.
#[derive(Debug, Default)]
struct Outcome {
    letters: usize,
    at_once: usize,
    /// Letters that the program hides, and how many of them showed.
    hidden: usize,
    leaked: usize,
    /// Pictures that no real screen had after them.
    wrong: Vec<String>,
    /// Pictures that took back what the person had seen.
    back: Vec<String>,
    /// Pictures with a guess, and how many of them looked different on the
    /// real screen.
    guessed: usize,
    unlike: usize,
}

impl Change {
    fn apply(&self, frame: &mut Frame) {
        for (row, cells) in &self.rows {
            frame.rows[*row].clone_from(cells);
        }
        frame.cursor = self.cursor;
    }
}

impl Seen {
    /// None while the program hides its cursor.
    fn new(at: f64, spot: &Spot, frame: &Frame) -> Option<Self> {
        spot.col?;
        let rows = spot.place().map_or(0..0, |place| place.rows());
        let text = |y: usize| frame.rows[y].iter().map(|cell| cell.text.trim());
        let rows = rows.map(|y| (y, text(y).collect()));
        let look = |cell: &Cell| {
            let text = cell.text.trim().to_owned();
            (text, cell.style.flags, cell.style.foreground)
        };
        Some(Self {
            at,
            look: (
                spot.cells.iter().map(look).collect(),
                spot.col,
                rows.collect(),
            ),
            words: spot.bare.as_ref().unwrap_or(&spot.words).clone(),
        })
    }
}

fn recordings(text: &str) -> Vec<Recording> {
    let mut all: Vec<Recording> = Vec::new();
    let mut looks: Vec<Cell> = Vec::new();
    for line in text.lines() {
        let mut line: Value = serde_json::from_str(line).unwrap();
        if let Some(name) = line["name"].as_str() {
            let [cols, rows]: [usize; 2] = serde_json::from_value(line["size"].clone()).unwrap();
            all.push(Recording {
                name: name.into(),
                blank: Frame {
                    rows: vec![Vec::new(); rows],
                    background: Rgb(0, 0, 0),
                    cursor: None,
                },
                steps: Vec::new(),
                real: Vec::new(),
            });
            looks = serde_json::from_value(line["looks"].take()).unwrap();
            all.last_mut()
                .unwrap()
                .blank
                .rows
                .fill(vec![looks[0].clone(); cols]);
            continue;
        }
        let recording = all.last_mut().unwrap();
        let at = line["t"].as_f64().unwrap();
        if let Some(text) = line["keys"].as_str() {
            let hidden = line["hidden"] == true;
            let text = text.into();
            // The host said a moment later that it had them.
            recording.steps.push((at - 4., Step::Keys { text, hidden }));
            continue;
        }
        let cells = |words: &Value| {
            let look = &looks[words[1].as_u64().unwrap_or(0) as usize];
            let words = words.as_str().or_else(|| words[0].as_str()).unwrap();
            let cell = |letter: char| Cell {
                // The second half of a wide letter.
                text: String::from(letter).replace('\u{ffff}', ""),
                ..look.clone()
            };
            words.chars().map(cell).collect::<Vec<_>>()
        };
        let rows = line["rows"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(row, words)| {
                let mut cells: Vec<Cell> =
                    words.as_array().unwrap().iter().flat_map(cells).collect();
                cells.resize(recording.blank.rows[0].len(), looks[0].clone());
                (row.parse().unwrap(), cells)
            });
        let change = Change {
            rows: rows.collect(),
            cursor: serde_json::from_value(line["cursor"].take()).unwrap(),
        };
        recording.steps.push((at, Step::Screen(change)));
    }
    for recording in &mut all {
        recording.steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut frame = recording.blank.clone();
        for (at, step) in &recording.steps {
            if let Step::Screen(change) = step {
                change.apply(&mut frame);
                let spot = Spot::read(&frame);
                recording
                    .real
                    .extend(spot.and_then(|spot| Seen::new(*at, &spot, &frame)));
            }
        }
    }
    all
}

impl Recording {
    /// When each step reaches the person who types or leaves there, with its
    /// number.
    fn events(&self, way: Way) -> Vec<(f64, usize)> {
        let mut events = Vec::new();
        // The terminal opens before anyone can type. Keep the opening
        // screens in front of all keys, even on a slow connection.
        let mut opening = true;
        let mut waits: Option<usize> = None;
        let mut free = f64::MIN;
        for (number, (at, step)) in self.steps.iter().enumerate() {
            if opening && matches!(step, Step::Screen(_)) {
                events.push((at - way.delay / 2., number));
                continue;
            }
            opening = false;
            // Only the newest screen leaves when the way is free again.
            if let Some(screen) = waits.filter(|_| free <= *at) {
                events.push((free + way.delay / 2., screen));
                waits = None;
                free += way.every;
            }
            match step {
                Step::Keys { .. } => events.push((at - way.delay / 2., number)),
                Step::Screen(_) if free <= *at => {
                    events.push((at + way.delay / 2., number));
                    free = at + way.every;
                }
                Step::Screen(_) => waits = Some(number),
            }
        }
        events.extend(waits.map(|screen| (free + way.delay / 2., screen)));
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        events
    }

    /// The same steps, and the looks of a computer that counts the keys.
    fn everything(&self, way: Way) -> Vec<(f64, Event)> {
        let steps = self.events(way).into_iter();
        let mut events: Vec<_> = steps.map(|(at, step)| (at, Event::Step(step))).collect();
        for (at, step) in &self.steps {
            if way.counts && matches!(step, Step::Keys { .. }) {
                let at = at + LOOKS;
                events.push((at + way.delay / 2., Event::Still(at)));
            }
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        events
    }

    /// Whether the last of so many steps is the newest screen at this time.
    fn stands(&self, steps: usize, at: f64) -> bool {
        let screen = |(time, step): &(f64, Step)| *time <= at && matches!(step, Step::Screen(_));
        self.steps.iter().rposition(screen).map(|step| step + 1) == Some(steps)
    }

    /// How many bytes the program has had for 80 ms at this time.
    fn taken(&self, at: f64) -> u64 {
        let sent = self.steps.iter().take_while(|(key, _)| *key <= at - 80.);
        let bytes = sent.map(|(_, step)| match step {
            Step::Keys { text, .. } => text.len() as u64,
            Step::Screen(_) => 0,
        });
        bytes.sum()
    }
}

/// What the program itself showed, and how much of it the person has seen.
struct Real {
    screens: Vec<Seen>,
    now: usize,
}

/// These letters without the blanks.
fn solid<'a>(letters: impl Iterator<Item = &'a char>) -> String {
    letters.filter(|letter| !letter.is_whitespace()).collect()
}

fn whole(words: &Words) -> String {
    solid(words.before.iter().chain(words.after.iter().rev()))
}

impl Real {
    /// Goes on to the screen that has these words. None when they lie between
    /// two screens, because the program showed two letters at once.
    fn reach(&mut self, shown: &Seen, latest: f64) -> Result<Option<&Look>, &'static str> {
        let same = |real: &Seen| {
            shown.words.fit(&real.words, false) && real.words.fit(&shown.words, false)
        };
        let letters = solid(shown.words.before.iter());
        let grows = |from: &Seen, to: &Seen| {
            let [from, to] = [from, to].map(|seen| solid(seen.words.before.iter()));
            letters.starts_with(&from) && to.starts_with(&letters)
        };
        for at in self.now..self.screens.len() {
            let real = &self.screens[at];
            if real.at >= latest && at > self.now {
                break;
            }
            if same(real) {
                self.now = at;
                return Ok(Some(&self.screens[at].look));
            }
            let Some(next) = self.screens.get(at + 1).filter(|next| !same(next)) else {
                continue;
            };
            if grows(real, next) || grows(next, real) {
                // From here on it is one of the real ones.
                let at = at + 1;
                let next = next.at;
                self.screens.insert(
                    at,
                    Seen {
                        at: next,
                        ..shown.clone()
                    },
                );
                self.now = at;
                return Ok(None);
            }
        }
        let seen = self.screens[..self.now].iter().any(same);
        Err(if seen { "went back" } else { "wrong" })
    }

    /// Whether letters go away that the program has not deleted. Its cursor is
    /// hidden, so only the letters count.
    fn blinks(&self, before: &Words, shown: &Words, latest: f64) -> bool {
        let (before, shown) = (whole(before), whole(shown));
        let mut next = self.screens[self.now..]
            .iter()
            .take_while(|real| real.at < latest);
        let gone = before != shown && before.starts_with(&shown);
        gone && !next.any(|real| whole(&real.words) == shown)
    }
}

fn play(recording: &Recording, way: Way) -> Outcome {
    let start = Instant::now();
    let clock = |at: f64| start + Duration::from_secs_f64((at + 5000.) / 1000.);
    let mut events = recording.everything(way).into_iter().peekable();
    let mut real = Real {
        screens: recording.real.clone(),
        now: 0,
    };
    let mut outcome = Outcome::default();
    let mut ahead = Ahead::default();
    let mut frame = recording.blank.clone();
    // The steps that the frame has.
    let mut steps = 0;
    let mut before: Option<Words> = None;
    let mut row = 0;
    let mut wake: Option<f64> = None;
    loop {
        // The picture also changes when a guess is given up.
        let next = events.peek().map(|(at, _)| *at);
        let (now, event) = match (wake, next) {
            (Some(at), Some(next)) if at < next => (at, None),
            (_, Some(next)) => (next, events.next().map(|(_, event)| event)),
            (_, None) => break,
        };
        let step = match event {
            Some(Event::Step(step)) => Some(step),
            Some(Event::Still(at)) => {
                if recording.stands(steps, at) {
                    let taken = Some(recording.taken(at));
                    ahead.still(&frame, taken, clock(now));
                    // It also starts the timeout of the keys that it counts.
                    ahead.receipt(taken, clock(now));
                }
                None
            }
            None => None,
        };
        let mut letters = 0;
        let mut secret = false;
        match step.map(|step| (step, &recording.steps[step])) {
            Some((step, (at, Step::Screen(_)))) => {
                for (_, step) in &recording.steps[steps..=step] {
                    if let Step::Screen(change) = step {
                        change.apply(&mut frame);
                    }
                }
                steps = step + 1;
                let taken = way.counts.then(|| recording.taken(*at));
                ahead.came(&frame, taken, clock(now));
            }
            Some((_, (_, Step::Keys { text, hidden }))) => {
                if steps == 0 {
                    continue;
                }
                let keys = keys::read(text).into_iter();
                letters = keys
                    .filter(|(key, _)| matches!(key, Key::Letter(_)))
                    .count();
                secret = *hidden;
                ahead.typed(&frame, text, clock(now));
            }
            None => {}
        }
        let left = ahead.changes_in(clock(now));
        wake = left.map(|left| now + left.as_secs_f64() * 1000. + 0.01);
        let edit = ahead.edit(&frame, clock(now));
        let mut edit = edit.map(|edit| (edit.rows.to_vec(), edit.cursor));
        let guessed = edit.is_some();
        let mut swap = |frame: &mut Frame| {
            if let Some((rows, cursor)) = &mut edit {
                for (row, cells) in rows {
                    mem::swap(&mut frame.rows[*row], cells);
                }
                mem::swap(&mut frame.cursor, cursor);
            }
        };
        swap(&mut frame);
        let spot = Spot::read(&frame)
            .or_else(|| Spot::row(&frame.rows, row, None))
            .unwrap();
        let shown = Seen::new(now, &spot, &frame);
        swap(&mut frame);
        let latest = now + way.delay + LATEST;
        let Some(shown) = shown else {
            let blinks = |before: &Words| real.blinks(before, &spot.words, latest);
            if before.as_ref().is_some_and(blinks) {
                let note = format!("{} {way:?} at {now:.0}: blinks", recording.name);
                outcome.back.push(note);
            }
            continue;
        };
        row = spot.row;
        let changed = before
            .as_ref()
            .is_none_or(|before| !before.equal(&shown.words));
        let (typed, showed) = match secret {
            true => (&mut outcome.hidden, &mut outcome.leaked),
            false => (&mut outcome.letters, &mut outcome.at_once),
        };
        *typed += letters;
        *showed += if changed { letters } else { 0 };
        if !changed {
            continue;
        }
        match real.reach(&shown, latest) {
            Ok(Some(look)) if guessed => {
                outcome.guessed += 1;
                outcome.unlike += usize::from(*look != shown.look);
            }
            Ok(_) => {}
            Err(what) => {
                let words = |words: &Words| words.before.iter().collect::<String>();
                let list = match what {
                    "wrong" => &mut outcome.wrong,
                    _ => &mut outcome.back,
                };
                list.push(format!(
                    "{} {way:?} at {now:.0}: {:?} after {:?}",
                    recording.name,
                    words(&shown.words),
                    before.as_ref().map(words),
                ));
            }
        }
        before = Some(shown.words);
    }
    outcome
}

/// There and back over near and far ways, in milliseconds.
const DELAYS: [f64; 6] = [0., 50., 150., 400., 800., 3000.];

/// Plays each recording over these ways, prints what came of it, and returns
/// the sum.
fn replay(program: &str, text: &str, delays: &[f64]) -> Outcome {
    let recordings = recordings(text);
    let mut all = Outcome::default();
    for &delay in delays {
        let mut sum = Outcome::default();
        for (every, counts) in [(0., true), (100., false)] {
            // Slow links in the live protocol and in older polling peers.
            if delay == 800. && !counts || delay == 3000. && counts {
                continue;
            }
            for recording in &recordings {
                let way = Way {
                    delay,
                    every,
                    counts,
                };
                sum.add(play(recording, way));
            }
        }
        println!(
            "{program}, {delay} ms: {} letters, {} at once, {} later, {} wrong, {} taken back, {} of {} hidden ones shown",
            sum.letters,
            sum.at_once,
            sum.letters - sum.at_once,
            sum.wrong.len(),
            sum.back.len(),
            sum.leaked,
            sum.hidden,
        );
        all.add(sum);
    }
    assert_eq!(all.wrong, [""; 0]);
    assert_eq!(all.back, [""; 0]);
    assert_eq!(all.leaked, 0);
    all
}

impl Outcome {
    fn add(&mut self, other: Self) {
        self.letters += other.letters;
        self.at_once += other.at_once;
        self.hidden += other.hidden;
        self.leaked += other.leaked;
        self.wrong.extend(other.wrong);
        self.back.extend(other.back);
        self.guessed += other.guessed;
        self.unlike += other.unlike;
    }
}

/// Most letters show at once, and look the way the program draws them.
fn assert_quick(seen: &Outcome, share: usize) {
    assert!(seen.at_once * 100 > seen.letters * share, "{seen:?}");
    assert!(seen.unlike * 20 < seen.guessed, "{seen:?}");
}

#[test]
fn claude_code_never_takes_a_letter_back() {
    let seen = replay(
        "Claude Code",
        include_str!("recorded/claude.jsonl"),
        &DELAYS,
    );
    assert_quick(&seen, 80);
}

#[test]
fn codex_never_takes_a_letter_back() {
    let seen = replay("Codex", include_str!("recorded/codex.jsonl"), &DELAYS);
    assert_quick(&seen, 80);
}

/// Its box looks like no other one, so its prompt counts as a row of a shell.
#[test]
fn a_box_that_nobody_knows_is_as_quick_as_a_shell() {
    let hermes = include_str!("recorded/hermes.jsonl");
    let seen = replay("Hermes", hermes, &DELAYS[..4]);
    // Only the color of a letter is another one for a moment.
    assert!(seen.at_once * 100 > seen.letters * 90, "{seen:?}");
}

/// On a phone a message soon has several rows, and a command too. These are
/// the versions of December 2026.
#[test]
fn letters_show_at_once_in_all_rows_on_a_phone() {
    for (program, text) in [
        ("Claude Code", include_str!("recorded/claude-phone.jsonl")),
        ("Codex", include_str!("recorded/codex-phone.jsonl")),
        ("Grok", include_str!("recorded/grok-phone.jsonl")),
    ] {
        assert_quick(&replay(program, text, &DELAYS), 95);
    }
    // Here someone types on before the prompt is back.
    let shells = include_str!("recorded/shells-phone.jsonl");
    let seen = replay("Shells", shells, &DELAYS[..4]);
    assert_quick(&seen, 90);
    assert!(seen.hidden > 400, "{seen:?}");
}

/// Where the next letter appears on each screen.
fn carets(text: &str, mut see: impl FnMut(&Frame, Found)) {
    for recording in recordings(text) {
        let mut caret = Caret::default();
        let mut frame = recording.blank.clone();
        for (at, step) in &recording.steps {
            if let Step::Screen(change) = step {
                change.apply(&mut frame);
                see(&frame, caret.find(&frame, at / 1000.).unwrap());
            }
        }
    }
}

#[test]
fn the_next_letter_has_a_place_while_a_program_hides_its_cursor() {
    let (mut hidden, mut drawn) = (0, 0);
    carets(include_str!("recorded/claude.jsonl"), |frame, found| {
        let (x, y) = found.at;
        if frame.cursor.is_none() {
            let cell = &frame.rows[usize::from(y)][usize::from(x)];
            hidden += 1;
            drawn += usize::from(cell.style.has(CellStyle::INVERSE));
        } else {
            assert_eq!(frame.cursor, Some(found.at));
        }
    });
    // A list of answers has no cursor at all.
    assert_eq!((hidden, drawn), (895, 894));
    let mut last = None;
    for text in [
        include_str!("recorded/codex.jsonl"),
        include_str!("recorded/shells.jsonl"),
    ] {
        carets(text, |frame, found| {
            last = frame.cursor.or(last);
            assert_eq!(Some(found.at), last);
        });
    }
}

#[test]
fn a_shell_never_shows_a_letter_that_it_hides() {
    let seen = replay("Shells", include_str!("recorded/shells.jsonl"), &DELAYS);
    assert!(seen.hidden > 500, "{seen:?}");
    assert!(seen.at_once * 2 > seen.letters, "{seen:?}");
}
