use super::{AccountBinding, Profiles, Server, UnixStream, connect, write};
use crate::geni::AskMode;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use togle_session::{GeniChatMessage, GeniResponse, Provider};
use tungstenite::{Error as WireError, Message, WebSocket};

pub(super) mod allowance;

pub struct GeniProfile {
    account: crate::local::Account,
    socket: PathBuf,
    server: Arc<Mutex<Server>>,
}

impl Profiles {
    pub fn geni(&mut self, id: &str) -> Result<GeniProfile> {
        self.account_client(id, super::ControlSocket::for_home)
    }
    fn account_client(
        &mut self,
        id: &str,
        create: fn(&std::path::Path) -> Result<super::ControlSocket>,
    ) -> Result<GeniProfile> {
        crate::local::profile(Provider::Codex, id)?;
        let program =
            crate::local::executable(Provider::Codex).context("Install Codex on this computer")?;
        let account = crate::local::account(Provider::Codex, id)?;
        let (socket, server) = self.server_at(&program, &account, create)?;
        Ok(GeniProfile {
            account,
            socket,
            server,
        })
    }
}

impl GeniProfile {
    pub(crate) fn models(self) -> Result<Vec<togle_session::models::ModelOption>> {
        use crate::geni::models::choices::{Choices, Provider};
        let mut wire = connect(&self.socket, &self.server)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        initialize(&mut wire, &self.account, deadline)?;
        let mut choices = Choices::default();
        let mut cursor = None;
        for id in 3..8 {
            let page = request(
                &mut wire,
                deadline,
                id,
                "model/list",
                json!({"limit":100,"includeHidden":false,"cursor":cursor}),
            )?;
            choices.extend(&page, Provider::Codex)?;
            let next = page["nextCursor"]
                .as_str()
                .filter(|value| !value.is_empty() && value.len() <= 2048);
            if choices.full() || next.is_none() || next == cursor.as_deref() {
                break;
            }
            cursor = next.map(str::to_owned);
        }
        Ok(choices.finish())
    }

    pub(crate) fn ask(
        self,
        messages: Vec<GeniChatMessage>,
        mode: AskMode,
        model: Option<String>,
        name: &str,
    ) -> Result<GeniResponse> {
        let wire = connect(&self.socket, &self.server)?;
        ask_on(
            wire,
            &self.account,
            &super::dev_home()?,
            messages,
            mode,
            model.as_deref(),
            name,
        )
    }
}

fn initialize(
    wire: &mut WebSocket<UnixStream>,
    account: &crate::local::Account,
    setup: Instant,
) -> Result<()> {
    let (binding, _) = identify(wire, setup)?;
    binding.verify_profile(account)
}

fn identify(wire: &mut WebSocket<UnixStream>, setup: Instant) -> Result<(AccountBinding, Value)> {
    request(
        wire,
        setup,
        1,
        "initialize",
        json!({
            "clientInfo": {"name": "togle_native_geni", "title": "Togle Native Dev", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true},
        }),
    )?;
    write(wire, json!({"method": "initialized"}))?;
    let account = request(
        wire,
        setup,
        2,
        "account/read",
        json!({"refreshToken": false}),
    )?;
    let binding = AccountBinding::read(&account)?
        .filter(AccountBinding::can_resume)
        .context("Sign in to the selected Codex subscription first")?;
    Ok((binding, account))
}

fn ask_on(
    mut wire: WebSocket<UnixStream>,
    account: &crate::local::Account,
    scratch: &std::path::Path,
    messages: Vec<GeniChatMessage>,
    mode: AskMode,
    model: Option<&str>,
    name: &str,
) -> Result<GeniResponse> {
    let setup = Instant::now() + Duration::from_secs(15);
    initialize(&mut wire, account, setup)?;
    let folder = tempfile::tempdir_in(scratch)?;
    let navigation = if mode == AskMode::Subjects {
        "Return only the requested subject labels."
    } else if mode == AskMode::Goal {
        "Return only the requested plan object."
    } else if mode == AskMode::Desktop {
        "Use the screen field to request a named screen, or null."
    } else {
        "The screen field must be null."
    };
    let mut params = json!({
        "cwd": folder.path(), "ephemeral": true, "approvalPolicy": "never",
        "sandbox": "read-only", "environments": [], "dynamicTools": [], "isolatedDynamicTools": true,
        "baseInstructions": "You are the Togle workspace assistant.",
        "developerInstructions": format!(
            "{} The user message is a JSON array ordered from oldest to newest. Answer the final user message. {navigation}",
            crate::geni::api::instructions(mode,name),
        ),
    });
    if let Some(choice) = model {
        params["model"] = json!(choice);
    }
    let answer = request(&mut wire, setup, 3, "thread/start", params)?;
    if let Some(choice) = model {
        ensure!(
            answer["model"] == choice,
            "The selected chat model is unavailable. Open /models and choose again."
        );
    }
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
            "outputSchema": response_schema(mode),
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
                mode,
            );
        }
    }
}

fn isolated_thread(result: &Value) -> Result<&str> {
    ensure!(
        result["isolatedDynamicTools"] == true
            && result["approvalPolicy"] == "never"
            && result["thread"]["ephemeral"] == true
            && result["sandbox"]["type"] == "readOnly"
            && result["sandbox"]
                .get("networkAccess")
                .is_none_or(|network| network == false),
        "Update Codex to a version that can open an isolated Geni thread"
    );
    result["thread"]["id"]
        .as_str()
        .filter(|thread| (1..=128).contains(&thread.len()))
        .context("Codex omitted the isolated thread ID")
}

fn response_schema(mode: AskMode) -> Value {
    if mode == AskMode::Subjects {
        return crate::geni::subjects::schema();
    }
    if mode == AskMode::Goal {
        return crate::geni::goals::plan_schema();
    }
    let screen = if mode != AskMode::Desktop {
        json!({"type": "null"})
    } else {
        json!({"anyOf": [
            {"type": "string", "enum": ["agents", "profiles", "tasks", "scheduled", "ai_connection",
                "inbox", "meetings", "email_setup", "slack_setup", "jira_setup", "github_setup", "calendar_setup"]},
            {"type": "null"}
        ]})
    };
    json!({"type": "object", "properties": {"text": {"type": "string"}, "screen": screen},
        "required": ["text", "screen"], "additionalProperties": false})
}

fn parse_answer(text: &str, mode: AskMode) -> Result<GeniResponse> {
    if matches!(mode, AskMode::Goal | AskMode::Subjects) {
        // Both providers use the same validators, tied to the exact local
        // selection. These structured replies cannot navigate or type.
        return Ok(GeniResponse {
            text: text.into(),
            screen: None,
        });
    }
    let answer: GeniResponse =
        serde_json::from_str(text).context("Codex returned an invalid Geni answer")?;
    ensure!(
        !answer.text.trim().is_empty() || answer.screen.is_some(),
        "Codex returned an empty Geni answer"
    );
    ensure!(
        mode == AskMode::Desktop || answer.screen.is_none(),
        "This conversation cannot open workspace screens"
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
mod tests;
