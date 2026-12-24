//! Streaming OSC 7501 reader for the foreground program. Keep only a state,
//! even when a PTY read ends halfway through a command, title or message.
use togle_session::AgentStatus;

const START: &[u8] = b"\x1b]7501;";
const LIMIT: usize = 4096;

#[derive(Default)]
enum Field {
    #[default]
    Key,
    State,
    Skip,
}

#[derive(Default)]
pub(super) struct Scanner {
    matched: usize,
    escaped: bool,
    length: usize,
    field: Field,
    word: [u8; 7],
    used: usize,
    status: Option<AgentStatus>,
}

impl Scanner {
    /// An OSC can span many reads. A read can also contain many reports.
    pub(super) fn observe(&mut self, bytes: &[u8]) -> Option<AgentStatus> {
        let mut last = None;
        let mut bytes = bytes.iter().copied();
        while let Some(byte) = bytes.next() {
            if self.matched == 0 && byte != START[0] {
                if !bytes.any(|byte| byte == START[0]) {
                    break;
                }
                self.matched = 1;
                continue;
            }
            if self.escaped {
                if byte == b'\\' {
                    last = self.finish().or(last);
                    continue;
                }
                // A broken record can be followed immediately by a new one.
                *self = Self {
                    matched: 1,
                    ..Self::default()
                };
            }
            if self.matched < START.len() {
                self.matched = if byte == START[self.matched] {
                    self.matched + 1
                } else {
                    usize::from(byte == START[0])
                };
                continue;
            }
            match byte {
                b'\x1b' => self.escaped = true,
                b'\x07' => last = self.finish().or(last),
                b' '..=b'~' if self.length < LIMIT => {
                    self.length += 1;
                    if !self.push(byte) {
                        *self = Self::default();
                    }
                }
                _ => *self = Self::default(),
            }
        }
        last
    }

    fn push(&mut self, byte: u8) -> bool {
        match byte {
            b':' => self.close_field(),
            b'=' if matches!(self.field, Field::Key) => {
                self.field = match self.word.get(..self.used) {
                    // A subagent or tool has its own id. A child must never
                    // finish, suspend or clear the parent agent's turn.
                    Some(b"" | b"id") => return false,
                    Some(b"state") if self.status.is_some() => return false,
                    Some(b"state") => Field::State,
                    _ => Field::Skip,
                };
                self.used = 0;
                true
            }
            _ if matches!(self.field, Field::Skip) => true,
            _ if matches!(self.field, Field::Key)
                && !byte.is_ascii_alphanumeric()
                && !matches!(byte, b'_' | b'-') =>
            {
                false
            }
            _ => {
                if let Some(slot) = self.word.get_mut(self.used) {
                    *slot = byte;
                }
                self.used += 1;
                true
            }
        }
    }

    fn close_field(&mut self) -> bool {
        match self.field {
            Field::Key => return false,
            Field::State => {
                self.status = Some(match self.word.get(..self.used) {
                    Some(b"idle" | b"clear") => AgentStatus::Idle,
                    Some(b"working") => AgentStatus::Working,
                    Some(b"blocked") => AgentStatus::Waiting,
                    Some(b"error") => AgentStatus::Failed,
                    Some(b"done") => AgentStatus::Ready,
                    _ => return false,
                });
            }
            Field::Skip => {}
        }
        self.used = 0;
        self.field = Field::Key;
        true
    }

    fn finish(&mut self) -> Option<AgentStatus> {
        let result = if self.close_field() {
            self.status
        } else {
            None
        };
        *self = Self::default();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentStatus::*;

    #[test]
    fn any_boundary_between_pty_reads_is_safe() {
        for (word, expected) in [
            ("idle", Idle),
            ("working", Working),
            ("blocked", Waiting),
            ("error", Failed),
            ("done", Ready),
            ("clear", Idle),
        ] {
            for end in ["\x07", "\x1b\\"] {
                let report = format!("text\x1b[1m\x1b]7501;app=agy:state={word}:msg=VGVzdA=={end}");
                for cut in 0..report.len() {
                    let mut scanner = Scanner::default();
                    assert_eq!(scanner.observe(&report.as_bytes()[..cut]), None);
                    assert_eq!(scanner.observe(&report.as_bytes()[cut..]), Some(expected));
                }
                let mut scanner = Scanner::default();
                assert_eq!(
                    report
                        .as_bytes()
                        .chunks(1)
                        .find_map(|byte| scanner.observe(byte)),
                    Some(expected)
                );
            }
        }
    }

    #[test]
    fn ignore_probes_children_unknown_states_and_corrupt_fields() {
        let mut scanner = Scanner::default();
        for bad in [
            "?",
            "state=next",
            "state=",
            "state=done:missing",
            "state=error:state=idle",
            "state=working:id=child",
            "id=x:state=error",
            "state=blocked\x03",
            "state=done: id=child",
            "msg=state=working",
            "app=agy",
            "state=done:",
        ] {
            assert_eq!(
                scanner.observe(format!("\x1b]7501;{bad}\x07").as_bytes()),
                None,
                "{bad}"
            );
        }
        let huge = format!("\x1b]7501;state=done:msg={}\x07", "x".repeat(50_000));
        assert_eq!(scanner.observe(huge.as_bytes()), None);
        assert_eq!(scanner.observe(b"\x1b]7501;state=done"), None);
        let next = b"\x1b]7501;state=working\x07\x1b]7501;state=blocked:kind=auth\x1b\\\x1b]7501;state=done:id=child\x07";
        assert_eq!(scanner.observe(next), Some(Waiting));
        assert_eq!(
            scanner.observe(b"\x1b]0;state=working\x07\x1b]7501;state=done\x07"),
            Some(Ready)
        );
    }
}
