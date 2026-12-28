//! Finds the last command of a shell and what it printed. A shell reports
//! neither, so the host notes the row where a person begins to type and reads
//! from there.
mod command;
mod listeners;
mod ports;

use anyhow::Result;
pub(crate) use ports::{Shells, conflict};
use std::collections::VecDeque;
use togle_native_ghostty::{Begun, Terminal};
use togle_session::{Cell, shell::Output};
use unicode_width::UnicodeWidthStr;

/// The program that listens on a port.
#[cfg(test)]
pub(crate) fn listener(port: u16) -> Option<u32> {
    let mut all = listeners::all()?.into_iter();
    all.find(|listener| listener.port == port)?.pid
}

/// How many rows of a long output are read, counted from its end.
const ROWS: usize = 400;

/// The last command and its output, as the terminal shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Printed {
    /// Another one for each command.
    pub number: u64,
    /// The words in front of the command.
    pub prompt: String,
    pub command: Option<String>,
    pub lines: Vec<String>,
    /// Earlier lines of the output are not here.
    pub cut: bool,
    /// The shell shows the prompt of this command again.
    pub ready: bool,
    /// A later command printed nothing.
    pub over: bool,
}

impl Printed {
    pub fn output(self) -> Output {
        Output::new(self.command.as_deref(), self.lines, self.cut)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    /// With the blanks at its end.
    text: String,
    /// The line goes on in the next row.
    goes_on: bool,
}

/// The words of a row. The second half of a wide letter has none.
pub(crate) fn words(cells: &[Cell]) -> String {
    let mut text = String::with_capacity(cells.len());
    let mut wide = false;
    for cell in cells {
        match cell.text.as_str() {
            "" if wide => {}
            "" => text.push(' '),
            letter => text.push_str(letter),
        }
        wide = !cell.text.is_empty() && cell.text.width() == 2;
    }
    text
}

/// The end of a terminal, down to the row of the cursor.
#[derive(Default)]
struct Tail {
    /// The number of its first row, counted from the oldest one.
    first: usize,
    rows: VecDeque<Row>,
    /// Where the cursor stands in the last row.
    column: usize,
}

impl Tail {
    fn end(&self) -> usize {
        self.first + self.rows.len()
    }

    fn row(&self, at: usize) -> Option<&Row> {
        self.rows.get(at.checked_sub(self.first)?)
    }

    /// The whole line that starts in this row, and the row after it.
    fn line(&self, at: usize) -> Option<(String, usize)> {
        let mut text = String::new();
        let mut next = at;
        while let Some(row) = self.row(next) {
            text += &row.text;
            next += 1;
            if !row.goes_on {
                break;
            }
        }
        (next > at).then_some((text, next))
    }

    /// The first row of the line with the cursor.
    fn open(&self) -> usize {
        let mut at = self.end().saturating_sub(1);
        while at > self.first && self.row(at - 1).is_some_and(|row| row.goes_on) {
            at -= 1;
        }
        at
    }

    /// Whole lines between two rows.
    fn lines(&self, from: usize, to: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let mut at = from.max(self.first);
        while at < to.min(self.end()) {
            let Some((text, next)) = self.line(at) else {
                break;
            };
            lines.push(text.trim_end().to_owned());
            at = next;
        }
        lines
    }
}

/// How the prompts of common shells end.
fn asks(prompt: &str) -> bool {
    prompt
        .trim_end()
        .ends_with(['>', '$', '#', '%', '❯', '›', '»', '➜', 'λ', '→', '▶'])
}

/// A command that someone typed: its row, its prompt and its words.
struct Typed {
    number: u64,
    row: usize,
    prompt: String,
    command: String,
    /// The row after the command.
    next: usize,
}

/// `older` reads the line of a row above the tail.
fn choose(tail: &Tail, begun: &[Begun], older: impl Fn(usize) -> Option<String>) -> Printed {
    let open = tail.open();
    let here = tail.line(open).map(|(text, _)| text).unwrap_or_default();
    let waits = |prompt: &str| here.starts_with(prompt.trim_end());
    // A command can also end at another prompt, as after `cd`.
    let asked = asks(&here[..at_column(&here, tail.column)]);
    let mut typed: Vec<Typed> = Vec::new();
    for begun in begun {
        let row = begun.row as usize;
        let prompt = begun.prompt.as_str();
        // An answer to a program is no command. A screen that someone cleared
        // doesn't show the prompt in this row any more.
        if prompt.trim().is_empty() || !(asks(prompt) || waits(prompt)) {
            continue;
        }
        let line = match row < tail.first {
            true => older(row).map(|text| (text, tail.first)),
            false => tail.line(row),
        };
        let Some((text, next)) = line else { continue };
        let Some(command) = text.strip_prefix(prompt.trim_end()) else {
            continue;
        };
        typed.retain(|before| before.row != row);
        typed.push(Typed {
            number: begun.number,
            row,
            prompt: prompt.trim_end().to_owned(),
            command: if begun.cancelled {
                String::new()
            } else {
                command.trim().to_owned()
            },
            next,
        });
    }
    if typed.is_empty() {
        typed.extend(guessed(tail, open, &here));
    }
    typed.sort_by_key(|line| line.row);
    let mut end = tail.end();
    let mut over = false;
    let mut quiet = None;
    for line in typed.iter().rev() {
        let printed = |lines, over| Printed {
            number: line.number,
            prompt: line.prompt.clone(),
            command: Some(line.command.clone()).filter(|words| !words.is_empty()),
            lines,
            cut: line.row < tail.first && tail.first > line.row + 1,
            ready: open > line.row && waits(&line.prompt),
            over,
        };
        if line.row >= open {
            // Someone types this one.
            end = line.row;
            continue;
        }
        let ready = open > line.row && waits(&line.prompt);
        let mut lines = tail.lines(line.next, if ready || asked { end.min(open) } else { end });
        while lines
            .last()
            .is_some_and(|last| last.is_empty() || *last == line.prompt)
        {
            lines.pop();
        }
        if !lines.is_empty() {
            return printed(lines, over);
        }
        end = line.row;
        if !line.command.is_empty() && !line.command.ends_with("^C") {
            quiet.get_or_insert_with(|| printed(Vec::new(), false));
            over = true;
        }
    }
    if let Some(quiet) = quiet {
        return quiet;
    }
    let last = if asked { open } else { tail.end() };
    Printed {
        lines: tail.lines(tail.first, last),
        cut: tail.first > 0,
        ..Printed::default()
    }
}

/// Where the letter in this column starts.
fn at_column(text: &str, column: usize) -> usize {
    text.char_indices()
        .nth(column)
        .map_or(text.len(), |(at, _)| at)
}

/// Nobody noted where the command began. The same prompt stands in front of
/// it and at the cursor. A short one could also start any other line.
fn guessed(tail: &Tail, open: usize, here: &str) -> Option<Typed> {
    let prompt = here[..at_column(here, tail.column)].trim_end();
    if prompt.chars().count() < 4 || !asks(prompt) {
        return None;
    }
    let mut at = tail.first;
    let mut found = None;
    while at < open {
        let Some((text, next)) = tail.line(at) else {
            break;
        };
        if let Some(command) = text.strip_prefix(prompt)
            && !command.trim().is_empty()
        {
            found = Some(Typed {
                number: 0,
                row: at,
                prompt: prompt.to_owned(),
                command: command.trim().to_owned(),
                next,
            });
        }
        at = next;
    }
    found
}

/// Notes that someone begins to type at the cursor.
pub(crate) fn begin(terminal: &mut Terminal, live: &togle_session::Frame) -> Result<()> {
    let Some((row, column)) = terminal.cursor_line()? else {
        return Ok(());
    };
    let top = terminal.kept()? as usize;
    let row = (row as usize).checked_sub(top);
    let cells = row.and_then(|row| live.rows.get(row));
    let cells = cells.map_or(&[][..], |cells| &cells[..cells.len().min(column.into())]);
    terminal.begin_line(words(cells))
}

pub(crate) fn read(terminal: &mut Terminal) -> Result<Printed> {
    let Some((cursor, column)) = terminal.cursor_line()? else {
        // A program fills the screen, and that is all there is to read.
        let (frame, view) = terminal.screen()?;
        let mut tail = Tail::default();
        tail.rows.extend(rows(&frame, &view));
        return Ok(Printed {
            lines: tail.lines(0, tail.end()),
            ..Printed::default()
        });
    };
    let kept = terminal.kept()? as usize;
    let end = cursor as usize + 1;
    let mut tail = Tail {
        first: end,
        rows: VecDeque::new(),
        column: column.into(),
    };
    let mut back = 0;
    loop {
        let (frame, at, view) = terminal.history(back as u32)?;
        let top = kept.saturating_sub(at as usize);
        let height = frame.rows.len();
        let fresh: Vec<Row> = rows(&frame, &view)
            .take(tail.first.saturating_sub(top))
            .collect();
        if fresh.is_empty() {
            break;
        }
        tail.first = top;
        for row in fresh.into_iter().rev() {
            tail.rows.push_front(row);
        }
        if top == 0 || tail.rows.len() >= ROWS {
            break;
        }
        back = kept - top + height;
    }
    let begun = terminal.begun();
    let mut above = Vec::new();
    for row in begun.iter().map(|begun| begun.row as usize) {
        if row < tail.first {
            let (frame, at, view) = terminal.history((kept - row) as u32)?;
            let top = kept.saturating_sub(at as usize);
            let mut near = Tail {
                first: top,
                ..Tail::default()
            };
            near.rows.extend(rows(&frame, &view));
            above.extend(near.line(row).map(|(text, _)| (row, text)));
        }
    }
    Ok(choose(&tail, &begun, |row| {
        let line = above.iter().find(|(at, _)| *at == row);
        line.map(|(_, text)| text.clone())
    }))
}

fn rows(
    frame: &togle_session::Frame,
    view: &togle_session::ScreenView,
) -> impl Iterator<Item = Row> {
    frame.rows.iter().enumerate().map(|(y, cells)| Row {
        text: words(cells),
        goes_on: view.marks.wrapped.contains(&(y as u16)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROMPT: &str = "PS D:\\storefront> ";

    fn tail(rows: &[&str]) -> Tail {
        let row = |text: &&str| Row {
            goes_on: text.ends_with('\\'),
            text: text.trim_end_matches('\\').to_owned(),
        };
        Tail {
            first: 0,
            rows: rows.iter().map(row).collect(),
            column: rows.last().map_or(0, |row| row.chars().count()),
        }
    }

    fn begun(rows: &[(u32, &str)]) -> Vec<Begun> {
        let begun = |(at, (row, prompt)): (usize, &(u32, &str))| Begun {
            number: at as u64 + 1,
            row: *row,
            prompt: (*prompt).to_owned(),
            cancelled: false,
        };
        rows.iter().enumerate().map(begun).collect()
    }

    fn found(rows: &[&str], typed: &[(u32, &str)]) -> Printed {
        choose(&tail(rows), &begun(typed), |_| None)
    }

    #[test]
    fn an_interrupted_draft_without_a_visible_control_character_is_not_a_quiet_command() {
        let rows = tail(&[
            "sh-3.2$ ./dev",
            "Port 3000 is already in use",
            "sh-3.2$ abc",
            "sh-3.2$ ",
        ]);
        let mut marks = begun(&[(0, "sh-3.2$ "), (2, "sh-3.2$ ")]);
        assert!(choose(&rows, &marks, |_| None).over);
        marks[1].cancelled = true;
        let printed = choose(&rows, &marks, |_| None);
        assert_eq!(printed.number, 1);
        assert_eq!(printed.lines, ["Port 3000 is already in use"]);
        assert!(printed.ready && !printed.over);
    }

    #[test]
    fn the_last_command_goes_from_its_prompt_to_the_next_one() {
        let printed = found(
            &[
                "PS D:\\storefront> git status",
                "clean",
                "",
                "PS D:\\storefront> npm run dev",
                "",
                "> storefront@1.0.0 dev",
                "> vite --port 3000 --\\",
                "strictPort",
                "",
                "Error: Port 3000 is already in use",
                "PS D:\\storefront> ",
                "PS D:\\storefront> ",
            ],
            &[(0, PROMPT), (3, PROMPT)],
        );
        assert_eq!(printed.command.as_deref(), Some("npm run dev"));
        assert_eq!(printed.prompt, PROMPT.trim_end());
        assert_eq!(
            printed.lines,
            [
                "",
                "> storefront@1.0.0 dev",
                "> vite --port 3000 --strictPort",
                "",
                "Error: Port 3000 is already in use",
            ]
        );
        assert!(printed.ready && !printed.cut && !printed.over);
        assert_eq!(printed.number, 2);
    }

    #[test]
    fn a_running_program_an_open_line_and_a_quiet_command_are_told_apart() {
        let running = found(
            &["PS D:\\storefront> npm run dev", "Local: 3000", ""],
            &[(0, PROMPT)],
        );
        assert_eq!(running.lines, ["Local: 3000"]);
        assert!(!running.ready);
        let rows = [
            "PS D:\\storefront> npm run dev",
            "Port 3000 is already in use",
            "PS D:\\storefront> npm run bui",
        ];
        let typing = found(&rows, &[(0, PROMPT), (2, PROMPT)]);
        assert_eq!(typing.command.as_deref(), Some("npm run dev"));
        assert!(typing.ready && !typing.over);
        let rows = [
            "PS D:\\storefront> npm run dev",
            "Port 3000 is already in use",
            "PS D:\\storefront> npm^C",
            "PS D:\\storefront> ",
        ];
        assert!(!found(&rows, &[(0, PROMPT), (2, PROMPT)]).over);
        let rows = [
            "PS D:\\storefront> npm run dev",
            "Port 3000 is already in use",
            "PS D:\\storefront> cd web",
            "PS D:\\storefront\\web> ",
        ];
        let moved = found(&rows, &[(0, PROMPT), (2, PROMPT)]);
        assert_eq!(moved.command.as_deref(), Some("npm run dev"));
        assert!(moved.over && !moved.ready);
        let quiet = found(
            &["PS D:\\storefront> cd web", "PS D:\\storefront\\web> "],
            &[(0, PROMPT)],
        );
        assert_eq!(quiet.command.as_deref(), Some("cd web"));
        assert!(quiet.output().is_empty());
    }

    #[test]
    fn answers_to_a_program_and_cleared_rows_are_no_commands() {
        let rows = [
            "PS D:\\storefront> npm init",
            "package name: shop",
            "Is this OK? (yes) y",
            "written",
            "PS D:\\storefront> ",
        ];
        let typed = [
            (0, PROMPT),
            (1, "package name: "),
            (2, "Is this OK? (yes) "),
        ];
        let printed = found(&rows, &typed);
        assert_eq!(printed.command.as_deref(), Some("npm init"));
        assert_eq!(printed.lines.len(), 3);
        let rows = ["one", "two", "PS D:\\storefront> "];
        let cleared = found(&rows, &[(0, PROMPT)]);
        assert_eq!(cleared.command, None);
        assert_eq!(cleared.lines, ["one", "two"]);
    }

    #[test]
    fn without_a_note_the_same_prompt_shows_where_the_command_began() {
        let rows = [
            "PS D:\\storefront> ls",
            "a.txt",
            "PS D:\\storefront> pwd",
            "D:\\storefront",
            "PS D:\\storefront> ",
        ];
        let printed = found(&rows, &[]);
        assert_eq!(printed.command.as_deref(), Some("pwd"));
        assert_eq!(printed.lines, ["D:\\storefront"]);
        // Programs print such short signs in front of other words too.
        let short = found(&["$ vite", "ready", "$ "], &[]);
        assert_eq!(short.command, None);
        assert_eq!(short.lines, ["$ vite", "ready"]);
    }

    #[test]
    fn a_command_above_a_long_output_keeps_its_words() {
        let mut rows = tail(&["1041", "1042", "PS D:\\storefront> "]);
        rows.first = 1_042;
        let begun = begun(&[(7, PROMPT)]);
        let printed = choose(&rows, &begun, |row| {
            (row == 7).then(|| format!("{PROMPT}npm test   "))
        });
        assert_eq!(printed.command.as_deref(), Some("npm test"));
        assert_eq!(printed.lines, ["1041", "1042"]);
        assert!(printed.cut && printed.ready);
        let gone = choose(&rows, &begun, |_| None);
        assert_eq!(gone.command, None);
        assert!(gone.cut);
    }

    #[test]
    fn a_real_terminal_gives_back_what_a_shell_printed() -> Result<()> {
        let Some(library) = std::env::var_os("TOGLE_GHOSTTY_VT") else {
            return Ok(());
        };
        let library = std::path::PathBuf::from(library);
        let mut terminal = unsafe { Terminal::load(&library, 30, 8) }?;
        let type_at = |terminal: &mut Terminal, command: &str| -> Result<()> {
            let (frame, _) = terminal.screen()?;
            begin(terminal, &frame)?;
            terminal.write(format!("{command}\r\n").as_bytes());
            Ok(())
        };
        terminal.write(b"\x1b[32muser@box\x1b[0m:~$ ");
        type_at(&mut terminal, "cat wide.txt")?;
        terminal.write("\x1b[1m界a💡b\x1b[0m\t|\r\n\x1b[8mhidden\x1b[0m seen\r\n".as_bytes());
        terminal.write(b"\x1b[32muser@box\x1b[0m:~$ ");
        let printed = read(&mut terminal)?;
        assert_eq!(printed.command.as_deref(), Some("cat wide.txt"));
        assert_eq!(printed.lines, ["界a💡b  |", "       seen"]);
        assert!(printed.ready);
        type_at(&mut terminal, "seq 1 3000")?;
        for line in 1..=3_000 {
            terminal.write(format!("{line}\r\n").as_bytes());
        }
        terminal.write(b"user@box:~$ ");
        let printed = read(&mut terminal)?;
        assert_eq!(printed.command.as_deref(), Some("seq 1 3000"));
        assert_eq!(printed.lines.last().unwrap(), "3000");
        assert!(printed.cut && printed.lines.len().abs_diff(ROWS) <= 8);
        let long = "x".repeat(70);
        type_at(&mut terminal, &format!("echo {long}"))?;
        terminal.write(format!("{long}\r\nuser@box:~$ ").as_bytes());
        let printed = read(&mut terminal)?;
        assert_eq!(printed.command, Some(format!("echo {long}")));
        assert_eq!(printed.lines, [long]);
        terminal.write(b"\x1b[?1049h\x1b[Hfull screen");
        assert_eq!(read(&mut terminal)?.lines[0], "full screen");
        Ok(())
    }
}
