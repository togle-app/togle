use crate::INPUT_BYTES;

// Even a mouse report with two five-digit coordinates fits in 20 bytes.
fn last_escape(bytes: &[u8]) -> Option<usize> {
    let from = bytes.len().saturating_sub(20);
    let offset = bytes[from..].iter().rposition(|&b| b == 0x1b)?;
    Some(from + offset)
}

/// The next host write from a batch of keys. Use the same boundary locally
/// and when a relay combines several small writes into one. A partial escape
/// sequence can be read as an Escape key while the next packet is in flight.
pub fn terminal_chunk_len(words: &str) -> usize {
    if words.len() <= INPUT_BYTES {
        return words.len();
    }
    let end = words.floor_char_boundary(INPUT_BYTES);
    let bytes = words.as_bytes();
    let Some(at) = last_escape(&bytes[..end]) else {
        return end;
    };
    // Wheel::click sends press and release together. A disconnect between
    // them would leave the program waiting for the user to lift the button.
    if let Some(previous) = last_escape(&bytes[..at]) {
        let press = &bytes[previous..at];
        let release = &bytes[at..];
        if (press.starts_with(b"\x1b[<0;")
            && press.ends_with(b"M")
            && release.starts_with(&press[..press.len() - 1])
            && release.get(press.len() - 1) == Some(&b'm'))
            || (press.starts_with(b"\x1b[M ") && release.starts_with(b"\x1b[M#"))
        {
            return previous;
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Wheel;

    #[test]
    fn no_host_write_ends_between_a_press_and_its_release() {
        for click in [
            Wheel::Mouse.click((u16::MAX, u16::MAX)).unwrap(),
            Wheel::Mouse.click((1, 2)).unwrap(),
            Wheel::MouseBytes.click((4, 36)).unwrap(),
        ] {
            for split in 1..click.len() {
                let prefix = "x".repeat(INPUT_BYTES - split);
                let batch = format!("{prefix}{click}{click}");
                let end = terminal_chunk_len(&batch);
                assert_eq!(end, prefix.len());
                assert_eq!(terminal_chunk_len(&batch[end..]), 2 * click.len());
            }
        }
    }

    #[test]
    fn combined_pastes_and_clicks_make_progress_and_preserve_every_byte() {
        let click = Wheel::Mouse.click((112, 221)).unwrap();
        let batch = format!("\x1b[200~📱ü雪\x1b[201~{click}").repeat(500);
        let mut words = batch.as_str();
        let mut copied = String::new();
        while !words.is_empty() {
            let end = terminal_chunk_len(words);
            assert!((1..=INPUT_BYTES).contains(&end));
            let (sent, rest) = words.split_at(end);
            assert_eq!(
                sent.matches(&click).count() * 2,
                sent.matches("\x1b[<").count()
            );
            copied.push_str(sent);
            words = rest;
        }
        assert_eq!(copied, batch);
    }
}
