//! What goes into the transcript of a running call, in which order, and which
//! moments are marked.
use anyhow::{Result, ensure};
use std::collections::HashMap;
use togle_session::calls::{Call, CallLine, NamedBy, Speaker, Voice};

/// The most moments one call can have marked.
const MARKS: usize = 200;
/// Both sides of an echo arrive within seconds.
const LOOKBACK: usize = 20;
const SLACK_MS: i64 = 800;
/// The most of one call's captions that people read at once.
const NAME_CHARS: usize = 31;

const NOT_NAMES: &[&str] = &[
    "sorry",
    "happy",
    "here",
    "ready",
    "going",
    "working",
    "calling",
    "speaking",
    "not",
    "the",
    "just",
    "really",
    "actually",
    "sure",
    "thanks",
    "fine",
    "good",
    "back",
    "done",
    "looking",
    "excited",
    "checking",
    "presenting",
    "important",
    "interesting",
    "clear",
    "true",
    "false",
    "wrong",
    "right",
    "possible",
    "only",
    "also",
    "about",
    "on",
    "in",
    "at",
    "from",
    "still",
    "having",
    "trying",
];

/// Adds a line where it was said. Without headphones the microphone hears the
/// other side as well. Such a copy goes out, whichever of the two came first.
pub fn add(call: &mut Call, line: CallLine) {
    let recent = call.lines.len().saturating_sub(LOOKBACK);
    match line.speaker {
        Speaker::Me => {
            if call.lines[recent..]
                .iter()
                .any(|other| other.speaker == Speaker::Them && echo(&line, other))
            {
                return;
            }
        }
        Speaker::Them => {
            let mut at = 0;
            call.lines.retain(|other| {
                at += 1;
                at <= recent || other.speaker == Speaker::Them || !echo(other, &line)
            });
        }
    }
    let after = call.lines.iter().rposition(|other| other.at <= line.at);
    let place = after.map_or(0, |at| at + 1);
    call.lines.insert(place, line);
    name(call, place);
}

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|letter: char| !letter.is_alphanumeric() && letter != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// Whether the microphone picked up a line of theirs: it covers half of the
/// time, and 60 % of the words are theirs.
fn echo(mine: &CallLine, theirs: &CallLine) -> bool {
    let from = mine.at.max(theirs.at - SLACK_MS);
    let to = mine.end.min(theirs.end + SLACK_MS);
    if (to - from) * 2 < mine.end - mine.at {
        return false;
    }
    let mut pool = HashMap::<String, usize>::new();
    for word in words(&theirs.text) {
        *pool.entry(word).or_default() += 1;
    }
    let (mut all, mut shared) = (0, 0);
    for word in words(&mine.text) {
        all += 1;
        if let Some(left) = pool.get_mut(&word).filter(|left| **left > 0) {
            *left -= 1;
            shared += 1;
        }
    }
    all > 0 && shared * 10 >= all * 6
}

/// Gives a voice the name that it said or already has.
fn name(call: &mut Call, place: usize) {
    let line = &call.lines[place];
    let Some(id) = line.voice.as_ref().map(|voice| voice.id.clone()) else {
        return;
    };
    let known = call.lines.iter().find_map(|other| {
        let voice = other.voice.as_ref().filter(|voice| voice.id == id)?;
        voice.name.is_some().then(|| voice.clone())
    });
    let Some(voice) = known.or_else(|| {
        Some(Voice {
            id: id.clone(),
            name: Some(introduced(&line.text)?),
            named_by: Some(NamedBy::Suggested),
            person: None,
        })
    }) else {
        return;
    };
    for line in &mut call.lines {
        if let Some(own) = line.voice.as_mut().filter(|own| own.id == id) {
            *own = voice.clone();
        }
    }
}

/// The name in "Hi, my name is Marta." A name in a question belongs to
/// someone else.
pub fn introduced(text: &str) -> Option<String> {
    let mut starts = vec![0];
    for (at, letter) in text.char_indices() {
        if matches!(letter, '.' | '!' | '?') {
            starts.push(at + letter.len_utf8());
        }
    }
    starts.into_iter().find_map(|at| in_sentence(&text[at..]))
}

fn in_sentence(text: &str) -> Option<String> {
    let text = text.trim_start().replace('’', "'");
    let mut rest = text.as_str();
    for hello in ["hi", "hello", "hey"] {
        if let Some(after) = without(rest, hello) {
            rest = after.trim_start_matches([',', '!', '.']).trim_start();
            break;
        }
    }
    let mut certain = true;
    let after = without(rest, "my name is").or_else(|| {
        certain = false;
        ["this is", "it's", "i am", "i'm"]
            .iter()
            .find_map(|words| without(rest, words))
    })?;
    let after = after
        .strip_prefix(char::is_whitespace)?
        .trim_start();
    let end = after
        .find(|letter: char| !(letter.is_alphabetic() || matches!(letter, '\'' | '-')))
        .unwrap_or(after.len());
    let name = &after[..end];
    let ended = after[end..]
        .chars()
        .next()
        .is_none_or(|next| next.is_whitespace() || matches!(next, ',' | '.' | '!' | '?'));
    let letters = name.chars().count();
    let first = name.chars().next()?;
    let fits = ended && first.is_alphabetic() && (2..=NAME_CHARS).contains(&letters);
    // "I'm ready" has no capital. "I'm Ready" is still not a name.
    if !fits
        || !(certain || first.is_uppercase())
        || NOT_NAMES.contains(&name.to_lowercase().as_str())
    {
        return None;
    }
    Some(first.to_uppercase().chain(name.chars().skip(1)).collect())
}

/// The text after these words, whatever their capitals.
fn without<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    let start = text.get(..words.len())?;
    let rest = &text[words.len()..];
    let whole = rest.chars().next().is_none_or(|next| !next.is_alphanumeric());
    (start.eq_ignore_ascii_case(words) && whole).then_some(rest)
}

/// Marks this moment. The notes list marked moments first.
pub fn mark(call: &mut Call, at: i64) {
    if call.marks.len() < MARKS {
        call.marks.push(at);
    }
}

/// Marks one line, or takes its mark away, even when more lines followed.
pub fn mark_line(call: &mut Call, id: u64, on: bool) -> Result<()> {
    let at = call.lines.iter().find(|line| line.id == id).map(|line| line.at);
    let marks = std::mem::take(&mut call.marks);
    let mut points = |mark: i64| {
        call.marks = vec![mark];
        call.marked_lines().contains(&id)
    };
    let known = at.is_some_and(&mut points);
    let (own, others): (Vec<_>, Vec<_>) = marks.iter().copied().partition(|mark| points(*mark));
    call.marks = marks;
    ensure!(known, "Choose a current transcript line.");
    if own.is_empty() == on {
        if on {
            ensure!(
                call.marks.len() < MARKS,
                "Remove a mark before adding another."
            );
            call.marks.extend(at);
            call.marks.sort_unstable();
        } else {
            call.marks = others;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u64, speaker: Speaker, text: &str, at: i64, end: i64) -> CallLine {
        CallLine {
            id,
            speaker,
            text: text.into(),
            at,
            end,
            voice: (speaker == Speaker::Me).then(|| Voice {
                id: "me".into(),
                name: None,
                named_by: None,
                person: None,
            }),
        }
    }

    fn call() -> Call {
        Call::live(1, 0, None)
    }

    fn texts(call: &Call) -> Vec<&str> {
        call.lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn a_copy_of_the_other_side_goes_out_whichever_came_first() {
        use Speaker::{Me, Them};
        let mut call = call();
        add(&mut call, line(1, Them, "Can you send the menu by Tuesday?", 0, 3_000));
        add(&mut call, line(2, Me, "can you send the menu by tuesday", 200, 3_100));
        assert_eq!(texts(&call), ["Can you send the menu by Tuesday?"]);
        add(&mut call, line(3, Me, "we could start with a tasting", 5_000, 7_000));
        add(&mut call, line(4, Them, "We could start with a tasting.", 4_900, 7_100));
        assert_eq!(call.lines.len(), 2);
        assert!(call.lines.iter().all(|line| line.speaker == Them));
        // My own words over theirs stay.
        add(&mut call, line(5, Me, "Yes, I will send it today.", 7_500, 9_000));
        assert_eq!(texts(&call).last(), Some(&"Yes, I will send it today."));
        // So do the same words much later.
        let late = line(6, Me, "We could start with a tasting.", 60_000, 62_000);
        add(&mut call, late);
        assert_eq!(call.lines.len(), 4);
    }

    #[test]
    fn lines_heard_out_of_order_go_where_they_were_said() {
        use Speaker::{Me, Them};
        let mut call = call();
        add(&mut call, line(1, Them, "Second.", 3_000, 4_000));
        add(&mut call, line(2, Me, "First.", 0, 1_000));
        add(&mut call, line(3, Them, "Third.", 6_000, 7_000));
        assert_eq!(texts(&call), ["First.", "Second.", "Third."]);
    }

    #[test]
    fn a_voice_that_says_who_it_is_gets_a_guess_and_keeps_a_given_name() {
        let mut call = call();
        add(&mut call, line(1, Speaker::Me, "Hi, my name is marta.", 0, 1_000));
        let voice = call.lines[0].voice.clone().unwrap();
        assert_eq!(voice.name.as_deref(), Some("Marta"));
        assert_eq!(voice.named_by, Some(NamedBy::Suggested));
        let given = Voice {
            name: Some("Marta Reyes".into()),
            named_by: Some(NamedBy::User),
            ..voice
        };
        call.lines[0].voice = Some(given.clone());
        add(&mut call, line(2, Speaker::Me, "I'm Diana, he said.", 2_000, 3_000));
        assert_eq!(call.lines[1].voice, Some(given));
        // An unknown voice gets no name from someone's introduction.
        add(&mut call, line(3, Speaker::Them, "My name is Luka.", 4_000, 5_000));
        assert_eq!(call.lines[2].voice, None);
    }

    #[test]
    fn names_come_from_introductions_only() {
        let named = |text: &str| introduced(text);
        assert_eq!(named("Hi, my name is Luka.").as_deref(), Some("Luka"));
        assert_eq!(named("My name is luka.").as_deref(), Some("Luka"));
        assert_eq!(
            named("I’m Diana, from engineering.").as_deref(),
            Some("Diana")
        );
        assert_eq!(named("Thanks! This is Ana-Lucía").as_deref(), Some("Ana-Lucía"));
        for text in [
            "Luka, what do you think?",
            "I'm Ready to show the demo.",
            "I'm tired after the release.",
            "We spoke to Dana yesterday.",
            "Hi.",
            "It's 5 o'clock.",
            "",
        ] {
            assert_eq!(named(text), None, "{text}");
        }
    }

    #[test]
    fn a_marked_line_keeps_its_mark_when_more_lines_follow() -> Result<()> {
        let mut call = call();
        add(&mut call, line(1, Speaker::Them, "Ship on Tuesday", 0, 3_000));
        add(&mut call, line(2, Speaker::Them, "Confirm the date", 4_100, 5_100));
        mark_line(&mut call, 2, true)?;
        assert_eq!(call.marks, [4_100]);
        mark_line(&mut call, 1, true)?;
        mark_line(&mut call, 1, true)?;
        assert_eq!(call.marks, [0, 4_100]);
        mark_line(&mut call, 2, false)?;
        assert_eq!(call.marks, [0]);
        assert!(mark_line(&mut call, 9, true).is_err());
        assert_eq!(call.marks, [0]);
        // A moment that was marked while the line was said belongs to it.
        mark(&mut call, 4_500);
        mark_line(&mut call, 2, false)?;
        assert_eq!(call.marks, [0]);
        for at in 0..300 {
            mark(&mut call, at);
        }
        assert_eq!(call.marks.len(), MARKS);
        Ok(())
    }
}
