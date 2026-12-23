//! A call's name. A greeting, a section heading or a paragraph is never one.
use super::{Call, Speaker, TITLE_LIMIT, TitledBy};
use regex::Regex;
use std::sync::LazyLock;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub const UNTITLED: &str = "Untitled call";

static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:untitled call|call|meeting|meeting notes|notes|summary|key points|decisions|action items|open questions|none|null|n/a)$",
    )
    .unwrap()
});
static GREETING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:(?:hi|hey|hello)(?: there| guys| team| everyone| everybody| all)?|all? ?right|okay|ok|good (?:morning|afternoon|evening)|thanks|thank you|can you hear me|yes|yeah|no)[\s,.!?…]*$",
    )
    .unwrap()
});
static HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^#[ \t]+([^\r\n]+)\r?$").unwrap());

/// A short label made from generated text, or nothing when the text is not one.
pub fn clean(value: &str) -> Option<String> {
    if value.chars().any(char::is_control) {
        return None;
    }
    let value = value.trim();
    let value = value
        .strip_prefix('#')
        .map(|rest| rest.trim_start_matches('#'))
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .unwrap_or(value)
        .trim_start();
    let value = value.strip_prefix(['"', '“']).unwrap_or(value);
    let value = value.strip_suffix(['"', '”']).unwrap_or(value);
    let title = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = title.encode_utf16().count();
    let usable = (2..=TITLE_LIMIT).contains(&length)
        && !GENERIC.is_match(&title)
        && !GREETING.is_match(&title);
    usable.then_some(title)
}

/// The title that notes start with.
pub fn from_notes(notes: &str) -> Option<String> {
    clean(HEADING.captures(notes.trim())?.get(1)?.as_str())
}

/// A name a person types: one line with something in it.
pub fn typed(value: &str) -> Result<String, &'static str> {
    let title = value.trim();
    if title.is_empty()
        || title.encode_utf16().count() > TITLE_LIMIT
        || title.chars().any(char::is_control)
    {
        return Err("Use a call title between 1 and 140 characters.");
    }
    Ok(title.into())
}

/// A file name from the title: lowercase letters, digits and single hyphens, such as `sprint-review`.
pub fn file_name(title: &str) -> String {
    let mut name = String::new();
    for letter in title
        .to_lowercase()
        .chars()
        .flat_map(|letter| match letter {
            'đ' => vec!['d'],
            'ł' => vec!['l'],
            'ø' => vec!['o'],
            'ß' => vec!['s', 's'],
            'æ' => vec!['a', 'e'],
            'œ' => vec!['o', 'e'],
            'þ' => vec!['t', 'h'],
            other => vec![other],
        })
        .nfkd()
        .filter(|&letter| !is_combining_mark(letter))
    {
        if letter.is_ascii_lowercase() || letter.is_ascii_digit() {
            name.push(letter);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(64);
    let name = name.trim_end_matches('-');
    if name.is_empty() {
        "call".into()
    } else {
        name.into()
    }
}

impl Call {
    /// Give the call the best name there is. A name a person typed always wins, then the meeting's.
    pub fn settle_title(&mut self) {
        (self.title, self.titled_by) = self.best_title();
    }

    fn best_title(&self) -> (String, TitledBy) {
        if self.titled_by == TitledBy::Person {
            return (self.title.clone(), TitledBy::Person);
        }
        if let Some(title) = self.meeting.as_ref().and_then(|meeting| {
            let title: String = meeting
                .title
                .split(['\r', '\n'])
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .chars()
                .take(TITLE_LIMIT)
                .collect();
            (!title.is_empty()).then_some(title)
        }) {
            return (title, TitledBy::Meeting);
        }
        if let Some(title) = self.brief.lines().next().and_then(clean) {
            return (title, TitledBy::Brief);
        }
        if self.titled_by == TitledBy::Earlier
            && !self.is_first_words(&self.title)
            && let Some(title) = clean(&self.title)
        {
            return (title, TitledBy::Earlier);
        }
        let named = (self.titled_by == TitledBy::Geni)
            .then(|| clean(&self.title))
            .flatten();
        if let Some(title) = named.or_else(|| from_notes(self.notes_text()?)) {
            return (title, TitledBy::Geni);
        }
        (UNTITLED.into(), TitledBy::Nobody)
    }

    /// Early versions named a call after the first thing someone else said.
    fn is_first_words(&self, title: &str) -> bool {
        self.lines
            .iter()
            .find(|line| line.speaker == Speaker::Them)
            .is_some_and(|line| line.text.trim().chars().take(TITLE_LIMIT).eq(title.chars()))
    }

    /// Take a generated name, unless the call already has a better one.
    pub fn name_after(&mut self, title: Option<&str>) {
        if !matches!(self.titled_by, TitledBy::Nobody | TitledBy::Geni) {
            return;
        }
        if let Some(title) = title.and_then(clean) {
            self.title = title;
            self.titled_by = TitledBy::Geni;
        }
    }
}
