//! Rounds of a question that can use operations. Every service gets the same request, and the words of the answer
//! arrive as they are written.
use super::{Credential, wire};
use crate::geni::work::{ROUNDS, Tokens, Turn};
use anyhow::Result;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Reasoning counts too.
const MOST_TOKENS: u32 = 4_000;
/// One round can think before it writes.
const ROUND: Duration = Duration::from_secs(90);

struct Call {
    id: String,
    name: String,
    input: Value,
}

pub(in crate::geni) fn answer(credential: &Credential, turn: &mut Turn<'_>) -> Result<String> {
    let mut input: Vec<Value> = turn
        .messages
        .iter()
        .map(|message| {
            json!({"role": if message.user { "user" } else { "assistant" }, "content": message.text})
        })
        .collect();
    let mut round = 0;
    loop {
        turn.check()?;
        let request = request(&credential.model, turn, &input, round);
        let left = turn.deadline.saturating_duration_since(Instant::now());
        let time = left.min(ROUND.max(credential.patience()));
        let mut shown = 0;
        let mut value = wire::stream(credential, &request, time, &mut |text| {
            turn.check()?;
            if text.len() != shown {
                shown = text.len();
                turn.write(text);
            }
            Ok(())
        })?;
        turn.spent(tokens(&value["usage"]));
        let output = match value["output"].take() {
            Value::Array(output) => output,
            _ => Vec::new(),
        };
        let calls: Vec<_> = output.iter().filter_map(call).collect();
        if calls.is_empty() || round >= ROUNDS {
            return Ok(words(&output));
        }
        // The next round needs everything that the model returned.
        input.extend(output.into_iter().filter(usable));
        for call in calls {
            turn.check()?;
            let output = turn.call(&call.name, &call.input);
            input.push(json!({"type":"function_call_output","call_id":call.id,"output":output}));
        }
        round += 1;
    }
}

fn request(model: &str, turn: &Turn<'_>, input: &[Value], round: usize) -> Value {
    let mut request = json!({
        "model": model,
        "store": false,
        "max_output_tokens": MOST_TOKENS,
        "instructions": turn.instructions,
        "input": input,
    });
    if turn.opening.tools.is_empty() {
        return request;
    }
    // The last round has to end in words. A person who asked for a change
    // gets a review, not an explanation of how to do it.
    let choice = if round >= ROUNDS {
        "none"
    } else if round == 0 && turn.opening.change {
        "required"
    } else {
        "auto"
    };
    request["tools"] = turn
        .opening
        .tools
        .iter()
        .map(|tool| {
            json!({"type":"function","name":tool.name,"description":tool.description,
                "parameters":tool.input,"strict":false})
        })
        .collect();
    request["tool_choice"] = json!(choice);
    request["parallel_tool_calls"] = json!(false);
    request["include"] = json!(["reasoning.encrypted_content"]);
    request
}

fn tokens(usage: &Value) -> Tokens {
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    Tokens {
        input: count(&usage["input_tokens"]),
        output: count(&usage["output_tokens"]),
        cached: count(&usage["input_tokens_details"]["cached_tokens"]),
    }
}

/// The service keeps nothing, so notes that only it could read help nobody.
fn usable(item: &Value) -> bool {
    item["type"] != "reasoning"
        || item["encrypted_content"].is_string()
        || item.get("claude").is_some()
}

fn call(item: &Value) -> Option<Call> {
    if item["type"] != "function_call" {
        return None;
    }
    let input = item["arguments"].as_str().unwrap_or_default();
    Some(Call {
        id: item["call_id"].as_str()?.into(),
        name: item["name"].as_str()?.into(),
        input: serde_json::from_str(input).unwrap_or(Value::Null),
    })
}

fn words(output: &[Value]) -> String {
    let parts: Vec<_> = output
        .iter()
        .filter(|item| item["type"] == "message")
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter_map(|part| part["text"].as_str().or_else(|| part["refusal"].as_str()))
        .collect();
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geni::work::{
        Live,
        tests::{Fixture, ask},
    };
    use std::sync::Arc;
    use togle_session::{GeniResponse, SecretText, geni_connections::Service};

    fn event(value: Value) -> String {
        format!("event: x\ndata: {value}\n\n")
    }

    fn completed() -> String {
        event(
            json!({"type":"response.completed","response":{"status":"completed","usage":{
            "input_tokens":120,"output_tokens":9,"input_tokens_details":{"cached_tokens":80}}}}),
        )
    }

    fn call(arguments: &str) -> (u16, String) {
        let rows = [
            event(json!({"type":"response.output_item.done","item":{
                "type":"reasoning","id":"r1","encrypted_content":"opaque"}})),
            event(json!({"type":"response.output_item.done","item":{
                "type":"reasoning","id":"r2"}})),
            event(json!({"type":"response.output_item.done","item":{
                "type":"function_call","call_id":"c1","name":"session_read","arguments":arguments}})),
            completed(),
        ];
        (200, rows.concat())
    }

    fn words(text: &str) -> (u16, String) {
        let (first, rest) = text.split_at(text.len() / 2);
        let rows = [
            event(json!({"type":"response.output_text.delta","delta":first})),
            event(json!({"type":"response.output_text.delta","delta":rest})),
            event(json!({"type":"response.output_item.done","item":{
                "type":"message","content":[{"type":"output_text","text":text}]}})),
            completed(),
        ];
        (200, rows.concat())
    }

    fn run(
        desk: Fixture,
        service: Service,
        replies: Vec<(u16, String)>,
    ) -> (Result<GeniResponse>, Vec<Value>) {
        let (address, seen) = wire::tests::server(replies);
        let credential = Credential {
            service,
            address,
            model: "fixture-work".into(),
            key: SecretText("fixture-key-0000000000".into()),
            context: "test-work".into(),
        };
        let live = Arc::new(Live::default());
        let result = ask(desk, live, move |turn| answer(&credential, turn));
        let seen = seen.lock().unwrap();
        (result, seen.iter().map(|seen| seen.body.clone()).collect())
    }

    #[test]
    fn a_model_reads_through_the_desk_and_then_answers() {
        let desk = Fixture::default();
        let (calls, spent) = (desk.calls.clone(), desk.spent.clone());
        let (answer, requests) = run(
            desk,
            Service::OpenAi,
            vec![
                call(r#"{"session":"S1"}"#),
                words("The filter works. Nothing waits for you."),
            ],
        );
        assert_eq!(
            answer.unwrap().text,
            "The filter works. Nothing waits for you."
        );
        assert_eq!(calls.lock().unwrap()[0].1, json!({"session":"S1"}));
        assert_eq!(
            *spent.lock().unwrap(),
            Tokens {
                input: 120,
                output: 9,
                cached: 80
            }
        );
        let first = &requests[0];
        assert_eq!(first["store"], false);
        assert_eq!(first["stream"], true);
        assert_eq!(first["tool_choice"], "auto");
        assert_eq!(first["parallel_tool_calls"], false);
        assert_eq!(first["tools"][0]["name"], "session_read");
        assert_eq!(first["tools"][0]["strict"], false);
        let input = requests[1]["input"].as_array().unwrap();
        // Notes that the service did not hand over are left out.
        let last = &input[input.len() - 3..];
        assert_eq!(last[0]["encrypted_content"], "opaque");
        assert_eq!(last[1]["type"], "function_call");
        assert_eq!(last[2]["type"], "function_call_output");
        assert_eq!(last[2]["call_id"], "c1");
        assert!(last[2]["output"].as_str().unwrap().contains("filter works"));
    }

    #[test]
    fn rounds_end_and_a_change_starts_with_an_operation() {
        let desk = Fixture {
            change: true,
            ..Fixture::default()
        };
        let mut replies = vec![call(r#"{"session":"S1"}"#); ROUNDS];
        replies.push(words("Review the message."));
        let (answer, requests) = run(desk, Service::OpenAi, replies);
        assert_eq!(answer.unwrap().text, "Review the message.");
        let choices: Vec<_> = requests
            .iter()
            .map(|request| request["tool_choice"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            choices,
            ["required", "auto", "auto", "auto", "auto", "none"]
        );
    }

    #[test]
    fn a_model_of_another_service_reads_through_the_desk_too() {
        let part = |delta: Value, end: Value| {
            event(json!({"choices":[{"index":0,"delta":delta,"finish_reason":end}]}))
        };
        let read = json!({"tool_calls":[{"index":0,"id":"c1","function":{
            "name":"session_read","arguments":"{\"session\":\"S1\"}"}}]});
        let desk = Fixture::default();
        let calls = desk.calls.clone();
        let (answer, requests) = run(
            desk,
            Service::Other,
            vec![
                (200, part(read, json!("tool_calls"))),
                (200, part(json!({"content":"It works."}), json!("stop"))),
            ],
        );
        assert_eq!(answer.unwrap().text, "It works.");
        assert_eq!(calls.lock().unwrap()[0].1, json!({"session":"S1"}));
        let messages = requests[1]["messages"].as_array().unwrap();
        assert_eq!(messages[messages.len() - 1]["tool_call_id"], "c1");
    }

    #[test]
    fn failures_are_named_without_the_key() {
        for (status, body, words) in [
            (401, String::new(), "API key"),
            (429, String::new(), "usage limit"),
            (500, String::new(), "had a problem"),
            (200, String::new(), "Could not reach"),
            (
                200,
                event(json!({"type":"response.failed","response":{"error":{
                    "code":"rate_limit_exceeded"}}})),
                "usage limit",
            ),
        ] {
            let (answer, _) = run(Fixture::default(), Service::OpenAi, vec![(status, body)]);
            let error = answer.unwrap_err().to_string();
            assert!(error.contains(words), "{error}");
            assert!(!error.contains("fixture-key"));
        }
    }
}
