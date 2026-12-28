//! Asynchronous questions in a Codex rollout. The tool result acknowledges
//! delivery. A later user message answers one or more individual questions.
//! This reader never opens a file or authorizes input to a terminal.
use crate::Question;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, sync::LazyLock};

const TOOL: &str = "request_user_input_async";
const OPEN: &str = "<send_user_message_question_reply>";
const CLOSE: &str = "</send_user_message_question_reply>";
const MAX_PENDING: usize = 32;
const MAX_OPTIONS: usize = 32;
const MAX_ITEM_BYTES: usize = 16_000;

fn item(id: &str) -> Option<(String, usize)> {
    let (tool, call, index) = serde_json::from_str::<(String, String, usize)>(id).ok()?;
    (tool == TOOL && !call.is_empty()).then_some((call, index))
}

/// Identify an asynchronous question when presenting a prompt. An id by
/// itself is never enough to answer it.
pub fn is_async(id: &str) -> bool {
    item(id).is_some()
}

/// A cheap prefilter for large JSONL files. Only `Questions::record` can
/// establish that a complete row belongs to a question in the main thread.
pub fn relevant(line: &[u8]) -> bool {
    static MARKER: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        regex::bytes::Regex::new(
            r#"request_user_input_async|send_user_message_question_reply|"questions"|"(?:task|turn)_(?:started|complete|aborted|cancelled|canceled|failed)"|"shutdown_complete""#,
        )
        .unwrap()
    });
    // Large final messages can carry a turn boundary. Tool output and
    // images this large cannot themselves be a structured question.
    if line.len() > 256 * 1024 {
        return line[..line.len().min(512)]
            .windows(11)
            .any(|s| s == b"\"event_msg\"")
            && MARKER.is_match(line);
    }
    MARKER.is_match(line)
        || std::str::from_utf8(line).is_ok_and(|s| {
            s.contains("\"function_call_output\"")
                && (s.contains("accepted") || s.contains("error"))
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    call: String,
    index: usize,
    pub title: String,
    pub options: Vec<String>,
}

impl Pending {
    pub fn id(&self) -> String {
        json!([TOOL, self.call, self.index]).to_string()
    }

    pub fn question(&self) -> Question {
        Question {
            id: self.id(),
            text: self.title.clone(),
            options: self.options.clone(),
            free: true,
            secret: false,
            plan: false,
        }
    }

    /// Codex accepts one answer without closing the other items in the call.
    pub fn reply(&self, answer: &str) -> String {
        // A small editor shows only the end of a paste. Keep the complete
        // item id and answer together there, independent of map key order.
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Reply<'a> {
            question: &'a str,
            question_item_id: String,
            answer: &'a str,
        }
        let body = serde_json::to_string(&[Reply {
            question: &self.title,
            question_item_id: self.id(),
            answer,
        }])
        .expect("a question reply contains only strings");
        format!("{OPEN}\n{body}\n{CLOSE}")
    }
}

#[derive(Deserialize)]
struct Input {
    title: String,
    options: Option<Vec<String>>,
    #[serde(default)]
    secret: bool,
}

#[derive(Deserialize)]
struct Arguments {
    questions: Vec<Input>,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Answer {
    question_item_id: String,
    question: String,
    answer: String,
}

fn answers(text: &str) -> Option<Vec<Answer>> {
    if text.len() > 200_000 {
        return None;
    }
    let body = text.trim().strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
    let batch: Vec<Answer> = if body.trim_start().starts_with('{') {
        vec![serde_json::from_str(body).ok()?]
    } else {
        serde_json::from_str(body).ok()?
    };
    (!batch.is_empty()
        && batch.len() <= MAX_PENDING
        && batch.iter().all(|a| {
            is_async(&a.question_item_id)
                && !a.question.trim().is_empty()
                && !a.answer.trim().is_empty()
        }))
    .then_some(batch)
}

/// Stable across object key ordering, formatting and single-item arrays.
/// Only the digest of this value is kept by the transcript reader.
pub fn reply_key(text: &str) -> Option<String> {
    serde_json::to_string(&answers(text)?).ok()
}

fn user_text(p: &Value) -> Option<&str> {
    if p["type"] != "message" || p["role"] != "user" {
        return None;
    }
    let [part] = p["content"].as_array()?.as_slice() else {
        return None;
    };
    (part["type"] == "input_text")
        .then(|| part["text"].as_str())
        .flatten()
}

/// Only a whole, standalone user reply may be displayed from response_item.
/// Return the original words for matching a send and a key for duplicate events.
pub fn response_reply<'a>(row: &'a Value, thread: &str) -> Option<(&'a str, String)> {
    let p = &row["payload"];
    if row["type"] != "response_item"
        || [&row["thread_id"], &p["thread_id"]]
            .into_iter()
            .any(|id| !id.is_null() && id != thread)
    {
        return None;
    }
    let text = user_text(p)?;
    Some((text, reply_key(text)?))
}

pub fn may_contain_reply(line: &[u8]) -> bool {
    line.len() <= 256 * 1024 && std::str::from_utf8(line).is_ok_and(|s| s.contains(OPEN))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Questions {
    pending: Vec<Pending>,
    // Some writers emit both the tool call and a public AgentMessage. A
    // delayed copy must not reopen a rejected or already answered item.
    seen: VecDeque<String>,
}

fn valid_call(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Public, structured question cards emitted by Codex. A plain final
/// message or a tool reporting somebody else's text is never a card.
pub fn public_call(message: &Value) -> Option<&str> {
    let id = message["id"].as_str()?;
    (matches!(message["type"].as_str()?, "agentMessage" | "AgentMessage")
        && message["delivery"] == "async"
        && matches!(
            message["phase"].as_str()?,
            "final_answer" | "finalAnswer" | "final" | "commentary" | "progress"
        )
        && id.starts_with("call_")
        && valid_call(id)
        && message["questions"]
            .as_array()
            .is_some_and(|q| (1..=MAX_PENDING).contains(&q.len())))
    .then_some(id)
}

impl Questions {
    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    /// Feed complete JSONL rows in file order. Neither compaction, ordinary
    /// user messages nor unrelated tool activity ends an asynchronous prompt.
    pub fn record(&mut self, row: &Value, thread: &str) {
        let p = &row["payload"];
        if [&row["thread_id"], &p["thread_id"]]
            .into_iter()
            .any(|id| !id.is_null() && id != thread)
        {
            return;
        }
        let Some(kind) = p["type"].as_str() else {
            return;
        };
        if row["type"] == "event_msg" {
            match kind {
                "task_started" | "turn_started" | "task_complete" | "turn_complete"
                | "task_aborted" | "turn_aborted" | "turn_cancelled" | "turn_canceled"
                | "task_failed" | "turn_failed" | "shutdown_complete" => {
                    self.pending.clear();
                    self.seen.clear();
                }
                "item_completed" => {
                    let message = &p["item"];
                    if let Some(id) = public_call(message)
                        && let Ok(args) = serde_json::from_value::<Arguments>(message.clone())
                    {
                        self.add(id, args);
                    }
                }
                "user_message" => {
                    if let Some(text) = p["message"].as_str() {
                        self.answered(text);
                    }
                }
                _ => {}
            }
            return;
        }
        if row["type"] != "response_item" {
            return;
        }
        match kind {
            "function_call"
                if (p["name"] == TOOL || p["name"] == "functions.request_user_input_async")
                    && (p["namespace"].is_null() || p["namespace"] == "functions") =>
            {
                self.asked(p);
            }
            "function_call_output" if self.pending.iter().any(|q| p["call_id"] == q.call) => {
                let output = &p["output"];
                let parsed = output
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok());
                let result = parsed.as_ref().unwrap_or(output);
                if result["accepted"] == false || !result["error"].is_null() {
                    self.pending.retain(|q| p["call_id"] != q.call);
                }
            }
            "message" => {
                if let Some(text) = user_text(p) {
                    self.answered(text);
                }
            }
            _ => {}
        }
    }

    fn asked(&mut self, p: &Value) {
        let Some(call) = p["call_id"].as_str().filter(|id| valid_call(id)) else {
            return;
        };
        let Some(args) = p["arguments"].as_str().filter(|s| s.len() <= 128 * 1024) else {
            return;
        };
        let Ok(args) = serde_json::from_str::<Arguments>(args) else {
            return;
        };
        self.add(call, args);
    }

    fn add(&mut self, call: &str, args: Arguments) {
        if self.pending.len() + args.questions.len() > MAX_PENDING
            || self.pending.iter().any(|q| q.call == call)
            || self.seen.iter().any(|s| s == call)
        {
            return;
        }
        if self.seen.len() == MAX_PENDING * 2 {
            self.seen.pop_front();
        }
        self.seen.push_back(call.to_owned());
        let readable = |s: &str| {
            !s.trim().is_empty()
                && !s
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
        };
        for (index, item) in args.questions.into_iter().enumerate() {
            let options = item.options.unwrap_or_default();
            if item.secret
                || options.len() > MAX_OPTIONS
                || item.title.len() + options.iter().map(String::len).sum::<usize>()
                    > MAX_ITEM_BYTES
                || !readable(&item.title)
                || !options.iter().all(|s| readable(s))
            {
                continue;
            }
            self.pending.push(Pending {
                call: call.to_owned(),
                index,
                title: item.title,
                options,
            });
        }
    }

    /// Recognize only the exact plain transcript copy of these cards.
    /// Keep any added prose, images or already-answered parts visible.
    pub fn displayed<'a>(&self, message: &'a Value) -> Option<(&'a str, Vec<String>)> {
        let id = public_call(message)?;
        let [part] = message["content"].as_array()?.as_slice() else {
            return None;
        };
        if !matches!(part["type"].as_str()?, "Text" | "text") {
            return None;
        }
        let text = part["text"].as_str()?;
        let cards = self.pending.iter().filter(|q| q.call == id);
        if cards.clone().count() != message["questions"].as_array()?.len() {
            return None;
        }
        let mut expected = String::new();
        let mut ids = Vec::new();
        for q in cards {
            if !expected.is_empty() {
                expected.push_str("\n\n");
            }
            expected.push_str(&q.title);
            for option in &q.options {
                expected.push_str("\n- ");
                expected.push_str(option);
            }
            ids.push(q.id());
        }
        (text == expected).then_some((text, ids))
    }

    fn answered(&mut self, text: &str) {
        if self.pending.is_empty() {
            return;
        }
        let Some(answers) = answers(text) else { return };
        for answer in answers {
            let Some((call, index)) = item(&answer.question_item_id) else {
                continue;
            };
            self.pending
                .retain(|q| q.call != call || q.index != index || q.title != answer.question);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(payload: Value) -> Value {
        json!({"type": "response_item", "payload": payload})
    }

    fn call(id: &str) -> Value {
        let args = json!({"questions": [
            {"title":"Which target?", "options":["The first", "The second"]},
            {"title":"Any notes?"}
        ]});
        row(json!({"type":"function_call","name":TOOL,"call_id":id,"arguments":args.to_string()}))
    }

    fn user(text: &str) -> Value {
        row(json!({"type":"message","role":"user","content":[{"type":"input_text","text":text}]}))
    }

    fn feed(questions: &mut Questions, row: Value) {
        if relevant(row.to_string().as_bytes()) {
            questions.record(&row, "main");
        }
    }

    #[test]
    fn a_public_async_item_and_its_tool_call_share_one_lifetime() {
        let public = json!({"type":"event_msg","payload":{"type":"item_completed",
            "thread_id":"main","item":{"type":"AgentMessage","delivery":"async",
            "phase":"final_answer","id":"call_1","questions":[
                {"title":"Which target?", "options":["The first","The second"]},
                {"title":"Any notes?"}
            ],"content":[{"type":"Text","text":"Which target?\n- The first\n- The second\n\nAny notes?"}]}}});
        let mut q = Questions::default();
        for (field, invalid) in [
            ("type", json!("UserMessage")),
            ("phase", json!("private")),
            ("id", json!("other")),
            ("delivery", json!("sync")),
        ] {
            let mut other = public.clone();
            other["payload"]["item"][field] = invalid;
            feed(&mut q, other);
        }
        assert!(q.pending().is_empty());
        feed(&mut q, public.clone());
        let cards = q.pending().to_vec();
        assert_eq!(cards.len(), 2);
        let item = &public["payload"]["item"];
        assert_eq!(q.displayed(item).unwrap().1.len(), 2);
        let mut extra = item.clone();
        extra["content"][0]["text"] = json!("Keep the additional explanation");
        assert!(q.displayed(&extra).is_none());
        feed(&mut q, call("call_1"));
        assert_eq!(q.pending(), cards);
        feed(&mut q, user(&cards[0].reply("The first")));
        feed(&mut q, public.clone());
        assert_eq!(q.pending(), &cards[1..]);
        assert!(q.displayed(item).is_none());
        feed(&mut q, user(&cards[1].reply("No notes")));
        feed(&mut q, public.clone());
        assert!(q.pending().is_empty());
        let mut rejected = Questions::default();
        feed(&mut rejected, call("call_1"));
        feed(
            &mut rejected,
            row(json!({"type":"function_call_output","call_id":"call_1",
            "output":{"accepted":false}})),
        );
        feed(&mut rejected, public);
        assert!(rejected.pending().is_empty());
    }

    #[test]
    fn ordinary_command_outputs_need_no_json_decode_and_rejections_still_count() {
        let output = |text: &str| {
            row(json!({
                "type":"function_call_output", "call_id":"call_one", "output":text
            }))
            .to_string()
        };
        assert!(!relevant(output("a normal tool result").as_bytes()));
        assert!(relevant(output(r#"{"accepted":false}"#).as_bytes()));
        assert!(relevant(output(r#"{"error":"unavailable"}"#).as_bytes()));
    }

    #[test]
    fn single_and_array_replies_share_a_key_without_changing_the_received_text() {
        let id = json!([TOOL, "call_one", 0]).to_string();
        let answer = json!({"questionItemId":id, "question":"Continue?", "answer":"Yes"});
        let single = format!("{OPEN}{answer}{CLOSE}");
        let array = format!("{OPEN}\n[ {answer} ]\n{CLOSE}");
        let received = user(&array);
        let (original, key) = response_reply(&received, "main").unwrap();
        assert_eq!(original, array);
        assert_eq!(Some(key), reply_key(&single));
        assert!(reply_key(&format!("{OPEN}[{answer}, {{}}]{CLOSE}")).is_none());
    }

    #[test]
    fn acknowledgement_progress_and_compaction_leave_each_question_open_until_its_reply() {
        let mut questions = Questions::default();
        feed(&mut questions, call("call_1"));
        let items = questions.pending().to_vec();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id(), r#"["request_user_input_async","call_1",0]"#);
        assert!(is_async(&items[0].question().id));
        assert_eq!(items[0].options, ["The first", "The second"]);
        assert!(items[1].options.is_empty() && items[1].question().free);
        for event in [
            row(
                json!({"type":"function_call_output","call_id":"call_1","output":r#"{"accepted":true}"#}),
            ),
            row(json!({"type":"function_call","name":"exec","arguments":"{}","call_id":"other"})),
            json!({"type":"event_msg","payload":{"type":"agent_message","phase":"commentary"}}),
            json!({"type":"compacted","payload":{"message":"Context compacted"}}),
            user("Keep working on the other changes"),
        ] {
            feed(&mut questions, event);
            assert_eq!(questions.pending(), items);
        }
        let reply = items[1].reply("Some \"notes\"\nand more");
        feed(&mut questions, user(&reply));
        assert_eq!(questions.pending(), &items[..1]);
        feed(&mut questions, user(&reply));
        assert_eq!(questions.pending(), &items[..1]);
        feed(&mut questions, user(&items[0].reply("The second")));
        assert!(questions.pending().is_empty());
    }

    #[test]
    fn only_explicit_calls_and_complete_matching_user_envelopes_count() {
        let mut questions = Questions::default();
        for (field, bad) in [
            ("name", json!("exec")),
            ("namespace", json!("another_tool")),
            ("thread_id", json!("child")),
            ("call_id", json!("")),
            ("arguments", json!(r#"{"questions":["#)),
        ] {
            let mut wrong = call("call_1");
            wrong["payload"][field] = bad;
            feed(&mut questions, wrong);
        }
        feed(&mut questions, user(&call("call_1").to_string()));
        assert!(questions.pending().is_empty());
        feed(&mut questions, call("call_1"));
        let reply = questions.pending()[0].reply("The first");
        let mut assistant = user(&reply);
        assistant["payload"]["role"] = json!("assistant");
        for event in [
            assistant,
            user(&format!("Example: {reply}")),
            user(reply.trim_end_matches(CLOSE)),
            user(&reply.replace("call_1", "other")),
            user(&reply.replace("Which target?", "A different question")),
            row(json!({"type":"function_call_output","call_id":"call_1","output":reply})),
            json!({"type":"event_msg","payload":{"type":"turn_complete","thread_id":"child"}}),
        ] {
            feed(&mut questions, event);
            assert_eq!(questions.pending().len(), 2);
        }
        feed(
            &mut questions,
            row(json!({"type":"function_call_output","call_id":"call_1",
            "output":r#"{"accepted":false}"#})),
        );
        assert!(questions.pending().is_empty());
    }

    #[test]
    fn lifecycle_boundaries_expire_old_questions_but_a_late_reply_cannot_close_a_new_one() {
        for kind in [
            "task_complete",
            "turn_aborted",
            "turn_failed",
            "task_started",
            "shutdown_complete",
        ] {
            let mut questions = Questions::default();
            feed(&mut questions, call("old"));
            let reply = questions.pending()[0].reply("The first");
            feed(
                &mut questions,
                json!({"type":"event_msg","payload":{"type":kind}}),
            );
            assert!(questions.pending().is_empty());
            feed(&mut questions, call("new"));
            feed(&mut questions, user(&reply));
            assert_eq!(questions.pending().len(), 2);
        }
    }
}
