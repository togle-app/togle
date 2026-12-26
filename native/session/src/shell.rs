//! What a shell printed last, as words that a person can read before an agent
//! gets them, and a development server that found its port taken.
use crate::{
    agent_start::one_line,
    collab::{hidden, visible},
    quote::REPLY_LIMIT,
};
use serde::{Deserialize, Serialize};

/// How much of an output fits into one message beside a question about it.
pub const OUTPUT_LIMIT: usize = 3_600;
/// A longer command doesn't fit the note about its port.
const COMMAND_LIMIT: usize = 2_000;
/// Stands where earlier lines of a long output are missing.
pub const CUT: &str = "[… earlier output left out …]";
/// Stands in front of an output when the draft is still empty.
pub const QUESTION: &str = "Help me understand this output.";
/// Nobody knows what became of a question about a shell.
pub const UNCLEAR: &str = "Togle did not answer. Try again.";

/// The last command of a shell and what it printed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    /// As it stands behind the prompt. Absent when Togle can't tell where the
    /// output began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub lines: Vec<String>,
    /// Earlier lines are not here.
    #[serde(default)]
    pub cut: bool,
}

/// A command that found its port taken, while a program listens there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    /// Another number for each command of this shell.
    pub number: u64,
    pub port: u16,
    pub holder: Holder,
    pub offer: Offer,
}

/// Who listens on the port.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    /// Something that runs in this terminal of Togle.
    Session(u64),
    /// The same for a window of another device. It knows the terminals beside
    /// an agent by these IDs, and the first terminal without one.
    Pane(Option<String>),
    /// A terminal of a session that the window doesn't show.
    Elsewhere,
    /// A program outside Togle, by its file name.
    Program(String),
    /// The computer doesn't say which program it is.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Offer {
    /// Nothing listens on this port, and the command takes it.
    Command { port: u16, command: String },
    /// Togle doesn't know how this command takes a port.
    Unknown { port: Option<u16> },
    /// Every port that Togle tried is taken.
    Full,
}

/// What a window of another device asks about a shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Help {
    /// The last command and what it printed.
    Output,
    /// Whether the last command found its port taken.
    Port,
    /// Puts that command into the prompt with this free port.
    Free { number: u64, port: u16 },
}

/// What the computer of the shell answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Helped {
    Output(Output),
    Port(Option<Conflict>),
    /// The command stands in the prompt.
    Typed,
}

impl Helped {
    /// None when it answers something else. The words came from another
    /// computer, so signs that nobody sees are taken out once more.
    pub fn to(self, help: Help) -> Option<Self> {
        Some(match (self, help) {
            (Self::Output(output), Help::Output) => {
                let command = output.command.as_deref();
                Self::Output(Output::new(command, output.lines, output.cut))
            }
            (Self::Port(conflict), Help::Port) => Self::Port(conflict.map(Conflict::clean)),
            (Self::Typed, Help::Free { .. }) => Self::Typed,
            _ => return None,
        })
    }
}

impl Conflict {
    fn clean(mut self) -> Self {
        if let Holder::Program(name) = &self.holder {
            let name = one_line(name, 80).filter(|name| !name.is_empty());
            self.holder = name.map_or(Holder::Unknown, Holder::Program);
        }
        if let Offer::Command { port, command } = &self.offer {
            let fits = units(command) <= COMMAND_LIMIT && !command.contains('\n');
            if !fits || seen(command) != *command {
                self.offer = Offer::Unknown { port: Some(*port) };
            }
        }
        self
    }
}

/// The text as a person sees it. Every kind of blank becomes a plain one.
pub fn seen(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        rest = &rest[ch.len_utf8()..];
        match ch {
            '\u{1b}' => rest = after_escape(rest),
            '\n' => clean.push('\n'),
            '\r' => {
                if !rest.starts_with('\n') {
                    clean.push('\n');
                }
            }
            '\t' => clean.push_str("    "),
            ch if ch.is_whitespace() && !ch.is_control() && !hidden(ch) => clean.push(' '),
            ch => clean.push(ch),
        }
    }
    visible(&clean)
}

/// What follows a control sequence of a terminal.
fn after_escape(text: &str) -> &str {
    let mut chars = text.char_indices();
    match chars.next().map(|(_, ch)| ch) {
        Some('[') => chars
            .find(|(_, ch)| ('@'..='~').contains(ch))
            .map_or("", |(at, ch)| &text[at + ch.len_utf8()..]),
        // A title, a link and the like. It ends with a bell or `ESC \`.
        Some(']' | 'P' | '^' | '_' | 'X') => chars
            .find(|(_, ch)| matches!(ch, '\u{7}' | '\u{1b}'))
            .map_or("", |(at, ch)| {
                let rest = &text[at + ch.len_utf8()..];
                rest.strip_prefix('\\')
                    .filter(|_| ch == '\u{1b}')
                    .unwrap_or(rest)
            }),
        Some(ch) if ch.is_ascii() => &text[1..],
        _ => text,
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The end of `line` that takes at most so many units.
fn end_of(line: &str, room: usize) -> &str {
    let mut from = line.len();
    let mut used = 0;
    for (at, ch) in line.char_indices().rev() {
        used += ch.len_utf16();
        if used > room {
            break;
        }
        from = at;
    }
    &line[from..]
}

impl Output {
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.trim().is_empty())
    }

    /// Clean words, no blank lines around them, and only as much of the end
    /// as fits into a message.
    pub fn new(command: Option<&str>, lines: impl IntoIterator<Item = String>, cut: bool) -> Self {
        let mut lines: Vec<String> = lines
            .into_iter()
            .map(|line| seen(&line).replace('\n', " ").trim_end().to_owned())
            .collect();
        let blank = |line: &String| line.is_empty();
        lines.truncate(lines.len() - lines.iter().rev().take_while(|line| blank(line)).count());
        lines.drain(..lines.iter().take_while(|line| blank(line)).count());
        let command = command
            .map(|command| seen(command).replace('\n', " ").trim().to_owned())
            .filter(|command| !command.is_empty());
        let mut output = Self {
            command,
            lines,
            cut,
        };
        output.fit(OUTPUT_LIMIT);
        output
    }

    /// Leaves out the first lines until the rest takes at most `room`. The
    /// end of an output says most about a failure.
    fn fit(&mut self, room: usize) {
        let mut left = room;
        let mut keep = self.lines.len();
        while keep > 0 {
            let line = &self.lines[keep - 1];
            let size = units(line) + 1;
            if size > left {
                // One endless line, such as a packed file.
                if keep == self.lines.len() {
                    self.lines[keep - 1] = end_of(line, left.saturating_sub(1)).to_owned();
                    keep -= 1;
                }
                self.cut = true;
                break;
            }
            left -= size;
            keep -= 1;
        }
        self.lines.drain(..keep);
    }

    /// The words that go into a message. `terminal` is the name of the shell.
    fn words(&self, terminal: &str) -> String {
        let mut text = match &self.command {
            Some(command) => format!("{terminal} > {command}"),
            None => format!("{terminal} >"),
        };
        if self.cut {
            text += "\n";
            text += CUT;
        }
        for line in &self.lines {
            text += "\n";
            text += line;
        }
        text
    }

    /// Puts the output under what the draft already says. A long draft leaves
    /// less room for it.
    pub fn draft(&self, before: &str, terminal: &str) -> String {
        let before = seen(before);
        let before = match before.trim() {
            "" => QUESTION,
            text => text,
        };
        let terminal = seen(terminal).replace('\n', " ");
        let mut output = self.clone();
        let join = |output: &Self| format!("{before}\n\n{}", output.words(terminal.trim()));
        let size = units(&join(&output));
        if size > REPLY_LIMIT {
            let lines: usize = output.lines.iter().map(|line| units(line) + 1).sum();
            let over = size - REPLY_LIMIT + units(CUT) + 1;
            output.fit(lines.saturating_sub(over));
        }
        join(&output)
    }
}

/// Whether a screen may hold the words of a program that found its port
/// taken. A window asks the host only then.
pub fn may_say_busy(screen: &str) -> bool {
    let screen = screen.to_ascii_lowercase();
    [
        "eaddrinuse",
        "address already in use",
        "in use",
        "10048",
        "only one usage of each socket",
        "already running on port",
        "port is already allocated",
    ]
    .iter()
    .any(|words| screen.contains(words))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(command: &str, lines: &[&str]) -> Output {
        let lines = lines.iter().map(|line| (*line).to_owned());
        Output::new(Some(command), lines, false)
    }

    #[test]
    fn a_draft_starts_with_a_question_or_with_the_words_that_were_there() {
        let printed = output("pwd", &["", "D:\\Projects\\storefront", "", ""]);
        assert_eq!(
            printed.draft("  ", "Terminal 2"),
            "Help me understand this output.\n\nTerminal 2 > pwd\nD:\\Projects\\storefront"
        );
        assert_eq!(
            printed.draft("Is this the right folder?\n", "Terminal 2"),
            "Is this the right folder?\n\nTerminal 2 > pwd\nD:\\Projects\\storefront"
        );
        let unknown = Output::new(None, ["one".to_owned()], false);
        assert!(
            unknown
                .draft("", "Terminal 2")
                .ends_with("\n\nTerminal 2 >\none")
        );
        assert!(output("cls", &["", "  "]).is_empty());
    }

    #[test]
    fn nothing_that_a_person_cannot_see_reaches_the_draft() {
        let printed = output(
            "echo \u{202e}hi\u{200b}",
            &[
                "\u{1b}[31mred\u{1b}[0m and \u{1b}]0;a title\u{7}plain",
                "\u{1b}]8;;https://example.test/hidden\u{1b}\\link\u{1b}]8;;\u{1b}\\",
                "a\tb\u{a0}c\u{3000}d\u{0}\u{8}\u{7f}\u{9b}",
                "tag\u{e0041}\u{e0042}\u{2066}\u{feff}s \u{2028}x\u{fe0f}",
            ],
        );
        assert_eq!(printed.command.as_deref(), Some("echo hi"));
        assert_eq!(
            printed.lines,
            ["red and plain", "link", "a    b c d", "tags x"]
        );
        let text = printed.draft("Wh\u{202e}y?\r\nNow\u{200d}", "Term\u{1b}[2Jinal\n2");
        assert!(
            text.starts_with("Why?\nNow\n\nTerminal 2 > echo hi\n"),
            "{text}"
        );
        assert!(crate::collab::in_sight(&text));
        assert_eq!(
            seen("\u{2764}\u{fe0f} 👩\u{200d}💻"),
            "\u{2764}\u{fe0f} 👩\u{200d}💻"
        );
        assert_eq!(seen("\u{1b}"), "");
        assert_eq!(seen("\u{1b}]never ends"), "");
        assert_eq!(seen("Grüße 界 💡 {}$`\\"), "Grüße 界 💡 {}$`\\");
    }

    #[test]
    fn a_long_output_keeps_its_end_and_says_that_the_start_is_missing() {
        let lines: Vec<String> = (0..2_000).map(|line| format!("line {line}")).collect();
        let printed = Output::new(Some("npm test"), lines, false);
        assert!(printed.cut);
        assert_eq!(printed.lines.last().unwrap(), "line 1999");
        for before in ["", &"💡".repeat(900), &"x".repeat(3_900)] {
            let text = printed.draft(before, "Terminal 2");
            assert!(crate::quote::fits_reply(&text), "{}", units(&text));
            assert!(text.contains(&format!("Terminal 2 > npm test\n{CUT}")));
        }
        assert!(printed.draft("", "Terminal 2").ends_with("\nline 1999"));
        let endless = Output::new(None, ["é界💡".repeat(4_000)], false);
        assert!(endless.cut && endless.lines.len() == 1);
        assert!(units(&endless.lines[0]) < OUTPUT_LIMIT);
        assert!(endless.lines[0].ends_with("é界💡"));
        let whole = output("ls", &["a", "b"]);
        assert!(!whole.cut && !whole.draft("", "x").contains(CUT));
    }

    #[test]
    fn an_answer_of_another_computer_fits_its_question_and_hides_nothing() {
        let port = |holder, command: &str| {
            Helped::Port(Some(Conflict {
                number: 4,
                port: 3000,
                holder,
                offer: Offer::Command {
                    port: 3001,
                    command: command.into(),
                },
            }))
        };
        let fine = port(Holder::Pane(None), "npm run dev --  --port 3001");
        assert_eq!(fine.clone().to(Help::Port), Some(fine.clone()));
        let wire = serde_json::to_value(&fine).unwrap();
        assert_eq!(serde_json::from_value::<Helped>(wire).unwrap(), fine);
        for command in [
            "npm run \u{202e}dev",
            "npm run dev\nrm -rf .",
            &"x".repeat(COMMAND_LIMIT + 1),
        ] {
            let name = Holder::Program("no\u{200b}de\n.exe".into());
            let Some(Helped::Port(Some(found))) = port(name, command).to(Help::Port) else {
                panic!("an answer about a port")
            };
            assert_eq!(found.offer, Offer::Unknown { port: Some(3001) });
            assert_eq!(found.holder, Holder::Program("node .exe".into()));
        }
        let printed = Output {
            command: Some("l\u{202e}s".into()),
            lines: vec!["\u{1b}[31mred\u{200b}".into()],
            cut: true,
        };
        let clean = Helped::Output(printed.clone()).to(Help::Output);
        let Some(Helped::Output(clean)) = clean else {
            panic!("an output")
        };
        assert_eq!(clean.command.as_deref(), Some("ls"));
        assert!(clean.lines == ["red"] && clean.cut);
        let free = Help::Free {
            number: 4,
            port: 3001,
        };
        assert_eq!(Helped::Typed.to(free), Some(Helped::Typed));
        assert_eq!(Helped::Typed.to(Help::Port), None);
        assert_eq!(Helped::Output(printed).to(free), None);
        let asked = serde_json::to_value([Help::Output, Help::Port, free]).unwrap();
        let wire = serde_json::json!(["output", "port", {"free": {"number": 4, "port": 3001}}]);
        assert_eq!(asked, wire);
    }

    #[test]
    fn only_a_screen_with_such_words_is_worth_a_question_to_the_host() {
        for screen in [
            "Error: listen EADDRINUSE: address already in use :::3000",
            "Port 4200 is already in use.",
            "listen tcp :8080: bind: Only one usage of each socket address",
            "Something is already running on port 3000.",
        ] {
            assert!(may_say_busy(screen), "{screen}");
        }
        assert!(!may_say_busy(
            "PS D:\\Projects> npm run dev\nLocal: http://localhost:3000"
        ));
    }
}
