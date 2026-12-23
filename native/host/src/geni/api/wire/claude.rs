//! Anthropic's Messages API, asked with the same small HTTP client as the other services.
use super::{
    Credential, Part, Step, answer, call, failure, format, in_words, object, parse, steps,
    stream::{Events, Words, follow},
    tools, words,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{LazyLock, Mutex, PoisonError},
    time::Duration,
};
use togle_session::geni_connections::State;

pub(super) const VERSION: &str = "2026-10-21";
/// Claude thinks first and that counts too. The instructions decide how long an answer gets.
const TOKENS: u32 = 16_000;

/// What a model takes, as Anthropic's model list says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Takes {
    /// A low effort answers sooner.
    pub effort: bool,
    pub format: bool,
}

static KNOWN: LazyLock<Mutex<BTreeMap<String, Takes>>> = LazyLock::new(Mutex::default);

fn takes(to: &Credential) -> Takes {
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(takes) = known().get(&to.model) {
        return *takes;
    }
    // Without the list Claude is asked in the way that every model takes.
    let Ok((200, text)) = to.get(&format!("/models/{}", to.model), Duration::from_secs(3)) else {
        return Takes::default();
    };
    let can = &parse(&text).unwrap_or_default()["capabilities"];
    let takes = Takes {
        effort: can["effort"]["low"]["supported"] == true,
        format: can["structured_outputs"]["supported"] == true,
    };
    known().insert(to.model.clone(), takes);
    takes
}

pub(super) fn send(to: &Credential, request: &Value, time: Duration) -> Result<Value> {
    let body = body(request, takes(to))?;
    let mut again = true;
    loop {
        let (status, text) = to.post("/messages", &body, time)?;
        if status != 200 {
            return Err(to.refused(status, &text));
        }
        let value = parse(&text)?;
        // An answer that missed its form is discarded. A second one often fits.
        if value["stop_reason"] == "schema_enforcement_failed" && std::mem::take(&mut again) {
            continue;
        }
        return read(&value, format(request).is_some());
    }
}

/// The same with words that arrive as they are written.
pub(super) fn stream(
    to: &Credential,
    request: &Value,
    time: Duration,
    words: &mut Words<'_>,
) -> Result<Value> {
    let mut body = body(request, takes(to))?;
    body["stream"] = json!(true);
    let (status, reply) = to.open("/messages", &body, time)?;
    if status != 200 {
        let (status, text) = to.read(reply)?;
        return Err(to.refused(status, &text));
    }
    let mut message = Message::default();
    let whole = follow(to, reply, &mut message, words)?;
    read(&whole.unwrap_or(message.value), format(request).is_some())
}

/// A message that arrives block by block.
#[derive(Default)]
struct Message {
    value: Value,
    written: String,
    /// The input of the open call. It is JSON only at its end.
    input: String,
    done: bool,
}

impl Message {
    fn block(&mut self) -> Option<&mut Value> {
        self.value["content"].as_array_mut()?.last_mut()
    }

    /// Adds to a text of the open block.
    fn add(&mut self, name: &str, more: &Value) {
        let more = more.as_str().unwrap_or_default();
        if let Some(block) = self.block() {
            let text = block[name].as_str().unwrap_or_default();
            block[name] = json!(format!("{text}{more}"));
        }
    }
}

impl Events for Message {
    fn take(&mut self, to: &Credential, event: &Value) -> Result<bool> {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.value = event["message"].clone();
                self.value["content"] = json!([]);
            }
            "content_block_start" => {
                let block = event["content_block"].clone();
                if block["type"] == "text" && !self.written.is_empty() {
                    self.written.push('\n');
                }
                self.input.clear();
                if let Some(content) = self.value["content"].as_array_mut() {
                    content.push(block);
                }
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => {
                        self.written += delta["text"].as_str().unwrap_or_default();
                        self.add("text", &delta["text"]);
                    }
                    "input_json_delta" => {
                        self.input += delta["partial_json"].as_str().unwrap_or_default();
                    }
                    "thinking_delta" => self.add("thinking", &delta["thinking"]),
                    "signature_delta" => self.add("signature", &delta["signature"]),
                    _ => {}
                }
            }
            "content_block_stop" => {
                let input = std::mem::take(&mut self.input);
                if let Some(block) = self.block()
                    && block["type"] == "tool_use"
                    && let Ok(input) = serde_json::from_str::<Value>(&input)
                {
                    block["input"] = input;
                }
            }
            "message_delta" => {
                self.value["stop_reason"] = event["delta"]["stop_reason"].clone();
                for (name, count) in event["usage"].as_object().into_iter().flatten() {
                    self.value["usage"][name] = count.clone();
                }
            }
            "message_stop" => {
                self.done = true;
                return Ok(true);
            }
            "error" => {
                let status = match event["error"]["type"].as_str().unwrap_or_default() {
                    "overloaded_error" => 529,
                    "rate_limit_error" => 429,
                    _ => 500,
                };
                return Err(to.refused(status, b""));
            }
            _ => {}
        }
        Ok(false)
    }

    fn words(&self) -> &str {
        &self.written
    }

    fn complete(&self) -> bool {
        self.done
    }
}

pub(super) fn body(request: &Value, takes: Takes) -> Result<Value> {
    let mut system = request["instructions"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let format = format(request);
    if let Some(format) = format.filter(|_| !takes.format) {
        system += &in_words(format);
    }
    if request["tool_choice"] == "required" {
        // Newer models refuse to be forced.
        system += "\n\nCall one of the tools before you answer.";
    }
    let mut messages: Vec<Value> = Vec::new();
    for step in steps(request)? {
        let (role, blocks) = match step {
            Step::Words { person, parts } => (
                if person { "user" } else { "assistant" },
                parts.iter().filter_map(block).collect(),
            ),
            Step::Thought(block) => ("assistant", vec![block.clone()]),
            Step::Call { id, name, input } => {
                let input: Value = serde_json::from_str(input).unwrap_or_else(|_| json!({}));
                (
                    "assistant",
                    vec![json!({"type": "tool_use", "id": id, "name": name, "input": input})],
                )
            }
            Step::Done { id, output } => (
                "user",
                vec![json!({"type": "tool_result", "tool_use_id": id, "content": output})],
            ),
        };
        if messages.is_empty() && role == "assistant" {
            messages.push(json!({"role": "user",
                "content": [{"type": "text", "text": "(This chat so far:)"}]}));
        }
        match messages.last_mut().filter(|last| last["role"] == role) {
            Some(last) => {
                if let Some(content) = last["content"].as_array_mut() {
                    content.extend(blocks);
                }
            }
            None => messages.push(json!({"role": role, "content": blocks})),
        }
    }
    let mut body = json!({
        "model": request["model"],
        "max_tokens": TOKENS,
        // The instructions repeat with every question, so later ones read them from Anthropic's cache.
        "system": [{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}],
        "messages": messages,
    });
    if !tools(request).is_empty() {
        body["tools"] = tools(request)
            .iter()
            .map(|tool| {
                let mut tool = json!({"name": tool["name"], "description": tool["description"],
                    "input_schema": tool["parameters"], "strict": tool["strict"]});
                if !takes.format || tool["strict"] != true {
                    tool.as_object_mut().map(|tool| tool.remove("strict"));
                }
                tool
            })
            .collect();
        body["tool_choice"] = if request["tool_choice"] == "none" {
            json!({"type": "none"})
        } else {
            json!({"type": "auto", "disable_parallel_tool_use": true})
        };
    }
    if takes.effort {
        body["output_config"]["effort"] = json!("low");
    }
    if let Some(format) = format.filter(|_| takes.format) {
        body["output_config"]["format"] =
            json!({"type": "json_schema", "schema": format["schema"]});
    }
    Ok(body)
}

fn block(part: &Part<'_>) -> Option<Value> {
    match part {
        // The API refuses an empty text.
        Part::Text(text) => (!text.is_empty()).then(|| json!({"type": "text", "text": text})),
        Part::Image(url) => {
            let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
            Some(json!({"type": "image",
                "source": {"type": "base64", "media_type": kind, "data": data}}))
        }
    }
}

fn read(value: &Value, one_object: bool) -> Result<Value> {
    let stopped = value["stop_reason"].as_str().unwrap_or_default();
    if stopped == "refusal" {
        return Err(failure(State::Connected, "Claude declined to answer this."));
    }
    if stopped == "schema_enforcement_failed" {
        return Err(failure(
            State::Connected,
            "Claude could not finish this answer. Try again.",
        ));
    }
    let blocks = || value["content"].as_array().into_iter().flatten();
    // With a form, the last text is the answer.
    let last = blocks().filter(|block| block["type"] == "text").count();
    let mut seen = 0;
    let mut output = Vec::new();
    for block in blocks() {
        match block["type"].as_str() {
            Some("text") => {
                seen += 1;
                let text = block["text"].as_str().unwrap_or_default();
                if one_object && seen == last {
                    output.push(words(object(text)));
                } else if !one_object && !text.trim().is_empty() {
                    output.push(words(text));
                }
            }
            // A call that was cut off has no complete input.
            Some("tool_use") if stopped == "tool_use" => output.push(call(
                block["id"].as_str().unwrap_or_default(),
                block["name"].as_str().unwrap_or_default(),
                block["input"].to_string(),
            )),
            Some("thinking" | "redacted_thinking") => {
                output.push(json!({"type": "reasoning", "claude": block}));
            }
            _ => {}
        }
    }
    let usage = &value["usage"];
    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
    let cached = count("cache_read_input_tokens");
    Ok(answer(
        output,
        stopped != "max_tokens",
        [
            // input_tokens leaves out what was read from or written to the cache.
            count("input_tokens") + count("cache_creation_input_tokens") + cached,
            cached,
            count("output_tokens"),
        ],
    ))
}
