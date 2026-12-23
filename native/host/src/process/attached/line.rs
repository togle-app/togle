//! Model edits to a possible slash command while the CLI repaints.
//! Keep only a bounded command name. Ordinary text and arguments are
//! represented by spaces or opaque cells, even during a bracketed paste.
const LIMIT: usize = 32;
const MASK: u8 = b'?';

#[derive(Clone, Default)]
pub(super) struct Line {
    prefix: Vec<u8>,
    length: usize,
    cursor: usize,
}

impl Line {
    pub fn empty(&self) -> bool {
        self.length == 0
    }

    pub fn text(&self) -> &str {
        if !self.prefix.starts_with(b"/") {
            return "";
        }
        let end = self
            .prefix
            .iter()
            .position(|b| *b == b' ')
            .unwrap_or(self.length);
        // The untracked part of a long word cannot be assumed to be an argument.
        self.prefix
            .get(..end)
            .and_then(|word| std::str::from_utf8(word).ok())
            .unwrap_or_default()
    }

    pub fn push(&mut self, byte: u8) {
        // The next deletion removes one scalar, not one UTF-8 code unit.
        if byte & 0xc0 == 0x80 || (self.cursor == 0 && byte.is_ascii_whitespace()) {
            return;
        }
        if self.cursor < LIMIT {
            let cell = if byte.is_ascii_whitespace() {
                b' '
            } else if byte.is_ascii_graphic() && !self.prefix[..self.cursor].contains(&b' ') {
                byte
            } else {
                MASK
            };
            self.prefix.insert(self.cursor, cell);
            self.prefix.truncate(LIMIT);
            self.protect();
        }
        self.cursor += 1;
        self.length += 1;
    }

    /// A user can type "resume", then insert the slash with Home, or
    /// delete the first character in "x/exit" before the CLI repaints.
    /// Apart from an actual slash command, retain only the normalized
    /// prefix of a known protected name. Always mask arguments.
    fn protect(&mut self) {
        let end = self
            .prefix
            .iter()
            .position(|b| *b == b' ')
            .unwrap_or(self.prefix.len());
        for cell in &mut self.prefix[end..] {
            if *cell != b' ' {
                *cell = MASK;
            }
        }
        let word = &mut self.prefix[..end];
        if word.starts_with(b"/") || word.is_empty() {
            return;
        }
        let start = word.iter().position(|b| *b == b'/').unwrap_or(0);
        word[..start].fill(MASK);
        let candidate = &mut word[start..];
        candidate.make_ascii_lowercase();
        if !super::possible_name(candidate.strip_prefix(b"/").unwrap_or(candidate)) {
            candidate.fill(MASK);
        }
    }

    fn erase(&mut self, start: usize, end: usize) {
        let n = self.prefix.len();
        self.prefix.drain(start.min(n)..end.min(n));
        self.length -= end - start;
        self.cursor = start;
        // Unknown characters pulled into the prefix by a deletion stay opaque.
        self.prefix.resize(self.length.min(LIMIT), MASK);
        self.protect();
    }

    /// Return true when a key edits text. Cursor motion alone does not
    /// change whether Chat may write to the PTY.
    pub fn edit(&mut self, key: &[u8]) -> bool {
        match key {
            b"\x01" | b"\x1b[H" | b"\x1bOH" | b"\x1b[1~" | b"\x1b[7~" => self.cursor = 0,
            b"\x05" | b"\x1b[F" | b"\x1bOF" | b"\x1b[4~" | b"\x1b[8~" => self.cursor = self.length,
            b"\x02" => self.left(),
            b"\x06" | b"\x1b[C" | b"\x1bOC" | b"\x1b[1C" | b"\x1b[1;1C" | b"\x1b[1;1:1C"
            | b"\x1b[1;1:2C" => {
                self.cursor = (self.cursor + 1).min(self.length);
            }
            b"\x08" | b"\x7f" if self.cursor > 0 => {
                self.erase(self.cursor - 1, self.cursor);
                return true;
            }
            b"\x04" | b"\x1b[3~" if self.cursor < self.length => {
                self.erase(self.cursor, self.cursor + 1);
                return true;
            }
            b"\x0b" => {
                self.erase(self.cursor, self.length);
                return true;
            }
            b"\x15" => {
                self.erase(0, self.cursor);
                return true;
            }
            b"\x17" if self.cursor <= self.prefix.len() => {
                let mut start = self.cursor;
                while start > 0 && self.prefix[start - 1] == b' ' {
                    start -= 1;
                }
                while start > 0 && self.prefix[start - 1] != b' ' {
                    start -= 1;
                }
                self.erase(start, self.cursor);
                return true;
            }
            _ => {}
        }
        false
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }
}
