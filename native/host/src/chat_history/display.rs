//! Match the visible excerpts in src/shared/chat.ts. Count UTF-16 units
//! for the UI and UTF-8 bytes for the relay, without cutting a code point.
use crate::credentials::redacted;

const REPLY_UNITS: usize = 20_000;
const PROGRESS_UNITS: usize = 600;
const TAKEN_UNITS: usize = 2_400;
const GAP: &str = "\n\n…\n\n";

/// A full local message stays intact. Never cut a secret away from the
/// label that allowed us to recognize it.
pub(crate) fn local(text: &str) -> String {
    if text.len() <= REPLY_UNITS || text.encode_utf16().count() <= REPLY_UNITS {
        return text.to_owned();
    }
    excerpt(&redacted(text, usize::MAX), REPLY_UNITS * 3, REPLY_UNITS)
}

#[cfg(feature = "reach-setup")]
pub(crate) fn shared(text: &str, bytes: usize, units: usize) -> String {
    excerpt(&redacted(text, usize::MAX), bytes, units)
}

fn excerpt(text: &str, bytes: usize, limit: usize) -> String {
    if text.len() <= bytes && text.encode_utf16().count() <= limit {
        return text.to_owned();
    }
    if bytes < GAP.len() || limit < GAP.encode_utf16().count() {
        return text[..prefix(text.chars(), bytes, limit)].to_owned();
    }
    let units = limit - GAP.encode_utf16().count();
    let available = bytes - GAP.len();
    let head_units = units * 2 / 3;
    let head_bytes = available / 3 * 2 + (available % 3) * 2 / 3;
    let head = prefix(text.chars(), head_bytes, head_units);
    let tail = prefix(
        text.chars().rev(),
        available - head_bytes,
        units - head_units,
    );
    format!(
        "{}{GAP}{}",
        text[..head].trim_end(),
        text[text.len() - tail..].trim_start()
    )
}

fn prefix(chars: impl Iterator<Item = char>, bytes: usize, mut units: usize) -> usize {
    let mut used = 0;
    for ch in chars {
        if ch.len_utf16() > units || used + ch.len_utf8() > bytes {
            break;
        }
        units -= ch.len_utf16();
        used += ch.len_utf8();
    }
    used
}

pub(crate) fn progress(text: &str) -> String {
    let line = redacted(text, usize::MAX)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    beginning(&line, PROGRESS_UNITS)
}

/// A message that waits for its agent, on another device.
#[cfg(feature = "reach-setup")]
pub(crate) fn queued(text: &str) -> String {
    let text = redacted(text.trim(), usize::MAX);
    beginning(&text, togle_session::PairedQueue::TEXT)
}

/// A message in the agent's own queue, in the window of its computer.
pub(crate) fn taken(text: &str) -> String {
    beginning(text, TAKEN_UNITS)
}

fn beginning(text: &str, units: usize) -> String {
    if text.encode_utf16().count() <= units {
        return text.to_owned();
    }
    let cut = prefix(text.chars(), usize::MAX, units - 1);
    format!("{}…", text[..cut].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "reach-setup")]
    #[test]
    fn a_queued_message_shows_that_it_goes_on() {
        assert_eq!(queued(" Next \n"), "Next");
        let long = queued(&"🌱".repeat(161));
        assert!(long.ends_with("🌱…"));
        assert!(long.encode_utf16().count() <= togle_session::PairedQueue::TEXT);
        assert_eq!(queued("password=one two"), "••••");
    }

    #[test]
    fn local_answer_and_wire_preserve_both_ends_and_mask_before_clipping() {
        let long = format!(
            "Opening\n{}\nsecret = {}\n{}\nFinished",
            "a".repeat(13_333),
            "x".repeat(16000),
            "🌱".repeat(9_000)
        );
        let answer = local(&long);
        assert!(answer.starts_with("Opening") && answer.ends_with("Finished"));
        assert!(answer.contains(GAP) && !answer.contains("xxx"));
        assert!(answer.encode_utf16().count() <= REPLY_UNITS);
        assert_eq!(local(&"🌱".repeat(10_000)), "🌱".repeat(10_000));
        for bytes in [40, 1024, 2400] {
            let short = excerpt(&answer, bytes, REPLY_UNITS);
            assert!(short.len() <= bytes);
            assert!(short.starts_with("Opening") && short.ends_with("Finished"));
        }
    }

    #[test]
    fn one_line_of_progress_is_safe_and_never_splits_a_non_bmp_character() {
        assert_eq!(
            progress("  Reviewing   files\n\ntoken=sensitive\n Done"),
            "Reviewing files •••• Done"
        );
        let status = progress(&"🌱".repeat(301));
        assert_eq!(status, format!("{}…", "🌱".repeat(299)));
    }
}
