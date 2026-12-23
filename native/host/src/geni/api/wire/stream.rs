//! An answer whose words arrive as they are written. Each service sends its own kind of server-sent events. The finished
//! answer has the same shape as one from `send`, so whoever asks needs to know only one.
use super::{CHAT_ONLY, Credential, MOST, chat, claude, failure, noted, parse};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::{BufRead, BufReader, Read},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use togle_session::geni_connections::{Service, State};

/// Gets the words so far. An error ends the answer, for example when nobody waits for it any more.
pub(crate) type Words<'a> = dyn FnMut(&str) -> Result<()> + 'a;

/// Asks once and shows the words while they are written.
pub(crate) fn stream(
    to: &Credential,
    request: &Value,
    time: Duration,
    words: &mut Words<'_>,
) -> Result<Value> {
    let answer = match to.service {
        Service::OpenAi => responses(to, request, time, words),
        Service::Claude => claude::stream(to, request, time, words),
        _ => chat::stream(to, request, time, words),
    };
    noted(to, answer)
}

/// The events of one service, put together.
pub(super) trait Events {
    /// Takes the next event and says whether it was the last one.
    fn take(&mut self, to: &Credential, event: &Value) -> Result<bool>;
    /// What a person can read so far.
    fn words(&self) -> &str;
    /// Whether an answer that ends now is a whole one.
    fn complete(&self) -> bool;
}

/// Reads events until the answer is complete. A server that doesn't know them sends one object, which comes back.
pub(super) fn follow(
    to: &Credential,
    mut reply: ureq::http::Response<ureq::Body>,
    events: &mut dyn Events,
    words: &mut Words<'_>,
) -> Result<Option<Value>> {
    let mut lines = BufReader::new(reply.body_mut().as_reader().take(MOST));
    let (mut line, mut data) = (String::new(), String::new());
    let mut first = true;
    loop {
        line.clear();
        let read = lines.read_line(&mut line).map_err(|_| to.unreachable())?;
        let row = line.trim_end_matches(['\r', '\n']);
        if first && row.trim_start().starts_with('{') {
            let mut text = std::mem::take(&mut line).into_bytes();
            lines.read_to_end(&mut text).map_err(|_| to.unreachable())?;
            return parse(&text).map(Some);
        }
        first &= row.is_empty();
        if let Some(part) = row.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(part.strip_prefix(' ').unwrap_or(part));
            continue;
        }
        // An event ends with an empty line, and the last one with the answer.
        if !data.is_empty() && row.is_empty() {
            let text = std::mem::take(&mut data);
            let last = text.trim() == "[DONE]" || events.take(to, &parse(text.as_bytes())?)?;
            words(events.words())?;
            if last {
                break;
            }
        }
        if read == 0 {
            break;
        }
    }
    if events.complete() {
        Ok(None)
    } else {
        Err(to.unreachable())
    }
}

/// Older models that refused a part of the request. They are asked without it from then on.
fn older(part: &'static str) -> MutexGuard<'static, BTreeSet<String>> {
    static NOTES: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);
    static TOOLS: LazyLock<Mutex<BTreeSet<String>>> = LazyLock::new(Mutex::default);
    let models = if part == "tools" { &TOOLS } else { &NOTES };
    models.lock().unwrap_or_else(PoisonError::into_inner)
}

fn responses(
    to: &Credential,
    request: &Value,
    time: Duration,
    words: &mut Words<'_>,
) -> Result<Value> {
    let place = format!("{} {}", to.address, to.model);
    loop {
        let mut body = request.clone();
        body["stream"] = json!(true);
        if older("include").contains(&place) {
            without(&mut body, &["include"]);
        }
        if older("tools").contains(&place) {
            // A change that needs an operation is never answered with words alone.
            if body["tool_choice"] == "required" {
                return Err(failure(State::Connected, CHAT_ONLY));
            }
            without(&mut body, &["tools", "tool_choice", "parallel_tool_calls"]);
        }
        let (status, reply) = to.open("/responses", &body, time)?;
        if status == 200 {
            let mut answer = Responses::default();
            let whole = follow(to, reply, &mut answer, words)?;
            return Ok(whole.unwrap_or(answer.answer));
        }
        let (status, text) = to.read(reply)?;
        let part = match status {
            400 | 422 => refused_part(&body, &text),
            _ => None,
        };
        let Some(part) = part else {
            return Err(to.refused(status, &text));
        };
        older(part).insert(place.clone());
    }
}

fn without(body: &mut Value, names: &[&str]) {
    if let Some(body) = body.as_object_mut() {
        for name in names {
            body.remove(*name);
        }
    }
}

/// The part that an older model turned down, if the question can do without it.
fn refused_part(body: &Value, text: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(text).to_lowercase();
    let names = |list: &[&str]| list.iter().any(|word| text.contains(word));
    if body.get("include").is_some() && names(&["include", "encrypted", "reasoning"]) {
        return Some("include");
    }
    (body.get("tools").is_some() && names(&["tool", "function"])).then_some("tools")
}

/// OpenAI's Responses API.
#[derive(Default)]
struct Responses {
    written: String,
    output: Vec<Value>,
    answer: Value,
}

impl Events for Responses {
    fn take(&mut self, to: &Credential, event: &Value) -> Result<bool> {
        match event["type"].as_str().unwrap_or_default() {
            "response.output_text.delta" | "response.refusal.delta" => {
                self.written += event["delta"].as_str().unwrap_or_default();
            }
            "response.output_item.done" => self.output.push(event["item"].clone()),
            "response.completed" | "response.incomplete" => {
                self.answer = event["response"].clone();
                if !self.output.is_empty() {
                    self.answer["output"] = json!(self.output);
                }
                ensure!(self.answer.is_object(), "Could not read the AI response");
                return Ok(true);
            }
            "response.failed" | "error" => {
                let error = match &event["response"]["error"] {
                    Value::Null => event,
                    error => error,
                };
                let code = error["code"].as_str().unwrap_or_default();
                let limited = code.contains("rate_limit") || code.contains("quota");
                return Err(to.refused(if limited { 429 } else { 500 }, b""));
            }
            _ => {}
        }
        Ok(false)
    }

    fn words(&self) -> &str {
        &self.written
    }

    fn complete(&self) -> bool {
        self.answer.is_object()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Seen, TIME, server, to};
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Asks and keeps every state of the words.
    fn ask(to: &Credential, request: &Value) -> (Result<Value>, Vec<String>) {
        let mut shown: Vec<String> = Vec::new();
        let answer = stream(to, request, TIME, &mut |text| {
            if shown.last().map(String::as_str) != Some(text) {
                shown.push(text.to_owned());
            }
            Ok(())
        });
        (answer, shown)
    }

    fn events(rows: &[Value]) -> (u16, String) {
        let rows: Vec<_> = rows
            .iter()
            .map(|row| format!("event: x\r\ndata: {row}\r\n\r\n"))
            .collect();
        (200, format!(": hello\n\n{}", rows.concat()))
    }

    fn bodies(seen: &Arc<Mutex<Vec<Seen>>>) -> Vec<Value> {
        let seen = seen.lock().unwrap();
        seen.iter().map(|seen| seen.body.clone()).collect()
    }

    fn question() -> Value {
        json!({"model": "fixture", "instructions": "Be brief.", "input": "What runs?",
            "include": ["reasoning.encrypted_content"], "tool_choice": "auto",
            "parallel_tool_calls": false,
            "tools": [{"type": "function", "name": "sessions_list", "description": "List",
                "strict": false, "parameters": {"type": "object"}}]})
    }

    #[test]
    fn openai_words_grow_and_an_older_model_gets_a_smaller_request() -> Result<()> {
        let done = json!({"type": "response.completed", "response": {"status": "completed",
            "output": [], "usage": {"input_tokens": 120, "output_tokens": 9,
                "input_tokens_details": {"cached_tokens": 80}}}});
        let words = || {
            events(&[
                json!({"type": "response.output_text.delta", "delta": "Nothing "}),
                json!({"type": "response.output_text.delta", "delta": "waits."}),
                json!({"type": "response.output_item.done", "item": {"type": "message",
                    "content": [{"type": "output_text", "text": "Nothing waits."}]}}),
                done.clone(),
            ])
        };
        let no_notes = r#"{"error":{"message":"Encrypted content is not supported"}}"#;
        let no_tools = r#"{"error":{"message":"This model does not support tools"}}"#;
        let (address, seen) = server(vec![
            words(),
            (400, no_notes.into()),
            (400, no_tools.into()),
            words(),
            words(),
        ]);
        let first = to(Service::OpenAi, &address, "newer");
        let (answer, shown) = ask(&first, &question());
        let answer = answer?;
        assert_eq!(shown, ["Nothing ", "Nothing waits."]);
        assert_eq!(answer["output"][0]["content"][0]["text"], "Nothing waits.");
        assert_eq!(answer["usage"]["input_tokens"], 120);
        let second = to(Service::OpenAi, &address, "older");
        ask(&second, &question()).0?;
        ask(&second, &question()).0?;
        let mut change = question();
        change["tool_choice"] = json!("required");
        assert_eq!(ask(&second, &change).0.unwrap_err().to_string(), CHAT_ONLY);

        let bodies = bodies(&seen);
        assert_eq!(bodies.len(), 5);
        assert!(bodies.iter().all(|body| body["stream"] == true));
        let has = |index: usize, key: &str| bodies[index].get(key).is_some();
        assert!(has(0, "include") && has(0, "tools"));
        assert!(!has(2, "include") && has(2, "tools"));
        assert!(!has(3, "tools") && !has(3, "tool_choice"));
        assert!(!has(4, "include") && !has(4, "tools"));
        Ok(())
    }

    #[test]
    fn claude_words_calls_and_thoughts_come_back_whole() -> Result<()> {
        let (address, seen) = server(vec![
            (404, String::new()),
            events(&[
                json!({"type": "message_start", "message": {"content": [], "usage": {
                    "input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 1}}}),
                json!({"type": "content_block_start", "index": 0,
                    "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
                json!({"type": "content_block_delta", "index": 0,
                    "delta": {"type": "signature_delta", "signature": "opaque"}}),
                json!({"type": "content_block_stop", "index": 0}),
                json!({"type": "ping"}),
                json!({"type": "content_block_start", "index": 1,
                    "content_block": {"type": "text", "text": ""}}),
                json!({"type": "content_block_delta", "index": 1,
                    "delta": {"type": "text_delta", "text": "Let me "}}),
                json!({"type": "content_block_delta", "index": 1,
                    "delta": {"type": "text_delta", "text": "look."}}),
                json!({"type": "content_block_stop", "index": 1}),
                json!({"type": "content_block_start", "index": 2, "content_block":
                    {"type": "tool_use", "id": "t1", "name": "session_read", "input": {}}}),
                json!({"type": "content_block_delta", "index": 2,
                    "delta": {"type": "input_json_delta", "partial_json": "{\"session\":"}}),
                json!({"type": "content_block_delta", "index": 2,
                    "delta": {"type": "input_json_delta", "partial_json": "\"S1\"}"}}),
                json!({"type": "content_block_stop", "index": 2}),
                json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"},
                    "usage": {"output_tokens": 21}}),
                json!({"type": "message_stop"}),
            ]),
            (404, String::new()),
            events(&[json!({"type": "error",
                "error": {"type": "overloaded_error", "message": "Overloaded"}})]),
        ]);
        let to = to(Service::Claude, &address, "claude-stream");
        let (answer, shown) = ask(&to, &question());
        let answer = answer?;
        assert_eq!(shown, ["", "Let me ", "Let me look."]);
        assert_eq!(answer["output"][0]["claude"]["signature"], "opaque");
        assert_eq!(answer["output"][1]["content"][0]["text"], "Let me look.");
        assert_eq!(answer["output"][2]["arguments"], r#"{"session":"S1"}"#);
        assert_eq!(answer["usage"]["input_tokens"], 100);
        assert_eq!(answer["usage"]["output_tokens"], 21);
        let error = ask(&to, &question()).0.unwrap_err().to_string();
        assert!(error.contains("overloaded"), "{error}");
        assert_eq!(bodies(&seen)[1]["stream"], true);
        Ok(())
    }

    #[test]
    fn chat_completions_hide_thoughts_and_join_the_parts_of_a_call() -> Result<()> {
        let part = |delta: Value| json!({"choices": [{"index": 0, "delta": delta}]});
        let end = |why: &str| json!({"choices": [{"index": 0, "delta": {}, "finish_reason": why}]});
        let usage = json!({"choices": [], "usage": {"prompt_tokens": 40, "completion_tokens": 6}});
        let words = [
            part(json!({"role": "assistant", "content": "<thi"})),
            part(json!({"content": "nk>hm</think>\nDone"})),
            part(json!({"content": "."})),
            end("stop"),
            usage,
        ];
        let calls = [
            part(
                json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function",
                "function": {"name": "session_read", "arguments": ""}}]}),
            ),
            part(json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"session\":"}}]})),
            part(json!({"tool_calls": [{"index": 0, "function": {"arguments": "\"S1\"}"}}]})),
            // Some servers count every call as the first one.
            part(json!({"tool_calls": [{"index": 0, "id": "c2",
                "function": {"name": "sessions_list", "arguments": "{}"}}]})),
            end("tool_calls"),
        ];
        let (status, mut ended) = events(&words);
        ended.push_str("data: [DONE]\n\n");
        let whole = json!({"choices": [{"message": {"content": "In one piece."},
            "finish_reason": "stop"}]});
        let refused = r#"{"error":{"message":"Unknown field stream_options"}}"#;
        let (address, seen) = server(vec![
            (status, ended),
            (400, refused.into()),
            events(&calls),
            (200, whole.to_string()),
            events(&words[..1]),
        ]);
        let first = to(Service::Grok, &address, "grok-stream");
        let (answer, shown) = ask(&first, &question());
        assert_eq!(shown, ["", "Done", "Done."]);
        assert_eq!(answer?["usage"]["input_tokens"], 40);
        let second = to(Service::Other, &address, "local-stream");
        let answer = ask(&second, &question()).0?;
        assert_eq!(answer["output"][0]["arguments"], r#"{"session":"S1"}"#);
        assert_eq!(answer["output"][1]["name"], "sessions_list");
        let answer = ask(&second, &question()).0?;
        assert_eq!(answer["output"][0]["content"][0]["text"], "In one piece.");
        // The connection broke in the middle.
        assert!(ask(&second, &question()).0.is_err());

        let bodies = bodies(&seen);
        assert_eq!(bodies[0]["stream_options"], json!({"include_usage": true}));
        assert!(bodies[2].get("stream_options").is_none());
        assert!(bodies[2]["stream"] == true && bodies[2]["tools"].is_array());
        Ok(())
    }

    #[test]
    fn whoever_waits_can_end_an_answer() {
        let (address, _) = server(vec![events(&[
            json!({"type": "response.output_text.delta", "delta": "Too late"}),
        ])]);
        // The other tests share an account and make it fail meanwhile.
        let to = Credential {
            context: "stopped".into(),
            ..to(Service::OpenAi, &address, "stopped")
        };
        let answer = stream(&to, &question(), TIME, &mut |_| {
            anyhow::bail!("Geni stopped.")
        });
        assert_eq!(answer.unwrap_err().to_string(), "Geni stopped.");
        assert_eq!(super::super::state("stopped"), State::Connected);
    }
}
