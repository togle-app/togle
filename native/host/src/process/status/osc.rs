//! Streaming terminal OSC status reader for the foreground program. Supports
//! `OSC 7501` (structured agent state), `OSC 9;4` (progress state), `OSC 133`
//! (semantic shell integration), and `OSC 0`/`OSC 2` (title spinner glyphs).
//! Never stores raw titles, prompts, or messages.
use togle_session::AgentStatus;

const LIMIT: usize = 4096;
const BUF_LIMIT: usize = 64;
const TITLE_LIMIT: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Signal {
    pub status: AgentStatus,
    pub structured: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Idle,
    Esc,
    Code,
    O7501,
    O9,
    O133,
    Title,
    Drop,
}

#[derive(Default, Clone, Copy)]
enum Field {
    #[default]
    Key,
    State,
    Skip,
}

pub(crate) struct Scanner {
    mode: Mode,
    escaped: bool,
    code: u32,
    code_len: u8,
    length: usize,
    field: Field,
    word: [u8; 7],
    used: usize,
    status: Option<AgentStatus>,
    buf: [u8; BUF_LIMIT],
    buf_len: usize,
    overflow: bool,
    /// Persists across OSC packets so non-status OSCs (e.g. OSC 7) do not
    /// forget that the tab title was showing an active spinner.
    title_spinning: bool,
}

impl Default for Scanner {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            escaped: false,
            code: 0,
            code_len: 0,
            length: 0,
            field: Field::default(),
            word: [0; 7],
            used: 0,
            status: None,
            buf: [0; BUF_LIMIT],
            buf_len: 0,
            overflow: false,
            title_spinning: false,
        }
    }
}

impl Scanner {
    fn reset_packet(&mut self) {
        self.mode = Mode::Idle;
        self.escaped = false;
        self.code = 0;
        self.code_len = 0;
        self.length = 0;
        self.field = Field::Key;
        self.word = [0; 7];
        self.used = 0;
        self.status = None;
        self.buf_len = 0;
        self.overflow = false;
    }

    /// An OSC can span many reads. A read can also contain many reports.
    /// Prefers the last structured signal in the chunk if one was observed.
    pub(crate) fn observe(&mut self, bytes: &[u8]) -> Option<Signal> {
        let mut best: Option<Signal> = None;
        let mut record = |sig: Option<Signal>| {
            if let Some(sig) = sig {
                match best {
                    Some(prev) if prev.structured && !sig.structured => {}
                    _ => best = Some(sig),
                }
            }
        };
        let mut iter = bytes.iter().copied();
        while let Some(byte) = iter.next() {
            if self.mode == Mode::Idle && byte != b'\x1b' {
                if !iter.any(|b| b == b'\x1b') {
                    break;
                }
                self.mode = Mode::Esc;
                continue;
            }
            if self.escaped {
                if byte == b'\\' {
                    let sig = self.finish();
                    record(sig);
                    continue;
                }
                // A broken record can be followed immediately by a new OSC.
                self.reset_packet();
                if byte == b']' {
                    self.mode = Mode::Code;
                    continue;
                }
                if byte == b'\x1b' {
                    self.mode = Mode::Esc;
                }
                continue;
            }
            match self.mode {
                Mode::Idle => {
                    if byte == b'\x1b' {
                        self.mode = Mode::Esc;
                    }
                }
                Mode::Esc => {
                    if byte == b']' {
                        self.mode = Mode::Code;
                        self.code = 0;
                        self.code_len = 0;
                    } else if byte == b'\x1b' {
                        self.mode = Mode::Esc;
                    } else {
                        self.reset_packet();
                    }
                }
                Mode::Code => match byte {
                    b'0'..=b'9' if self.code_len < 6 => {
                        self.code = self.code * 10 + u32::from(byte - b'0');
                        self.code_len += 1;
                    }
                    b';' if self.code_len > 0 => {
                        self.mode = match self.code {
                            7501 => Mode::O7501,
                            9 => Mode::O9,
                            133 => Mode::O133,
                            0 | 2 => Mode::Title,
                            _ => Mode::Drop,
                        };
                    }
                    b'\x1b' => self.mode = Mode::Esc,
                    _ => self.reset_packet(),
                },
                Mode::O7501 => match byte {
                    b'\x1b' => self.escaped = true,
                    b'\x07' => {
                        let sig = self.finish();
                        record(sig);
                    }
                    b' '..=b'~' if self.length < LIMIT => {
                        self.length += 1;
                        if !self.push_7501(byte) {
                            self.reset_packet();
                        }
                    }
                    _ => self.reset_packet(),
                },
                Mode::O9 | Mode::O133 => match byte {
                    b'\x1b' => self.escaped = true,
                    b'\x07' => {
                        let sig = self.finish();
                        record(sig);
                    }
                    b' '..=b'~' if self.length < LIMIT => {
                        self.length += 1;
                        if self.buf_len < BUF_LIMIT {
                            self.buf[self.buf_len] = byte;
                            self.buf_len += 1;
                        } else {
                            self.overflow = true;
                        }
                    }
                    _ => self.reset_packet(),
                },
                Mode::Title => match byte {
                    b'\x1b' => self.escaped = true,
                    b'\x07' => {
                        let sig = self.finish();
                        record(sig);
                    }
                    b if b < b' ' => self.reset_packet(),
                    byte if self.length < LIMIT => {
                        self.length += 1;
                        if self.buf_len == 0 && matches!(byte, b' ' | b'\t') {
                            continue;
                        }
                        if self.buf_len < TITLE_LIMIT {
                            self.buf[self.buf_len] = byte;
                            self.buf_len += 1;
                        }
                    }
                    _ => self.overflow = true,
                },
                Mode::Drop => match byte {
                    b'\x1b' => self.escaped = true,
                    b'\x07' => self.reset_packet(),
                    _ if self.length < LIMIT => self.length += 1,
                    _ => self.reset_packet(),
                },
            }
        }
        best
    }

    fn push_7501(&mut self, byte: u8) -> bool {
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

    fn finish(&mut self) -> Option<Signal> {
        let result = match self.mode {
            Mode::O7501 => self
                .close_field()
                .then_some(self.status)
                .flatten()
                .map(|status| Signal {
                    status,
                    structured: true,
                }),
            Mode::O9 => self.finish_9(),
            Mode::O133 => self.finish_133(),
            Mode::Title => self.finish_title(),
            _ => None,
        };
        self.reset_packet();
        result
    }

    fn finish_9(&self) -> Option<Signal> {
        if self.overflow {
            return None;
        }
        let body = std::str::from_utf8(&self.buf[..self.buf_len]).ok()?;
        let rest = body.strip_prefix("4;")?;
        let (state, percent) = match rest.split_once(';') {
            Some((state, pct)) => (state, Some(pct)),
            None => (rest, None),
        };
        if let Some(pct) = percent
            && (pct.is_empty() || !pct.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        let status = match state {
            "0" => AgentStatus::Idle,
            "1" | "3" => AgentStatus::Working,
            "2" => AgentStatus::Failed,
            "4" => AgentStatus::Waiting,
            _ => return None,
        };
        Some(Signal {
            status,
            structured: true,
        })
    }

    fn finish_133(&self) -> Option<Signal> {
        let body = std::str::from_utf8(&self.buf[..self.buf_len]).ok()?;
        let (marker, rest) = match body.split_once(';') {
            Some((marker, rest)) => (marker, Some(rest)),
            None => (body, None),
        };
        let status = match marker {
            "A" | "B" => AgentStatus::Idle,
            "C" => AgentStatus::Working,
            "D" => match rest {
                None => AgentStatus::Ready,
                Some(rest) => {
                    let code = rest.split(';').next().unwrap_or_default();
                    let code: i32 = code.parse().ok()?;
                    if code == 0 {
                        AgentStatus::Ready
                    } else {
                        AgentStatus::Failed
                    }
                }
            },
            _ => return None,
        };
        Some(Signal {
            status,
            structured: true,
        })
    }

    fn finish_title(&mut self) -> Option<Signal> {
        if self.buf_len == 0 {
            return None;
        }
        let slice = &self.buf[..self.buf_len];
        let valid_len = match std::str::from_utf8(slice) {
            Ok(s) => s.len(),
            Err(err) => err.valid_up_to(),
        };
        let text = std::str::from_utf8(&slice[..valid_len]).ok()?;
        let first = text.chars().next()?;
        let status = match first {
            '\u{2800}'..='\u{28ff}' | '◐' | '◓' | '◑' | '◒' | '\u{25f4}'..='\u{25f7}' => {
                self.title_spinning = true;
                AgentStatus::Working
            }
            '🔔' | '⚠' | '❓' | '✋' => {
                self.title_spinning = false;
                AgentStatus::Waiting
            }
            '❌' | '✖' | '✗' => {
                self.title_spinning = false;
                AgentStatus::Failed
            }
            '✳' | '✓' | '✔' | '✅' | '◇' | '◆' => {
                let was = std::mem::replace(&mut self.title_spinning, false);
                if was {
                    AgentStatus::Ready
                } else {
                    AgentStatus::Idle
                }
            }
            _ => {
                if std::mem::replace(&mut self.title_spinning, false) {
                    AgentStatus::Ready
                } else {
                    return None;
                }
            }
        };
        Some(Signal {
            status,
            structured: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AgentStatus::*;

    fn status(sig: Option<Signal>) -> Option<AgentStatus> {
        sig.map(|s| s.status)
    }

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
                    assert_eq!(
                        scanner.observe(&report.as_bytes()[cut..]),
                        Some(Signal {
                            status: expected,
                            structured: true
                        })
                    );
                }
                let mut scanner = Scanner::default();
                assert_eq!(
                    report
                        .as_bytes()
                        .chunks(1)
                        .find_map(|byte| scanner.observe(byte)),
                    Some(Signal {
                        status: expected,
                        structured: true
                    })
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
        assert_eq!(status(scanner.observe(next)), Some(Waiting));
        assert_eq!(
            status(scanner.observe(b"\x1b]0;state=working\x07\x1b]7501;state=done\x07")),
            Some(Ready)
        );
    }

    #[test]
    fn parses_osc_9_4_progress_and_ignores_notifications() {
        for (payload, expected) in [
            ("4;0", Idle),
            ("4;1;42", Working),
            ("4;2", Failed),
            ("4;3", Working),
            ("4;4;80", Waiting),
        ] {
            let packet = format!("\x1b]9;{payload}\x07");
            let mut scanner = Scanner::default();
            assert_eq!(
                packet
                    .as_bytes()
                    .chunks(1)
                    .find_map(|b| scanner.observe(b)),
                Some(Signal {
                    status: expected,
                    structured: true
                }),
                "{payload}"
            );
        }
        let mut scanner = Scanner::default();
        assert_eq!(scanner.observe(b"\x1b]9;Build finished\x07"), None);
        assert_eq!(scanner.observe(b"\x1b]9;4;9\x07"), None);
        assert_eq!(scanner.observe(b"\x1b]9;4;1;abc\x07"), None);
    }

    #[test]
    fn parses_osc_133_semantic_shell_integration() {
        let mut scanner = Scanner::default();
        for (payload, expected) in [
            ("A", Idle),
            ("A;aid=12", Idle),
            ("B", Idle),
            ("C", Working),
            ("D", Ready),
            ("D;0", Ready),
            ("D;0;aid=12", Ready),
            ("D;1", Failed),
            ("D;127", Failed),
        ] {
            assert_eq!(
                scanner.observe(format!("\x1b]133;{payload}\x07").as_bytes()),
                Some(Signal {
                    status: expected,
                    structured: true
                }),
                "{payload}"
            );
        }
        assert_eq!(scanner.observe(b"\x1b]133;D;nope\x07"), None);
        assert_eq!(scanner.observe(b"\x1b]133;Z\x07"), None);
    }

    #[test]
    fn parses_osc_0_and_2_title_spinners_without_triggering_on_static_titles() {
        let mut scanner = Scanner::default();
        assert_eq!(scanner.observe(b"\x1b]0;user@host: ~/repo\x07"), None);
        assert_eq!(scanner.observe(b"\x1b]2;zsh\x07"), None);
        assert_eq!(
            scanner.observe("\x1b]0;⠋ Thinking…\x07".as_bytes()),
            Some(Signal {
                status: Working,
                structured: false
            })
        );
        // Unrelated OSC 7 between title frames does not clear title_spinning.
        assert_eq!(scanner.observe(b"\x1b]7;file://host/repo\x07"), None);
        assert_eq!(
            scanner.observe("\x1b]2;✳ Done\x07".as_bytes()),
            Some(Signal {
                status: Ready,
                structured: false
            })
        );
        // Repeating done/idle icon when not spinning reports Idle.
        assert_eq!(
            scanner.observe("\x1b]0;✳ Claude Code\x07".as_bytes()),
            Some(Signal {
                status: Idle,
                structured: false
            })
        );
        // Spinning -> plain title transitions to Ready.
        let mut s2 = Scanner::default();
        assert_eq!(
            "\x1b]2;⠙ Working\x07"
                .as_bytes()
                .chunks(1)
                .find_map(|b| s2.observe(b)),
            Some(Signal {
                status: Working,
                structured: false
            })
        );
        assert_eq!(
            s2.observe(b"\x1b]2;zsh\x07"),
            Some(Signal {
                status: Ready,
                structured: false
            })
        );
        assert_eq!(
            s2.observe("\x1b]0;🔔 Approval needed\x07".as_bytes()),
            Some(Signal {
                status: Waiting,
                structured: false
            })
        );
        assert_eq!(
            s2.observe("\x1b]0;❌ Failed\x07".as_bytes()),
            Some(Signal {
                status: Failed,
                structured: false
            })
        );
    }
}
