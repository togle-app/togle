//! Chat Completions, for Gemini, Grok, Kimi, compatible services and models on this computer.
use super::{
    CHAT_ONLY, Credential, Part, Step, answer, call, failure, format, in_words, object, parse,
    steps,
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

/// What a server and model turned down before. They are asked without it from then on.
#[derive(Clone, Copy, Default, PartialEq)]
struct Without {
    tools: bool,
    format: bool,
    /// The token count of an answer that arrives word by word.
    count: bool,
}

static LEARNED: LazyLock<Mutex<BTreeMap<String, Without>>> = LazyLock::new(Mutex::default);

pub(super) fn send(to: &Credential, request: &Value, time: Duration) -> Result<Value> {
    ask(to, request, time, None)
}

/// The same with words that arrive as they are written.
pub(super) fn stream(
    to: &Credential,
    request: &Value,
    time: Duration,
    words: &mut Words<'_>,
) -> Result<Value> {
    ask(to, request, time, Some(words))
}

fn ask(
    to: &Credential,
    request: &Value,
    time: Duration,
    mut words: Option<&mut Words<'_>>,
) -> Result<Value> {
    let place = format!("{} {}", to.address, to.model);
    loop {
        let without = LEARNED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&place)
            .copied()
            .unwrap_or_default();
        if without.tools && request["tool_choice"] == "required" {
            return Err(failure(State::Connected, CHAT_ONLY));
        }
        let mut body = body(request, without)?;
        if words.is_some() {
            body["stream"] = json!(true);
            if !without.count {
                body["stream_options"] = json!({"include_usage": true});
            }
        }
        let (status, reply) = to.open("/chat/completions", &body, time)?;
        let one_object = format(request).is_some();
        if status == 200
            && let Some(words) = words.as_deref_mut()
        {
            let mut parts = Parts::default();
            let whole = follow(to, reply, &mut parts, words)?;
            return read(&whole.unwrap_or_else(|| parts.whole()), one_object);
        }
        let (status, text) = to.read(reply)?;
        if status == 200 {
            return read(&parse(&text)?, one_object);
        }
        let Some(next) = learn(&body, without, status, &text) else {
            return Err(to.refused(status, &text));
        };
        LEARNED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(place.clone(), next);
    }
}

/// Whether the server refused a part of the request that the question can do without.
fn learn(body: &Value, without: Without, status: u16, text: &[u8]) -> Option<Without> {
    if !matches!(status, 400 | 404 | 422) {
        return None;
    }
    let text = String::from_utf8_lossy(text).to_lowercase();
    let names = |list: &[&str]| list.iter().any(|word| text.contains(word));
    if names(&[
        "context",
        "too long",
        "too many tokens",
        "reduce the length",
    ]) {
        return None;
    }
    if body.get("response_format").is_some()
        && names(&[
            "response_format",
            "json_schema",
            "json schema",
            "structured",
        ])
    {
        return Some(Without {
            format: true,
            ..without
        });
    }
    if body.get("stream_options").is_some()
        && names(&["stream_options", "include_usage", "stream options"])
    {
        return Some(Without {
            count: true,
            ..without
        });
    }
    (body.get("tools").is_some() && names(&["tool", "function"])).then_some(Without {
        tools: true,
        ..without
    })
}

fn body(request: &Value, without: Without) -> Result<Value> {
    let mut system = request["instructions"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let format = format(request);
    if let Some(format) = format {
        system += &in_words(format);
    }
    let mut messages = vec![json!({"role": "system", "content": system})];
    for step in steps(request)? {
        match step {
            Step::Words { person, parts } => {
                let role = if person { "user" } else { "assistant" };
                messages.push(json!({"role": role, "content": content(&parts)}));
            }
            Step::Thought(_) => {}
            Step::Call { id, name, input } => {
                let call = json!({"id": id, "type": "function",
                    "function": {"name": name, "arguments": input}});
                // The words and calls of one answer belong in one message.
                match messages
                    .last_mut()
                    .filter(|last| last["role"] == "assistant")
                {
                    Some(last) => match last["tool_calls"].as_array_mut() {
                        Some(calls) => calls.push(call),
                        None => last["tool_calls"] = json!([call]),
                    },
                    None => messages
                        .push(json!({"role": "assistant", "content": null, "tool_calls": [call]})),
                }
            }
            Step::Done { id, output } => {
                messages.push(json!({"role": "tool", "tool_call_id": id, "content": output}));
            }
        }
    }
    let mut body = json!({"model": request["model"], "stream": false, "messages": messages});
    if !tools(request).is_empty() && !without.tools {
        body["tools"] = tools(request)
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {"name": tool["name"],
                    "description": tool["description"], "parameters": tool["parameters"]}})
            })
            .collect();
        let last = request["tool_choice"] == "none";
        body["tool_choice"] = json!(if last { "none" } else { "auto" });
    }
    if let Some(format) = format.filter(|_| !without.format) {
        body["response_format"] = json!({"type": "json_schema", "json_schema": {
            "name": format["name"], "strict": true, "schema": format["schema"]}});
    }
    Ok(body)
}

fn content(parts: &[Part<'_>]) -> Value {
    if let [Part::Text(text)] = parts {
        return json!(text);
    }
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({"type": "text", "text": text}),
            Part::Image(url) => json!({"type": "image_url", "image_url": {"url": url}}),
        })
        .collect()
}

/// A reasoning model on a server that doesn't set its thoughts apart writes them first.
fn without_thoughts(text: &str) -> &str {
    match text.trim_start().strip_prefix("<think>") {
        Some(rest) => rest
            .split_once("</think>")
            .map_or("", |(_, answer)| answer.trim_start()),
        None => text,
    }
}

/// An answer that arrives in parts.
#[derive(Default)]
struct Parts {
    text: String,
    calls: Vec<Call>,
    end: Option<String>,
    usage: Value,
}

struct Call {
    index: u64,
    id: String,
    name: String,
    input: String,
}

impl Parts {
    fn call(&mut self, item: &Value) {
        let index = item["index"].as_u64().unwrap_or_default();
        let id = item["id"].as_str().unwrap_or_default();
        // Some servers count every call as the first one. A new id starts the next.
        let open = self.calls.iter().rposition(|call| {
            call.index == index && (id.is_empty() || call.id.is_empty() || call.id == id)
        });
        let open = open.unwrap_or_else(|| {
            self.calls.push(Call {
                index,
                id: String::new(),
                name: String::new(),
                input: String::new(),
            });
            self.calls.len() - 1
        });
        let call = &mut self.calls[open];
        if call.id.is_empty() {
            call.id = id.into();
        }
        if call.name.is_empty() {
            call.name = item["function"]["name"].as_str().unwrap_or_default().into();
        }
        match &item["function"]["arguments"] {
            Value::Null => {}
            Value::String(text) => call.input += text,
            other => call.input += &other.to_string(),
        }
    }

    /// The same object as from an answer in one piece.
    fn whole(self) -> Value {
        let calls: Vec<_> = self
            .calls
            .into_iter()
            .map(|call| {
                json!({"id": call.id, "function": {"name": call.name, "arguments": call.input}})
            })
            .collect();
        json!({"choices": [{"message": {"content": self.text, "tool_calls": calls},
            "finish_reason": self.end}], "usage": self.usage})
    }
}

impl Events for Parts {
    fn take(&mut self, _: &Credential, event: &Value) -> Result<bool> {
        if event["error"].is_object() {
            return Err(failure(
                State::Connected,
                "The AI service had a problem. Try again.",
            ));
        }
        if event["usage"].is_object() {
            self.usage = event["usage"].clone();
        }
        let choice = &event["choices"][0];
        let delta = &choice["delta"];
        self.text += delta["content"].as_str().unwrap_or_default();
        for part in delta["content"].as_array().into_iter().flatten() {
            self.text += part["text"].as_str().unwrap_or_default();
        }
        for item in delta["tool_calls"].as_array().into_iter().flatten() {
            self.call(item);
        }
        if let Some(end) = choice["finish_reason"].as_str() {
            self.end = Some(end.into());
        }
        // The token count can follow the last words.
        Ok(false)
    }

    fn words(&self) -> &str {
        // The mark in front of the thoughts can arrive in pieces.
        if "<think>".starts_with(self.text.trim_start()) {
            return "";
        }
        without_thoughts(&self.text)
    }

    fn complete(&self) -> bool {
        self.end.is_some()
    }
}

fn read(value: &Value, one_object: bool) -> Result<Value> {
    let choice = &value["choices"][0];
    let message = &choice["message"];
    if value["error"].is_object() || !message.is_object() {
        // Some services answer 200 with an error inside.
        return Err(failure(
            State::Connected,
            "The AI service had a problem. Try again.",
        ));
    }
    let mut text = message["content"].as_str().unwrap_or_default().to_owned();
    for part in message["content"].as_array().into_iter().flatten() {
        text += part["text"].as_str().unwrap_or_default();
    }
    let text = without_thoughts(&text);
    let text = if one_object { object(text) } else { text };
    let mut output = Vec::new();
    if !text.trim().is_empty() {
        output.push(words(text));
    }
    let calls = message["tool_calls"].as_array().into_iter().flatten();
    for (index, item) in calls.enumerate() {
        let Some(name) = item["function"]["name"].as_str() else {
            continue;
        };
        // A few servers send the input as an object, or no id.
        let input = match &item["function"]["arguments"] {
            Value::String(text) if text.is_empty() => "{}".into(),
            Value::String(text) => text.clone(),
            Value::Null => "{}".into(),
            other => other.to_string(),
        };
        let own = format!("call_{index}");
        let id = item["id"].as_str().filter(|id| !id.is_empty());
        output.push(call(id.unwrap_or(&own), name, input));
    }
    let usage = &value["usage"];
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    Ok(answer(
        output,
        choice["finish_reason"] != "length",
        [
            count(&usage["prompt_tokens"]),
            count(&usage["prompt_tokens_details"]["cached_tokens"]),
            count(&usage["completion_tokens"]),
        ],
    ))
}
