//! What someone typed, one key at a time. Only the keys whose effect can be
//! told before the program answers have a name of their own here.
use std::iter;
use unicode_width::UnicodeWidthChar as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    /// A letter that fills one cell.
    Letter(char),
    /// A letter that fills two cells, or a letter and the mark that belongs to
    /// it. The words are known then, but not where the next one goes.
    Wide(char),
    Back,
    Delete,
    Left,
    Right,
    Home,
    End,
    /// Everything before the cursor goes.
    BackLine,
    /// The word before the cursor goes, or the cursor goes over a word.
    BackWord,
    WordLeft,
    WordRight,
    /// To the start or to the end of the line, through all of its rows.
    Start,
    Finish,
    /// The message goes on in the next row.
    Break,
    Enter,
    /// A turn of the wheel, or this window came to the front. What is typed
    /// stays as it is.
    Still,
    /// Shift+Tab. Agents change to another mode and keep the message.
    Mode,
    /// The key after this one is a command, even in the box of an agent.
    Chord,
    /// Anything else. It can change what the keys after it mean.
    Other,
}

impl Key {
    /// Whether typing means the same after this key.
    pub fn goes_on(self) -> bool {
        matches!(
            self,
            Self::Letter(_) | Self::Wide(_) | Self::Back | Self::Left | Self::Right | Self::Still
        )
    }
}

/// The most letters that count as typed when they come in one piece, such as
/// a dictated sentence. Programs show only a label for a long paste.
const PIECE: usize = 200;
const PASTE: &str = "\x1b[200~";
const PASTED: &str = "\x1b[201~";

/// The keys in `text` and how many bytes each of them has.
pub(super) fn read(text: &str) -> Vec<(Key, usize)> {
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let length = match first {
            '\x1b' if rest.starts_with(PASTE) => paste(rest, &mut keys),
            '\x1b' => {
                let (key, length) = escape(rest);
                keys.push((key, length));
                length
            }
            '\r' | '\x7f' | '\x18' | '\x01' | '\x05' | '\x15' | '\x17' => {
                let key = match first {
                    '\r' => Key::Enter,
                    '\x7f' => Key::Back,
                    '\x01' => Key::Start,
                    '\x05' => Key::Finish,
                    '\x15' => Key::BackLine,
                    '\x17' => Key::BackWord,
                    _ => Key::Chord,
                };
                keys.push((key, 1));
                1
            }
            _ if first.is_control() => {
                keys.push((Key::Other, first.len_utf8()));
                first.len_utf8()
            }
            _ => {
                let words = rest.find(char::is_control).unwrap_or(rest.len());
                // A message that comes with its Enter leaves the box at once.
                let sent = rest[words..].starts_with('\r');
                if sent || rest[..words].chars().count() > PIECE {
                    keys.push((Key::Other, words));
                } else {
                    keys.extend(letters(&rest[..words]).map(|(key, c)| (key, c.len_utf8())));
                }
                words
            }
        };
        rest = &rest[length..];
    }
    keys
}

fn letters(words: &str) -> impl Iterator<Item = (Key, char)> {
    let mut letters = words.chars().peekable();
    iter::from_fn(move || {
        let letter = letters.next()?;
        let marked = letters.peek().is_some_and(|next| next.width() == Some(0));
        let key = match letter.width() {
            Some(1) if !marked => Key::Letter(letter),
            _ => Key::Wide(letter),
        };
        Some((key, letter))
    })
}

/// The program reads a paste as a whole. So its letters count as read when
/// the end of it is. The path of a picture becomes a label in some programs.
fn paste(text: &str, keys: &mut Vec<(Key, usize)>) -> usize {
    let (words, length) = match text.find(PASTED) {
        Some(end) => (&text[PASTE.len()..end], end + PASTED.len()),
        None => ("\r", text.len()),
    };
    let short = words.chars().count() <= PIECE;
    if words.is_empty() || !short || words.contains(|c: char| c.is_control() || "/\\".contains(c)) {
        keys.push((Key::Other, length));
        return length;
    }
    let typed = letters(words).enumerate();
    keys.extend(typed.map(|(at, (key, _))| (key, if at == 0 { length } else { 0 })));
    length
}

/// A key that starts with the Escape character.
fn escape(text: &str) -> (Key, usize) {
    let mut letters = text[1..].char_indices();
    let end = |at: usize, last: char| 1 + at + last.len_utf8();
    match letters.next() {
        None | Some((_, '\x1b')) => (Key::Other, 1),
        Some((_, '\r')) => (Key::Break, 2),
        Some((_, '\x7f')) => (Key::BackWord, 2),
        Some((_, 'b')) => (Key::WordLeft, 2),
        Some((_, 'f')) => (Key::WordRight, 2),
        Some((_, 'O')) => match letters.next() {
            Some((at, 'C')) => (Key::Right, end(at, 'C')),
            Some((at, 'D')) => (Key::Left, end(at, 'D')),
            Some((at, 'H')) => (Key::Home, end(at, 'H')),
            Some((at, 'F')) => (Key::End, end(at, 'F')),
            Some((at, last)) => (Key::Other, end(at, last)),
            None => (Key::Other, text.len()),
        },
        Some((_, '[')) => {
            let Some((at, last)) = letters.find(|(_, c)| matches!(c, '@'..='~')) else {
                return (Key::Other, text.len());
            };
            let length = end(at, last);
            match (&text[2..length - 1], last) {
                ("", 'C') => (Key::Right, length),
                ("", 'D') => (Key::Left, length),
                ("1;3" | "1;5", 'C') => (Key::WordRight, length),
                ("1;3" | "1;5", 'D') => (Key::WordLeft, length),
                ("", 'H') | ("1" | "7", '~') => (Key::Home, length),
                ("", 'F') | ("4" | "8", '~') => (Key::End, length),
                ("3", '~') => (Key::Delete, length),
                ("", 'Z') => (Key::Mode, length),
                ("", 'I' | 'O') => (Key::Still, length),
                // The old report of the mouse has three more bytes.
                ("", 'M') => {
                    let more = text[length..].chars().take(3);
                    let turn = text[length..].starts_with(['`', 'a']);
                    let length = length + more.map(char::len_utf8).sum::<usize>();
                    (if turn { Key::Still } else { Key::Other }, length)
                }
                (report, 'M' | 'm') if report.starts_with(['<']) => {
                    let button = report[1..].split(';').next();
                    let turn = button.and_then(|n| n.parse().ok()).is_some_and(wheel);
                    (if turn { Key::Still } else { Key::Other }, length)
                }
                _ => (Key::Other, length),
            }
        }
        Some((at, last)) => (Key::Other, end(at, last)),
    }
}

fn wheel(button: u32) -> bool {
    button & 64 != 0
}

#[cfg(test)]
mod tests {
    use super::{Key::*, *};

    fn keys(text: &str) -> Vec<Key> {
        let keys = read(text);
        let bytes: usize = keys.iter().map(|(_, bytes)| bytes).sum();
        assert_eq!(bytes, text.len(), "{text:?}");
        keys.into_iter().map(|(key, _)| key).collect()
    }

    #[test]
    fn every_byte_belongs_to_one_key() {
        assert_eq!(keys("aé\x7f\r"), [Letter('a'), Letter('é'), Back, Enter]);
        assert_eq!(keys("\x18a"), [Chord, Letter('a')]);
        assert_eq!(keys("\x1b[D\x1b[C\x1bOD\x1bOC"), [Left, Right, Left, Right]);
        let edges = "\x1b[H\x1b[F\x1bOH\x1bOF\x1b[1~\x1b[4~\x1b[7~\x1b[8~";
        assert_eq!(keys(edges), [Home, End].repeat(4));
        assert_eq!(keys("\x1b[3~\x1b[3;5~\x1b[1;2H"), [Delete, Other, Other]);
        assert_eq!(keys("\x1b\x1b[A\x1b[1;2D\t\x0b"), [Other; 5]);
        assert_eq!(
            keys("\x1b\rb\x1bd\x1b[Z"),
            [Break, Letter('b'), Other, Mode]
        );
        assert_eq!(keys("\x1bb\x1b[1;3D\x1b[1;5D"), [WordLeft; 3]);
        assert_eq!(keys("\x1bf\x1b[1;3C\x1b[1;5C"), [WordRight; 3]);
        assert_eq!(
            keys("\x17\x1b\x7f\x15\x01\x05"),
            [BackWord, BackWord, BackLine, Start, Finish]
        );
        assert_eq!(keys("中e\u{301}"), [Wide('中'), Wide('e'), Wide('\u{301}')]);
        assert_eq!(keys("\x1b["), [Other]);
        assert_eq!(keys("\x1bO"), [Other]);
    }

    #[test]
    fn the_wheel_and_the_front_of_the_window_change_no_words() {
        assert_eq!(keys("\x1b[<64;5;10M\x1b[<65;5;10M\x1b[I\x1b[O"), [Still; 4]);
        assert_eq!(keys("\x1b[M`%*\x1b[Ma%*a"), [Still, Still, Letter('a')]);
        assert_eq!(keys("\x1b[<0;5;10M\x1b[<0;5;10m\x1b[M %*"), [Other; 3]);
    }

    #[test]
    fn only_a_short_plain_paste_counts_as_typed() {
        let paste = |words: &str| keys(&format!("\x1b[200~{words}\x1b[201~"));
        assert_eq!(paste("so"), [Letter('s'), Letter('o')]);
        for long in ["two\rrows", "a/picture.png", &"x".repeat(201), ""] {
            assert_eq!(paste(long), [Other], "{long:?}");
        }
        assert_eq!(keys("\x1b[200~the first half"), [Other]);
        assert_eq!(keys(&"x".repeat(200)).len(), 200);
        assert_eq!(keys(&format!("{}\r", "x".repeat(201))), [Other, Enter]);
    }

    #[test]
    fn a_message_that_comes_with_its_enter_is_not_typed_by_hand() {
        assert_eq!(keys("yes\r"), [Other, Enter]);
        assert_eq!(keys("yes\x1b\r")[3], Break);
    }
}
