//! Keyboard events and one-shot touch modifiers share the same VT encoding.
//! Only the current pane's owner decides whether to enqueue the returned text.
use anyhow::{Result, ensure};
use egui::{Event, ImeEvent, Key, Modifiers};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
}

impl Held {
    pub fn press(&mut self, key: Key, modifiers: Modifiers) -> String {
        let mut bytes = String::new();
        let ctrl = self.ctrl || modifiers.ctrl;
        let alt = self.alt || modifiers.alt;
        let shift = modifiers.shift;
        let mode = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
        let cursor = match key {
            Key::ArrowUp => Some('A'),
            Key::ArrowDown => Some('B'),
            Key::ArrowRight => Some('C'),
            Key::ArrowLeft => Some('D'),
            Key::Home => Some('H'),
            Key::End => Some('F'),
            _ => None,
        };
        if let Some(direction) = cursor {
            bytes = if mode == 1 {
                format!("\x1b[{direction}")
            } else {
                format!("\x1b[1;{mode}{direction}")
            };
        } else {
            let plain = match key {
                Key::Escape => "\x1b",
                Key::Enter if shift => "\x1b\r",
                Key::Enter => "\r",
                Key::Tab if shift => "\x1b[Z",
                Key::Tab => "\t",
                Key::Backspace if ctrl => "\x08",
                Key::Backspace => "\x7f",
                Key::Insert => "\x1b[2~",
                Key::Delete => "\x1b[3~",
                Key::PageUp => "\x1b[5~",
                Key::PageDown => "\x1b[6~",
                Key::F1 => "\x1bOP",
                Key::F2 => "\x1bOQ",
                Key::F3 => "\x1bOR",
                Key::F4 => "\x1bOS",
                Key::F5 => "\x1b[15~",
                Key::F6 => "\x1b[17~",
                Key::F7 => "\x1b[18~",
                Key::F8 => "\x1b[19~",
                Key::F9 => "\x1b[20~",
                Key::F10 => "\x1b[21~",
                Key::F11 => "\x1b[23~",
                Key::F12 => "\x1b[24~",
                _ => "",
            };
            if !plain.is_empty() {
                if alt {
                    bytes.push('\x1b');
                }
                bytes.push_str(plain);
            } else if (modifiers.ctrl || modifiers.alt) && !modifiers.mac_cmd && !modifiers.shift {
                // A physical chord may not produce a separate text event.
                let name = key.name();
                if name.len() == 1 && name.as_bytes()[0].is_ascii_alphabetic() {
                    bytes = Self { ctrl, alt }.text(&name.to_ascii_lowercase());
                }
            }
        }
        if !bytes.is_empty() {
            *self = Self::default();
        }
        bytes
    }

    pub fn text(&mut self, value: &str) -> String {
        if value.is_empty() {
            return String::new();
        }
        let held = std::mem::take(self);
        let mut text = String::new();
        if held.alt {
            text.push('\x1b');
        }
        if held.ctrl && value.len() == 1 {
            let ch = value.as_bytes()[0].to_ascii_uppercase();
            if (b'A'..=b'_').contains(&ch) {
                text.push(char::from(ch & 0x1f));
                return text;
            }
        }
        text.push_str(value);
        text
    }
}

/// What a program gets for pasted words. When it takes a paste as one piece,
/// the line breaks stay in it. In any other program a line break would press
/// Enter, so it becomes a space.
pub fn paste(words: &str, whole: bool) -> String {
    let mut text = String::with_capacity(words.len());
    let mut letters = words.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\r' | '\n' => {
                if letter == '\r' {
                    letters.next_if_eq(&'\n');
                }
                text.push(if whole { '\r' } else { ' ' });
            }
            '\t' => text.push(letter),
            _ if letter.is_control() => {}
            _ => text.push(letter),
        }
    }
    if whole && !text.is_empty() {
        text = format!("\x1b[200~{text}\x1b[201~");
    }
    text
}

/// A path as it goes to a program: in quotes when it has a space, as a
/// terminal puts a file that someone dropped on it.
pub fn path_words(path: &std::path::Path) -> Result<String> {
    let plain = path
        .to_str()
        .filter(|path| !path.is_empty() && !path.chars().any(char::is_control));
    let Some(path) = plain else {
        anyhow::bail!("Rename the file to remove control characters before attaching it.");
    };
    Ok(if path.contains(char::is_whitespace) {
        format!("\"{path}\"")
    } else {
        path.to_owned()
    })
}

pub fn capture(events: &[Event], composing: &mut bool, held: &mut Held) -> Result<String> {
    let ime = *composing
        || events.iter().any(|event| {
            matches!(
                event,
                Event::Ime(ImeEvent::Commit(_) | ImeEvent::Preedit(_))
            )
        });
    // AltGr on international layouts can also arrive as Ctrl+Alt and a
    // printable character. Prefer the text generated by the OS.
    let printable = events
        .iter()
        .any(|event| matches!(event, Event::Text(_) | Event::Paste(_)));
    let mut text = String::new();
    for event in events {
        match event {
            Event::Ime(ImeEvent::Preedit(value)) => *composing = !value.is_empty(),
            Event::Ime(ImeEvent::Disabled) => *composing = false,
            Event::Ime(ImeEvent::Commit(value)) => {
                *composing = false;
                if !value.chars().any(char::is_control) {
                    text.push_str(&held.text(value));
                }
            }
            Event::Text(value) if !ime && !value.chars().any(char::is_control) => {
                text.push_str(&held.text(value))
            }
            Event::Paste(value) => {
                ensure!(
                    !value.chars().any(char::is_control),
                    "Paste one line of plain text into this terminal."
                );
                *held = Held::default();
                text.push_str(value);
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } if !ime => {
                if printable && (modifiers.alt || modifiers.ctrl) && key.name().len() == 1 {
                    continue;
                }
                text.push_str(&held.press(*key, *modifiers));
            }
            _ => {}
        }
    }
    ensure!(
        text.len() <= togle_session::INPUT_BYTES,
        "Paste up to 4 KB at a time."
    );
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_actions_cannot_become_control_keys_after_focus_changes() {
        let press = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        };
        let send = |events: &[Event]| capture(events, &mut false, &mut Held::default()).unwrap();
        assert_eq!(send(&[Event::Copy, Event::Cut]), "");
        assert_eq!(send(&[press(Key::C)]), "\x03");
        assert_eq!(send(&[press(Key::X)]), "\x18");
    }

    #[test]
    fn buttons_and_physical_keys_have_the_same_effect() {
        let mut held = Held::default();
        assert_eq!(held.press(Key::Tab, Modifiers::SHIFT), "\x1b[Z");
        assert_eq!(held.press(Key::C, Modifiers::CTRL), "\x03");
        held.ctrl = true;
        assert_eq!(held.text("c"), "\x03");
        assert_eq!(held.text("c"), "c");
        held.alt = true;
        assert_eq!(held.press(Key::ArrowLeft, Modifiers::NONE), "\x1b[1;3D");
        assert_eq!(held.press(Key::ArrowLeft, Modifiers::NONE), "\x1b[D");
        held.ctrl = true;
        assert_eq!(held.press(Key::ArrowRight, Modifiers::NONE), "\x1b[1;5C");
        assert_eq!(held.press(Key::D, Modifiers::CTRL), "\x04");
    }
    #[test]
    fn a_paste_keeps_its_lines_only_where_the_program_takes_it_as_one() {
        let words = "one\r\n\ttwo\rthree\n\x1b[201~four\x07\u{85}";
        assert_eq!(
            paste(words, true),
            "\x1b[200~one\r\ttwo\rthree\r[201~four\x1b[201~"
        );
        assert_eq!(paste(words, false), "one \ttwo three [201~four");
        assert_eq!(paste("\x1b\x07", true), "");
        let long = "Zeile äöü\n".repeat(9000);
        assert_eq!(paste(&long, true).matches("Zeile äöü\r").count(), 9000);
    }

    #[test]
    fn a_path_with_a_space_is_quoted() {
        let words = |path: &str| path_words(std::path::Path::new(path));
        assert_eq!(words("/tmp/a.png").unwrap(), "/tmp/a.png");
        assert_eq!(
            words("C:\\My files\\a.png").unwrap(),
            "\"C:\\My files\\a.png\""
        );
        assert!(words("/tmp/a\x1b.png").is_err());
    }

    #[test]
    fn composition_is_not_duplicated_or_split_by_paste() {
        let mut composing = false;
        let mut held = Held::default();
        let mut keys = |events: &[Event]| capture(events, &mut composing, &mut held);
        assert_eq!(
            keys(&[Event::Ime(ImeEvent::Preedit("a".into()))]).unwrap(),
            ""
        );
        assert_eq!(
            keys(&[
                Event::Text("Ä".into()),
                Event::Ime(ImeEvent::Commit("Ä".into()))
            ])
            .unwrap(),
            "Ä"
        );
        assert!(keys(&[Event::Paste("text\nnext".into())]).is_err());
        assert!(keys(&[Event::Paste("text\x1b[201~".into())]).is_err());
        assert!(keys(&[Event::Text("🌱".repeat(1100))]).is_err());
    }
}
