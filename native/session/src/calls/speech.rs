//! How a call's words are shown: who said a line, which lines belong together, and which of them were marked.
use super::{Call, CallLine, NamedBy, Speaker};
use std::collections::BTreeSet;

/// A mark names the line being said, or the last one that ended this long before it.
const MARK_REACH: i64 = 45_000;
/// The same voice within this long goes on without a new avatar, name and time.
pub const CONTINUES_WITHIN: i64 = 30_000;
/// After this long the next line shows them again, so that a long speech still says where it is.
pub const STRETCH: i64 = 60_000;

/// Who said a line. A name nobody confirmed has a question mark.
pub fn label(line: &CallLine) -> String {
    let voice = line.voice.as_ref();
    if let Some((voice, name)) = voice.and_then(|voice| Some((voice, voice.name.as_ref()?))) {
        let open = voice.named_by == Some(NamedBy::Suggested);
        return format!("{name}{}", if open { "?" } else { "" });
    }
    match (line.speaker, voice) {
        (Speaker::Me, _) => "You".into(),
        (Speaker::Them, Some(voice)) => {
            format!("Voice {}", voice.id.rsplit(':').next().unwrap_or_default())
        }
        (Speaker::Them, None) => "Call".into(),
    }
}

/// Lines of one voice that follow each other closely, joined as one turn. The turn keeps the ID of its first line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub line: CallLine,
    pub ids: Vec<u64>,
}

fn same_turn(a: &CallLine, b: &CallLine) -> bool {
    let voice = |line: &CallLine| line.voice.as_ref().map(|voice| voice.id.clone());
    a.speaker == b.speaker
        && (a.speaker == Speaker::Me || voice(a).is_some() && voice(a) == voice(b))
        && b.at >= a.at
        && b.at >= a.end - 320
        && b.at - a.end <= 2_000
}

pub fn turns(lines: &[CallLine]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    for line in lines {
        match turns.last_mut() {
            Some(turn) if same_turn(&turn.line, line) => {
                turn.line.text.push(' ');
                turn.line.text.push_str(&line.text);
                turn.line.end = turn.line.end.max(line.end);
                turn.ids.push(line.id);
            }
            _ => turns.push(Turn {
                line: line.clone(),
                ids: vec![line.id],
            }),
        }
    }
    turns
}

/// For each line, whether it goes on from the one before it.
pub fn continuations<'a>(lines: impl IntoIterator<Item = &'a CallLine>) -> Vec<bool> {
    let voice = |line: &CallLine| match line.speaker {
        Speaker::Me => "me".to_owned(),
        Speaker::Them => line
            .voice
            .as_ref()
            .map_or_else(|| "call".to_owned(), |voice| voice.id.clone()),
    };
    let mut from = 0;
    let mut before: Option<&CallLine> = None;
    lines
        .into_iter()
        .map(|line| {
            let goes_on = before.is_some_and(|before| {
                voice(before) == voice(line)
                    && line.at - before.end.max(before.at) <= CONTINUES_WITHIN
                    && line.at - from < STRETCH
            });
            if !goes_on {
                from = line.at;
            }
            before = Some(line);
            goes_on
        })
        .collect()
}

impl Call {
    /// The lines the person marked: for each mark the last line that began before it, if it was recent.
    pub fn marked_lines(&self) -> BTreeSet<u64> {
        self.marks
            .iter()
            .filter_map(|&mark| {
                let line = self
                    .lines
                    .iter()
                    .filter(|line| line.at <= mark)
                    .max_by_key(|line| line.at)?;
                (mark - line.end <= MARK_REACH).then_some(line.id)
            })
            .collect()
    }

    /// The turn that a time cited in the notes means.
    pub fn cited_turn(&self, turns: &[Turn], seconds: i64) -> Option<usize> {
        let at = self.started_at + seconds * 1_000;
        // Notes use whole seconds. Prefer the turn that starts in that second, even when voices overlap.
        if let Some(exact) = turns
            .iter()
            .position(|turn| (at..at + 1_000).contains(&turn.line.at))
        {
            return Some(exact);
        }
        turns
            .iter()
            .enumerate()
            .min_by_key(|(_, turn)| 0.max(turn.line.at - at).max(at - turn.line.end))
            .map(|(index, _)| index)
    }
}

/// Time into a call as the notes cite it, such as `3:07` or `75:20`.
pub fn clock(milliseconds: i64) -> String {
    let seconds = (milliseconds / 1_000).max(0);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// How long a call ran, such as `23 min` or `1 h 5 min`.
pub fn length(milliseconds: i64) -> String {
    let minutes = (milliseconds.max(0) + 30_000) / 60_000;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "under a minute".into(),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}
