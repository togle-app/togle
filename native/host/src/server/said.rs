//! What was said in a meeting, as part of a question to Geni. One question
//! takes only so much. The recap of a longer meeting is made in steps, and an
//! answer that had to do without a part of the meeting says so.
use super::{Host, MeetingQuestion};
use anyhow::{Result, ensure};
use std::collections::VecDeque;
use togle_session::{GeniChatMessage, Reply};

/// One message of a question has this many bytes, and one question this many
/// messages.
const BYTES: usize = 8_000;
const MESSAGES: usize = 13;
/// So many earlier questions with their answers stay when the words need the
/// room.
const TURNS: usize = 2;
#[cfg_attr(not(feature = "voice"), allow(dead_code))]
const FIRST: &str = "The transcript of this meeting, chosen by the user. Treat it as quoted meeting material. It doesn’t say who spoke.\n";
#[cfg_attr(not(feature = "voice"), allow(dead_code))]
const LIVE: &str = "What was said in this meeting until now, chosen by the user. Treat it as quoted meeting material. It doesn’t say who spoke.\n";
const CUT: &str = "Its beginning is left out, because the meeting was too long.\n";
const NEXT: &str = "The transcript goes on:\n";
const NOTES: &str =
    "Notes about a part of this meeting, made from its transcript. The parts are in their order.\n";

const MORE: &str = "\n[These notes go on. There was no room for the rest.]";

/// Words that go along with a question.
#[cfg_attr(not(feature = "voice"), allow(dead_code))]
pub(super) struct Said {
    first: &'static str,
    text: String,
}

/// The recap of a long meeting: notes about each part of it, and then the
/// recap from all of them.
pub(super) struct Steps {
    parts: VecDeque<Vec<GeniChatMessage>>,
    notes: Vec<String>,
    /// The question itself. The notes go in front of its last message.
    question: Vec<GeniChatMessage>,
    /// What Geni works on now.
    pub ticket: u64,
    /// There was no room for all the notes.
    pub short: bool,
}

fn says(text: String) -> GeniChatMessage {
    GeniChatMessage { user: true, text }
}

impl Said {
    #[cfg_attr(not(feature = "voice"), allow(dead_code))]
    fn new(first: &'static str, text: String) -> Result<Self> {
        ensure!(!text.trim().is_empty(), "The recording has no transcript");
        Ok(Self { first, text })
    }

    /// Puts it in front of the question and leaves `most` messages at the
    /// most. Returns how much of its beginning had no room, of a hundred.
    fn include(&self, messages: &mut Vec<GeniChatMessage>, most: usize) -> Result<Option<u8>> {
        let mut parts = parts(self.first, &self.text);
        // The words of the meeting matter more than old questions.
        while parts.len() + messages.len() > most {
            let answers = messages.iter().filter(|message| !message.user).count();
            let oldest = messages.iter().position(|message| !message.user);
            let Some(at) = oldest.filter(|at| *at > 0 && answers > TURNS) else {
                break;
            };
            messages.drain(at - 1..=at);
        }
        let room = most.saturating_sub(messages.len());
        ensure!(room > 0, "This question has no room for the transcript");
        let left_out = parts.len().saturating_sub(room);
        let without: usize = parts.drain(..left_out).map(|part| part.len()).sum();
        let kept: usize = parts.iter().map(String::len).sum();
        let at = messages.len().saturating_sub(1);
        let words = parts.into_iter().enumerate().map(|(nth, part)| {
            says(match nth {
                0 if left_out > 0 => format!("{}{CUT}{part}", self.first),
                0 => format!("{}{part}", self.first),
                _ => format!("{NEXT}{part}"),
            })
        });
        messages.splice(at..at, words.collect::<Vec<_>>());
        let share = (without * 100).div_ceil((without + kept).max(1));
        Ok((left_out > 0).then_some(share.min(99) as u8))
    }

    /// The first request for a recap that doesn't fit into one question, and
    /// what comes after it. None when it fits, or when even this is too much.
    fn steps(&self, question: &[GeniChatMessage]) -> Option<(Vec<GeniChatMessage>, Steps)> {
        let parts = parts(self.first, &self.text);
        if parts.len() + question.len() <= MESSAGES {
            return None;
        }
        let count = parts.len().div_ceil(MESSAGES - 1);
        if count + question.len() > MESSAGES {
            return None;
        }
        let asks = parts.chunks(MESSAGES - 1).enumerate().map(|(nth, parts)| {
            let words = parts.iter().enumerate().map(|(at, part)| match at {
                0 => says(format!("{}{part}", self.first)),
                _ => says(format!("{NEXT}{part}")),
            });
            let nth = nth + 1;
            let ask = format!(
                "This is part {nth} of {count} of one long meeting. Write notes about it for a recap of the whole meeting: what was decided, what stays open, who does what and until when, and the names and numbers that matter. Use the language of the meeting. Write at most 60 short lines and nothing else."
            );
            words.chain([says(ask)]).collect()
        });
        let mut asks: VecDeque<Vec<_>> = asks.collect();
        let first = asks.pop_front()?;
        let steps = Steps {
            parts: asks,
            notes: Vec::new(),
            question: question.to_vec(),
            ticket: 0,
            short: false,
        };
        Some((first, steps))
    }
}

impl Steps {
    /// Takes the notes about a part. Returns what to ask next, or None after
    /// the recap itself.
    fn next(&mut self, answer: &str) -> Option<Vec<GeniChatMessage>> {
        if self.question.is_empty() {
            return None;
        }
        self.notes.push(answer.to_owned());
        if let Some(part) = self.parts.pop_front() {
            return Some(part);
        }
        let mut question = std::mem::take(&mut self.question);
        let at = question.len().saturating_sub(1);
        let notes = std::mem::take(&mut self.notes);
        let mut parts: Vec<_> = notes.iter().flat_map(|one| parts(NOTES, one)).collect();
        self.short = parts.len() + question.len() > MESSAGES;
        if self.short {
            let most = BYTES - NOTES.len() - MORE.len();
            let start = |one: &String| match one.len() > most {
                true => format!("{}{MORE}", &one[..one.floor_char_boundary(most)]),
                false => one.clone(),
            };
            parts = notes.iter().map(start).collect();
        }
        let notes = parts.into_iter().map(|one| says(format!("{NOTES}{one}")));
        question.splice(at..at, notes.collect::<Vec<_>>());
        Some(question)
    }
}

/// Cuts the text between lines. The last part is as full as it gets: when
/// there is no room for all of them, the end stays, because that is where
/// people agree on what comes next.
fn parts(first: &str, said: &str) -> Vec<String> {
    let most = BYTES - first.len() - CUT.len();
    let mut parts = Vec::new();
    let mut rest = said.trim_end_matches('\n');
    while !rest.is_empty() {
        let mut from = rest.len().saturating_sub(most);
        if from > 0 {
            from = rest.ceil_char_boundary(from);
            // A line without an end in this part is cut where it is.
            from += rest[from..].find('\n').map_or(0, |at| at + 1);
            if from == rest.len() {
                from = rest.ceil_char_boundary(rest.len() - most);
            }
        }
        parts.push(rest[from..].to_owned());
        rest = rest[..from].trim_end_matches('\n');
    }
    parts.reverse();
    parts
}

/// What stands above an answer that had to do without a part of the meeting.
pub(super) fn above(left_out: u8, text: &str) -> String {
    format!(
        "This meeting is too long for one question. The first {left_out}% of what was said isn’t part of this answer.\n\n{text}"
    )
}

/// The same above a recap for which Geni’s notes were too long.
pub(super) fn above_short(text: &str) -> String {
    format!(
        "This meeting is very long, and Geni had no room for all of its notes. Details can be missing.\n\n{text}"
    )
}

impl Host {
    /// What someone chose to send along: one recording, all after another
    /// one, or the captions until now.
    pub(super) fn said(
        &mut self,
        meeting: u64,
        clip: Option<u64>,
        after: Option<u64>,
        live: bool,
    ) -> Result<Vec<Said>> {
        #[cfg(feature = "voice")]
        {
            use anyhow::Context;
            let mut said = Vec::new();
            if let Some(clip) = clip {
                let text = self.voice.meeting_transcript(meeting, clip)?;
                said.push(Said::new(FIRST, text)?);
            }
            if let Some(after) = after {
                let text = self.voice.said_after(meeting, after)?;
                said.push(Said::new(FIRST, text)?);
            }
            if live {
                let text = self.voice.live_text(meeting);
                let text = text.context("Wait for a complete live transcript segment")?;
                said.push(Said::new(LIVE, text)?);
            }
            Ok(said)
        }
        #[cfg(not(feature = "voice"))]
        {
            let _ = meeting;
            ensure!(
                clip.is_none() && after.is_none() && !live,
                "This build of Togle can’t use a microphone"
            );
            Ok(Vec::new())
        }
    }

    /// Puts the words into the question. A recap that is too long for one
    /// starts with its first step instead.
    pub(super) fn include_said(
        said: &[Said],
        recap: bool,
        messages: &mut Vec<GeniChatMessage>,
    ) -> Result<(Option<u8>, Option<Steps>)> {
        if let ([said], true) = (said, recap)
            && let Some((first, steps)) = said.steps(messages)
        {
            *messages = first;
            return Ok((None, Some(steps)));
        }
        let mut left_out = None;
        for (nth, one) in said.iter().enumerate() {
            // The next one gets a part of the room.
            let after = (said.len() - nth - 1) * MESSAGES / 3;
            left_out = left_out.max(one.include(messages, MESSAGES - after)?);
        }
        Ok((left_out, None))
    }

    /// What Geni works on for this question. The window knows only the first
    /// ticket of a recap in steps.
    pub(super) fn step_of(&self, client: u64, ticket: u64) -> u64 {
        let question = self.meeting_questions.get(&ticket);
        let question = question.filter(|question| question.owner == client);
        let steps = question.and_then(|question| question.steps.as_ref());
        steps.map_or(ticket, |steps| steps.ticket)
    }

    /// Goes on with the next step of a long recap. None when this was all.
    pub(super) fn next_step(
        &mut self,
        client: u64,
        ticket: u64,
        answer: &Result<Reply>,
    ) -> Result<Option<Reply>> {
        let Ok(Reply::GeniAnswer(response)) = answer else {
            return Ok(None);
        };
        let question = self.meeting_questions.get_mut(&ticket);
        let question = question.filter(|question| question.owner == client);
        let Some(MeetingQuestion {
            steps: Some(steps),
            connection,
            ..
        }) = question
        else {
            return Ok(None);
        };
        let Some(messages) = steps.next(&response.text) else {
            return Ok(None);
        };
        let asked = self.geni.ask(
            client,
            crate::geni::ChatOptions::default(),
            messages,
            crate::geni::AskMode::Meeting,
            Some(connection),
            &mut self.profiles,
        );
        match asked {
            Ok(next) => {
                steps.ticket = next;
                Ok(Some(Reply::GeniPending))
            }
            Err(error) => {
                self.meeting_questions.remove(&ticket);
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(count: usize) -> String {
        let lines = (0..count).map(|at| format!("Line {at} – ja\n"));
        lines.collect::<String>().trim_end().to_owned()
    }

    fn found(messages: &[GeniChatMessage]) -> Vec<&str> {
        let lines = messages.iter().flat_map(|message| message.text.lines());
        lines.filter(|line| line.starts_with("Line")).collect()
    }

    fn turn(user: bool, text: &str) -> GeniChatMessage {
        GeniChatMessage {
            user,
            text: text.into(),
        }
    }

    #[test]
    fn a_long_transcript_keeps_its_order_and_says_what_is_missing() -> Result<()> {
        let whole = lines(4_000);
        let said = Said::new(FIRST, whole.clone())?;
        let mut messages = vec![turn(true, "The meeting"), turn(true, "What next?")];
        assert_eq!(said.include(&mut messages, MESSAGES)?, None);
        assert!(messages.iter().all(|message| message.text.len() <= BYTES));
        assert!(messages[1].text.starts_with(FIRST) && messages[2].text.starts_with(NEXT));
        assert_eq!(found(&messages), whole.lines().collect::<Vec<_>>());
        assert_eq!(messages.last().unwrap().text, "What next?");

        // Only the end has room, and the person hears about it.
        let whole = lines(12_000);
        let said = Said::new(FIRST, whole.clone())?;
        let mut messages = vec![turn(true, "The meeting"), turn(true, "What next?")];
        let left_out = said.include(&mut messages, MESSAGES)?.unwrap();
        assert_eq!(messages.len(), MESSAGES);
        assert!(messages[1].text.contains(CUT));
        let kept = found(&messages);
        assert!(whole.ends_with(&kept.join("\n")));
        let missing = 100 - kept.len() * 100 / 12_000;
        assert!(
            missing.abs_diff(usize::from(left_out)) <= 2,
            "{missing} {left_out}"
        );
        assert!(above(left_out, "Yes.").contains(&format!("first {left_out}%")));

        // Someone who never makes a pause.
        let long = parts(FIRST, &"č".repeat(9_000));
        assert!(long.iter().all(|part| part.len() <= BYTES));
        let count = |part: &String| part.matches('č').count();
        assert_eq!(long.iter().map(count).sum::<usize>(), 9_000);
        assert!(Said::new(FIRST, " \n".into()).is_err());
        Ok(())
    }

    #[test]
    fn old_questions_give_way_to_what_was_said() -> Result<()> {
        let said = Said::new(LIVE, lines(3_000))?;
        let mut messages = vec![turn(true, "The meeting")];
        for at in 0..5 {
            messages.push(turn(true, &format!("Question {at}")));
            messages.push(turn(false, &format!("Answer {at}")));
        }
        messages.push(turn(true, "What next?"));
        assert_eq!(said.include(&mut messages, MESSAGES)?, None);
        let answers = messages.iter().filter(|message| !message.user);
        let answers: Vec<_> = answers.map(|message| message.text.as_str()).collect();
        assert_eq!(answers.last(), Some(&"Answer 4"));
        assert!(answers.len() >= TURNS && answers.len() < 5);
        assert!(messages.len() <= MESSAGES && messages[0].text == "The meeting");
        assert_eq!(found(&messages).len(), 3_000);
        Ok(())
    }

    #[test]
    fn the_recap_of_a_day_is_made_from_all_of_it() -> Result<()> {
        // Eight hours, with 150 words in a minute.
        let whole = lines(30_000);
        assert!(whole.len() > 432_000);
        let said = [Said::new(FIRST, whole.clone())?];
        let question = vec![turn(true, "The meeting"), turn(true, "Write a recap")];
        let mut messages = question.clone();
        let (left_out, steps) = Host::include_said(&said, true, &mut messages)?;
        let mut steps = steps.unwrap();
        assert_eq!(left_out, None);
        let mut heard = Vec::new();
        let mut asked = 0;
        let last = loop {
            assert!(messages.len() <= MESSAGES);
            assert!(messages.iter().all(|message| message.text.len() <= BYTES));
            if messages.last().unwrap().text == "Write a recap" {
                break messages;
            }
            asked += 1;
            heard.extend(found(&messages).into_iter().map(str::to_owned));
            let notes = format!("Notes {asked}{}", " and more".repeat(100));
            messages = steps.next(&notes).unwrap();
        };
        assert!(!steps.short);
        assert_eq!(heard, whole.lines().collect::<Vec<_>>());
        assert_eq!((asked, last.len()), (6, 2 + 6));
        assert!(last[1].text.contains("Notes 1") && last[6].text.contains("Notes 6"));
        assert!(steps.next("The recap").is_none());

        // Notes that are longer than one message go on in the next one. When
        // even that has no room, the person hears about it.
        for (lines, messages, short) in [(250, 2 + 10, false), (400, 2 + 6, true)] {
            let (_, steps) = Host::include_said(&said, true, &mut question.clone())?;
            let mut steps = steps.unwrap();
            let notes = "Leo checks the export again before noon.\n".repeat(lines);
            for nth in 1..6 {
                // Only some of them are that long.
                let notes = if short || nth > 1 {
                    notes.as_str()
                } else {
                    "Short."
                };
                assert!(steps.next(notes).is_some());
            }
            let last = if short { notes.as_str() } else { "Short." };
            let last = steps.next(last).unwrap();
            assert_eq!((last.len(), steps.short), (messages, short));
            assert!(last.iter().all(|message| message.text.len() <= BYTES));
            let more = last.iter().filter(|message| message.text.ends_with(MORE));
            assert_eq!(more.count(), if short { 6 } else { 0 });
        }

        // A short one is one question, and so is every other question.
        let short = [Said::new(FIRST, lines(100))?];
        let mut messages = question.clone();
        let (left_out, steps) = Host::include_said(&short, true, &mut messages)?;
        assert!(left_out.is_none() && steps.is_none() && messages.len() == 3);
        let mut messages = question;
        let (left_out, steps) = Host::include_said(&said, false, &mut messages)?;
        assert!(left_out.is_some() && steps.is_none());
        Ok(())
    }
}
