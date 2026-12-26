//! A made-up CLI for tests: lines that it printed, and a prompt below them.
//! It draws like Codex or like Claude Code and leaves the wheel to the window.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The marks around a paste.
pub(crate) const PASTE: (&str, &str) = ("\x1b[200~", "\x1b[201~");

pub(crate) struct Cli {
    /// Codex hides the cursor, shows a part of the echo and then all of it.
    /// Claude Code always hides it and draws one of its own.
    pub codex: bool,
    pub got: String,
    pub lines: Vec<String>,
    words: String,
    pasting: bool,
    drawn: bool,
}

impl Cli {
    pub fn new(codex: bool, lines: usize) -> Self {
        Self {
            codex,
            got: String::new(),
            lines: (0..lines).map(|line| format!("line {line}.")).collect(),
            words: String::new(),
            pasting: false,
            drawn: false,
        }
    }

    pub fn take(&mut self, keys: &str) {
        self.got.push_str(keys);
        let mut rest = keys;
        while let Some(key) = rest.chars().next() {
            if let Some(next) = rest.strip_prefix(PASTE.0) {
                (self.pasting, rest) = (true, next);
                continue;
            }
            if let Some(next) = rest.strip_prefix(PASTE.1) {
                (self.pasting, rest) = (false, next);
                continue;
            }
            rest = &rest[key.len_utf8()..];
            match key {
                '\r' | '\n' if self.pasting => self.words.push(' '),
                '\r' => {
                    let words = std::mem::take(&mut self.words);
                    self.lines.push(format!("sent {words}."));
                }
                '\x7f' => {
                    self.words.pop();
                }
                key => self.words.push(key),
            }
        }
    }

    /// The row of the prompt, and the column of the cursor in it. A long
    /// prompt shows its end.
    pub fn prompt(&self, whole: bool) -> (String, usize) {
        let mark = if self.codex { '›' } else { '❯' };
        let count = self.words.chars().count();
        let left = count - usize::from(!whole && count > 0);
        let from = left.saturating_sub(50);
        let words: String = self.words.chars().take(left).skip(from).collect();
        let col = words.chars().count() + 2;
        let own = if self.codex { "" } else { "\x1b[7m \x1b[27m" };
        (format!("{mark} {words}{own}"), col)
    }

    /// What it writes to a real terminal, with lines that are new.
    pub fn draw(&mut self, new: &[String], whole: bool) -> String {
        let mut text = String::from("\x1b[?25l");
        let (prompt, col) = self.prompt(whole);
        if self.drawn && !whole && new.is_empty() {
            return text + "\r" + &prompt + "\x1b[K";
        }
        if std::mem::replace(&mut self.drawn, true) {
            text += "\x1b[1A\r\x1b[J";
        }
        for line in new {
            text += line;
            text += "\r\n";
        }
        text += &format!("\r\n{prompt}\r\nready\x1b[1A\r\x1b[{col}C");
        if whole && self.codex {
            text += "\x1b[?25h";
        }
        text
    }
}

/// How long something felt on a computer that has other work at the same time.
/// It counts the naps of a thread that does nothing else. When the processors
/// have no time for this program, the naps wait as well.
pub(crate) struct Felt(Arc<Mutex<Vec<Instant>>>);

const NAP: Duration = Duration::from_millis(5);

impl Felt {
    pub fn start() -> Self {
        let naps = Arc::<Mutex<Vec<Instant>>>::default();
        let kept = Arc::downgrade(&naps);
        std::thread::spawn(move || {
            while let Some(naps) = kept.upgrade() {
                naps.lock().unwrap().push(Instant::now());
                drop(naps);
                std::thread::sleep(NAP);
            }
        });
        Self(naps)
    }

    /// A nap takes at least this time, so this is never too long.
    pub fn between(&self, from: Instant, to: Instant) -> Duration {
        let naps = self.0.lock().unwrap();
        let during = naps.iter().filter(|at| (from..to).contains(at)).count();
        NAP * during.saturating_sub(1) as u32
    }
}
