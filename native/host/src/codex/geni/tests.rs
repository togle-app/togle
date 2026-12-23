use super::*;
use tungstenite::protocol::Role;

fn isolated() -> Value {
    json!({
        "thread": {"id": "fixture", "ephemeral": true},
        "sandbox": {"type":"readOnly", "networkAccess":false},
        "isolatedDynamicTools": true, "approvalPolicy": "never"
    })
}

#[test]
fn subscription_chat_requires_isolation_and_valid_screen() {
    let open = isolated();
    assert_eq!(isolated_thread(&open).unwrap(), "fixture");
    assert!(isolated_thread(&json!({"thread": {"id": "fixture"}})).is_err());
    assert!(
        parse_answer(
            r#"{"text":"Open the Inbox","screen":"inbox"}"#,
            AskMode::Meeting
        )
        .is_err()
    );
    assert!(
        parse_answer(
            r#"{"text":"Open the Inbox","screen":"inbox"}"#,
            AskMode::Desktop
        )
        .is_ok()
    );
    assert!(
        parse_answer(
            r#"{"text":"Approve a command","screen":"terminal_input"}"#,
            AskMode::Desktop
        )
        .is_err()
    );
}

#[test]
fn private_questions_require_a_fresh_read_only_thread() {
    for (path, value) in [
        ("/isolatedDynamicTools", json!(false)),
        ("/approvalPolicy", json!("on-request")),
        ("/thread/ephemeral", json!(false)),
        ("/sandbox/type", json!("workspaceWrite")),
        ("/sandbox/networkAccess", json!(true)),
    ] {
        let mut result = isolated();
        *result.pointer_mut(path).unwrap() = value;
        assert!(isolated_thread(&result).is_err(), "{path}");
    }
}

fn read(wire: &mut WebSocket<UnixStream>) -> Value {
    serde_json::from_str(&wire.read().unwrap().into_text().unwrap()).unwrap()
}

fn answer_on_fixture(mode: AskMode) -> Result<GeniResponse> {
    let profile = tempfile::tempdir()?;
    let scratch = tempfile::tempdir()?;
    let (client, peer) = UnixStream::pair()?;
    client.set_read_timeout(Some(Duration::from_secs(12)))?;
    peer.set_read_timeout(Some(Duration::from_secs(12)))?;
    let server = std::thread::spawn(move || {
        let mut wire = WebSocket::from_raw_socket(peer, Role::Server, None);
        assert_eq!(read(&mut wire)["method"], "initialize");
        write(&mut wire, json!({"id":1,"result":{}})).unwrap();
        assert_eq!(read(&mut wire)["method"], "initialized");
        assert_eq!(read(&mut wire)["method"], "account/read");
        write(
            &mut wire,
            json!({"id":2,"result":{
                "account":{"type":"chatgpt"},"requiresOpenaiAuth":true,
                "userId":"test-user","workspaceRouting":{"chatgptAccountId":"test-workspace"},
            }}),
        )
        .unwrap();
        let start = read(&mut wire);
        assert_eq!(start["method"], "thread/start");
        let params = &start["params"];
        assert_eq!(params["ephemeral"], true);
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["approvalPolicy"], "never");
        assert_eq!(params["isolatedDynamicTools"], true);
        assert_eq!(params["dynamicTools"], json!([]));
        assert_eq!(params["environments"], json!([]));
        let instructions = params["developerInstructions"].as_str().unwrap();
        assert!(instructions.contains("screen field must be null"));
        if !matches!(mode, AskMode::Inbox { .. }) {
            assert!(instructions.contains("\"Nora\""));
        }
        assert!(!instructions.contains("togle_ui"));
        write(&mut wire, json!({"id":3,"result":isolated()})).unwrap();
        let prompt = read(&mut wire);
        assert_eq!(prompt["method"], "turn/start");
        assert_eq!(
            prompt["params"]["outputSchema"]["properties"]["screen"]["type"],
            "null"
        );
        assert_eq!(prompt["params"]["input"].as_array().unwrap().len(), 1);
        let messages: Value =
            serde_json::from_str(prompt["params"]["input"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(messages, json!([{"user":true,"text":"What is next?"}]));
        write(
            &mut wire,
            json!({"id":4,"result":{"turn":{"id":"expected"}}}),
        )
        .unwrap();
        for (id, text) in [
            ("expected", "Here is a private reply."),
            ("other", "Wrong conversation"),
        ] {
            write(&mut wire, json!({"method":"item/completed","params":{
                "threadId":"fixture","turnId":id,"item":{"type":"agentMessage","phase":"final_answer",
                "text":json!({"text":text,"screen":null}).to_string()}
            }})).unwrap();
        }
        write(
            &mut wire,
            json!({"method":"turn/completed","params":{
                "threadId":"fixture","turn":{"id":"expected","status":"completed"}
            }}),
        )
        .unwrap();
    });
    let result = ask_on(
        WebSocket::from_raw_socket(client, Role::Client, None),
        &crate::local::Account::own(Provider::Codex, profile.path()),
        scratch.path(),
        vec![GeniChatMessage {
            user: true,
            text: "What is next?".into(),
        }],
        mode,
        None,
        "Nora",
    );
    server.join().unwrap();
    assert_eq!(std::fs::read_dir(scratch.path())?.count(), 0);
    result
}

#[test]
fn meeting_codex_uses_an_isolated_thread_without_navigation() -> Result<()> {
    assert_eq!(
        answer_on_fixture(AskMode::Meeting)?.text,
        "Here is a private reply."
    );
    Ok(())
}

#[cfg(feature = "reach-setup")]
#[test]
fn phone_codex_uses_only_the_approved_message_and_cannot_navigate() -> Result<()> {
    assert_eq!(
        answer_on_fixture(AskMode::Phone)?.text,
        "Here is a private reply."
    );
    assert!(parse_answer(r#"{"text":"Open","screen":"agents"}"#, AskMode::Phone).is_err());
    Ok(())
}
