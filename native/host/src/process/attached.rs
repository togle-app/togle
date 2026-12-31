//! The owning agent is fixed for the lifetime of this PTY. Intercept keys at
//! the host so a phone, desktop or a change of input owner sees the same line.
//! Project shells, sign-in PTYs and Chat delivery never use this path.
mod encoding;
mod line;
mod screen;
#[cfg(test)]
mod tests;

use line::Line;
pub(super) use screen::Editor;
use std::time::{Duration, Instant};
use togle_session::Provider;

const CLEAR_LINE: &[u8] = b"\x05\x15"; // End, then erase back to the start.
/// The rest of a cursor key can follow its Escape so long. What comes later is
/// a key of its own.
const ESCAPE: Duration = Duration::from_millis(50);
const NAVIGATION: &str =
    "This terminal stays on its agent session. Choose another one in Sessions.";

const FINISH: &[&str] = &["exit", "quit"];
const CHANGE: &[&str] = &["resume", "fork"];
const CLAUDE: &[&str] = &["continue", "clear", "branch"];
const CODEX: &[&str] = &[
    "agents",
    "agent",
    "new",
    "clear",
    "worktree",
    "subagents",
    "side",
    "btw",
];
const INTERACTIVE: &[&str] = &[
    "new",
    "reset",
    "clear",
    "sessions",
    "conversation",
    "switch",
    "continue",
    "branch",
];
const HERMES: &[&str] = &["sessions", "new", "reset"];

fn possible_name(word: &[u8]) -> bool {
    [FINISH, CHANGE, CLAUDE, CODEX, HERMES, INTERACTIVE]
        .into_iter()
        .flatten()
        .any(|name| name.as_bytes().starts_with(word))
}

fn blocked(provider: Provider, text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?.strip_prefix('/')?;
    if word.len() > 12 {
        return None;
    }
    let name = word.to_ascii_lowercase();
    let commands = match provider {
        Provider::Claude => CLAUDE,
        Provider::Codex => CODEX,
        Provider::Hermes => HERMES,
        Provider::Grok | Provider::Antigravity => INTERACTIVE,
    };
    if FINISH.contains(&name.as_str()) {
        Some(format!(
            "/{name} would close this session. Use Finish session on the computer that runs it."
        ))
    } else if CHANGE.contains(&name.as_str()) || commands.contains(&name.as_str()) {
        Some(format!(
            "/{name} would change this conversation. Choose another one in Sessions."
        ))
    } else {
        None
    }
}

#[derive(Clone, Default)]
pub(super) struct Keys {
    line: Line,
    paste: bool,
    partial: Vec<u8>,
    /// The first byte in `partial` is an Escape that went out then.
    escaped: Option<Instant>,
    // The CLI can still show the last character for several input packets
    // after we deleted it. Do not let Ctrl+D or Left act on an empty editor.
    cleared: bool,
}

pub(super) struct Filtered {
    pub bytes: Vec<u8>,
    pub notice: Option<String>,
    pub editing: Option<bool>,
    pub message: bool,
    pub dismissal: bool,
}

impl Keys {
    pub(super) fn incomplete(&self) -> bool {
        // A lone Escape was already forwarded as an interrupt.
        self.paste || (!self.partial.is_empty() && self.partial != b"\x1b")
    }

    pub fn filter_at(
        &mut self,
        now: Instant,
        provider: Provider,
        bytes: &[u8],
        read: impl FnOnce() -> Option<Editor>,
    ) -> Filtered {
        let view = std::cell::LazyCell::new(|| read().unwrap_or_default());
        let mut output = Filtered {
            bytes: Vec::with_capacity(bytes.len()),
            notice: None,
            editing: None,
            message: false,
            dismissal: false,
        };
        let mut prefix = std::mem::take(&mut self.partial);
        let mut escaped = self.escaped.take();
        // Nobody presses Escape in the middle of a paste. There it begins the
        // end of that, however late the rest comes. A busy computer can also
        // cut a cursor key and send its rest late, in one piece.
        if prefix == b"\x1b"
            && !self.paste
            && !cursor_rest(bytes)
            && escaped.is_some_and(|at| now.saturating_duration_since(at) > ESCAPE)
        {
            prefix.clear();
            escaped = None;
        }
        let mut skip = usize::from(escaped.is_some());
        let mut rest = if prefix.is_empty() {
            bytes
        } else {
            prefix.extend_from_slice(bytes);
            &prefix
        };
        let mut fresh = self.line.empty() && !self.paste;
        let mut line_start = 0;
        while !rest.is_empty() {
            let Some(len) = key_length(rest) else {
                // A lone Escape must interrupt immediately. Keep the prefix
                // only for recognizing a split cursor key or paste marker.
                if rest == b"\x1b" {
                    output.bytes.push(27);
                    // An idle Claude model chooser uses Escape to leave its
                    // menu. The live key is still delivered to the terminal.
                    output.dismissal = bytes == b"\x1b"
                        && !self.paste
                        && provider == Provider::Claude
                        && view.dismissal;
                    if output.dismissal {
                        self.line = Line::default();
                        self.cleared = true;
                        output.editing = Some(false);
                    }
                }
                self.escaped = match skip {
                    0 => (rest == b"\x1b").then_some(now),
                    _ => escaped,
                };
                self.partial.extend_from_slice(rest);
                break;
            };
            let (key, remaining) = rest.split_at(len);
            rest = remaining;
            let forward = &key[skip..];
            skip = 0;
            // Only the classifier sees canonical keys. 'forward' still
            // points to the caller's report, even if it spans two reads.
            let decoded = if self.paste {
                None
            } else {
                encoding::editor_key(key).map(|b| [b])
            };
            let key = decoded.as_ref().map_or(key, |byte| byte.as_slice());
            match key {
                b"\x1b[201~" => self.paste = false,
                _ if self.paste => {
                    self.cleared = false;
                    for byte in key {
                        self.line.push(*byte);
                    }
                    output.editing = Some(true);
                }
                b"\x1b[200~" => self.paste = true,
                b"\x18" | b"\x1f" if provider == Provider::Codex => {
                    output.notice = Some(NAVIGATION.to_owned());
                    continue;
                }
                b"\x04" if self.line.empty() && (self.cleared || view.empty()) => {
                    output.notice = Some(NAVIGATION.to_owned());
                    continue;
                }
                _ if plain_left(key)
                    && provider != Provider::Hermes
                    && self.line.empty()
                    && (self.cleared || view.empty()) =>
                {
                    output.notice = Some(NAVIGATION.to_owned());
                    continue;
                }
                b"\r" | b"\n" => {
                    let caught = [
                        &view.prompt[..],
                        self.line.text(),
                        view.highlighted.as_deref().unwrap_or_default(),
                    ]
                    .into_iter()
                    .find_map(|line| blocked(provider, line));
                    // A redraw can lag behind Backspace or Ctrl+U.
                    let message = !self.cleared && view.message;
                    self.line = Line::default();
                    self.cleared = true;
                    output.editing = Some(false);
                    if let Some(note) = caught {
                        // Do not leave a second Enter (CRLF, phone key burst)
                        // to submit an approval or a blank line afterwards.
                        if fresh && !view.prompt.starts_with('/') {
                            output.bytes.truncate(line_start);
                        } else {
                            output.bytes.extend_from_slice(CLEAR_LINE);
                        }
                        output.notice = Some(note);
                        break;
                    }
                    // A pasted line break, Shift+Enter, history navigation,
                    // editing key or a stale screen cannot resume agent mail.
                    output.message =
                        key == b"\r" && message && output.bytes.is_empty() && rest.is_empty();
                    line_start = output.bytes.len() + forward.len();
                    fresh = true;
                }
                b"\x03" if self.line.empty() && view.idle => {
                    output.notice = Some(
                        "The agent is idle. Use Finish session on the computer that runs it."
                            .into(),
                    );
                    continue;
                }
                b"\x03" => {
                    self.line = Line::default();
                    self.cleared = true;
                    output.editing = Some(false);
                    line_start = output.bytes.len() + forward.len();
                    fresh = true;
                }
                // The editor itself now owns a recalled or completed line.
                b"\x1b[A" | b"\x1bOA" | b"\x1b[B" | b"\x1bOB" | b"\x10" | b"\x0e" | b"\x12"
                | b"\t" => self.cleared = false,
                _ if plain_left(key) => self.line.left(),
                [byte @ (0x20..=0x7e | 0x80..=0xff)] => {
                    self.cleared = false;
                    self.line.push(*byte);
                    output.editing = Some(true);
                }
                _ => {
                    if self.line.edit(key) {
                        output.editing = Some(!self.line.empty());
                        if self.line.empty() {
                            self.cleared = true;
                            line_start = output.bytes.len() + forward.len();
                            fresh = true;
                        }
                    }
                }
            }
            output.bytes.extend_from_slice(forward);
        }
        output
    }
}

fn plain_left(key: &[u8]) -> bool {
    matches!(
        key,
        b"\x1bOD" | b"\x1b[D" | b"\x1b[1D" | b"\x1b[1;1D" | b"\x1b[1;1:1D" | b"\x1b[1;1:2D"
    )
}

/// Whether this is a cursor key without its Escape, and nothing else.
fn cursor_rest(bytes: &[u8]) -> bool {
    match bytes {
        [b'O', b'A'..=b'D' | b'F' | b'H'] => true,
        [b'[', numbers @ .., b'A'..=b'D' | b'F' | b'H'] => numbers
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b';')),
        _ => false,
    }
}

// Consume one byte or escape sequence. Mouse reports, cursor-position
// replies and focus events are forwarded intact without changing the line.
pub(super) fn key_length(bytes: &[u8]) -> Option<usize> {
    match bytes {
        [27] | [27, b'O'] => None,
        [27, b'O', 0x20..=0x7e, ..] => Some(3),
        [27, b'[', b'M', ..] => (bytes.len() >= 6).then_some(6),
        [27, b'[', tail @ ..] => {
            for (index, byte) in tail.iter().take(64).enumerate() {
                match byte {
                    0x40..=0x7e => return Some(index + 3),
                    0x20..=0x3f => {}
                    _ => return Some(index + 2),
                }
            }
            (tail.len() >= 64).then_some(66)
        }
        _ => Some(1),
    }
}
