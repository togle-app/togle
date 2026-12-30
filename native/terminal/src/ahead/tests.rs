//! What someone sees who types into a program on another computer.
use super::*;
use togle_session::{CellStyle, Rgb};

const COLS: usize = 40;
const ROWS: usize = 9;
/// The row of a message that has only one.
const MESSAGE: usize = ROWS - 3;

impl Ahead {
    /// The screen that someone sees: `frame` with what was typed.
    fn screen(&self, frame: &Frame, now: Instant) -> Option<Frame> {
        let edit = self.edit(frame, now)?;
        let mut rows = frame.rows.clone();
        for (row, cells) in edit.rows {
            rows[*row].clone_from(cells);
        }
        Some(Frame {
            rows,
            background: frame.background,
            cursor: edit.cursor,
        })
    }
}

/// Rows of a screen. `|` is the cursor, and faint words are in `{` and `}`.
fn screen(rows: &[&str], drawn: bool) -> Frame {
    let cell = |text: &str, flags: u16| Cell {
        style: CellStyle {
            flags,
            ..Default::default()
        },
        text: text.into(),
        foreground: Rgb(255, 255, 255),
        background: Rgb(0, 0, 0),
        selected: false,
    };
    let mut cursor = None;
    let mut read = |(y, row): (usize, &&str)| {
        let mut cells: Vec<Cell> = Vec::new();
        let mut flags = 0;
        for letter in row.chars() {
            match letter {
                '|' => cursor = Some((cells.len(), y)),
                '{' => flags = CellStyle::FAINT,
                '}' => flags = 0,
                '中' => cells.extend([cell("中", flags), cell("", flags)]),
                _ => cells.push(cell(&letter.to_string(), flags)),
            }
        }
        cells.resize(COLS, cell("", 0));
        cells
    };
    let mut rows: Vec<_> = rows.iter().enumerate().map(&mut read).collect();
    if let Some((x, y)) = cursor.filter(|_| drawn) {
        rows[y][x].style.flags = CellStyle::INVERSE;
        cursor = None;
    }
    Frame {
        rows,
        background: Rgb(0, 0, 0),
        cursor: cursor.map(|(x, y)| (x as u16, y as u16)),
    }
}

/// Claude Code with this message in its box. It draws its cursor itself.
fn claude(message: &str) -> Frame {
    claude_with(message, "⏵⏵ accept edits on (shift+tab to cycle)")
}

fn claude_with(message: &str, footer: &str) -> Frame {
    boxed(&format!("❯ {message}"), footer, true)
}

fn codex(message: &str) -> Frame {
    boxed(&format!("› {message}"), "? for shortcuts", false)
}

fn boxed(message: &str, footer: &str, drawn: bool) -> Frame {
    let rule = "─".repeat(COLS);
    let footer = format!("  {footer}");
    let mut rows = vec![rule.as_str()];
    rows.extend(message.split('\n'));
    rows.extend([rule.as_str(), &footer]);
    let mut above = vec![""; ROWS - rows.len()];
    above[0] = "● Done.";
    screen(&[above, rows].concat(), drawn)
}

/// Grok with this message in its box. It has an edge on every side.
fn framed(message: &str) -> Frame {
    let mut rows = vec![format!("  ╭{}╮", "─".repeat(COLS - 6))];
    for (y, row) in message.split('\n').enumerate() {
        let mark = if y == 0 { "❯ " } else { "  " };
        let row = row.strip_prefix("  ").unwrap_or(row);
        let count = row
            .chars()
            .filter(|c| !matches!(c, '|' | '{' | '}'))
            .count();
        rows.push(format!("  │ {mark}{row}{}│", " ".repeat(COLS - 9 - count)));
    }
    rows.push(format!("  ╰{} Model ─╯", "─".repeat(COLS - 14)));
    rows.extend([String::new(), "  Enter:send".into(), String::new()]);
    let mut all = vec![String::new(); ROWS + 3 - rows.len()];
    all[0] = "● Done.".into();
    all.extend(rows);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    screen(&all, false)
}

/// The cursor, or the cell in inverse video that a program draws.
fn caret(frame: &Frame) -> Option<(usize, usize)> {
    let inverse = |cell: &Cell| cell.style.has(CellStyle::INVERSE);
    let mut rows = frame.rows.iter().enumerate();
    let drawn = rows.find_map(|(y, row)| Some((row.iter().position(inverse)?, y)));
    let cursor = frame.cursor.map(|(x, y)| (x.into(), y.into()));
    cursor.or(drawn)
}

/// The words of all rows.
fn text(frame: &Frame) -> Vec<String> {
    let row = |row: &Vec<Cell>| {
        let cells = row.iter().map(|cell| match cell.text.as_str() {
            "" => " ",
            text => text,
        });
        cells.collect::<String>().trim_end().to_owned()
    };
    frame.rows.iter().map(row).collect()
}

fn shell(row: &str) -> Frame {
    screen(&["total 0", row, ""], false)
}

/// A person who types, and the newest real screen.
struct Desk {
    ahead: Ahead,
    real: Frame,
    now: Instant,
    sent: usize,
}

impl Desk {
    fn new(real: Frame) -> Self {
        let mut desk = Self {
            ahead: Ahead::default(),
            real,
            now: Instant::now(),
            sent: 0,
        };
        desk.ahead.came(&desk.real, Some(0), desk.now);
        desk
    }

    /// Returns the row of the cursor right after these keys.
    fn types(&mut self, keys: &str) -> String {
        self.sent += keys.len();
        self.ahead.typed(&self.real, keys, self.now);
        self.sees()
    }

    /// A screen comes that was read when the program had all keys.
    fn gets(&mut self, real: Frame) -> String {
        self.gets_with(real, Some(self.sent))
    }

    fn gets_with(&mut self, real: Frame, taken: Option<usize>) -> String {
        self.real = real;
        let taken = taken.map(|taken| taken as u64);
        self.ahead.came(&self.real, taken, self.now);
        self.sees()
    }

    /// The other computer looks again after so many bytes, and still has this
    /// screen.
    fn stands(&mut self, taken: usize) -> String {
        let taken = Some(taken as u64);
        self.ahead.still(&self.real, taken, self.now);
        self.ahead.receipt(taken, self.now);
        self.sees()
    }

    fn waits(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self
    }

    fn sees(&self) -> String {
        let guess = self.ahead.screen(&self.real, self.now);
        let frame = guess.as_ref().unwrap_or(&self.real);
        let Some((x, y)) = caret(frame) else {
            return "no cursor".into();
        };
        let words = |cells: &[Cell]| {
            let words = cells.iter().map(|cell| match cell.text.as_str() {
                "" => " ",
                text => text,
            });
            words.collect::<String>()
        };
        let row = &frame.rows[y];
        format!("{}|{}", words(&row[..x]), words(&row[x..]))
            .trim_end()
            .into()
    }

    /// The whole screen that someone sees.
    fn screen(&self) -> Frame {
        let guess = self.ahead.screen(&self.real, self.now);
        guess.unwrap_or_else(|| self.real.clone())
    }

    /// Whether it is the one that comes, up to the rows above the box.
    fn looks_like(&self, real: &Frame) {
        let seen = self.screen();
        let from = real.rows.len() - 7;
        assert_eq!(text(&seen)[from..], text(real)[from..]);
        assert_eq!(caret(&seen), caret(real), "{:?}", text(real));
    }

    fn guesses(&self) -> bool {
        self.ahead.screen(&self.real, self.now).is_some()
    }
}

#[test]
fn a_letter_shows_at_once_in_the_empty_box_of_an_agent() {
    let hermes = |words: &str| screen(&[" ─ ready │ gpt-5.4 │ 18s", &format!(" ❯ {words}")], false);
    for (empty, row) in [
        (claude("|"), "❯ "),
        (claude("|{Try \"fix the tests\"}"), "❯ "),
        (codex("|"), "› "),
        (codex("|{Ask Codex to do anything}"), "› "),
        (hermes("|"), " ❯ "),
    ] {
        let mut desk = Desk::new(empty);
        assert_eq!(desk.types("h"), format!("{row}h|"));
        assert_eq!(desk.types("ow"), format!("{row}how|"));
        assert_eq!(desk.types("\x7f"), format!("{row}ho|"));
    }
}

#[test]
fn the_real_letters_take_the_place_of_the_guessed_ones() {
    for program in [claude, codex] {
        let mut desk = Desk::new(program("|"));
        let row = desk.types("hi");
        // This screen left before the first letter got there.
        assert_eq!(desk.waits(60).gets_with(program("|"), Some(0)), row);
        assert_eq!(desk.waits(20).gets_with(program("h|"), Some(0)), row);
        assert!(desk.guesses());
        assert_eq!(desk.waits(80).gets(program("hi|")), row);
        assert!(!desk.guesses());
    }
}

#[test]
fn committing_text_and_enter_in_one_frame_sends_the_whole_line() {
    for (program, row) in [(claude as fn(&str) -> Frame, "❯ |"), (codex, "› |")] {
        let mut desk = Desk::new(program("|"));
        desk.types("r");
        assert_eq!(desk.types("un work\r"), row);
        desk.ahead.receipt(Some(9), desk.now);
        for part in ["|", "r|", "run |", "ru|", "|", "run w|", "run work|"] {
            assert_eq!(
                desk.waits(58).gets_with(program(part), Some(0)),
                row,
                "{part}"
            );
        }
        desk.waits(80).gets_with(program("|"), Some(9));
        assert!(!desk.guesses());
        assert!(desk.ahead.open.is_empty());
        // A fully assembled command might go directly to output.
        let mut whole = Desk::new(program("|"));
        whole.types("run work\r");
        assert!(!whole.guesses());
        assert_eq!(whole.waits(60).gets_with(program("r|"), Some(0)), row);
        assert_eq!(whole.waits(60).gets_with(program("ru|"), Some(2)), row);
        whole.waits(60).gets_with(program("|"), Some(9));
        assert!(!whole.guesses());
    }
    for prompt in ["Password: |", "Continue (y/n)? |", "Pin: |"] {
        let mut desk = Desk::new(shell(prompt));
        assert_eq!(desk.types("yes\r"), prompt);
        assert!(!desk.guesses());
    }
}

#[test]
fn receipts_dont_turn_the_old_empty_box_into_a_submission() {
    for program in [claude, codex] {
        let mut desk = Desk::new(program("|"));
        desk.types("run now");
        let row = desk.types("\r");
        assert_eq!(desk.waits(80).gets_with(program("|"), Some(2)), row);
        desk.waits(40);
        desk.ahead.receipt(Some(8), desk.now);
        assert_eq!(desk.sees(), row);
        assert_eq!(desk.types("s"), row);
        for part in ["r|", "ru|", "run |", "run n|", "run now|"] {
            assert_eq!(desk.waits(120).gets_with(program(part), Some(8)), row);
        }
        // It doesn't take the message, so the words are back.
        assert!(desk.waits(2000).sees().ends_with("run now|"));
        // The new question gets the next key, even with a receipt for Enter.
        desk.gets_with(shell("Password: |"), Some(8));
        assert_eq!(desk.types("ecret"), "Password: |");
        assert!(!desk.guesses());
        assert!(desk.ahead.open.iter().all(|open| open.key == Key::Other));
    }
}

#[test]
fn a_moving_echo_keeps_the_rest_of_its_burst_on_screen() {
    for program in [claude, codex] {
        for counts in [true, false] {
            let mut desk = Desk::new(program("|"));
            // First teach it that the peer is usually fast.
            desk.types("x");
            desk.waits(20).gets_with(program("x|"), counts.then_some(1));
            desk.types("seg");
            desk.types("ment");
            let row = desk.types(" two");
            let taken = counts.then_some(desk.sent);
            desk.waits(180);
            for part in ["xs|", "xseg|", "xsegmen|", "xsegment t|"] {
                assert_eq!(desk.gets_with(program(part), taken), row, "{part}");
                assert_eq!(desk.waits(480).sees(), row, "{part}");
            }
            assert_eq!(desk.gets_with(program("xsegment two|"), taken), row);
            assert!(!desk.guesses());
            assert!(desk.ahead.open.is_empty());
        }
    }
}

#[test]
fn a_box_keeps_letters_until_a_slow_agent_paints_them() {
    for program in [claude, codex] {
        // The other computer usually is fast.
        let fast = || {
            let mut desk = Desk::new(program("|"));
            desk.types("x");
            desk.waits(20).gets(program("x|"));
            desk
        };
        let mut desk = fast();
        desk.types("seg");
        let row = desk.types("ment");
        let sent = desk.sent;
        assert_eq!(desk.waits(90).stands(sent), row);
        assert_eq!(desk.waits(1100).sees(), row);
        assert_eq!(desk.gets(program("xsegment|")), row);
        assert!(!desk.guesses());
        // A letter that never comes goes away a little later.
        let mut desk = fast();
        desk.types("y");
        desk.waits(90).stands(2);
        assert!(desk.waits(1190).guesses());
        assert!(!desk.waits(20).guesses());
    }
    // Any program can hide the letters in its row.
    let mut desk = Desk::new(shell("$ |"));
    desk.types("e");
    desk.waits(20).gets(shell("$ e|"));
    assert_eq!(desk.types("c"), "$ ec|");
    desk.waits(90).stands(2);
    assert!(desk.waits(390).guesses());
    assert!(!desk.waits(20).guesses());
}

#[test]
fn stalled_echoes_and_receipts_dont_postpone_expiry() {
    let mut desk = Desk::new(codex("|"));
    desk.types("abcde");
    desk.waits(80).gets_with(codex("a|"), Some(2));
    let until = desk.now + desk.ahead.changes_in(desk.now).unwrap();
    for count in [3, 4, 5] {
        desk.waits(60);
        desk.ahead.receipt(Some(count), desk.now);
        desk.waits(60).gets_with(codex("a|"), Some(count as usize));
        assert_eq!(desk.now + desk.ahead.changes_in(desk.now).unwrap(), until);
    }
    desk.now = until;
    assert_eq!(desk.sees(), "› a|");
    assert_eq!(desk.gets(codex("a|")), "› a|");
    assert!(!desk.guesses());
}

#[test]
fn uncounted_redraws_cannot_extend_or_revive_an_acknowledged_guess() {
    for program in [claude, codex] {
        for redraw_before_expiry in [true, false] {
            let mut desk = Desk::new(program("|"));
            desk.gets_with(program("|"), None);
            let predicted = desk.types("x");
            assert!(desk.guesses());
            desk.waits(100);
            desk.ahead.receipt(Some(1), desk.now);
            let due = desk.now + desk.ahead.changes_in(desk.now).unwrap();
            if redraw_before_expiry {
                desk.now = due - Duration::from_millis(50);
                desk.gets_with(program("|"), None);
                desk.ahead.receipt(Some(1), desk.now);
                assert_eq!(desk.sees(), predicted);
                assert_eq!(desk.now + desk.ahead.changes_in(desk.now).unwrap(), due);
            }
            desk.now = due;
            assert!(!desk.guesses());
            // A paired view can repeat the latest receipt after every
            // redraw, even when its host lacks per-screen byte counts.
            for count in [None, Some(0), None] {
                desk.waits(100).gets_with(program("|"), count);
                desk.ahead.receipt(Some(1), desk.now);
                assert!(!desk.guesses());
                assert_eq!(desk.ahead.taken, Some(1));
                assert_eq!(desk.ahead.shown, count.map(|n| n as u64));
            }
            assert!(desk.ahead.open.is_empty());
        }
    }
}

#[test]
fn a_receipt_before_uncounted_pixels_cannot_confirm_enter_for_the_next_answer() {
    let mut desk = Desk::new(claude("run|"));
    desk.types("\r");
    desk.ahead.receipt(Some(1), desk.now);
    desk.waits(40).gets_with(claude("|"), None);
    assert_eq!(desk.ahead.taken, Some(1));
    assert_eq!(desk.ahead.shown, None);
    assert_eq!(desk.types("answer"), "❯ |");
    assert!(!desk.guesses());
    desk.waits(40).gets_with(shell("Password: |"), None);
    assert!(desk.ahead.open.iter().all(|open| open.key == Key::Other));
}

#[test]
fn receipts_time_out_the_visible_key_without_rebuilding_the_row() {
    let mut desk = Desk::new(codex("|"));
    // The first three bytes only report focus. The visible key comes later.
    assert_eq!(desk.types("\x1b[Ix"), "› x|");
    let cells = desk.ahead.edit(&desk.real, desk.now).unwrap().rows.as_ptr();
    desk.waits(90);
    desk.ahead.receipt(Some(3), desk.now);
    assert!(desk.ahead.changes_in(desk.now).is_none());
    desk.waits(90);
    desk.ahead.receipt(Some(4), desk.now);
    assert_eq!(
        desk.ahead.edit(&desk.real, desk.now).unwrap().rows.as_ptr(),
        cells
    );
    let left = desk.ahead.changes_in(desk.now).unwrap();
    assert!(left <= Duration::from_secs(2));
    desk.now += left;
    assert_eq!(desk.sees(), "› |");
}

#[test]
fn a_redraw_can_repaint_a_shorter_prefix_but_cannot_replay_a_submission() {
    for program in [claude, codex] {
        let mut desk = Desk::new(program("|"));
        let row = desk.types("read");
        assert_eq!(desk.waits(30).gets_with(program("rea|"), Some(0)), row);
        assert_eq!(desk.waits(20).gets_with(program("r|"), Some(1)), row);
        let longer = desk.types(" more");
        assert!(longer.ends_with("read more|"));
        assert_eq!(desk.waits(40).gets_with(program("|"), Some(2)), longer);
        assert_eq!(
            desk.waits(40).gets_with(program("read m|"), Some(5)),
            longer
        );
        assert_eq!(desk.waits(80).gets(program("read more|")), longer);
        assert!(!desk.guesses());
        assert_eq!(desk.waits(10).gets(program("read|")), longer);
        assert_eq!(desk.waits(10).gets(program("read more|")), longer);
        let sent = desk.types("\r");
        assert_eq!(desk.waits(10).gets_with(program("read|"), Some(9)), sent);
        desk.waits(80).gets(program("|"));
        assert!(!desk.guesses());
        assert!(desk.ahead.open.is_empty());
    }
}

#[test]
fn a_redraw_cannot_hide_an_edit_a_new_prompt_or_a_concealed_cell() {
    let mut desk = Desk::new(codex("old |"));
    desk.types("abcd");
    desk.waits(30).gets_with(codex("old ab|"), Some(2));
    assert_eq!(desk.waits(10).gets_with(codex("ol|"), Some(2)), "› ol|");
    assert!(!desk.guesses());
    desk.waits(10).gets_with(codex("old ab|"), Some(2));
    let mut hidden = codex("old a|");
    hidden.rows[MESSAGE][7].style.flags |= CellStyle::HIDDEN;
    desk.waits(10).gets_with(hidden, Some(2));
    desk.types("secret");
    assert!(!desk.guesses());
    assert!(desk.ahead.open.iter().all(|open| open.key == Key::Other));

    let mut desk = Desk::new(codex("|"));
    desk.types("abc");
    desk.gets(codex("abc|"));
    assert_eq!(desk.types("\x7f"), "› ab|");
    assert_eq!(desk.gets(codex("ab|")), "› ab|");
    assert!(!desk.guesses());
}

#[test]
fn a_proven_shell_echo_survives_a_brief_redraw_only() {
    let mut desk = Desk::new(shell("$ |"));
    assert_eq!(desk.types("e"), "$ |");
    desk.waits(30).gets(shell("$ e|"));
    assert_eq!(desk.types("cho"), "$ echo|");
    assert_eq!(desk.waits(60).gets(shell("$ ec|")), "$ echo|");
    assert_eq!(desk.waits(20).gets(shell("$ e|")), "$ echo|");
    assert_eq!(desk.types(" word"), "$ echo word|");
    assert_eq!(desk.waits(60).gets(shell("$ echo word|")), "$ echo word|");
    assert!(!desk.guesses());
    assert_eq!(desk.waits(20).gets(shell("$ echo |")), "$ echo word|");
    desk.now += DRAWS;
    assert_eq!(desk.sees(), "$ echo |");
    assert_eq!(desk.gets(shell("$ echo |")), "$ echo |");
    assert!(!desk.guesses());
}

#[test]
fn progress_with_a_lagging_cursor_is_not_one_long_torn_frame() {
    for program in [claude, codex] {
        let mut desk = Desk::new(program("|"));
        let row = desk.types("abcdef");
        for part in ["|a", "a|b", "ab|c", "abc|d", "abcd|e"] {
            assert_eq!(desk.waits(150).gets_with(program(part), Some(0)), row);
            let edit = desk.ahead.edit(&desk.real, desk.now).unwrap();
            let inverse = edit.rows[0]
                .1
                .iter()
                .filter(|cell| cell.style.has(CellStyle::INVERSE));
            assert_eq!(inverse.count() + usize::from(edit.cursor.is_some()), 1);
        }
        assert_eq!(desk.waits(150).gets(program("abcdef|")), row);
        assert!(!desk.guesses());
    }
}

#[test]
fn a_shorter_redraw_switching_caret_styles_still_has_one_caret() {
    // The same prompt can temporarily report a hardware cursor while
    // repainting a line it normally marks with an inverse-video cell.
    let hardware = |words: &str| {
        let mut frame = claude(&format!("{words}|"));
        let x = 2 + words.len();
        frame.rows[MESSAGE][x].style.flags &= !CellStyle::INVERSE;
        frame.cursor = Some((x as u16, MESSAGE as u16));
        frame
    };
    let mut desk = Desk::new(claude("|"));
    let row = desk.types("abc");
    assert_eq!(desk.waits(30).gets_with(claude("ab|"), Some(2)), row);
    let shown = desk.waits(20).gets_with(hardware("a"), Some(2));
    let edit = desk.ahead.edit(&desk.real, desk.now).unwrap();
    let inverse = edit.rows[0]
        .1
        .iter()
        .enumerate()
        .filter_map(|(x, cell)| cell.style.has(CellStyle::INVERSE).then_some(x));
    let inverse = inverse.collect::<Vec<_>>();
    assert_eq!(inverse.len() + usize::from(edit.cursor.is_some()), 1);
    assert_eq!(inverse, [5]);
    assert_eq!(shown, row);
    let mut moved = desk.real.clone();
    moved.cursor = Some((0, 0));
    assert!(desk.ahead.edit(&moved, desk.now).is_none());
    assert_eq!(desk.waits(20).gets(hardware("abc")), row);
    assert!(!desk.guesses());
    assert_eq!(desk.real.cursor, Some((5, MESSAGE as u16)));
}

#[test]
fn a_guess_looks_like_typed_text_and_carries_the_drawn_cursor() {
    let mut desk = Desk::new(claude("|{Try \"fix the tests\"}"));
    desk.types("h");
    let seen = desk.ahead.screen(&desk.real, desk.now).unwrap();
    let flags = |x: usize| seen.rows[MESSAGE][x].style.flags;
    assert_eq!((flags(2), flags(3), flags(4)), (0, CellStyle::INVERSE, 0));
    assert_eq!(seen.cursor, None);

    let mut desk = Desk::new(codex("|"));
    desk.types("h");
    let seen = desk.ahead.screen(&desk.real, desk.now).unwrap();
    assert_eq!(seen.cursor, Some((3, MESSAGE as u16)));
}

#[test]
fn an_agent_that_works_takes_no_letter_back() {
    let mut desk = Desk::new(claude("|"));
    desk.types("wait");
    for (up, spinner) in ["✻ Cooking…", "✶ Cooking…", "* Cooking…"]
        .iter()
        .enumerate()
    {
        let mut working = claude("|");
        working.rows[0] = screen(&[spinner], false).rows.remove(0);
        // The box can move while the answer changes.
        working.rows[1..].rotate_left(up);
        let seen = desk.waits(100).gets_with(working, Some(0));
        assert_eq!(seen, "❯ wait|", "{spinner}");
    }
}

#[test]
fn a_password_never_shows() {
    for prompt in [
        "Password: |",
        "Enter passphrase for key: |",
        "|",
        "[sudo] password for me: |",
    ] {
        let mut desk = Desk::new(shell(prompt));
        for letter in ["o", "p", "e", "n", " ", "1", "\x7f"] {
            assert_eq!(desk.waits(100).types(letter), prompt);
            assert_eq!(desk.waits(100).gets(shell(prompt)), prompt);
        }
    }
    // This one shows a star for each letter.
    let mut desk = Desk::new(shell("Secret: |"));
    desk.types("*");
    desk.gets(shell("Secret: *|"));
    assert_eq!(desk.types("ab"), "Secret: *|");
}

#[test]
fn an_agent_box_or_partial_echo_is_not_proof_in_a_private_prompt() {
    for frame in [
        claude("Enter passphrase: |"),
        codex("API key: |"),
        codex("{Paste your access token}|"),
        claude_with("|", "Enter one-time code"),
        screen(&["─ ready │ local", "❯ Password: |"], false),
    ] {
        let mut desk = Desk::new(frame);
        let before = desk.sees();
        assert_eq!(desk.types("abc"), before);
        assert!(!desk.guesses());
        assert!(desk.ahead.open.iter().all(|item| item.key == Key::Other));
        assert_eq!(desk.ahead.sent, 3);
    }
    for label in ["Secret", "Access token", "Verification code", "PIN"] {
        let mut desk = Desk::new(shell(&format!("{label}: |")));
        desk.types("a");
        let prompt = format!("{label}: a|");
        desk.gets(shell(&prompt));
        assert_eq!(desk.types("rest"), prompt);
        assert!(!desk.guesses());
    }
    let mut desk = Desk::new(codex("Fix password reset|"));
    assert_eq!(desk.types(" now"), "› Fix password reset now|");
}

#[test]
fn a_concealed_cell_revokes_an_existing_preview_even_if_the_text_did_not_change() {
    let mut desk = Desk::new(codex("key|"));
    assert_eq!(desk.types("a"), "› keya|");
    let mut hidden = desk.real.clone();
    hidden.rows[MESSAGE][5].style.flags |= CellStyle::HIDDEN;
    assert!(desk.ahead.edit(&hidden, desk.now).is_none());
    desk.gets_with(hidden, Some(0));
    desk.types("do not preview");
    assert!(!desk.guesses());
    assert!(desk.ahead.open.iter().all(|item| item.key == Key::Other));
}

#[test]
fn a_new_prompt_cannot_borrow_the_previous_prompts_echo() {
    for password in ["Password: |", "Enter access token: |"] {
        let mut desk = Desk::new(shell("$ |"));
        desk.types("a");
        desk.waits(50).gets(shell("$ a|"));
        // The old prompt is still in the scrollback on screen while the
        // next program asks for a secret on a different row.
        desk.gets(screen(&["total 0", "$ a", password], false));
        assert_eq!(desk.types("secret"), password);
        assert!(!desk.guesses());

        let mut desk = Desk::new(shell("$ |"));
        desk.types("a");
        desk.waits(50).gets(shell("$ a|"));
        desk.gets(screen(&["total 0", "$ a", "Sign in"], false));
        assert_eq!(desk.types("secret"), "no cursor");

        let mut desk = Desk::new(shell("$ |"));
        desk.types("a");
        desk.waits(50).gets(shell("$ a|"));
        // The old program hid the cursor, then left a different prompt.
        desk.gets(shell("loading"));
        desk.waits(500).gets(shell("loading"));
        desk.gets(shell(password));
        assert_eq!(desk.types("secret"), password);
        assert!(!desk.guesses());
    }
}

#[test]
fn a_password_typed_before_its_prompt_is_there_stays_hidden() {
    let mut desk = Desk::new(shell("$ |"));
    desk.types("sudo ls");
    desk.waits(50).gets(shell("$ sudo ls|"));
    assert_eq!(desk.types("\ropen1"), "$ sudo ls|");
    // The letters also reach the terminal before the program hides them.
    let prompt = "Password: |";
    assert_eq!(desk.waits(50).gets_with(shell("|"), Some(8)), "|");
    assert_eq!(desk.waits(50).gets_with(shell(prompt), Some(8)), prompt);
    assert_eq!(desk.waits(50).types("x"), prompt);
    assert_eq!(desk.waits(900).gets(shell(prompt)), prompt);
}

#[test]
fn a_shell_has_to_show_one_letter_first() {
    let mut desk = Desk::new(shell("$ |"));
    assert_eq!(desk.types("l"), "$ |");
    assert_eq!(desk.waits(50).gets(shell("$ l|")), "$ l|");
    assert_eq!(desk.types("s -"), "$ ls -|");
    // The next command starts over.
    desk.waits(50).gets(shell("$ ls -|"));
    assert_eq!(desk.types("\rx"), "$ ls -|");
}

#[test]
fn a_question_shows_no_letter() {
    let rule = "─".repeat(COLS);
    let menu = |cursor: &str| {
        let first = format!("❯ {cursor}1. Yes");
        let rows = [
            &rule,
            "Do you want to proceed?",
            &first,
            "  2. No",
            "",
            "  esc to cancel",
        ];
        screen(&rows, false)
    };
    for (question, key) in [
        (menu("|"), "2"),
        (menu(""), "2"),
        (shell("Overwrite the file (y/n)? |"), "y"),
        (screen(&["one line", "another", ":|"], false), "j"),
    ] {
        let mut desk = Desk::new(question);
        let before = desk.sees();
        assert_eq!(desk.types(key), before);
        assert_eq!(desk.types(key), before);
    }
}

#[test]
fn a_first_screen_says_whether_an_agent_takes_a_message() {
    let rule = "─".repeat(COLS);
    let takes = |frame: Frame| Ahead::takes_words(&frame);
    assert_eq!(takes(claude("|")), Some(true));
    assert_eq!(takes(codex("|")), Some(true));
    // The agent asked that in its last message. The box takes the answer.
    let said = [
        "Do you want to go on?",
        &rule,
        "❯ |",
        &rule,
        "  ? for shortcuts",
    ];
    assert_eq!(takes(screen(&said, true)), Some(true));

    let menu = [&rule, "Do you want to proceed?", "❯ 1. Yes", "  2. No"];
    let list = ["Which model?", "  1. Large", "❯ 2. Small"];
    for question in [
        screen(&menu, false),
        screen(&list, false),
        shell("Overwrite the file (y/n)? |"),
        shell("Password: |"),
        claude_with("|", "enter to confirm · esc to cancel"),
    ] {
        assert_eq!(takes(question), Some(false));
    }
    for unclear in [screen(&[""], false), shell("Loading the session|")] {
        assert_eq!(takes(unclear), None);
    }
}

/// Codex draws its box without lines on some screens.
#[test]
fn codex_takes_a_message_behind_a_bold_mark_too() {
    let open = |message: &[&str], foot: [&str; 2], bold: bool| {
        let mut rows = vec!["● Done.", ""];
        rows.extend(message);
        rows.extend([""; ROWS]);
        rows.truncate(ROWS - 2);
        rows.extend(foot);
        let mut frame = screen(&rows, false);
        if bold {
            frame.rows[2][0].style.flags = CellStyle::BOLD;
        }
        Ahead::takes_words(&frame)
    };
    let state = ["  gpt-5.4 · D:/plan", ""];
    assert_eq!(open(&["› |"], state, true), Some(true));
    assert_eq!(open(&["› one", "  two|"], state, true), Some(true));
    let help = ["", "  ? for shortcuts"];
    assert_eq!(open(&["› |"], help, true), Some(true));
    // It says nothing about its state yet, or the mark is one of a list.
    assert_eq!(open(&["› |"], ["", ""], true), None);
    assert_eq!(open(&["› |"], state, false), None);
    assert_eq!(open(&["› |1. Yes", "  2. No"], state, true), Some(false));
    let asks = ["", "  enter to confirm · esc to cancel"];
    assert_eq!(open(&["› |"], asks, true), Some(false));
}

#[test]
fn an_editor_shows_letters_only_while_it_inserts_them() {
    let mut desk = Desk::new(screen(&["|hello", "~", "~", "a.txt"], false));
    // In normal mode x deletes a letter.
    assert_eq!(desk.types("x"), "|hello");
    desk.waits(50)
        .gets(screen(&["|ello", "~", "~", "a.txt"], false));
    assert_eq!(desk.types("i"), "|ello");
    let insert = |row| screen(&[row, "~", "~", "-- INSERT --"], false);
    desk.waits(50).gets(insert("|ello"));
    assert_eq!(desk.types("j"), "|ello");
    desk.waits(50).gets(insert("j|ello"));
    assert_eq!(desk.types("o"), "jo|ello");
}

#[test]
fn a_box_with_the_keys_of_vim_takes_letters_only_in_insert_mode() {
    let mut desk = Desk::new(claude_with("|", "-- INSERT -- ⏵⏵ accept edits on"));
    assert_eq!(desk.types("hi"), "❯ hi|");
    desk.waits(50)
        .gets(claude_with("hi|", "-- INSERT -- ⏵⏵ accept edits on"));
    desk.types("\x1b");
    // Normal mode has no word for it.
    desk.waits(50).gets(claude("h|i"));
    assert_eq!(desk.types("x"), "❯ h|i");
}

#[test]
fn enter_hides_letters_until_the_empty_box_is_back() {
    let mut desk = Desk::new(claude("|"));
    desk.types("go");
    desk.waits(50).gets(claude("go|"));
    assert_eq!(desk.types("\ra"), "❯ |");
    assert_eq!(desk.waits(80).gets_with(claude("|"), Some(3)), "❯ a|");
    assert_eq!(desk.types("nd"), "❯ and|");
    assert_eq!(desk.waits(80).gets(claude("and|")), "❯ and|");
}

#[test]
fn an_uncounted_redraw_after_enter_cannot_reveal_a_queued_answer() {
    let mut desk = Desk::new(claude("run|"));
    desk.gets_with(claude("run|"), None);
    desk.types("\r");
    desk.waits(2600).types("answer");
    assert_eq!(desk.waits(480).gets_with(claude("|"), None), "❯ |");
    assert!(!desk.guesses());
    let mut desk = Desk::new(shell("Proceed (y/n)? |"));
    desk.types("y");
    desk.gets(shell("Proceed (y/n)? y|"));
    assert_eq!(desk.types("next"), "Proceed (y/n)? y|");
}

#[test]
fn an_empty_redraw_before_the_receipt_for_enter_cannot_expose_a_new_answer() {
    for taken in [None, Some(0)] {
        let mut desk = Desk::new(claude("run|"));
        desk.types("\r");
        desk.waits(20).gets_with(claude("|"), taken);
        assert_eq!(desk.types("secret"), "❯ |");
        assert!(!desk.guesses());
        desk.ahead.receipt(Some(1), desk.now);
        assert!(!desk.guesses());
        assert_eq!(desk.waits(20).gets(shell("Password: |")), "Password: |");
        assert!(desk.ahead.open.iter().all(|open| open.key == Key::Other));
    }
}

#[test]
fn an_empty_box_that_still_stands_after_enter_takes_the_next_message() {
    type Program = fn(&str) -> Frame;
    let programs: [(Program, &str); 2] = [(claude, "❯ "), (codex, "› ")];
    for (program, row) in programs {
        for again in [false, true] {
            let mut desk = Desk::new(program("run|"));
            desk.types("\r");
            desk.waits(20).gets_with(program("|"), Some(0));
            assert_eq!(desk.types("y"), format!("{row}|"));
            desk.waits(60);
            desk.ahead.receipt(Some(1), desk.now);
            assert_eq!(desk.sees(), format!("{row}|"), "a receipt says too little");
            // Its next screen counts Enter, or it says that this one stands.
            let seen = match again {
                true => desk.gets_with(program("|"), Some(1)),
                false => desk.stands(1),
            };
            assert_eq!(seen, format!("{row}y|"));
            assert_eq!(desk.types("es"), format!("{row}yes|"));
        }
    }
}

#[test]
fn an_empty_box_shows_no_key_that_the_program_kept_for_itself() {
    let mut desk = Desk::new(claude("run|"));
    desk.types("\r");
    desk.waits(20).gets_with(claude("|"), Some(0));
    desk.types("y");
    // It had the letter as long as Enter, and the box doesn't have it.
    assert_eq!(desk.waits(120).stands(2), "❯ |");
    assert_eq!(desk.types("es"), "❯ |");
    assert_eq!(desk.waits(80).gets_with(claude("|"), Some(2)), "❯ |");
    assert!(!desk.guesses());
}

#[test]
fn a_slow_agent_that_still_has_its_old_empty_box_has_not_taken_enter() {
    for program in [claude, codex] {
        let mut desk = Desk::new(program("|"));
        desk.types("run now");
        let row = desk.types("\r");
        assert_eq!(desk.waits(80).gets_with(program("|"), Some(2)), row);
        assert_eq!(desk.waits(40).stands(8), row);
        for part in ["r|", "ru|", "run |", "run n|", "run now|"] {
            assert_eq!(desk.waits(120).gets_with(program(part), Some(8)), row);
        }
    }
}

const PROMPT: &str = "me@pc:~$ ";

/// A screen of a shell. All of them have the same size.
fn tall(rows: &[&str]) -> Frame {
    let mut rows = rows.to_vec();
    rows.resize(6, "");
    screen(&rows, false)
}

/// The screen after a command that printed one line.
fn after(command: &str, next: &str) -> Frame {
    let next = format!("{next}|");
    tall(&["total 0", command, "notes", &next])
}

/// A shell that showed `ls` at this prompt and has printed what it found. The
/// next prompt came too early to count Enter.
fn listed(prompt: &str, next: &str) -> Desk {
    let at = |words: &str| {
        let row = format!("{prompt}{words}|");
        tall(&["total 0", &row])
    };
    let mut desk = Desk::new(at(""));
    desk.types("l");
    desk.waits(50).gets(at("l"));
    desk.types("s");
    desk.waits(50).gets(at("ls"));
    desk.types("\r");
    let next = after(&format!("{prompt}ls"), next);
    desk.waits(20).gets_with(next, Some(2));
    desk
}

/// The same when its host has looked again and still has this screen.
fn known() -> Desk {
    let mut desk = listed(PROMPT, PROMPT);
    assert_eq!(desk.waits(60).stands(3), "me@pc:~$ |");
    desk
}

/// Types this command at a known prompt, which shows it. `next` comes after
/// Enter, first without a count for it.
fn runs(desk: &mut Desk, command: &str, next: Frame) {
    for letter in command.chars() {
        desk.waits(50).types(&letter.to_string());
    }
    let row = format!("{PROMPT}{command}");
    let seen = desk.waits(50).gets(after("", &row));
    assert_eq!(seen, format!("{row}|"));
    desk.types("\r");
    let sent = desk.sent;
    desk.waits(20).gets_with(next, Some(sent - 1));
    desk.waits(60).stands(sent);
}

#[test]
fn a_prompt_that_has_shown_letters_is_known_after_enter() {
    let mut desk = known();
    assert_eq!(desk.types("p"), "me@pc:~$ p|");
    assert_eq!(desk.types("wd"), "me@pc:~$ pwd|");
    // The same when all rows moved up, and the count came with the prompt.
    for again in [false, true] {
        let mut desk = known();
        assert_eq!(desk.types("p"), "me@pc:~$ p|");
        desk.waits(50).gets(after("me@pc:~$ ls", "me@pc:~$ p"));
        desk.types("\r");
        // First the cursor goes to an empty row.
        let empty = tall(&["me@pc:~$ p", "|"]);
        assert_eq!(desk.waits(10).gets_with(empty, Some(4)), "|");
        let next = tall(&["p: not found", "me@pc:~$ |"]);
        let seen = match again {
            true => desk.waits(80).gets_with(next, Some(5)),
            false => {
                desk.waits(20).gets_with(next, Some(4));
                desk.waits(60).stands(5)
            }
        };
        assert_eq!(seen, "me@pc:~$ |");
        assert_eq!(desk.types("l"), "me@pc:~$ l|");
    }
}

#[test]
fn a_known_prompt_shows_nothing_until_its_screen_counts_every_key() {
    // Nobody said that the program had Enter for a while, or that this screen
    // came after it.
    let mut desk = listed(PROMPT, PROMPT);
    assert_eq!(desk.types("p"), "me@pc:~$ |");
    let mut desk = listed(PROMPT, PROMPT);
    desk.waits(60);
    desk.ahead.receipt(Some(3), desk.now);
    assert_eq!(desk.types("p"), "me@pc:~$ |");
    // A letter from before that can belong to another program.
    let mut desk = listed(PROMPT, PROMPT);
    desk.types("p");
    assert_eq!(desk.waits(60).stands(3), "me@pc:~$ |");
    assert_eq!(desk.waits(60).stands(4), "me@pc:~$ |");
    assert_eq!(desk.types("w"), "me@pc:~$ |");
    // A slow shell still has its old prompt while the next command waits. A
    // password can follow it.
    let mut desk = known();
    assert_eq!(desk.types("sudo x"), "me@pc:~$ sudo x|");
    desk.types("\r");
    assert_eq!(desk.waits(90).stands(10), "me@pc:~$ sudo x|");
    assert_eq!(desk.types("open"), "me@pc:~$ sudo x|");
}

#[test]
fn a_prompt_in_front_of_a_second_command_shows_nothing_ahead() {
    let mut desk = known();
    desk.types("ls");
    desk.waits(50).gets(after("me@pc:~$ ls", "me@pc:~$ ls"));
    desk.types("\r");
    desk.types("sudo x");
    desk.types("\r");
    // This is the prompt after the first one. The slow shell has not come to
    // the second one, and it asks for a password.
    desk.waits(50)
        .gets_with(after("me@pc:~$ ls", PROMPT), Some(6));
    let sent = desk.sent;
    assert_eq!(desk.waits(90).stands(sent), "me@pc:~$ |");
    assert_eq!(desk.types("open"), "me@pc:~$ |");
    assert!(!desk.guesses());
}

#[test]
fn letters_of_a_finished_line_never_show_at_the_next_prompt() {
    let screens = [
        ("ls", "\r", after("me@pc:~$ ls", PROMPT)),
        ("clear", "\r", tall(&["me@pc:~$ |"])),
        ("stty -echo", "\r", after("me@pc:~$ stty -echo", PROMPT)),
        ("ls", "\x03", after("me@pc:~$ ls^C", PROMPT)),
        ("ls", "\x15", after("me@pc:~$ ls", PROMPT)),
    ];
    for (words, end, next) in screens {
        for counts in [false, true] {
            let mut desk = known();
            desk.types(words);
            assert_eq!(desk.types(end), format!("{PROMPT}{words}|"));
            // Nothing came through for a moment. The first new screen has the
            // next prompt already.
            let taken = if counts { desk.sent } else { 3 };
            let seen = desk.waits(60).gets_with(next.clone(), Some(taken));
            assert_eq!(seen, "me@pc:~$ |", "{words}");
            // Another line doesn't bring them back.
            for keys in ["p", "wd", "\r", "x"] {
                assert_eq!(desk.waits(20).types(keys), "me@pc:~$ |", "{words}");
            }
        }
    }
    // The next command starts with the same letter.
    let mut desk = known();
    desk.types("git add");
    desk.types("\r");
    let next = after("me@pc:~$ git add", PROMPT);
    desk.waits(60).gets_with(next, Some(3));
    desk.types("g");
    let next = after("me@pc:~$ git add", "me@pc:~$ g");
    assert_eq!(desk.waits(60).gets_with(next, Some(11)), "me@pc:~$ g|");
    assert!(!desk.guesses());
}

#[test]
fn a_command_that_ends_like_a_prompt_keeps_the_letters_behind_it() {
    for words in ["echo a > ", "echo $ ", "echo 5 % ", "echo a # "] {
        let mut desk = known();
        desk.types(words);
        desk.types("book");
        let row = format!("{PROMPT}{words}book|");
        assert_eq!(desk.types("\r"), row);
        // The first letters come back when Enter is on its way already.
        for end in 1..=words.len() {
            let part = format!("{PROMPT}{}", &words[..end]);
            let next = after("me@pc:~$ ls", &part);
            assert_eq!(desk.waits(20).gets_with(next, Some(3)), row, "{part}");
        }
    }
}

#[test]
fn a_password_after_a_line_typed_ahead_stays_hidden() {
    for again in [false, true] {
        let mut desk = known();
        let runs_on = tall(&["total 0", "me@pc:~$ sleep 5", "|"]);
        runs(&mut desk, "sleep 5", runs_on);
        assert_eq!(desk.types("sudo x"), "|");
        desk.types("\r");
        // The shell has printed its prompt and not read the line yet.
        let next = tall(&["total 0", "me@pc:~$ sleep 5", "sudo x", "me@pc:~$ |"]);
        let sent = desk.sent;
        if again {
            desk.waits(60).gets_with(next, Some(sent - 1));
            desk.waits(60).stands(sent);
        } else {
            desk.waits(90).gets_with(next, Some(sent));
        }
        assert_eq!(desk.types("open"), "me@pc:~$ |");
        assert!(!desk.guesses());
    }
}

#[test]
fn a_password_after_a_known_prompt_stays_hidden() {
    for (command, prompt) in [
        ("sudo x", "[sudo] password for me: "),
        ("ssh pc", "me@pc's password: "),
        ("ssh-add", "Enter passphrase for key: "),
        ("read -s x", ""),
    ] {
        let mut desk = known();
        let next = after(&format!("{PROMPT}{command}"), prompt);
        runs(&mut desk, command, next);
        let row = format!("{prompt}|");
        for letter in ["o", "p", "e", "n"] {
            assert_eq!(desk.waits(50).types(letter), row, "{command}");
            let sent = desk.sent;
            assert_eq!(desk.waits(90).stands(sent), row, "{command}");
        }
        assert!(!desk.guesses());
    }
}

#[test]
fn a_known_prompt_shows_nothing_ahead_after_the_echo_was_switched_off() {
    for next in [after("me@pc:~$ stty -echo", PROMPT), tall(&["me@pc:~$ |"])] {
        let mut desk = known();
        runs(&mut desk, "stty -echo", next);
        assert_eq!(desk.types("x"), "me@pc:~$ |");
    }
    // A script did it, and nothing on the screen says so. All letters go away
    // within two seconds after the first one, and no other one shows.
    let mut desk = known();
    runs(&mut desk, "./quiet", after("me@pc:~$ ./quiet", PROMPT));
    let first = desk.now;
    let mut letters = String::new();
    for letter in "abcdefghijklmnopqrst".chars() {
        letters.push(letter);
        let seen = desk.types(&letter.to_string());
        let shows = seen != "me@pc:~$ |";
        assert!(!shows || seen == format!("me@pc:~$ {letters}|"), "{seen}");
        assert!(!shows || desk.now < first + Duration::from_secs(2));
        // The program has had this one, and its screen stays the same.
        desk.waits(150);
        desk.stands(desk.sent);
    }
    assert!(desk.now > first + Duration::from_secs(2));
    assert_eq!(desk.sees(), "me@pc:~$ |");
    assert!(desk.ahead.prompt.is_none());
}

#[test]
fn only_the_same_prompt_with_a_name_in_it_is_known() {
    // Many programs have one of these.
    for prompt in ["$ ", "> ", ">>> ", "Name: ", "less"] {
        let mut desk = listed(prompt, prompt);
        let row = desk.waits(60).stands(3);
        assert_eq!(desk.types("p"), row);
    }
    // Another folder, or a program that starts with the same words.
    for next in ["me@pc:/$ ", "me@pc:~$ >", "ftp> "] {
        let mut desk = listed(PROMPT, next);
        let row = desk.waits(60).stands(3);
        assert_eq!(desk.types("p"), row);
    }
    // The same words in another color, or with something below them.
    let mut red = after("me@pc:~$ ls", PROMPT);
    red.rows[3][0].foreground = Rgb(255, 0, 0);
    let mut below = after("me@pc:~$ ls", PROMPT);
    below.rows[5] = below.rows[0].clone();
    for next in [red, below] {
        let mut desk = listed(PROMPT, PROMPT);
        desk.waits(60).gets_with(next, Some(3));
        assert_eq!(desk.types("p"), "me@pc:~$ |");
    }
}

#[test]
fn a_question_after_enter_gets_the_letters_and_shows_none() {
    let mut desk = Desk::new(claude("go|"));
    desk.types("\r");
    desk.types("yes");
    let rule = "─".repeat(COLS);
    let rows = [
        &rule,
        "Which one?",
        "❯ 1. Red",
        "  2. Blue",
        "",
        "  enter to select · esc to cancel",
    ];
    assert_eq!(
        desk.waits(80).gets_with(screen(&rows, false), Some(1)),
        "no cursor"
    );
    assert_eq!(desk.waits(80).types("2"), "no cursor");
    // The answer brings the box back, and doesn't go into it.
    assert_eq!(desk.waits(80).gets_with(claude("|"), Some(4)), "❯ |");
    assert_eq!(desk.types("a"), "❯ |");
    assert_eq!(desk.waits(80).gets_with(claude("|"), Some(5)), "❯ a|");
}

#[test]
fn a_new_row_of_a_message_opens_at_once() {
    let mut desk = Desk::new(claude("one|"));
    desk.types("\x1b\r");
    desk.looks_like(&claude("one\n  |"));
    desk.types("t");
    desk.looks_like(&claude("one\n  t|"));
    let seen = desk.waits(80).gets_with(claude("one\n  |"), Some(2));
    assert_eq!(seen, "  t|");
    assert_eq!(desk.types("wo\x7f\x7f\x7f"), "  |");
    desk.types("\x7f");
    desk.looks_like(&claude("one|"));
    // Behind a backslash Enter opens one too, and only the program knows how.
    let mut desk = Desk::new(claude("one|"));
    desk.types("\\\r");
    assert_eq!(desk.types("t"), "❯ one|");
    let real = claude("one\n  |");
    assert_eq!(desk.waits(80).gets_with(real, Some(2)), "  t|");
}

#[test]
fn a_sent_message_leaves_its_box_at_once() {
    for program in [claude, codex, framed] {
        let mut desk = Desk::new(program("first\n  second|"));
        desk.types("\r");
        // The box keeps its rows until the program shows the message.
        let (seen, before) = (text(&desk.screen()), text(&desk.real));
        assert_eq!(seen.len(), before.len());
        let words = seen.concat();
        assert!(!words.contains("first") && !words.contains("second"));
        let same = seen.iter().zip(&before).filter(|(a, b)| a == b).count();
        assert_eq!(same, before.len() - 2);
        desk.waits(80).gets(program("|"));
        assert!(!desk.guesses() && desk.ahead.open.is_empty());
    }
    // Enter can choose from a list for these.
    for words in ["/model", "@src", "look at @src", "!ls", "so $re", "?"] {
        let mut desk = Desk::new(codex(&format!("{words}|")));
        assert_eq!(desk.types("\r"), format!("› {words}|"));
    }
}

#[test]
fn a_framed_box_takes_the_first_letter_and_keeps_its_edges() {
    for empty in ["|", "|{Type a message}"] {
        let mut desk = Desk::new(framed(empty));
        desk.types("so");
        desk.looks_like(&framed("so|"));
        desk.waits(80).gets(framed("so|"));
        assert!(!desk.guesses());
        assert_eq!(Ahead::takes_words(&desk.real), Some(true));
    }
    // A choice and a sign-in have a frame too.
    let with = |old: &str, new: &str| {
        let mut frame = framed("|");
        let rows = text(&frame);
        let at = rows.iter().position(|row| row.contains(old)).unwrap();
        for (cell, letter) in frame.rows[at][4..].iter_mut().zip(new.chars()) {
            cell.text = letter.into();
        }
        frame
    };
    for frame in [
        with("Enter:send", "Enter to select"),
        with("Enter:send", "Paste your API key:"),
        with("Model", "Password:"),
        framed("1. Yes|"),
        framed("Password: |"),
    ] {
        let mut desk = Desk::new(frame);
        let before = text(&desk.real);
        desk.types("secret");
        assert_eq!(text(&desk.screen()), before);
    }
}

#[test]
fn a_long_command_goes_on_in_the_next_row_of_a_shell() {
    let words = "cat orders.csv menu.md notes.md > ";
    let (first, more) = words.split_at(words.len() - 2);
    let row = |typed: &str| format!("me@pc:~$ {typed}");
    let split = |typed: &str| {
        let row: Vec<char> = row(typed).chars().collect();
        let (a, b) = row.split_at(COLS);
        [a, b].map(|row| row.iter().collect::<String>())
    };
    // There is room below the prompt.
    let [above, below] = split(words);
    let known = |rows: &[&str]| screen(rows, false);
    let mut desk = Desk::new(known(&["total 0", &row("|"), "", ""]));
    desk.types("c");
    desk.waits(80).gets(known(&["total 0", &row("c|"), "", ""]));
    desk.types(&first[1..]);
    desk.types(more);
    let real = known(&["total 0", &above, &format!("{below}|"), ""]);
    assert_eq!(text(&desk.screen()), text(&real));
    assert_eq!(caret(&desk.screen()), caret(&real));
    desk.waits(80).gets(real);
    assert!(!desk.guesses());
    assert_eq!(desk.types("a"), format!("{below}a|"));
    // The letters behind the edge go away again.
    desk.types(&"\x7f".repeat(below.len() + 2));
    let [shorter, _] = split(words);
    let real = known(&["total 0", &format!("{}|", &shorter[..COLS - 1]), "", ""]);
    assert_eq!(text(&desk.screen()), text(&real));
    // At the bottom the whole screen goes up.
    let mut desk = Desk::new(known(&["total 0", "a.txt", &row("c|")]));
    desk.types("a");
    desk.waits(80)
        .gets(known(&["total 0", "a.txt", &row("ca|")]));
    desk.types(&words[2..]);
    let real = known(&["a.txt", &above, &format!("{below}|")]);
    assert_eq!(text(&desk.screen()), text(&real));
    desk.waits(80).gets(real);
    assert!(!desk.guesses());
    // An editor has something below, and moves that in its own way.
    let editor = |row: &str| known(&[row, "~", "-- INSERT --", "", ""]);
    let mut desk = Desk::new(editor(&row("c|")));
    desk.types("a");
    desk.waits(80).gets(editor(&row("ca|")));
    let seen = desk.types(&words[2..]);
    assert_eq!(seen.chars().count(), COLS);
}

#[test]
fn a_password_stays_hidden_behind_a_question_with_two_rows() {
    let ask = "Enter the passphrase for the key in /shop/keys/kitchen: |";
    let (above, below) = ask.split_at(COLS);
    let mut desk = Desk::new(shell("me@pc:~$ |"));
    desk.types("s");
    desk.gets(shell("me@pc:~$ s|"));
    desk.types("sh pc\r");
    let real = screen(&["me@pc:~$ ssh pc", above, below, ""], false);
    let seen = desk.waits(80).gets(real);
    assert_eq!(desk.types("secret"), seen);
    assert_eq!(desk.waits(80).stands(14), seen);
    assert_eq!(desk.types("words\r"), seen);
}

#[test]
fn a_letter_in_the_middle_pushes_the_rest_of_the_row() {
    for (program, mark) in [(claude as fn(&str) -> Frame, '❯'), (codex, '›')] {
        let mut desk = Desk::new(program("one three|"));
        let left = "\x1b[D";
        assert_eq!(desk.types(&left.repeat(5)), format!("{mark} one |three"));
        assert_eq!(desk.types("two "), format!("{mark} one two |three"));
        assert_eq!(desk.types("\x7f\x7f"), format!("{mark} one tw|three"));
        assert_eq!(desk.types("\x1b[C"), format!("{mark} one twt|hree"));
        assert_eq!(
            desk.waits(80).gets(program("one twt|hree")),
            format!("{mark} one twt|hree")
        );
        assert!(!desk.guesses());
    }
}

#[test]
fn editing_a_line_stays_instant_with_a_slow_or_partial_echo() {
    for (program, mark) in [(claude as fn(&str) -> Frame, '❯'), (codex, '›')] {
        let mut desk = Desk::new(program("ab|cd"));
        assert_eq!(desk.types("\x1b[H"), format!("{mark} |abcd"));
        assert_eq!(desk.types("\x1b[3~"), format!("{mark} |bcd"));
        assert_eq!(desk.types("A"), format!("{mark} A|bcd"));
        assert_eq!(desk.types("\x1b[F!"), format!("{mark} Abcd!|"));
        // The first few screens travelled for nearly a second. None of
        // them may move the cursor back or repeat a confirmed character.
        let line = format!("{mark} Abcd!|");
        for (seen, count) in [("ab|cd", 0), ("|abcd", 3), ("|bcd", 7), ("A|bcd", 8)] {
            assert_eq!(desk.waits(230).gets_with(program(seen), Some(count)), line);
        }
        assert_eq!(desk.waits(100).gets(program("Abcd!|")), line);
        assert!(!desk.guesses());
    }
}

#[test]
fn uncertain_edits_wait_for_the_host() {
    for (frame, keys) in [
        (shell("Password: |"), "\x1b[Hsecret"),
        (claude("one\n  tw|o"), "\x1b[F!"),
        (codex("a|中"), "\x1b[3~x"),
        (claude("end|"), "\x1b[3~x"),
        (codex("a|b"), "\x1b[<0;4;7M\x1b[<0;4;7mx"),
    ] {
        let mut desk = Desk::new(frame);
        let before = desk.sees();
        assert_eq!(desk.types(keys), before);
    }
}

#[test]
fn the_left_arrow_in_an_empty_box_can_open_another_page() {
    let mut desk = Desk::new(claude("|"));
    assert_eq!(desk.types("\x1b[D"), "❯ |");
    assert_eq!(desk.types("a"), "❯ |");
}

#[test]
fn a_first_sign_can_open_a_shell_or_the_help() {
    for sign in ["!", "?"] {
        let mut desk = Desk::new(claude("|"));
        assert_eq!(desk.types(sign), "❯ |");
        assert_eq!(desk.types("ls"), "❯ |");
        let mut desk = Desk::new(claude("so|"));
        assert_eq!(desk.types(sign), format!("❯ so{sign}|"));
    }
    // The mark says that the shell is open.
    let mut desk = Desk::new(claude("|"));
    desk.types("!");
    desk.waits(80).gets(boxed("! |", "! for shell mode", true));
    assert_eq!(desk.types("ls"), "! ls|");
}

#[test]
fn a_key_that_can_do_anything_hides_the_letters_after_it() {
    for key in ["\t", "\x1b", "\x0b", "\x18", "\x1b[A", "\x1b[<0;5;5M"] {
        let mut desk = Desk::new(claude("so|"));
        assert_eq!(desk.types(&format!("{key}a")), "❯ so|", "{key:?}");
        // Here it did nothing.
        let seen = desk.waits(80).gets(claude("soa|"));
        assert_eq!(seen, "❯ soa|", "{key:?}");
        assert_eq!(desk.types("b"), "❯ soab|", "{key:?}");
    }
    // The wheel and Shift+Tab leave the message alone.
    let mut desk = Desk::new(claude("so|"));
    assert_eq!(desk.types("\x1b[<64;5;5M\x1b[Za"), "❯ soa|");
}

/// Types the last letters, looks after each of them, and then lets the real
/// screens come.
fn follows(desk: &mut Desk, steps: &[(&str, Frame)]) {
    for (keys, real) in steps {
        desk.types(keys);
        desk.looks_like(real);
    }
    for (_, real) in steps {
        desk.waits(30).gets_with(real.clone(), Some(0));
        desk.looks_like(&steps.last().unwrap().1);
    }
    let real = steps.last().unwrap().1.clone();
    desk.waits(80).gets(real);
    assert!(!desk.guesses());
}

#[test]
fn a_word_moves_to_the_next_row_and_back_with_its_box() {
    // Codex uses all columns but one, and the cursor goes on to a new row.
    let mut desk = Desk::new(codex("a message that goes on and on to t|"));
    follows(
        &mut desk,
        &[
            ("he", codex("a message that goes on and on to the|")),
            (" ", codex("a message that goes on and on to the |")),
            ("e", codex("a message that goes on and on to the\n  e|")),
            ("nd", codex("a message that goes on and on to the\n  end|")),
            (
                "\x7f\x7f",
                codex("a message that goes on and on to the\n  e|"),
            ),
            ("\x7f\x7f", codex("a message that goes on and on to the|")),
        ],
    );
    // In a frame there is less room. The first full row shows how much.
    let mut desk = Desk::new(framed("a message that goes on and on|"));
    let row = desk.types("e");
    assert!(row.ends_with("goes on and one| │"), "{row}");
    desk.waits(80)
        .gets(framed("a message that goes on and one\n|"));
    follows(
        &mut desk,
        &[
            (" t", framed("a message that goes on and one\nt|")),
            ("o", framed("a message that goes on and one\nto|")),
            ("\x17", framed("a message that goes on and one\n|")),
            ("\x7f\x7f", framed("a message that goes on and on|")),
            ("s", framed("a message that goes on and ons\n|")),
            ("e", framed("a message that goes on and\nonse|")),
        ],
    );
}

#[test]
fn the_first_moved_word_shows_how_wide_the_rows_are() {
    let mut desk = Desk::new(claude("a message that goes on and on to row|"));
    // Another program could still have room for this letter.
    assert!(desk.types("s").ends_with("to rows|"));
    let real = claude("a message that goes on and on to\n  rows|");
    assert_eq!(desk.waits(80).gets(real), "  rows|");
    // This one keeps two columns empty, and the cursor can stand in one.
    let next = |words: &str| {
        let above = "a message that goes on and on to";
        claude(&format!("{above}\n  {words}"))
    };
    follows(
        &mut desk,
        &[
            (
                " and more words come here in",
                next("rows and more words come here in|"),
            ),
            (" its", next("rows and more words come here in its|")),
            ("x", next("rows and more words come here in\n  itsx|")),
            ("\x7f", next("rows and more words come here in its|")),
            (" ", next("rows and more words come here in its\n  |")),
        ],
    );
    // That blank still counts in the row that starts behind it.
    let next = |words: &str| next(&format!("rows and more words come here in its\n  {words}"));
    follows(
        &mut desk,
        &[
            (
                "and more words that come here to do",
                next("and more words that come here to do|"),
            ),
            ("n", next("and more words that come here to\n  don|")),
        ],
    );
}

#[test]
fn a_blank_behind_a_full_row_is_out_of_sight() {
    // The cursor of this program is in the next row then, with or without it.
    let full = codex("a message that goes on and on to them\n  |");
    let mut desk = Desk::new(codex("a message that goes on and on to the|"));
    desk.types("m");
    desk.waits(80).gets(full.clone());
    follows(&mut desk, &[(" ", full.clone())]);
    // Without the cursor that row goes away.
    let left = codex("a message that goes on and on to the|m");
    follows(&mut desk, &[("\x1b[D\x1b[D", left.clone())]);
    follows(&mut desk, &[("\x05", full.clone())]);
    let next = codex("a message that goes on and on to them\n  s|");
    follows(&mut desk, &[("s", next)]);
    follows(&mut desk, &[("\x7f\x7f", full)]);
    follows(&mut desk, &[("\x1b[D", left)]);
    // The program doesn't show a blank at the end, and it is still there.
    for program in [claude, codex] {
        let mut desk = Desk::new(program("so |"));
        follows(&mut desk, &[("\x1b[D", program("so| "))]);
        follows(&mut desk, &[("\x05", program("so |"))]);
    }
}

#[test]
fn rows_behind_an_edit_stay_the_way_the_program_broke_them() {
    // This one also breaks a row behind a sign.
    let rows = "a row that is nearly full with a pre-\n  view end";
    let real = |first: &str| codex(&format!("{first}\n  {rows}"));
    let mut desk = Desk::new(real("first|"));
    follows(
        &mut desk,
        &[(" x", real("first x|")), ("\x01", real("|first x"))],
    );
}

#[test]
fn a_key_for_the_whole_line_waits_when_it_has_more_rows() {
    // Some programs take the row for the line, others the whole message.
    let words = "a message that goes on and on to the next row";
    for key in ["\x15", "\x1b[H"] {
        let mut desk = Desk::new(codex("|"));
        let row = desk.types(words);
        assert_eq!(desk.types(key), row, "{key:?}");
        let mut desk = Desk::new(codex("a message|"));
        assert_eq!(desk.types(key).chars().nth(2), Some('|'), "{key:?}");
    }
}

#[test]
fn a_box_with_room_below_it_grows_down() {
    let low = |message: &str| {
        let mut frame = claude(message);
        let (top, rows) = (frame.rows.remove(0), message.matches('\n').count());
        let blank = frame.rows[0].clone();
        frame.rows.insert(0, top);
        // It starts at the third row, and grows from there.
        while text(&frame)[2].is_empty() {
            frame.rows.remove(1);
            frame.rows.push(blank.clone());
        }
        assert!(rows < 4);
        frame
    };
    let mut desk = Desk::new(low("one|"));
    desk.types("\x1b\rtwo");
    assert_eq!(text(&desk.screen()), text(&low("one\n  two|")));
    desk.waits(80).gets(low("one\n  two|"));
    desk.types("\x7f\x7f\x7f\x7f");
    assert_eq!(text(&desk.screen()), text(&low("one|")));
}

#[test]
fn an_edit_in_the_middle_moves_the_words_behind_it() {
    let mut desk = Desk::new(codex("a message that goes on and on to |the\n  end"));
    follows(
        &mut desk,
        &[
            (
                "my",
                codex("a message that goes on and on to\n  my|the end"),
            ),
            (
                " ",
                codex("a message that goes on and on to my \n  |the end"),
            ),
            (
                "\x1b\x7f",
                codex("a message that goes on and on to |the\n  end"),
            ),
            (
                "\x01",
                codex("|a message that goes on and on to the\n  end"),
            ),
            (
                "\x05",
                codex("a message that goes on and on to the\n  end|"),
            ),
        ],
    );
}

#[test]
fn a_long_word_goes_on_in_the_next_row() {
    for program in [claude, codex] {
        let words = "x".repeat(COLS - 5);
        let mut desk = Desk::new(program(&format!("{words}|")));
        assert!(desk.types("yz").ends_with("xyz|"));
        assert_eq!(desk.types("abc"), "  abc|");
        // The program can break it somewhere else.
        let real = program(&format!("\n  {words}y\n  zabc|"));
        assert_eq!(desk.waits(80).gets_with(real, Some(0)), "  zabc|");
    }
}

#[test]
fn wide_letters_and_pastes_show_at_once() {
    let words = "some words ".repeat(3);
    let paste = format!("\x1b[200~{words}\x1b[201~");
    for (keys, real, row) in [("中", "中", "中 "), (&paste, &words, &words)] {
        let mut desk = Desk::new(claude("|"));
        assert_eq!(desk.types(keys), format!("❯ {row}|"));
        assert_eq!(desk.types("a"), format!("❯ {row}a|"));
        let seen = desk.waits(80).gets(claude(&format!("{real}a|")));
        assert_eq!(seen, format!("❯ {row}a|"));
        assert!(!desk.guesses());
    }
    // Programs show only a label for a long one.
    let paste = format!("\x1b[200~{}\x1b[201~", "long ".repeat(50));
    let mut desk = Desk::new(claude("|"));
    assert_eq!(desk.types(&paste), "❯ |");
    assert_eq!(desk.types("a"), "❯ |");
    // A mark has no place of its own.
    let mut desk = Desk::new(claude("|"));
    assert_eq!(desk.types("e\u{301}a"), "❯ |");
}

#[test]
fn a_wrong_guess_goes_away_and_the_next_ones_wait() {
    let mut desk = Desk::new(claude("|"));
    assert_eq!(desk.types("a"), "❯ a|");
    // The program has read the letter, and does something else with it.
    assert_eq!(desk.waits(90).gets(claude("|")), "❯ a|");
    let left = desk.ahead.changes_in(desk.now).unwrap();
    assert!(left <= Duration::from_secs(2));
    desk.now += left;
    assert_eq!(desk.sees(), "❯ |");
    assert_eq!(desk.gets(claude("|")), "❯ |");
    assert_eq!(desk.types("b"), "❯ |");
    // From here on letters show up again.
    desk.waits(50).gets(claude("b|"));
    assert_eq!(desk.types("c"), "❯ bc|");
}

#[test]
fn a_slow_peer_keeps_unconfirmed_letters_until_its_echo_catches_up() {
    let mut desk = Desk::new(codex("|"));
    desk.gets_with(codex("|"), None);
    assert_eq!(desk.types("build"), "› build|");
    assert_eq!(desk.waits(950).gets_with(codex("|"), None), "› build|");
    assert_eq!(desk.waits(1750).sees(), "› build|");
    assert_eq!(desk.types(" it"), "› build it|");
    assert_eq!(
        desk.waits(460).gets_with(codex("bui|"), None),
        "› build it|"
    );
    assert_eq!(
        desk.waits(360).gets_with(codex("build|"), None),
        "› build it|"
    );
    assert_eq!(
        desk.waits(2530).gets_with(codex("build it|"), None),
        "› build it|"
    );
    assert!(!desk.guesses());
    assert!(desk.ahead.open.is_empty());
}

#[test]
fn a_computer_that_does_not_count_gets_the_time_that_it_took_before() {
    let mut desk = Desk::new(shell("$ |"));
    let mut words = String::from("$ ");
    let left = |desk: &Desk| desk.ahead.changes_in(desk.now).unwrap().as_millis();
    for letter in "echo ".chars() {
        desk.types(&letter.to_string());
        words.push(letter);
        desk.waits(60).gets_with(shell(&format!("{words}|")), None);
    }
    desk.types("a");
    // Nothing says so far that the letter is lost.
    assert_eq!(left(&desk), pace::MOST.as_millis());
    assert_eq!(
        desk.waits(150).gets_with(shell("$ echo |"), None),
        "$ echo a|"
    );
    assert!((150..200).contains(&left(&desk)), "{}", left(&desk));
    assert_eq!(desk.waits(200).sees(), "$ echo |");
}

#[test]
fn a_half_drawn_screen_takes_nothing_back() {
    let mut desk = Desk::new(codex("so|"));
    assert_eq!(desk.types("on"), "› soon|");
    // Codex hides the cursor to draw, and can stop in the middle.
    for half in ["so", "soo"] {
        assert_eq!(
            desk.waits(10).gets_with(codex(half), Some(0)),
            "› soon|",
            "{half}"
        );
    }
    assert_eq!(desk.waits(10).gets(codex("soon|")), "› soon|");
    // Other words show as they are.
    desk.types("er");
    assert_eq!(desk.waits(10).gets(codex("something else")), "no cursor");
}

#[test]
fn refused_unsent_input_does_not_shift_the_following_acknowledgements() {
    let mut desk = Desk::new(claude("|"));
    desk.types("a");
    desk.gets(claude("a|"));
    desk.types("é");
    desk.ahead.discard_unsent("é".len());
    desk.sent -= "é".len();
    assert!(!desk.guesses());
    assert_eq!(desk.types("b"), "❯ ab|");
    assert_eq!(desk.gets(claude("ab|")), "❯ ab|");
    assert_eq!(desk.ahead.sent, 2);
    assert!(desk.ahead.open.is_empty());
}

#[test]
fn old_receipts_and_a_refused_paste_do_not_replay_accepted_keys() {
    let mut desk = Desk::new(claude("|"));
    desk.types("abc");
    assert_eq!(desk.waits(820).gets_with(claude("a|"), Some(1)), "❯ abc|");
    let paste = "\x1b[200~écho\x1b[201~";
    assert_eq!(desk.types(paste), "❯ abcécho|");
    desk.ahead.discard_unsent(paste.len());
    desk.sent -= paste.len();
    assert_eq!(desk.ahead.sent, 3);
    assert!(!desk.guesses());
    assert_eq!(desk.waits(240).gets_with(claude("ab|"), Some(0)), "❯ ab|");
    assert_eq!(desk.ahead.taken, Some(1));
    assert_eq!(desk.waits(620).gets(claude("abc|")), "❯ abc|");
    assert!(desk.ahead.open.is_empty());
    assert_eq!(desk.types("d"), "❯ abcd|");
    assert_eq!(desk.waits(900).gets(claude("abcd|")), "❯ abcd|");
    assert_eq!(desk.ahead.taken, Some(4));
    assert!(!desk.guesses());
}

#[test]
fn clear_forgets_what_was_typed_but_not_how_much() {
    let mut desk = Desk::new(claude("|"));
    desk.types("one");
    desk.ahead.clear();
    assert_eq!(desk.sees(), "❯ |");
    assert_eq!(desk.ahead.changes_in(desk.now), None);
    // The keys are still on their way, and come before the next ones.
    desk.real = claude("|");
    assert_eq!(desk.types("t"), "❯ |");
    assert_eq!(desk.waits(80).gets_with(claude("one|"), Some(3)), "❯ onet|");
}

#[test]
fn another_size_takes_the_guess_away_until_a_screen_has_that_size() {
    let mut desk = Desk::new(claude("|"));
    desk.types("one");
    let mut wide = claude("|");
    for row in &mut wide.rows {
        let last = row[COLS - 1].clone();
        row.resize(COLS + 5, last);
    }
    assert!(desk.ahead.screen(&wide, desk.now).is_none());
    assert_eq!(desk.waits(50).gets_with(wide, Some(0)), "❯ one|");
}

/// A new split moved the input down one row and one column.
fn moved_editor(mut frame: Frame) -> Frame {
    let blank = frame.rows[0][COLS - 1].clone();
    frame.rows[MESSAGE].insert(0, blank.clone());
    for row in &mut frame.rows {
        row.resize(COLS + 4, row.last().unwrap().clone());
    }
    frame.rows.insert(0, vec![blank; COLS + 4]);
    if let Some((x, y)) = &mut frame.cursor {
        *x += 1;
        *y += 1;
    }
    frame
}

#[test]
fn a_split_rebuilds_only_the_pending_suffix_at_the_new_cursor() {
    for program in [codex, claude] {
        let mut desk = Desk::new(program("go |"));
        let before = desk.real.clone();
        let row = desk.types("now");
        assert!(desk.guesses());
        desk.waits(80);
        desk.ahead.receipt(Some(3), desk.now);
        let after = moved_editor(program("go n|"));
        assert!(desk.ahead.edit(&after, desk.now).is_none());
        let expected = format!(" {row}");
        assert_eq!(desk.waits(50).gets_with(after, Some(1)), expected);
        assert!(desk.ahead.edit(&before, desk.now).is_none());
        let edit = desk.ahead.edit(&desk.real, desk.now).unwrap();
        let [(row, cells)] = edit.rows else {
            panic!("one row differs");
        };
        assert_eq!((*row, cells.len()), (MESSAGE + 1, COLS + 4));
        assert_eq!(
            desk.waits(60).gets(moved_editor(program("go now|"))),
            expected
        );
        assert!(desk.ahead.open.is_empty() && !desk.guesses());
    }
}

#[test]
fn a_split_discards_edits_at_private_or_unrelated_prompts() {
    let mut concealed = claude("|");
    concealed.rows[MESSAGE][2].style.flags |= CellStyle::HIDDEN;
    for next in [
        concealed,
        claude("Password: |"),
        claude_with("|", "Enter a passphrase:"),
        claude_with("|", "Enter to select · Esc to cancel"),
        claude("Something else|"),
        claude("|{A different question}"),
        codex("|"),
        claude("!|"),
    ] {
        let mut desk = Desk::new(claude("|"));
        desk.types("private");
        assert!(desk.guesses());
        desk.waits(50).gets_with(moved_editor(next), Some(0));
        assert!(!desk.guesses());
        assert!(desk.ahead.open.iter().all(|open| open.key == Key::Other));
    }
    let mut desk = Desk::new(codex("|"));
    desk.types("run");
    desk.types("\r");
    desk.types("answer");
    desk.waits(50).gets_with(moved_editor(codex("|")), Some(0));
    assert!(!desk.guesses());
    assert!(desk.ahead.open.iter().all(|open| open.key == Key::Other));
}

#[test]
fn many_keys_take_no_more_room_than_a_few() {
    let mut desk = Desk::new(shell("$ |"));
    for _ in 0..5000 {
        desk.types("ab\x7f");
    }
    assert!(desk.ahead.open.len() <= MOST);
    assert!(desk.ahead.ways.len() <= MOST + 1);
    let seen = desk.waits(80).gets(shell("$ aaaa|"));
    assert_eq!(seen, "$ aaaa|");
    desk.types("b");
    desk.waits(80).gets(shell("$ aaaab|"));
    assert_eq!(desk.types("c"), "$ aaaabc|");
}

#[test]
fn a_guess_costs_one_row_of_a_large_screen() {
    let mut large = claude("|");
    let rule = large.rows[MESSAGE - 1][0].clone();
    for row in &mut large.rows {
        let fill = if row[0].text == "─" {
            rule.clone()
        } else {
            row[COLS - 1].clone()
        };
        row.resize(300, fill);
    }
    let words = vec![
        Cell {
            text: "x".into(),
            ..large.rows[0][1].clone()
        };
        300
    ];
    large.rows.splice(0..0, vec![words; 100 - ROWS]);
    let mut desk = Desk::new(large);
    assert_eq!(desk.types("hello"), "❯ hello|");

    let edit = desk.ahead.edit(&desk.real, desk.now).unwrap();
    let again = desk.ahead.edit(&desk.real, desk.now).unwrap();
    assert_eq!(edit.rows[0].1.len(), 300);
    assert!(std::ptr::eq(edit.rows, again.rows), "it was copied");
    // Every other row of the whole screen is a copy of the real one.
    let seen = desk.ahead.screen(&desk.real, desk.now).unwrap();
    let text = |row: &Vec<Cell>| row.iter().map(|cell| cell.text.clone()).collect::<Vec<_>>();
    let rows = seen.rows.iter().zip(&desk.real.rows);
    let other: Vec<_> = rows
        .enumerate()
        .filter(|(_, (a, b))| text(a) != text(b))
        .collect();
    assert_eq!((seen.rows.len(), other.len()), (100, 1));
    assert_eq!(other[0].0, edit.rows[0].0);
}

#[test]
fn no_screen_and_no_key_stops_it() {
    let rule = "─".repeat(COLS);
    let rows = [
        "",
        &rule,
        "❯ so",
        "› {Ask}",
        "! ls",
        "  two",
        "中中",
        "-- INSERT --",
        " ─ ready │ 1",
        "  esc to cancel",
        "           ❯",
        "Password:",
        "$ ls    -la",
        "word{↑}",
        "╭──────────────────╮",
        "│ ❯ so             │",
        "│   two rows     █ │",
        "╰──────────── M ─╯",
        "a row that has a letter in all its cells",
    ];
    let keys = [
        "a",
        "é",
        "中",
        "e\u{301}",
        " ",
        "\x7f",
        "\r",
        "\\\r",
        "\x1b\r",
        "\x1b[D",
        "\x1b[C",
        "\x1b",
        "!",
        "?",
        "\x18",
        "\x1b[Z",
        "\x1b[200~so\x1b[201~",
        "so on",
        "a longer piece with more words",
        "\x01",
        "\x05",
        "\x15",
        "\x17",
        "\x1bb",
        "\x1bf",
    ];
    let mut seed = 7_u64;
    let mut any = |most: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % most as u64) as usize
    };
    let mut ahead = Ahead::default();
    let mut frame = screen(&[], false);
    let mut now = Instant::now();
    for _ in 0..40_000 {
        now += Duration::from_millis(any(150) as u64);
        match any(8) {
            0..3 => {
                let height = any(8);
                let picked: Vec<&str> = (0..height).map(|_| rows[any(rows.len())]).collect();
                frame = screen(&picked, false);
                let width = [0, 1, 9, 12, COLS][any(5)];
                for row in &mut frame.rows {
                    row.truncate(width);
                    let at = any(4 * COLS);
                    if let Some(cell) = row.get_mut(at) {
                        cell.style.flags = CellStyle::INVERSE;
                    }
                }
                let cursor = (any(width + 2) as u16, any(height + 1) as u16);
                frame.cursor = (any(3) > 0).then_some(cursor);
                let read = ahead.sent.saturating_sub(any(9) as u64);
                ahead.came(&frame, (any(4) > 0).then_some(read), now);
            }
            3..7 => ahead.typed(&frame, keys[any(keys.len())], now),
            _ if any(20) == 0 => ahead.clear(),
            _ => {}
        }
        ahead.changes_in(now);
        if let Some(seen) = ahead.screen(&frame, now) {
            let size = |frame: &Frame| frame.rows.iter().map(Vec::len).collect::<Vec<_>>();
            assert_eq!(size(&seen), size(&frame));
        }
    }
}
