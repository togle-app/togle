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
mod work;
#[cfg(feature = "geni-api")]
mod writing;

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
    /// Read only the selected subscription's public account metadata. This
    /// never starts a thread, refreshes a token or enrolls a profile owner.
    pub(crate) fn previous_identity(self) -> Result<(String, String, String)> {
        let mut wire = connect(&self.socket, &self.server)?;
        let (binding, account) = identify(&mut wire, Instant::now() + Duration::from_secs(12))?;
        ensure!(
            self.account.found() || allowance::owner(&self.account.home).as_ref() == Some(&binding),
            "The selected profile owner is unavailable."
        );
        let email = account["account"]["email"]
            .as_str()
            .filter(|text| !text.is_empty() && text.len() <= 320)
            .context("Missing subscription email.")?;
        Ok((
            binding.user.context("Missing subscription identity.")?,
            email.to_owned(),
            binding
                .workspace
                .context("Missing subscription workspace.")?,
        ))
    }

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
        self.ask_later(move || Ok(messages), mode, model, name)
    }

    /// Opens the conversation first and asks for its messages when it is
    /// ready to answer.
    pub(crate) fn ask_later(
        self,
        messages: impl FnOnce() -> Result<Vec<GeniChatMessage>>,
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
    exchange(
        wire,
        setup,
        Identity::Pending,
        1,
        "initialize",
        json!({
            "clientInfo": {"name": "togle_native_geni", "title": "Togle Native Dev", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": true},
        }),
    )?;
    write(wire, json!({"method": "initialized"}))?;
    let account = exchange(
        wire,
        setup,
        Identity::Pending,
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
    messages: impl FnOnce() -> Result<Vec<GeniChatMessage>>,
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
    let messages_are = match mode {
        #[cfg(feature = "voice")]
        AskMode::Dictation => {
            "The user message is a JSON array with one entry. Its text is the JSON to edit. Put the cleaned text in the text field."
        }
        _ => {
            "The user message is a JSON array ordered from oldest to newest. Answer the final user message."
        }
    };
    let params = json!({
        "cwd": folder.path(), "ephemeral": true, "approvalPolicy": "never",
        "sandbox": "read-only", "environments": [], "dynamicTools": [], "isolatedDynamicTools": true,
        "baseInstructions": "You are the Togle workspace assistant.",
        "developerInstructions": format!(
            "{} {messages_are} {navigation}",
            crate::geni::api::instructions(mode,name),
        ),
    });
    let answer = open_thread(&mut wire, setup, params, model)?;
    let thread = isolated_thread(&answer)?;
    let prompt = serde_json::to_string(&messages()?)?;
    let deadline = Instant::now() + Duration::from_secs(75);
    #[cfg_attr(not(feature = "voice"), expect(unused_mut))]
    let mut turn = json!({
        "threadId": thread, "environments": [],
        "input": [{"type": "text", "text": prompt, "text_elements": []}],
        "outputSchema": response_schema(mode),
    });
    #[cfg(feature = "voice")]
    if mode == AskMode::Dictation {
        // Someone waits for these words with the cursor in their text.
        turn["effort"] = json!("low");
    }
    let result = request(&mut wire, deadline, 4, "turn/start", turn)?;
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

/// Opens a thread with the chosen model, and never with another one.
fn open_thread(
    wire: &mut WebSocket<UnixStream>,
    deadline: Instant,
    mut params: Value,
    model: Option<&str>,
) -> Result<Value> {
    if let Some(choice) = model {
        params["model"] = json!(choice);
    }
    let answer = request(wire, deadline, 3, "thread/start", params)?;
    ensure!(
        model.is_none_or(|choice| answer["model"] == choice),
        "The selected chat model is unavailable. Open /models and choose again."
    );
    Ok(answer)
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

/// What a model may return. Sources and reviews come from the host alone.
#[derive(serde::Deserialize)]
struct Answer {
    text: String,
    screen: Option<togle_session::GeniScreen>,
}

fn parse_answer(text: &str, mode: AskMode) -> Result<GeniResponse> {
    if matches!(mode, AskMode::Goal | AskMode::Subjects) {
        // Both providers use the same validators, tied to the exact local
        // selection. These structured replies cannot navigate or type.
        return Ok(GeniResponse {
            text: text.into(),
            screen: None,
            work: None,
        });
    }
    let answer: Answer =
        serde_json::from_str(text).context("Codex returned an invalid Geni answer")?;
    ensure!(
        !answer.text.trim().is_empty() || answer.screen.is_some(),
        "Codex returned an empty Geni answer"
    );
    ensure!(
        mode == AskMode::Desktop || answer.screen.is_none(),
        "This conversation cannot open workspace screens"
    );
    Ok(GeniResponse {
        text: answer.text,
        screen: answer.screen,
        work: None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Identity {
    Pending,
    Bound,
}

fn request(
    wire: &mut WebSocket<UnixStream>,
    deadline: Instant,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value> {
    exchange(wire, deadline, Identity::Bound, id, method, params)
}

fn exchange(
    wire: &mut WebSocket<UnixStream>,
    deadline: Instant,
    identity: Identity,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value> {
    write(wire, json!({"id": id, "method": method, "params": params}))?;
    loop {
        let packet = receive_for(wire, deadline, identity)?;
        if packet["id"] == id {
            return packet
                .get("result")
                .cloned()
                .context("Codex declined the Geni request");
        }
    }
}

fn receive(wire: &mut WebSocket<UnixStream>, deadline: Instant) -> Result<Value> {
    receive_for(wire, deadline, Identity::Bound)
}

fn receive_for(
    wire: &mut WebSocket<UnixStream>,
    deadline: Instant,
    identity: Identity,
) -> Result<Value> {
    while Instant::now() < deadline {
        if let Some(packet) = poll_for(wire, identity)? {
            ensure!(
                packet["method"].is_null() || packet["id"].is_null(),
                "The isolated Geni thread requested an unexpected action"
            );
            return Ok(packet);
        }
    }
    bail!("Codex did not answer before the Geni request expired")
}

/// One packet, or nothing when none came in for a moment.
fn poll(wire: &mut WebSocket<UnixStream>) -> Result<Option<Value>> {
    poll_for(wire, Identity::Bound)
}

fn poll_for(wire: &mut WebSocket<UnixStream>, identity: Identity) -> Result<Option<Value>> {
    match wire.read() {
        Ok(Message::Text(text)) => {
            let packet: Value = serde_json::from_str(&text)?;
            // Codex announces the current sign-in immediately after
            // initialization. Until account/read supplies the identity
            // there is no previous account to invalidate. Once bound, even
            // another read of the same account must fail on a change.
            if packet["method"] == "account/updated" {
                ensure!(
                    identity == Identity::Pending && packet["id"].is_null(),
                    "The selected Codex account changed"
                );
                return Ok(None);
            }
            Ok(Some(packet))
        }
        Ok(Message::Close(_)) => bail!("Codex closed Geni's connection"),
        Ok(_) => Ok(None),
        Err(WireError::Io(error))
            if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
        {
            Ok(None)
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests;
