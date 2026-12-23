//! The wire keeps the quote separate from the person's reply. Only the
//! host combines them after validating what may enter the CLI editor.
use serde::{Deserialize, Serialize};

const LEAD: &str = "Replying to “";
const QUOTE_LIMIT: usize = 500;
pub const REPLY_LIMIT: usize = 4_000;

/// The original clients count UTF-16 code units, independently of the
/// quoted excerpt. Keep byte limits separate from the composer limit.
pub fn fits_reply(text: &str) -> bool {
    text.encode_utf16().nth(REPLY_LIMIT).is_none()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Quote(String);

impl TryFrom<String> for Quote {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text.encode_utf16().nth(QUOTE_LIMIT).is_some() {
            return Err("Choose a shorter quote.");
        }
        Self::from_visible_text(&text).ok_or("Choose some text to quote.")
    }
}

impl Quote {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Fold selections into a single line and remove terminal escape
    /// sequences, direction overrides, and ambiguous quotation delimiters.
    pub fn from_visible_text(text: &str) -> Option<Self> {
        let mut chars = text.chars().peekable();
        let mut clean = String::new();
        let mut space = false;
        let mut width = 0;
        while let Some(ch) = chars.next() {
            match ch {
                '\x1b' => {
                    match chars.peek() {
                        Some('[') => {
                            chars.next();
                            for part in chars.by_ref() {
                                if ('@'..='~').contains(&part) {
                                    break;
                                }
                            }
                        }
                        Some(']' | 'P' | '^' | '_') => {
                            chars.next();
                            while let Some(part) = chars.next() {
                                if part == '\x07' {
                                    break;
                                }
                                if part == '\x1b' && chars.peek() == Some(&'\\') {
                                    chars.next();
                                    break;
                                }
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{feff}' => continue,
                '\t' | '\n' | '\r' => {
                    space = !clean.is_empty();
                    continue;
                }
                ch if ch.is_control() => continue,
                ch if ch.is_whitespace() => {
                    space = !clean.is_empty();
                    continue;
                }
                _ => {}
            }
            if space {
                width += 1;
                clean.push(' ');
                space = false;
            }
            clean.push(if matches!(ch, '“' | '”') { '"' } else { ch });
            width += ch.len_utf16();
            if width > QUOTE_LIMIT {
                while width >= QUOTE_LIMIT {
                    width -= clean.pop()?.len_utf16();
                }
                clean.truncate(clean.trim_end().len());
                clean.push('…');
                break;
            }
        }
        (!clean.is_empty()).then_some(Self(clean))
    }

    pub fn with_reply(&self, text: &str) -> String {
        format!("{LEAD}{}”: {}", self.0, text.trim())
    }
}

/// The message recorded by the CLI and used to reconcile its receipt.
pub fn reply_words(quote: Option<&Quote>, reply: &str) -> String {
    quote.map_or_else(|| reply.to_owned(), |q| q.with_reply(reply))
}

/// Keep message text and the excerpt as distinct wire fields. Older
/// clients require the unused field to be absent, even when sending an image.
pub fn send_message(
    task: &str,
    id: &str,
    at: u64,
    text: &str,
    quote: Option<&Quote>,
) -> serde_json::Value {
    let mut act =
        serde_json::json!({"what":"send-message","task":task,"id":id,"createdAt":at,"text":text});
    if let Some(quote) = quote {
        act["quote"] = serde_json::json!(quote);
    }
    act
}

pub fn split_quote(text: &str) -> Option<(&str, &str)> {
    let (quote, rest) = text.trim().strip_prefix(LEAD)?.split_once('”')?;
    let reply = rest.strip_prefix(':').unwrap_or(rest).trim();
    (!quote.is_empty() && !reply.is_empty()).then_some((quote, reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_format_round_trips_and_the_excerpt_cannot_control_a_terminal() {
        let q = Quote::from_visible_text(
            " \x1b[35mOne\x1b[0m\n  “two” \x1b]0;secret\x07\t\u{202e}three\u{200b}\x7f ",
        )
        .unwrap();
        assert_eq!(q.as_str(), "One \"two\" three");
        assert_eq!(serde_json::to_value(&q).unwrap(), "One \"two\" three");
        let words = reply_words(Some(&q), "  hello\nthere  ");
        assert_eq!(words, "Replying to “One \"two\" three”: hello\nthere");
        assert_eq!(split_quote(&words), Some((q.as_str(), "hello\nthere")));
        assert_eq!(split_quote("Replying to “a” b"), Some(("a", "b")));
        assert!(split_quote("Replying to “missing”: ").is_none());
        assert_eq!(reply_words(None, " text "), " text ");
        assert!(Quote::from_visible_text("\x1bPignored\x1b\\ \t\u{2066}").is_none());
        assert!(Quote::from_visible_text("\x1b]0;unterminated").is_none());
    }

    #[test]
    fn wire_keeps_the_unmodified_reply_separate_even_for_commands() {
        let q = Quote::from_visible_text("hello\nthere").unwrap();
        let act = send_message("42", "abc", 37, "/exit", Some(&q));
        assert_eq!(act["quote"], "hello there");
        assert_eq!(act["text"], "/exit");
        assert_eq!(act["createdAt"], 37);
        assert!(
            send_message("42", "abc", 37, "reply", None)
                .get("quote")
                .is_none()
        );
    }

    #[test]
    fn a_whole_reply_fits_with_a_separate_unicode_excerpt() {
        assert!(fits_reply(&"界".repeat(4000)));
        assert!(!fits_reply(&"界".repeat(4001)));
        assert!(fits_reply(&"💡".repeat(2000)));
        assert!(!fits_reply(&"💡".repeat(2001)));
        let exact = Quote::from_visible_text(&"💡".repeat(250)).unwrap();
        assert_eq!(exact.as_str().encode_utf16().count(), 500);
        let clipped = Quote::from_visible_text(&"💡".repeat(251)).unwrap();
        assert_eq!(clipped.as_str(), format!("{}…", "💡".repeat(249)));
        assert!(Quote::try_from("a".repeat(501)).is_err());
        assert!(serde_json::from_str::<Quote>("\"  \"").is_err());
        assert_eq!(Quote::try_from(clipped.0.clone()).unwrap(), clipped);
    }
}
