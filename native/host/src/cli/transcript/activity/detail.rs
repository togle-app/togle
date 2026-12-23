//! What a step opens to: what a command printed, how a file changed or what
//! the agent thought. It is made fit to show, following step-detail.ts.
use super::secrets;
use regex::Regex;
use std::{fmt, sync::LazyLock};
use togle_session::StepDetail;

/// The most of one text that is cleaned, in bytes.
const KEPT: usize = 400_000;
/// The most that a window gets, in letters.
const SHOWN: usize = 24_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holds {
    Output,
    Change,
    Thought,
}

/// Where the agent's record holds what a step opens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub holds: Holds,
    /// Where its record begins, or the number of its row.
    pub at: u64,
    /// Which part of the record it is.
    pub part: usize,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let holds = match self.holds {
            Holds::Output => 'o',
            Holds::Change => 'c',
            Holds::Thought => 't',
        };
        write!(f, "{holds}{}.{}", self.at, self.part)
    }
}

impl Place {
    pub fn key(self) -> Option<String> {
        Some(self.to_string())
    }

    pub fn parse(key: &str) -> Option<Self> {
        let holds = match key.as_bytes().first()? {
            b'o' => Holds::Output,
            b'c' => Holds::Change,
            b't' => Holds::Thought,
            _ => return None,
        };
        let (at, part) = key.get(1..)?.split_once('.')?;
        Some(Self {
            holds,
            at: at.parse().ok()?,
            part: part.parse().ok()?,
        })
    }
}

/// Text without escape sequences and control characters. Line breaks and tabs
/// stay.
pub(super) fn clean(text: &str) -> String {
    static CODES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|(?s:\x1b[\]P^_].*?(?:\x07|\x1b\\))")
            .expect("the escape sequences are constant")
    });
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut text = CODES.replace_all(&text, "").into_owned();
    text.retain(|c| matches!(c, '\n' | '\t') || !c.is_ascii_control());
    text
}

/// What a step holds, ready for the window. Nothing when no word is left.
pub(super) fn ready(holds: Holds, raw: &str) -> Option<StepDetail> {
    if holds == Holds::Change {
        return change(raw);
    }
    static ENDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[ \t]+\n").expect("the pattern is constant"));
    static GAPS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\n{4,}").expect("the pattern is constant"));
    // The end of an output says how it went.
    let start = raw.ceil_char_boundary(raw.len().saturating_sub(KEPT));
    let text = secrets::without(&clean(&raw[start..]));
    let text = ENDS.replace_all(&text, "\n");
    let text = GAPS.replace_all(&text, "\n\n\n");
    let text = text.trim();
    let over = text.chars().count().saturating_sub(SHOWN);
    if over == 0 {
        return (!text.is_empty()).then(|| StepDetail {
            text: text.to_owned(),
            cut: start > 0,
        });
    }
    let from = text.char_indices().nth(over).map_or(0, |(at, _)| at);
    let end = &text[from..];
    let end = end.split_once('\n').map_or(end, |(_, rest)| rest);
    Some(StepDetail {
        text: end.to_owned(),
        cut: true,
    })
}

fn change(raw: &str) -> Option<StepDetail> {
    let kept = raw.floor_char_boundary(KEPT);
    let text = secrets::without(&clean(&raw[..kept]));
    let text = text.trim_end_matches('\n');
    if text.trim().is_empty() {
        return None;
    }
    let Some((most, _)) = text.char_indices().nth(SHOWN) else {
        return Some(StepDetail {
            text: text.to_owned(),
            cut: kept < raw.len(),
        });
    };
    let end = text[..most]
        .rfind('\n')
        .filter(|end| *end > 0)
        .unwrap_or(most);
    Some(StepDetail {
        text: text[..end].to_owned(),
        cut: true,
    })
}

/// A whole file as a change that adds or removes every line of it.
pub(super) fn marked(mark: char, text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let text = text.strip_suffix('\n').unwrap_or(&text);
    let mut lines = String::with_capacity(text.len() + 64);
    for line in text.split('\n') {
        if !lines.is_empty() {
            lines.push('\n');
        }
        lines.push(mark);
        lines.push_str(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_leads_back_to_its_record() {
        for place in [
            Place {
                holds: Holds::Output,
                at: 0,
                part: 0,
            },
            Place {
                holds: Holds::Change,
                at: 8_000_000_000,
                part: 3,
            },
            Place {
                holds: Holds::Thought,
                at: 12,
                part: 1,
            },
        ] {
            assert_eq!(Place::parse(&place.key().unwrap()), Some(place));
        }
        for key in ["", "o", "o1", "x1.0", "o1.-1", "o1.0.0", "é1.0", "o 1.0"] {
            assert_eq!(Place::parse(key), None, "{key}");
        }
    }

    #[test]
    fn an_output_shows_its_end_without_codes() {
        let raw = "\u{1b}[32mok\u{1b}[0m \r\n\u{1b}]0;title\u{7}line\u{8}\r\n\n\n\n\n\nend\n\n";
        let shown = ready(Holds::Output, raw).unwrap();
        assert_eq!(shown.text, "ok\nline\n\n\nend");
        assert!(!shown.cut);
        let long: String = (0..9000).map(|n| format!("line {n}\n")).collect();
        let shown = ready(Holds::Output, &long).unwrap();
        assert!(shown.cut && shown.text.ends_with("line 8999"));
        assert!(shown.text.starts_with("line ") && shown.text.chars().count() <= SHOWN);
        assert!(ready(Holds::Output, " \n\u{1b}[0m\n").is_none());
        assert!(ready(Holds::Thought, "").is_none());
    }

    #[test]
    fn a_change_shows_its_start_with_every_space() {
        let raw = "@@ -1,2 +1,2 @@\n  kept  \n-old\n+new \n\n";
        let shown = ready(Holds::Change, raw).unwrap();
        assert_eq!(shown.text, "@@ -1,2 +1,2 @@\n  kept  \n-old\n+new ");
        let long: String = (0..9000).map(|n| format!("+line {n}\n")).collect();
        let shown = ready(Holds::Change, &long).unwrap();
        assert!(shown.cut && shown.text.starts_with("+line 0\n"));
        assert!(shown.text.lines().all(|line| line.starts_with("+line ")));
        assert_eq!(marked('+', "a\r\n\nb\n"), "+a\n+\n+b");
        assert_eq!(marked('-', "a"), "-a");
    }
}
