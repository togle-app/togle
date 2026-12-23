//! A pretend server answers on this computer. No test reaches a real service.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
};
use togle_session::SecretText;

pub(crate) struct Seen {
    pub line: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Gives each request the next answer and keeps what was asked.
pub(crate) fn server(answers: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for (status, answer) in answers {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut lines = Vec::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                lines.push(line.trim().to_owned());
            }
            let headers: Vec<(String, String)> = lines[1..]
                .iter()
                .filter_map(|line| line.split_once(':'))
                .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
                .collect();
            let size = headers
                .iter()
                .find(|(name, _)| name == "content-length")
                .map_or(0, |(_, value)| value.parse().unwrap());
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            kept.lock().unwrap().push(Seen {
                line: lines[0].clone(),
                headers,
                body: serde_json::from_slice(&body).unwrap_or_default(),
            });
            write!(
                stream,
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        }
    });
    (address, seen)
}

pub(super) fn to(service: Service, address: &str, model: &str) -> Credential {
    Credential {
        service,
        address: address.into(),
        model: model.into(),
        key: SecretText("fixture-key-0000000000".into()),
        context: "fixture".into(),
    }
}

fn question() -> Value {
    json!({
        "model": "fixture",
        "store": false,
        "max_output_tokens": 800,
        "instructions": "Be brief.",
        "input": [
            {"role": "assistant", "content": "Hello."},
            {"role": "user", "content": "Open my tasks."},
        ],
        "tools": [{"type": "function", "name": "togle_ui", "description": "Open a screen.",
            "strict": true, "parameters": {"type": "object"}}],
    })
}

fn planned() -> Value {
    json!({
        "model": "fixture", "instructions": "Plan.", "input": "Release",
        "text": {"format": {"type": "json_schema", "name": "goal_plan", "strict": true,
            "schema": {"type": "object", "required": ["summary"]}}},
    })
}

pub(super) const TIME: Duration = Duration::from_secs(10);

fn chat(text: &str) -> (u16, String) {
    let answer = json!({"choices": [{"message": {"role": "assistant", "content": text},
        "finish_reason": "stop"}], "usage": {"prompt_tokens": 40, "completion_tokens": 6,
        "prompt_tokens_details": {"cached_tokens": 30}}});
    (200, answer.to_string())
}

fn said_by(value: &Value) -> &str {
    value["output"][0]["content"][0]["text"].as_str().unwrap()
}

#[test]
fn another_service_gets_the_same_question_as_chat_completions() -> Result<()> {
    let call = json!({"choices": [{"message": {"content": null, "tool_calls": [
        {"id": "", "function": {"name": "togle_ui", "arguments": {"screen": "tasks"}}}]},
        "finish_reason": "tool_calls"}]});
    let (address, seen) = server(vec![
        (200, call.to_string()),
        chat("<think>hm</think>\nDone."),
    ]);
    let to = to(Service::Grok, &address, "grok-first");
    let answer = send(&to, &question(), TIME)?;
    assert_eq!(answer["output"][0]["type"], "function_call");
    assert_eq!(answer["output"][0]["name"], "togle_ui");
    assert_eq!(answer["output"][0]["arguments"], r#"{"screen":"tasks"}"#);
    let answer = send(&to, &question(), TIME)?;
    assert_eq!(said_by(&answer), "Done.");
    assert_eq!(answer["usage"]["input_tokens"], 40);
    assert_eq!(answer["usage"]["input_tokens_details"]["cached_tokens"], 30);

    let seen = seen.lock().unwrap();
    assert!(seen[0].line.starts_with("POST /v1/chat/completions "));
    assert_eq!(
        seen[0].header("authorization"),
        Some("Bearer fixture-key-0000000000")
    );
    assert_eq!(seen[0].header("http-referer"), None);
    let body = &seen[0].body;
    assert_eq!(
        body["messages"][0],
        json!({"role": "system", "content": "Be brief."})
    );
    assert_eq!(
        body["messages"][1],
        json!({"role": "assistant", "content": "Hello."})
    );
    assert_eq!(
        body["messages"][2],
        json!({"role": "user", "content": "Open my tasks."})
    );
    assert_eq!(body["tools"][0]["function"]["name"], "togle_ui");
    assert_eq!(body["tool_choice"], "auto");
    assert!(body.get("max_output_tokens").is_none() && body.get("store").is_none());
    Ok(())
}

#[test]
fn a_server_without_tools_or_forms_is_asked_once_more_and_remembered() -> Result<()> {
    let no_tools = r#"{"error":{"message":"fixture does not support tools"}}"#;
    let no_form = r#"{"error":"response_format json_schema is unavailable"}"#;
    let (address, seen) = server(vec![
        (400, no_tools.into()),
        chat("Open Tasks."),
        chat("Still here."),
        (422, no_form.into()),
        chat("Here it is:\n```json\n{\"summary\":\"One\"}\n```"),
    ]);
    let to = to(Service::Other, &address, "local-first");
    assert_eq!(said_by(&send(&to, &question(), TIME)?), "Open Tasks.");
    assert_eq!(said_by(&send(&to, &question(), TIME)?), "Still here.");
    // A change that needs an operation is never answered with words alone.
    let mut change = question();
    change["tool_choice"] = json!("required");
    assert_eq!(send(&to, &change, TIME).unwrap_err().to_string(), CHAT_ONLY);
    let plan = send(&to, &planned(), TIME)?;
    assert_eq!(said_by(&plan), r#"{"summary":"One"}"#);

    let seen = seen.lock().unwrap();
    let has = |index: usize, key: &str| seen[index].body.get(key).is_some();
    assert!(has(0, "tools") && !has(1, "tools") && !has(2, "tools"));
    assert!(has(3, "response_format") && !has(4, "response_format"));
    let system = seen[4].body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("Plan.") && system.contains(r#""required":["summary"]"#));
    Ok(())
}

#[test]
fn a_model_on_this_computer_needs_no_key_and_says_when_it_is_off() -> Result<()> {
    let (address, seen) = server(vec![chat("Hi.")]);
    let mut to = to(Service::Other, &address, "qwen");
    to.key = SecretText(String::new());
    send(&to, &planned(), TIME)?;
    assert_eq!(seen.lock().unwrap()[0].header("authorization"), None);
    // The pretend server has stopped.
    let error = send(&to, &planned(), TIME).unwrap_err();
    assert_eq!(
        error.downcast_ref::<Failure>().unwrap().state,
        State::Offline
    );
    assert!(error.to_string().contains("on this computer"), "{error}");
    Ok(())
}

fn claude(answer: Value) -> (u16, String) {
    (200, answer.to_string())
}

#[test]
fn claude_is_asked_with_what_its_model_takes() -> Result<()> {
    let model = json!({"id": "claude-fixture-1", "capabilities": {
        "effort": {"supported": true, "low": {"supported": true}},
        "structured_outputs": {"supported": true}}});
    let (address, seen) = server(vec![
        (200, model.to_string()),
        claude(json!({"stop_reason": "tool_use", "content": [
            {"type": "thinking", "thinking": "", "signature": "opaque"},
            {"type": "text", "text": "Opening your tasks."},
            {"type": "tool_use", "id": "t1", "name": "togle_ui", "input": {"screen": "tasks"}}],
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 90,
                "cache_creation_input_tokens": 5, "output_tokens": 7}})),
        claude(json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "Open."}]})),
        claude(json!({"stop_reason": "schema_enforcement_failed", "content": []})),
        claude(json!({"stop_reason": "end_turn", "content": [
            {"type": "text", "text": "Thinking aloud."},
            {"type": "text", "text": "{\"summary\":\"Two\"}"}]})),
    ]);
    let to = to(Service::Claude, &address, "claude-fixture-1");
    let first = send(&to, &question(), TIME)?;
    assert_eq!(first["usage"]["input_tokens"], 105);
    assert_eq!(first["usage"]["input_tokens_details"]["cached_tokens"], 90);
    // The next round repeats the answer and adds what the tool said.
    let mut next = question();
    let input = next["input"].as_array_mut().unwrap();
    input.extend(first["output"].as_array().unwrap().iter().cloned());
    input.push(json!({"type": "function_call_output", "call_id": "t1", "output": "Opened"}));
    assert_eq!(said_by(&send(&to, &next, TIME)?), "Open.");
    let plan = send(&to, &planned(), TIME)?;
    assert_eq!(said_by(&plan), r#"{"summary":"Two"}"#);
    assert_eq!(plan["output"].as_array().unwrap().len(), 1);

    let seen = seen.lock().unwrap();
    assert!(seen[0].line.starts_with("GET /v1/models/claude-fixture-1 "));
    assert!(seen[1].line.starts_with("POST /v1/messages "));
    assert_eq!(seen[1].header("x-api-key"), Some("fixture-key-0000000000"));
    assert_eq!(seen[1].header("anthropic-version"), Some(claude::VERSION));
    assert_eq!(seen[1].header("authorization"), None);
    let body = &seen[1].body;
    // The person opens the conversation, although the chat began with Geni.
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][1]["role"], "assistant");
    assert_eq!(body["messages"][2]["content"][0]["text"], "Open my tasks.");
    assert_eq!(body["tools"][0]["strict"], true);
    assert_eq!(body["tool_choice"]["type"], "auto");
    assert_eq!(body["output_config"], json!({"effort": "low"}));
    for refused in ["temperature", "top_p", "thinking", "stream"] {
        assert!(body.get(refused).is_none(), "{refused}");
    }
    let messages = seen[2].body["messages"].as_array().unwrap();
    let answered = &messages[messages.len() - 2];
    assert_eq!(answered["role"], "assistant");
    assert_eq!(answered["content"][0]["signature"], "opaque");
    assert_eq!(answered["content"][2]["type"], "tool_use");
    let result = &messages[messages.len() - 1]["content"][0];
    assert_eq!(result["tool_use_id"], "t1");
    let form = &seen[3].body["output_config"]["format"];
    assert_eq!(form["type"], "json_schema");
    assert_eq!(seen[3].body["system"][0]["text"], "Plan.");
    Ok(())
}

#[test]
fn an_older_claude_model_gets_the_form_in_words() -> Result<()> {
    let body = claude::body(&planned(), claude::Takes::default())?;
    assert!(body.get("output_config").is_none());
    let system = body["system"][0]["text"].as_str().unwrap();
    assert!(system.contains("JSON schema"));
    let image = json!({"model": "fixture", "input": [{"role": "user", "content": [
        {"type": "input_text", "text": "What is this?"},
        {"type": "input_image", "image_url": "data:image/png;base64,AAAA"}]}]});
    let body = claude::body(&image, claude::Takes::default())?;
    assert_eq!(
        body["messages"][0]["content"][1]["source"],
        json!({"type": "base64", "media_type": "image/png", "data": "AAAA"})
    );
    Ok(())
}

#[test]
fn failures_say_what_to_do_and_never_repeat_the_key() {
    let refused = json!({"error": {"message": "Incorrect key sk-fixture0123456789abcdef"}});
    let cases = [
        (Service::Kimi, 401, State::KeyRefused, "API key (401)"),
        (
            Service::Claude,
            403,
            State::KeyRefused,
            "Anthropic turned down",
        ),
        (Service::OpenAi, 401, State::KeyRefused, "OpenAI API key"),
        (Service::Gemini, 402, State::Limited, "more credit"),
        (Service::OpenAi, 429, State::Limited, "usage limit"),
        (Service::Gemini, 429, State::Limited, "at its limit"),
        (Service::Grok, 502, State::Connected, "had a problem"),
        (
            Service::Other,
            409,
            State::Connected,
            "turned the request down (409).",
        ),
    ];
    for (service, status, state, words) in cases {
        let to = to(service, "http://127.0.0.1:9/v1", "fixture");
        let error = to.refused(status, refused.to_string().as_bytes());
        let error = error.downcast_ref::<Failure>().unwrap();
        assert_eq!(error.state, state, "{status}");
        let text = error.to_string();
        assert!(text.contains(words), "{text}");
        assert!(!text.contains("sk-fixture"), "{text}");
    }
    let page = b"<html><h1>Bad   gateway</h1><p>Try later</p></html>";
    assert_eq!(said(page).as_deref(), Some("Bad gateway Try later"));
}

#[test]
fn the_first_model_is_a_quick_one_that_can_chat() -> Result<()> {
    let list = json!({"data": [
        {"id": "models/gemini-3-pro"}, {"id": "models/gemini-embedding-001"},
        {"id": "models/imagen-4"}, {"id": "models/gemini-3-flash-lite"},
        {"id": "models/gemini-3-flash", "name": "Gemini 3 Flash"}, {"id": "veo-3"},
    ]});
    let (address, seen) = server(vec![(200, list.to_string()), (200, "{\"data\":[]}".into())]);
    let rows = models(&to(Service::Gemini, &address, ""))?;
    assert_eq!(rows.len(), 3, "{rows:?}");
    let first = pick(&rows).unwrap();
    assert_eq!(first.id, "models/gemini-3-flash");
    assert_eq!(first.label, "Gemini 3 Flash");
    assert!(pick(&models(&to(Service::Claude, &address, ""))?).is_none());
    let seen = seen.lock().unwrap();
    assert!(seen[0].line.starts_with("GET /v1/models "));
    assert!(seen[1].line.starts_with("GET /v1/models?limit=100 "));
    Ok(())
}
