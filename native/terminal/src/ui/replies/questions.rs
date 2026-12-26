//! A saved Codex answer belongs in the same user bubble as a normal quote.
//! Keep the original message and identifiers intact for history and delivery.
use egui::{
    Ui,
    cache::{ComputerMut, FrameCache},
};
use serde::Deserialize;
use std::sync::Arc;
use togle_session::{Quote, quote::split_quote};

const OPEN: &str = "<send_user_message_question_reply>";
const CLOSE: &str = "</send_user_message_question_reply>";

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "questionItemId")]
    _id: String,
    question: String,
    answer: String,
}

type Replies = Arc<[(Quote, String)]>;

/// Only unwrap a complete control message. Examples in prose, fenced code,
/// attachments and partial or mixed arrays keep their original presentation.
fn payload(text: &str, pictures: bool) -> Option<&str> {
    if pictures || text.len() > 200_000 {
        return None;
    }
    let mut body = text.trim();
    if let Some(context) = body.strip_prefix("# Context from my IDE setup:") {
        if !context.starts_with('\n') && !context.starts_with("\r\n") {
            return None;
        }
        let (_, request) = context.rsplit_once("\n## My request for Codex:")?;
        if !request.starts_with('\n') && !request.starts_with("\r\n") {
            return None;
        }
        body = request.trim();
    }
    Some(body.strip_prefix(OPEN)?.strip_suffix(CLOSE)?.trim())
}

#[derive(Default)]
struct Parse;

impl ComputerMut<&str, Option<Replies>> for Parse {
    fn compute(&mut self, json: &str) -> Option<Replies> {
        let answers: Vec<Answer> = if json.starts_with('{') {
            vec![serde_json::from_str(json).ok()?]
        } else {
            serde_json::from_str(json).ok()?
        };
        if answers.is_empty() {
            return None;
        }
        answers
            .into_iter()
            .map(|row| {
                let question = Quote::from_visible_text(&row.question)?;
                (!row.answer.trim().is_empty()).then_some((question, row.answer))
            })
            .collect()
    }
}

pub(in crate::ui) struct Prompt<'a> {
    text: &'a str,
    replies: Option<Replies>,
}

impl<'a> Prompt<'a> {
    pub fn new(ui: &Ui, text: &'a str, pictures: bool) -> Self {
        let replies = payload(text, pictures).and_then(|json| {
            ui.memory_mut(|memory| {
                memory
                    .caches
                    .cache::<FrameCache<Option<Replies>, Parse>>()
                    .get(json)
            })
        });
        Self { text, replies }
    }

    /// An ordinary message has exactly one part. A batch keeps every answer
    /// next to its own question, under one delivery mark.
    pub fn parts(&self) -> impl Iterator<Item = (Option<&str>, &str)> {
        let ordinary = self
            .replies
            .is_none()
            .then(|| match split_quote(self.text) {
                Some((quote, reply)) => (Some(quote), reply),
                None => (None, self.text),
            });
        let replies = self
            .replies
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|(question, answer)| (Some(question.as_str()), answer.as_str()));
        ordinary.into_iter().chain(replies)
    }

    #[cfg(feature = "window")]
    pub fn last_answer(&self) -> Option<(&str, &str)> {
        let (question, answer) = self.replies.as_ref()?.last()?;
        Some((question.as_str(), answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str =
        r#"{"answer":"First\nsecond","question":"Which\noption?","questionItemId":"[\"call\",0]"}"#;

    #[test]
    fn reads_one_or_several_complete_answers_and_an_optional_ide_preamble() {
        let body = format!("  {OPEN}\n{ONE}\n{CLOSE}\n");
        let ide =
            format!("# Context from my IDE setup:\r\neditor\r\n## My request for Codex:\r\n{body}");
        for input in [body, ide, format!("{OPEN}[{ONE}]{CLOSE}")] {
            let replies = Parse.compute(payload(&input, false).unwrap()).unwrap();
            assert_eq!(replies.len(), 1);
            assert_eq!(replies[0].0.as_str(), "Which option?");
            assert_eq!(replies[0].1, "First\nsecond");
        }
        let batch =
            format!(r#"[{ONE},{{"questionItemId":"b","question":"Where?","answer":"Here"}}]"#);
        let replies = Parse.compute(&batch).unwrap();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[1].0.as_str(), "Where?");
        assert_eq!(replies[1].1, "Here");
    }

    #[test]
    fn preserves_pictures_prose_examples_and_invalid_batches_in_full() {
        let valid = format!("{OPEN}[{ONE}]{CLOSE}");
        assert!(payload(&valid, true).is_none());
        for input in [
            format!("Example: {valid}"),
            format!("{valid} after"),
            format!("[Image #1] {valid}"),
            format!("[2 images]\n{valid}"),
            format!("{OPEN}{ONE}"),
            format!("{OPEN}[{ONE},{{}}]{CLOSE}"),
            format!("{OPEN}[]{CLOSE}"),
            format!("{OPEN}invalid{CLOSE}"),
            format!(r#"{OPEN}{{"questionItemId":"a","question":"Q","answer":42}}{CLOSE}"#),
        ] {
            assert!(
                payload(&input, false)
                    .and_then(|json| Parse.compute(json))
                    .is_none()
            );
        }
    }
}
