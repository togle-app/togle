//! Interpret modern keyboard reports for the attached editor's command
//! check. The PTY still receives the original bytes, including modifiers,
//! release events and protocol replies. Never decode the body of a paste.
//! See https://sw.kovidgoyal.net/kitty/keyboard-protocol/ and
//! https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h2-Other-Keys.

fn number(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn printable(code: u32) -> Option<u8> {
    match code {
        0x20..=0x7e => Some(code as u8),
        // One opaque cell for a non-ASCII character, excluding Kitty's
        // private key codes (modifiers, media keys and the numeric keypad).
        0xa0..=0xd7ff | 0xf900..=0x10ffff => Some(b'?'),
        _ => None,
    }
}

/// Only ordinary editor keys have a one-byte equivalent in the guard.
pub(super) fn editor_key(key: &[u8]) -> Option<u8> {
    let report = std::str::from_utf8(key.strip_prefix(b"\x1b[")?).ok()?;
    let (code, modifiers, shifted, text) = if let Some(report) = report.strip_suffix('u') {
        let mut params = report.split(';');
        let mut codes = params.next()?.split(':');
        let key = number(codes.next()?)?;
        let shifted = codes.next().filter(|s| !s.is_empty()).map(number);
        // The optional base layout key does not change the typed character.
        if let Some(layout) = codes.next() {
            number(layout)?;
        }
        if codes.next().is_some() {
            return None;
        }
        let mut mods = params.next().unwrap_or_default().split(':');
        let modifier = match mods.next()? {
            "" => 1,
            value => number(value)?,
        };
        if !matches!(mods.next(), None | Some("1" | "2")) || mods.next().is_some() {
            return None;
        }
        let text = match params.next() {
            Some(text) if !text.is_empty() => Some(number(text)?),
            _ => None,
        };
        if params.next().is_some() {
            return None;
        }
        (key, modifier, shifted, text)
    } else {
        let (modifier, key) = report
            .strip_prefix("27;")?
            .strip_suffix('~')?
            .split_once(';')?;
        (number(key)?, number(modifier)?, None, None)
    };
    // The wire value includes one. Caps Lock and Num Lock need not be
    // released for the ordinary editor keys to work.
    let flags = modifiers.checked_sub(1)? & !(64 | 128);
    match (flags, code) {
        (0, 8 | 9 | 10 | 13 | 127) => Some(code as u8),
        (0, _) => printable(text.unwrap_or(code)),
        (1, _) => printable(text.unwrap_or(match shifted {
            Some(value) => value?,
            None => code,
        })),
        (4, 65..=90 | 97..=122 | 95) => Some((code & 0x1f) as u8),
        _ => None,
    }
}
