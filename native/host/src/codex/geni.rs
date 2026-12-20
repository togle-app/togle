use super::{AccountBinding, Profiles, Server, UnixStream, connect, write};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use togle_session::{GeniChatMessage, GeniResponse, Provider};
use tungstenite::{Error as WireError, Message, WebSocket};

pub struct GeniProfile {
    home: PathBuf,
    socket: PathBuf,
    server: Arc<Mutex<Server>>,
}

impl Profiles {
    pub fn geni(&mut self, id: &str) -> Result<GeniProfile> {
        crate::local::profile(Provider::Codex, id)?;
        let program =
            crate::local::executable(Provider::Codex).context("Install Codex on this computer")?;
        let home = super::profile_home(id)?;
        let (socket, server) = self.server(&program, &home)?;
        Ok(GeniProfile {
            home,
            socket,
            server,
        })
    }
}

impl GeniProfile {
    pub fn ask(self, messages: Vec<GeniChatMessage>, meeting: bool) -> Result<GeniResponse> {
        let mut wire = connect(&self.socket, &self.server)?;
        let setup = Instant::now() + Duration::from_secs(15);
        request(
            &mut wire,
            setup,
            1,
            "initialize",
            json!({
                "clientInfo": {"name": "togle_native_geni", "title": "Togle Native Dev", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true},
            }),
        )?;
        write(&mut wire, json!({"method": "initialized"}))?;
        let account = request(
            &mut wire,
            setup,
            2,
            "account/read",
            json!({"refreshToken": false}),
        )?;
        let binding = AccountBinding::read(&account)?
            .filter(AccountBinding::can_resume)
            .context("Sign in to the selected Codex subscription first")?;
        binding.verify_profile(&self.home)?;
        let folder = tempfile::tempdir_in(super::dev_home()?)?;
        let answer = request(
            &mut wire,
            setup,
            3,
            "thread/start",
            json!({
                "cwd": folder.path(), "ephemeral": true, "approvalPolicy": "never",
                "sandbox": "read-only", "environments": [], "dynamicTools": [], "isolatedDynamicTools": true,
            "baseInstructions": "You are Geni, the Togle workspace assistant. Follow the supplied workspace setup guidance.",
                "developerInstructions": format!(
                    "{} The user message is a JSON array ordered from oldest to newest. Answer the final user message. Use the screen field to request a named screen, or null.",
                    crate::geni::api::instructions(meeting),
                ),
            }),
        )?;
        let thread = isolated_thread(&answer)?;
        let prompt = serde_json::to_string(&messages)?;
        let deadline = Instant::now() + Duration::from_secs(75);
        let result = request(
            &mut wire,
            deadline,
            4,
            "turn/start",
            json!({
                "threadId": thread, "environments": [],
            "input": [{"type": "text", "text": prompt, "text_elements": []}],
                "outputSchema": response_schema(meeting),
            }),
        )?;
        let turn = result["turn"]["id"]
            .as_str()
            .context("Could not start Geni's Codex turn")?;
        let mut text = None;
        loop {
            let packet = receive(&mut wire, deadline)?;
            let params = &packet["params"];
            if params["threadId"] != thread {
                continue;
            }
            let method = packet["method"].as_str();
            let item = &params["item"];
            if method == Some("item/completed")
                && params["turnId"] == turn
                && item["type"] == "agentMessage"
                && (item["phase"].is_null() || item["phase"] == "final_answer")
            {
                text = item["text"]
                    .as_str()
                    .filter(|text| text.len() <= 16_000)
                    .map(str::to_owned);
            }
            if method == Some("turn/completed") && params["turn"]["id"] == turn {
                ensure!(
                    params["turn"]["status"] == "completed",
                    "Geni's Codex turn did not finish"
                );
                return parse_answer(
                    text.as_deref().context("Codex returned no Geni answer")?,
                    meeting,
                );
            }
        }
    }
}

fn isolated_thread(result: &Value) -> Result<&str> {
    ensure!(
        result["isolatedDynamicTools"] == true && result["approvalPolicy"] == "never",
        "Update Codex to a version that can open an isolated Geni thread"
    );
    result["thread"]["id"]
        .as_str()
        .filter(|thread| (1..=128).contains(&thread.len()))
        .context("Codex omitted the isolated thread ID")
}

fn response_schema(meeting: bool) -> Value {
    let screen = if meeting {
        json!({"type": "null"})
    } else {
        json!({"anyOf": [
            {"type": "string", "enum": ["agents", "profiles", "tasks", "scheduled", "ai_connection",
                "inbox", "meetings", "email_setup", "slack_setup", "jira_setup", "calendar_setup"]},
            {"type": "null"}
        ]})
    };
    json!({"type": "object", "properties": {"text": {"type": "string"}, "screen": screen},
        "required": ["text", "screen"], "additionalProperties": false})
}

fn parse_answer(text: &str, meeting: bool) -> Result<GeniResponse> {
    let answer: GeniResponse =
        serde_json::from_str(text).context("Codex returned an invalid Geni answer")?;
    ensure!(
        !answer.text.trim().is_empty() || answer.screen.is_some(),
        "Codex returned an empty Geni answer"
    );
    ensure!(
        !meeting || answer.screen.is_none(),
        "Meeting Chat cannot navigate the workspace"
    );
    Ok(answer)
}

fn request(
    wire: &mut WebSocket<UnixStream>,
    deadline: Instant,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value> {
    write(wire, json!({"id": id, "method": method, "params": params}))?;
    loop {
        let packet = receive(wire, deadline)?;
        if packet["id"] == id {
            return packet
                .get("result")
                .cloned()
                .context("Codex declined the Geni request");
        }
    }
}

fn receive(wire: &mut WebSocket<UnixStream>, deadline: Instant) -> Result<Value> {
    while Instant::now() < deadline {
        match wire.read() {
            Ok(Message::Text(text)) => {
                let packet: Value = serde_json::from_str(&text)?;
                ensure!(
                    packet["method"] != "account/updated",
                    "The selected Codex account changed"
                );
                ensure!(
                    packet["method"].is_null() || packet["id"].is_null(),
                    "The isolated Geni thread requested an unexpected action"
                );
                return Ok(packet);
            }
            Ok(Message::Close(_)) => bail!("Codex closed Geni's connection"),
            Ok(_) => {}
            Err(WireError::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
            Err(error) => return Err(error.into()),
        }
    }
    bail!("Codex did not answer before the Geni request expired")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_chat_requires_isolation_and_valid_screen() {
        let open = json!({"thread": {"id": "fixture"}, "isolatedDynamicTools": true, "approvalPolicy": "never"});
        assert_eq!(isolated_thread(&open).unwrap(), "fixture");
        assert!(isolated_thread(&json!({"thread": {"id": "fixture"}})).is_err());
        assert!(parse_answer(r#"{"text":"Open the Inbox","screen":"inbox"}"#, true).is_err());
        assert!(parse_answer(r#"{"text":"Open the Inbox","screen":"inbox"}"#, false).is_ok());
        assert!(
            parse_answer(
                r#"{"text":"Approve a command","screen":"terminal_input"}"#,
                false
            )
            .is_err()
        );
    }
}
