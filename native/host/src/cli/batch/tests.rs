//! How a run keeps its conversation. Nothing starts here.
use super::*;

const THREAD: &str = "01900000-0000-7000-8000-0000000000ab";

fn line(keep: Option<&Option<String>>) -> Vec<String> {
    let limits = ["--sandbox", "read-only", "--ephemeral"].map(str::to_owned);
    exec_line(limits.into(), keep, keep.is_some())
}

#[test]
fn a_kept_run_is_saved_and_goes_on_where_it_was() {
    let once = ["--sandbox", "read-only", "--ephemeral", "-"];
    assert_eq!(line(None), once);
    let first = ["--sandbox", "read-only", "--json", "-"];
    assert_eq!(line(Some(&None)), first);
    let next = ["--sandbox", "read-only", "--json", "resume", THREAD, "-"];
    assert_eq!(line(Some(&Some(THREAD.into()))), next);
    assert!(is_thread(THREAD));
    for other in ["", "--last", "-1900000-0000-7000-8000-0000000000ab", "a b"] {
        assert!(!is_thread(other), "{other}");
    }
}

#[test]
fn the_events_of_a_run_give_its_conversation_and_last_answer() {
    let long = "x".repeat(MAX_EVENT as usize + 10);
    let output = format!(
        r#"not an event
{{"type":"thread.started","thread_id":"{THREAD}"}}
{{"type":"item.completed","item":{{"id":"item_0","type":"agent_message","text":"first"}}}}
{{"type":"item.completed","item":{{"id":"item_1","type":"mcp_tool_call","result":"{long}"}}}}
{{"type":"item.completed","item":{{"id":"item_2","type":"agent_message","text":"last"}}}}
{{"type":"item.started","item":{{"id":"item_3","type":"mcp_tool_call","server":"post","status":"in_progress"}}}}
{{"type":"item.started","item":{{"id":"item_4","type":"mcp_tool_call","server":"down","status":"in_progress"}}}}
{{"type":"item.completed","item":{{"id":"item_4","type":"mcp_tool_call","server":"down","status":"failed"}}}}
{{"type":"turn.completed"}}
"#
    );
    let thread = Mutex::new(None);
    let calls = Mutex::default();
    assert_eq!(events(output.as_bytes(), &thread, &calls).unwrap(), "last");
    assert_eq!(thread.lock().unwrap().as_deref(), Some(THREAD));
    // A call counts unless it failed, also when its result is too long to read.
    let called: Vec<_> = calls.lock().unwrap().values().cloned().collect();
    assert_eq!(called, ["post"]);
    // A run that couldn't open its conversation names none.
    let thread = Mutex::new(None);
    let answer = events(&b"Error: no rollout found\n"[..], &thread, &calls);
    assert_eq!(answer.unwrap(), "");
    assert!(thread.lock().unwrap().is_none());
}

#[test]
fn agy_events_reads_result_response_and_rejects_failure_status() {
    let long = "x".repeat(MAX_EVENT as usize + 10);
    let output = format!(
        r#"not json
{{"event":"assistant","message":{{"content":"ignored"}}}}
{{"event":"big","data":"{long}"}}
{{"event":"result","result":{{"status":"SUCCESS","response":"OK\n"}}}}
"#
    );
    assert_eq!(agy_events(output.as_bytes()).unwrap(), "OK\n");

    let failed = br#"{"event":"result","result":{"status":"ERROR","response":"nope"}}"#;
    let err = agy_events(&failed[..]).unwrap_err().to_string();
    assert!(err.contains("ERROR"), "{err}");
}
