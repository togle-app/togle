//! A call's notes as the page shows them: the lead, then a section for each `##` heading, with the times they cite.
use regex::{Captures, Regex};
use std::ops::Range;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Marked,
    Decided,
    Todo,
    Open,
    Topic,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub heading: String,
    pub kind: SectionKind,
    /// Markdown with the reference links of the whole notes, so that a link defined elsewhere still works.
    pub body: String,
    /// A table, a code block or a long text has a row of its own.
    pub wide: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub lead: String,
    pub sections: Vec<Section>,
}

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}
pattern!(MARKED_WORDS, r"(?i)\b(?:marked|highlights?|moments?)\b");
pattern!(DECIDED_WORDS, r"(?i)\b(?:decided|decisions?)\b");
pattern!(STILL_OPEN, r"(?i)\b(?:outstanding|open|pending)\b");
pattern!(
    TODO_WORDS,
    r"(?i)\b(?:to[- ]?do|action|actions|tasks?|next steps?)\b"
);
pattern!(
    OPEN_WORDS,
    r"(?i)\b(?:questions?|outstanding|open|unresolved|pending)\b"
);
pattern!(FENCE, r"^\s{0,3}(?:```|~~~)");
pattern!(TITLE, r"^#\s+\S");
pattern!(SECTION, r"^##\s+(.+?)\s*#*\s*$");
pattern!(REFERENCE, r"^\s{0,3}\[[^\]]+\]:\s+\S");
pattern!(
    TABLE,
    r"^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)*\|?\s*$"
);
pattern!(
    OWNER,
    r"^(\s*(?:[-*+]|[0-9]+[.)])\s+(?:\[[ xX]\]\s+)?)(?:\*\*)?(You|\p{Lu}[\p{L}'’.-]*(?: \p{Lu}[\p{L}'’.-]*){0,2})(?:\*\*)?:(?:\*\*)?\s+(\S)"
);
pattern!(
    TENTATIVE_OWNER,
    r"(?i)^((?:\s*(?:[-*+]|[0-9]+[.)])\s+(?:\[[ xX]\]\s+)?)?\**You\**)\s*\(speaker\s+label(?:l)?ed\s+[^()\n]{1,100}?,\s*(?:identity|name)\s+tentative\)(\**\s*:)"
);
pattern!(
    CITATION,
    &format!(r"\[\s*{RANGE}(?:\s*[,;]\s*{RANGE})*\s*\]")
);
pattern!(DASH, r"\s*[-‐‑‒–—−]\s*");
const RANGE: &str = r"[0-9]{1,3}:[0-5][0-9](?::[0-5][0-9])?(?:\s*[-‐‑‒–—−]\s*[0-9]{1,3}:[0-5][0-9](?::[0-5][0-9])?)?";

/// What a heading names, in the words Togle's notes use.
pub fn kind(heading: &str) -> SectionKind {
    if MARKED_WORDS.is_match(heading) {
        SectionKind::Marked
    } else if DECIDED_WORDS.is_match(heading) && !STILL_OPEN.is_match(heading) {
        SectionKind::Decided
    } else if TODO_WORDS.is_match(heading) {
        SectionKind::Todo
    } else if OPEN_WORDS.is_match(heading) {
        SectionKind::Open
    } else {
        SectionKind::Topic
    }
}

/// Some saved notes spell out a tentative microphone label inside the owner. The owner is still You.
pub fn plain_owner(line: &str) -> std::borrow::Cow<'_, str> {
    TENTATIVE_OWNER.replace(line, "$1$2")
}

/// Under To do the name of who took an item is bold, so that the items read by person.
fn owners_first(body: &str) -> String {
    body.split('\n')
        .map(|line| {
            OWNER
                .replace(&plain_owner(line), |found: &Captures<'_>| {
                    format!("{}**{}** {}", &found[1], &found[2], &found[3])
                })
                .into_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The page shows the call's name, so the notes' own title is left out. The saved text never changes.
pub fn split(markdown: &str) -> Parts {
    struct Chunk<'a> {
        heading: Option<String>,
        lines: Vec<&'a str>,
    }
    let text = markdown.replace("\r\n", "\n").replace('\r', "\n");
    let mut references = Vec::new();
    let mut chunks = vec![Chunk {
        heading: None,
        lines: Vec::new(),
    }];
    let (mut fenced, mut titled) = (false, false);
    for line in text.split('\n') {
        let fence = FENCE.is_match(line);
        fenced ^= fence;
        if !fenced && !fence {
            if REFERENCE.is_match(line) {
                references.push(line.trim());
            }
            if !titled && !line.trim().is_empty() {
                titled = true;
                if TITLE.is_match(line) {
                    continue;
                }
            }
            if let Some(section) = SECTION.captures(line) {
                chunks.push(Chunk {
                    heading: Some(section[1].to_owned()),
                    lines: Vec::new(),
                });
                continue;
            }
        }
        if let Some(chunk) = chunks.last_mut() {
            chunk.lines.push(line);
        }
    }
    let tail = if references.is_empty() {
        String::new()
    } else {
        format!("\n\n{}", references.join("\n"))
    };
    let mut parts = Parts::default();
    for chunk in chunks {
        let body = chunk.lines.join("\n");
        let body = body.trim();
        if body.is_empty() {
            continue;
        }
        let Some(heading) = chunk.heading else {
            parts.lead = format!("{body}{tail}");
            continue;
        };
        let kind = kind(&heading);
        let wide = body.chars().count() > 700
            || chunk
                .lines
                .iter()
                .any(|line| TABLE.is_match(line) || FENCE.is_match(line));
        let body = match kind {
            SectionKind::Todo => owners_first(body),
            _ => body.to_owned(),
        };
        parts.sections.push(Section {
            heading,
            kind,
            body: format!("{body}{tail}"),
            wide,
        });
    }
    parts
}

/// A time that the notes cite, with the seconds into the call it points to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cited {
    pub label: String,
    pub seconds: i64,
}

/// Every complete transcript reference in a text, such as `[3:59]` or `[1:57–2:54, 4:26]`.
pub fn citations(text: &str) -> Vec<(Range<usize>, Vec<Cited>)> {
    CITATION
        .find_iter(text)
        .map(|found| {
            let inside = &text[found.start() + 1..found.end() - 1];
            let times = inside
                .split([',', ';'])
                .map(|part| {
                    let label = DASH.replace(part.trim(), "–").into_owned();
                    let start = label.split('–').next().unwrap_or_default();
                    let seconds = start.split(':').fold(0, |total, part| {
                        total * 60 + part.parse::<i64>().unwrap_or_default()
                    });
                    Cited { label, seconds }
                })
                .collect();
            (found.range(), times)
        })
        .collect()
}

/// The words alone. A full stop after a cited time moves back to the last word.
pub(super) fn without_citations(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = 0;
    for found in CITATION.find_iter(text) {
        plain.push_str(&text[rest..found.start()]);
        rest = found.end();
        if text[rest..].starts_with(['.', ',', ';', ':', '!', '?']) {
            plain.truncate(plain.trim_end().len());
        } else {
            plain.push(' ');
        }
    }
    plain.push_str(&text[rest..]);
    plain
}
