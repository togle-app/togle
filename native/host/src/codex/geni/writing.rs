//! One long text in a thread of its own: read-only, without tools, and gone when it ends.
use super::{GeniProfile, initialize, isolated_thread, open_thread, receive, request};
use crate::codex::{Server, UnixStream, connect};
use crate::geni::writing::Writing;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};
use tungstenite::WebSocket;

#[derive(Deserialize)]
struct Answer {
    text: String,
}

impl GeniProfile {
    pub(crate) fn write(&self, writing: &Writing<'_>, model: Option<&str>) -> Result<String> {
        let server: &std::sync::Arc<std::sync::Mutex<Server>> = &self.server;
        let wire = connect(&self.socket, server)?;
        write_on(
            wire,
            &self.account,
            &crate::codex::dev_home()?,
            writing,
            model,
        )
    }
}

fn write_on(
    mut wire: WebSocket<UnixStream>,
    account: &crate::local::Account,
    scratch: &Path,
    writing: &Writing<'_>,
    model: Option<&str>,
) -> Result<String> {
    let deadline = Instant::now() + writing.time;
    let setup = deadline.min(Instant::now() + Duration::from_secs(15));
    initialize(&mut wire, account, setup)?;
    let folder = tempfile::tempdir_in(scratch)?;
    let opened = open_thread(
        &mut wire,
        setup,
        json!({
            "cwd": folder.path(), "ephemeral": true, "approvalPolicy": "never",
            "sandbox": "read-only", "environments": [], "dynamicTools": [], "isolatedDynamicTools": true,
            "baseInstructions": "You write private texts for the Togle workspace.",
            "developerInstructions": format!(
                "{} Put the whole answer into the text field.", writing.system
            ),
        }),
        model,
    )?;
    let thread = isolated_thread(&opened)?;
    let started = request(
        &mut wire,
        deadline,
        4,
        "turn/start",
        json!({
            "threadId": thread, "environments": [],
            "input": [{"type": "text", "text": writing.input, "text_elements": []}],
            "outputSchema": {
                "type": "object", "properties": {"text": {"type": "string"}},
                "required": ["text"], "additionalProperties": false,
            },
        }),
    )?;
    let turn = started["turn"]["id"]
        .as_str()
        .context("Could not start the Codex turn")?;
    let mut text = None;
    loop {
        let packet = receive(&mut wire, deadline)?;
        let params = &packet["params"];
        if params["threadId"] != thread {
            continue;
        }
        let item = &params["item"];
        if packet["method"] == "item/completed"
            && params["turnId"] == turn
            && item["type"] == "agentMessage"
            && (item["phase"].is_null() || item["phase"] == "final_answer")
        {
            text = item["text"].as_str().map(str::to_owned);
        }
        if packet["method"] == "turn/completed" && params["turn"]["id"] == turn {
            ensure!(
                params["turn"]["status"] == "completed",
                "The Codex turn did not finish"
            );
            let answer: Answer =
                serde_json::from_str(text.as_deref().context("Codex returned no answer")?)
                    .context("Codex returned an invalid answer")?;
            ensure!(
                !answer.text.trim().is_empty() && answer.text.chars().count() <= writing.most,
                "The model returned no usable answer"
            );
            return Ok(answer.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::write;
    use serde_json::Value;
    use togle_session::Provider;
    use tungstenite::protocol::Role;

    #[test]
    fn notes_come_from_an_isolated_thread_that_holds_only_the_text() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let scratch = tempfile::tempdir()?;
        let (client, peer) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_secs(12)))?;
        peer.set_read_timeout(Some(Duration::from_secs(12)))?;
        let server = std::thread::spawn(move || {
            let mut wire = WebSocket::from_raw_socket(peer, Role::Server, None);
            let read = |wire: &mut WebSocket<UnixStream>| -> Value {
                serde_json::from_str(&wire.read().unwrap().into_text().unwrap()).unwrap()
            };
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
            assert_eq!(start["params"]["ephemeral"], true);
            assert_eq!(start["params"]["sandbox"], "read-only");
            assert_eq!(start["params"]["dynamicTools"], json!([]));
            assert_eq!(start["params"]["model"], "chosen");
            let rules = start["params"]["developerInstructions"].as_str().unwrap();
            assert!(rules.starts_with("Write notes."));
            write(
                &mut wire,
                json!({"id":3,"result":{
                    "model": "chosen",
                    "thread": {"id": "fixture", "ephemeral": true},
                    "sandbox": {"type":"readOnly", "networkAccess":false},
                    "isolatedDynamicTools": true, "approvalPolicy": "never",
                }}),
            )
            .unwrap();
            let turn = read(&mut wire);
            assert_eq!(turn["params"]["input"][0]["text"], "[0:01] You: Hello");
            write(&mut wire, json!({"id":4,"result":{"turn":{"id":"mine"}}})).unwrap();
            let long = "word ".repeat(9_000);
            for (id, text) in [("mine", long.as_str()), ("other", "Someone else's")] {
                write(
                    &mut wire,
                    json!({"method":"item/completed","params":{
                        "threadId":"fixture","turnId":id,"item":{"type":"agentMessage",
                        "phase":"final_answer","text":json!({"text":text}).to_string()}
                    }}),
                )
                .unwrap();
            }
            write(
                &mut wire,
                json!({"method":"turn/completed","params":{
                    "threadId":"fixture","turn":{"id":"mine","status":"completed"}
                }}),
            )
            .unwrap();
        });
        let answer = write_on(
            WebSocket::from_raw_socket(client, Role::Client, None),
            &crate::local::Account::own(Provider::Codex, profile.path()),
            scratch.path(),
            &Writing {
                system: "Write notes.",
                input: "[0:01] You: Hello".into(),
                most: 60_000,
                time: Duration::from_secs(12),
            },
            Some("chosen"),
        );
        server.join().unwrap();
        // Ordinary answers stop at 16,000 characters. The notes of a long call need more.
        assert_eq!(answer?.chars().count(), 45_000);
        assert_eq!(std::fs::read_dir(scratch.path())?.count(), 0);
        Ok(())
    }
}
