//! Codex as the model of a question that can use operations. The thread has no
//! folder access, no network and no tools besides those of the host's desk.
use super::{
    GeniProfile, UnixStream, connect, initialize, isolated_thread, open_thread, poll, write,
};
use crate::geni::work::{NO_ANSWER, Tokens, Turn};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tungstenite::WebSocket;

const TURN: u64 = 4;
const STOP: u64 = 5;

impl GeniProfile {
    pub(crate) fn work(self, turn: &mut Turn<'_>, model: Option<&str>) -> Result<String> {
        let wire = connect(&self.socket, &self.server)?;
        let scratch = crate::codex::dev_home()?;
        work_on(wire, &self.account, &scratch, turn, model)
    }
}

pub(super) fn work_on(
    mut wire: WebSocket<UnixStream>,
    account: &crate::local::Account,
    scratch: &std::path::Path,
    turn: &mut Turn<'_>,
    model: Option<&str>,
) -> Result<String> {
    let setup = Instant::now() + Duration::from_secs(15);
    initialize(&mut wire, account, setup)?;
    let folder = tempfile::tempdir_in(scratch)?;
    let tools: Vec<_> = turn
        .opening
        .tools
        .iter()
        .map(|tool| {
            json!({"type":"function","name":tool.name,"description":tool.description,
                "inputSchema":tool.input})
        })
        .collect();
    let first = if turn.opening.change {
        " The user asked for a change. Prepare its review with a tool before you answer."
    } else {
        ""
    };
    let params = json!({
        "cwd": folder.path(), "ephemeral": true, "approvalPolicy": "never",
        "sandbox": "read-only", "environments": [], "dynamicTools": tools,
        "isolatedDynamicTools": true,
        "baseInstructions": "You are the Togle workspace assistant.",
        "developerInstructions": format!(
            "{}\nThe user message is a JSON array ordered from oldest to newest. Answer the final user message in plain text. Use at most five rounds of tools.{first}",
            turn.instructions,
        ),
    });
    let opened = open_thread(&mut wire, setup, params, model)?;
    let thread = isolated_thread(&opened)?.to_owned();
    let prompt = serde_json::to_string(&turn.messages)?;
    write(
        &mut wire,
        json!({"id":TURN,"method":"turn/start","params":{
            "threadId":thread,"environments":[],
            "input":[{"type":"text","text":prompt,"text_elements":[]}],
        }}),
    )?;
    let mut own = None;
    let result = follow(&mut wire, &thread, turn, &mut own);
    if result.is_err()
        && let Some(id) = own
    {
        // The thread ends with this connection. The turn stops at once.
        let _ = write(
            &mut wire,
            json!({"id":STOP,"method":"turn/interrupt","params":{"threadId":thread,"turnId":id}}),
        );
    }
    result
}

/// The answer as it is written. A comment before an operation is not part of it.
#[derive(Default)]
struct Words {
    item: Option<String>,
    text: String,
    last: Option<String>,
}

impl Words {
    fn started(&mut self, item: &Value) {
        let shown = item["type"] == "agentMessage" && item["phase"] != "commentary";
        self.item = shown
            .then(|| item["id"].as_str().map(str::to_owned))
            .flatten();
        self.text.clear();
    }

    fn completed(&mut self, item: &Value) {
        if item["type"] == "agentMessage" && item["phase"] != "commentary" {
            self.last = item["text"].as_str().map(str::to_owned);
        }
    }
}

/// `own` keeps the turn's ID, so an early end can stop it.
fn follow(
    wire: &mut WebSocket<UnixStream>,
    thread: &str,
    turn: &mut Turn<'_>,
    own: &mut Option<String>,
) -> Result<String> {
    let mut words = Words::default();
    let mut tokens = Tokens::default();
    loop {
        turn.check()?;
        let Some(packet) = poll(wire)? else {
            continue;
        };
        if packet["method"].is_null() {
            if packet["id"] == TURN {
                *own = Some(
                    packet["result"]["turn"]["id"]
                        .as_str()
                        .context("Could not start Geni's Codex turn")?
                        .to_owned(),
                );
            }
            continue;
        }
        let params = &packet["params"];
        let method = packet["method"].as_str().unwrap_or_default();
        if !packet["id"].is_null() {
            ensure!(
                method == "item/tool/call"
                    && params["threadId"] == thread
                    && own.as_deref().is_none_or(|id| params["turnId"] == id),
                "The isolated Geni thread requested an unexpected action"
            );
            let name = params["tool"].as_str().unwrap_or_default();
            let output = turn.call(name, &params["arguments"]);
            write(
                wire,
                json!({"id":packet["id"],"result":{"success":true,
                    "contentItems":[{"type":"inputText","text":output}]}}),
            )?;
            continue;
        }
        let ended = method == "turn/completed";
        let id = if ended {
            &params["turn"]["id"]
        } else {
            &params["turnId"]
        };
        if params["threadId"] != thread || own.as_deref().is_some_and(|own| id != own) {
            continue;
        }
        match method {
            "item/started" => words.started(&params["item"]),
            "item/agentMessage/delta" if params["itemId"].as_str() == words.item.as_deref() => {
                words
                    .text
                    .push_str(params["delta"].as_str().unwrap_or_default());
                turn.write(&words.text);
            }
            "item/completed" => words.completed(&params["item"]),
            "thread/tokenUsage/updated" => {
                let total = &params["tokenUsage"]["total"];
                let count = |key: &str| total[key].as_u64().unwrap_or_default();
                tokens = Tokens {
                    input: count("inputTokens"),
                    output: count("outputTokens"),
                    cached: count("cachedInputTokens"),
                };
            }
            "turn/completed" => {
                turn.spent(tokens);
                ensure!(
                    params["turn"]["status"] == "completed",
                    "Geni's Codex turn did not finish"
                );
                return words.last.context(NO_ANSWER);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{account, isolated, read, welcome};
    use super::*;
    use crate::geni::work::{
        Live,
        tests::{Fixture, ask},
    };
    use std::sync::Arc;
    use togle_session::GeniResponse;
    use tungstenite::protocol::Role;

    fn told(wire: &mut WebSocket<UnixStream>, method: &str, mut params: Value) {
        params["threadId"] = json!("fixture");
        if method != "turn/completed" {
            params["turnId"] = json!("expected");
        }
        write(wire, json!({"method":method,"params":params})).unwrap();
    }

    fn serve(
        script: impl FnOnce(&mut WebSocket<UnixStream>, Value) + Send + 'static,
        desk: Fixture,
        live: Arc<Live>,
    ) -> Result<GeniResponse> {
        let (client, peer) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_millis(40)))?;
        peer.set_read_timeout(Some(Duration::from_secs(12)))?;
        let server = std::thread::spawn(move || {
            let mut wire = WebSocket::from_raw_socket(peer, Role::Server, None);
            welcome(&mut wire);
            let start = read(&mut wire);
            write(&mut wire, json!({"id":3,"result":isolated()})).unwrap();
            assert_eq!(read(&mut wire)["method"], "turn/start");
            write(
                &mut wire,
                json!({"id":4,"result":{"turn":{"id":"expected"}}}),
            )
            .unwrap();
            script(&mut wire, start);
        });
        let client = std::sync::Mutex::new(Some(client));
        let scratch = tempfile::tempdir()?;
        let (home, account) = account();
        let place = scratch.path().to_owned();
        let result = ask(desk, live, move |turn| {
            let wire = client.lock().unwrap().take().unwrap();
            let wire = WebSocket::from_raw_socket(wire, Role::Client, None);
            work_on(wire, &account, &place, turn, None)
        });
        server.join().unwrap();
        drop(home);
        result
    }

    #[test]
    fn a_subscription_can_use_the_desk_and_only_the_desk() -> Result<()> {
        let desk = Fixture::default();
        let (calls, spent) = (desk.calls.clone(), desk.spent.clone());
        let live = Arc::new(Live::default());
        let answer = serve(
            |wire, start| {
                let params = &start["params"];
                assert_eq!(params["dynamicTools"][0]["name"], "session_read");
                assert_eq!(params["isolatedDynamicTools"], true);
                assert_eq!(params["environments"], json!([]));
                assert_eq!(params["ephemeral"], true);
                let note = json!({"item":{"type":"agentMessage","id":"a","phase":"commentary"}});
                told(wire, "item/started", note);
                told(
                    wire,
                    "item/agentMessage/delta",
                    json!({"itemId":"a","delta":"Let me look."}),
                );
                write(
                    wire,
                    json!({"id":"call-1","method":"item/tool/call","params":{
                        "threadId":"fixture","turnId":"expected","callId":"c","tool":"session_read",
                        "arguments":{"session":"S1"}}}),
                )
                .unwrap();
                let result = read(wire);
                assert_eq!(result["id"], "call-1");
                assert_eq!(result["result"]["success"], true);
                let text = &result["result"]["contentItems"][0];
                assert_eq!(text["type"], "inputText");
                assert!(text["text"].as_str().unwrap().contains("filter works"));
                let item = json!({"type":"agentMessage","id":"b","phase":"final_answer",
                    "text":"The filter works."});
                told(wire, "item/started", json!({"item":item}));
                told(
                    wire,
                    "item/agentMessage/delta",
                    json!({"itemId":"b","delta":"The filter"}),
                );
                told(wire, "item/completed", json!({"item":item}));
                told(
                    wire,
                    "thread/tokenUsage/updated",
                    json!({"tokenUsage":{"total":{
                        "inputTokens":300,"outputTokens":20,"cachedInputTokens":100}}}),
                );
                told(
                    wire,
                    "turn/completed",
                    json!({"turn":{"id":"expected","status":"completed"}}),
                );
            },
            desk,
            live,
        )?;
        assert_eq!(answer.text, "The filter works.");
        assert_eq!(calls.lock().unwrap().len(), 1);
        assert_eq!(
            *spent.lock().unwrap(),
            Tokens {
                input: 300,
                output: 20,
                cached: 100
            }
        );
        Ok(())
    }

    #[test]
    fn a_shell_request_ends_the_question_and_stop_reaches_codex() {
        let error = serve(
            |wire, _| {
                write(
                    wire,
                    json!({"id":9,"method":"item/commandExecution/requestApproval",
                        "params":{"threadId":"fixture","turnId":"expected"}}),
                )
                .unwrap();
                let stop = read(wire);
                assert_eq!(stop["method"], "turn/interrupt");
                assert_eq!(stop["params"]["turnId"], "expected");
            },
            Fixture::default(),
            Arc::default(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("unexpected action"));
        let live = Arc::new(Live::default());
        let stop = live.clone();
        let error = serve(
            move |wire, _| {
                // Someone who sees words of the answer stops it. Before that
                // Codex may not have said which turn it is.
                told(
                    wire,
                    "item/started",
                    json!({"item":{"type":"agentMessage","id":"a"}}),
                );
                told(
                    wire,
                    "item/agentMessage/delta",
                    json!({"itemId":"a","delta":"Let me"}),
                );
                let start = Instant::now();
                while stop.progress().text.is_empty() {
                    assert!(start.elapsed() < Duration::from_secs(10), "No words came");
                    std::thread::sleep(Duration::from_millis(5));
                }
                stop.stop();
                let stop = read(wire);
                assert_eq!(stop["method"], "turn/interrupt");
                assert_eq!(stop["params"]["turnId"], "expected");
            },
            Fixture::default(),
            live,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), crate::geni::work::STOPPED);
    }
}
