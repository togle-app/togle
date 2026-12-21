use crate::{
    Courier, Identity, JoinedDevice, PeerExchange, PeerMessage, RelayAuthorization, RelayEndpoint,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Deserialize)]
pub struct DeviceTask {
    pub key: String,
    pub title: String,
    pub folder: String,
    pub state: String,
    #[serde(rename = "canRead", default)]
    pub can_read: bool,
    #[serde(default)]
    pub mine: bool,
    #[serde(rename = "canSend", default)]
    pub can_send: bool,
    #[serde(default)]
    pub pending: Vec<DeviceRequest>,
    #[serde(rename = "remoteTerminal", default)]
    pub remote_terminal: bool,
    #[serde(rename = "nativePanes", default)]
    pub native_panes: Option<Vec<DevicePane>>,
}

#[derive(Clone, Deserialize)]
pub struct DevicePane {
    pub id: String,
    pub label: Option<String>,
}

#[derive(Deserialize)]
pub struct DeviceTasks {
    pub tasks: Vec<DeviceTask>,
    #[serde(default, rename = "nativeProjectTasks")]
    pub project_tasks: bool,
    #[serde(default, rename = "nativeProjectInbox")]
    pub project_inbox: bool,
    #[serde(default, rename = "nativeProjectCalendar")]
    pub project_calendar: bool,
    #[serde(default, rename = "nativeAgentSetup")]
    pub agent_setup: bool,
}

#[derive(Deserialize)]
pub struct ProjectTasks {
    pub tasks: Vec<ProjectTask>,
    pub scheduled: Vec<ProjectSchedule>,
}

#[derive(Deserialize)]
pub struct ProjectTask {
    pub title: String,
    pub done: bool,
}

#[derive(Deserialize)]
pub struct ProjectSchedule {
    pub title: String,
    pub enabled: bool,
    pub next: Option<i64>,
    pub state: Option<String>,
}

#[derive(Deserialize)]
pub struct ProjectInboxItem {
    pub title: String,
    pub source: String,
    pub next: String,
    pub urgent: bool,
}

#[derive(Deserialize)]
pub struct ProjectEvent {
    pub title: String,
    pub source: String,
    pub when: String,
    #[serde(default)]
    pub preparation: Option<String>,
    #[serde(default)]
    pub prepare: Option<ProjectPrepare>,
}

#[derive(Deserialize)]
pub struct ProjectPrepare {
    pub meeting: u64,
    pub working: bool,
    #[serde(default)]
    pub ready_for_review: bool,
    #[serde(default)]
    pub failed: bool,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
pub struct DeviceChat {
    pub task: String,
    pub activity: Vec<ChatLine>,
    #[serde(default, rename = "canSend")]
    pub can_send: Option<bool>,
    #[serde(default)]
    pub pending: Option<Vec<DeviceRequest>>,
    #[serde(default)]
    pub history_allowed: bool,
    #[serde(default)]
    pub earlier: Option<String>,
    #[serde(default)]
    pub history_notice: Option<String>,
    #[serde(default)]
    pub receipts: Option<Vec<DeviceReplyReceipt>>,
}

#[derive(Deserialize)]
pub struct DeviceReplyReceipt {
    pub id: String,
    pub state: DeviceReplyState,
    pub text: Option<String>,
    pub cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceReplyState {
    Queued,
    Unconfirmed,
    Delivered,
}

#[derive(Clone, Deserialize)]
pub struct DeviceRequest {
    pub id: String,
    #[serde(flatten)]
    pub prompt: DevicePrompt,
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DevicePrompt {
    Question {
        #[serde(default)]
        question: String,
        #[serde(default)]
        choices: Vec<String>,
    },
    Command {
        #[serde(default)]
        command: String,
        #[serde(default)]
        folder: String,
        approval: Option<String>,
    },
    #[serde(other)]
    Other,
}

pub enum DeviceAction {
    Send {
        id: String,
        text: String,
    },
    Choice {
        request: String,
        index: usize,
    },
    Decide {
        request: String,
        approval: String,
        allow: bool,
    },
}

impl DeviceAction {
    pub fn reply(text: String) -> Result<Self> {
        let id = random_id::<12>()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self::Send { id, text })
    }
}

#[derive(Clone, Deserialize)]
pub struct ChatLine {
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub cursor: Option<String>,
}

type Changed = Box<dyn FnMut(&Identity, &JoinedDevice, u64) -> Result<()> + Send>;

pub struct DeviceReader {
    local: Identity,
    joined: JoinedDevice,
    remote: String,
    relay: Courier,
    peer: PeerExchange,
    membership_changed: Changed,
    initial_report: Option<DeviceTasks>,
}

impl DeviceReader {
    pub fn connect(
        endpoint: &RelayEndpoint,
        local: Identity,
        joined: JoinedDevice,
        remote: String,
        account_access: &str,
        membership_changed: impl FnMut(&Identity, &JoinedDevice, u64) -> Result<()> + Send + 'static,
    ) -> Result<Self> {
        let at = now()?;
        let mut relay = endpoint.connect_member(
            &local,
            &joined.relay_pass,
            RelayAuthorization::Account(account_access),
        )?;
        relay.set_idle_poll(Duration::from_millis(500))?;
        ensure!(
            relay
                .roster()?
                .into_iter()
                .any(|device| device.device == remote && device.online),
            "This host is offline"
        );
        let (peer, hello) = PeerExchange::begin(&local, &joined.roster, &remote, at)?;
        relay.send(hello)?;
        let mut connected = Self {
            local,
            joined,
            remote,
            relay,
            peer,
            membership_changed: Box::new(membership_changed),
            initial_report: None,
        };
        let deadline = Instant::now() + Duration::from_secs(22);
        let mut sent = Instant::now();
        while !connected.peer.ready() {
            connected.receive(deadline)?;
            if !connected.peer.ready() && sent.elapsed() >= Duration::from_secs(2) {
                let hello = connected.peer.greet(&connected.joined.roster, now()?)?;
                connected.relay.send(hello)?;
                sent = Instant::now();
            }
        }
        // A read-only request establishes the wire version before sending any action.
        connected.initial_report = Some(connected.session_report()?);
        Ok(connected)
    }

    pub fn tasks(&mut self) -> Result<DeviceTasks> {
        match self.initial_report.take() {
            Some(report) => Ok(report),
            None => self.session_report(),
        }
    }

    fn session_report(&mut self) -> Result<DeviceTasks> {
        let request = json!({"kind": "want", "at": now()?, "greeting": true});
        let reply = self.query(&request, |note| note["kind"] == "tasks")?;
        let mut tasks: DeviceTasks =
            serde_json::from_value(reply).context("The host sent an invalid session list")?;
        tasks.tasks.truncate(128);
        for task in &mut tasks.tasks {
            task.can_read |= task.mine;
        }
        ensure!(
            tasks
                .tasks
                .iter()
                .all(|task| (1..=200).contains(&task.key.len())
                    && task.title.len() <= 2000
                    && task.folder.len() <= 512),
            "The host sent an invalid session"
        );
        Ok(tasks)
    }

    pub fn project_tasks(&mut self) -> Result<ProjectTasks> {
        let report: ProjectTasks = self.project_report("project-tasks")?;
        ensure!(
            report.tasks.len() <= 32 && report.scheduled.len() <= 24,
            "The project task list is too large"
        );
        Ok(report)
    }

    pub fn project_inbox(&mut self) -> Result<Vec<ProjectInboxItem>> {
        self.project_items("project-inbox")
    }

    pub fn project_calendar(&mut self) -> Result<Vec<ProjectEvent>> {
        self.project_items("project-calendar")
    }

    fn project_items<T: serde::de::DeserializeOwned>(&mut self, kind: &str) -> Result<Vec<T>> {
        let report: Items<T> = self.project_report(kind)?;
        ensure!(report.items.len() <= 40, "The project list is too large");
        Ok(report.items)
    }

    fn project_report<T: serde::de::DeserializeOwned>(&mut self, kind: &str) -> Result<T> {
        let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        let response = format!("{kind}-report");
        let request = json!({"kind": kind, "n": id, "at": now()?});
        let reply = self.query(&request, |note| note["kind"] == response && note["n"] == id)?;
        ensure!(
            reply["allowed"] == true,
            "This phone cannot view this part of the project"
        );
        serde_json::from_value(reply).context("The host returned an invalid project report")
    }

    pub fn agent_setup(&mut self, request: Value) -> Result<Value> {
        self.native_request("native-agent-setup", request)
    }

    pub fn prepare_meeting(&mut self, meeting: u64) -> Result<Value> {
        self.native_request(
            "native-meeting-chat",
            serde_json::json!({"operation": "prepare", "meeting": meeting}),
        )
    }

    fn native_request(&mut self, kind: &str, request: Value) -> Result<Value> {
        let nonce = random_id::<12>()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let report = format!("{kind}-report");
        let note = json!({"kind": kind, "n": nonce, "at": now()?, "request": request});
        let reply = self.query(&note, |note| note["kind"] == report && note["n"] == nonce)?;
        reply
            .get("response")
            .cloned()
            .context("The host returned no response")
    }

    pub fn chat(&mut self, task: &str) -> Result<DeviceChat> {
        self.chat_page(task, None)
    }

    pub fn earlier_chat(&mut self, task: &str, before: &str) -> Result<DeviceChat> {
        self.chat_page(task, Some(before))
    }

    fn chat_page(&mut self, task: &str, before: Option<&str>) -> Result<DeviceChat> {
        ensure!((1..=200).contains(&task.len()), "Invalid conversation ID");
        let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        let mut query =
            json!({"kind": "session", "task": task, "view": "chat", "native_history": true});
        if let Some(before) = before {
            query["before"] = json!(before);
        } else {
            query["native_receipts"] = json!(true);
        }
        let request = json!({"kind": "phone-read", "n": id, "at": now()?, "query": query});
        let reply = self.query(&request, |note| {
            note["kind"] == "phone-report" && note["n"] == id
        })?;
        let mut report: DeviceChat = serde_json::from_value(reply["report"].clone())
            .context("The host did not share this conversation")?;
        ensure!(
            report.task == task,
            "The host returned a different conversation"
        );
        report.activity.truncate(32);
        for item in &mut report.activity {
            item.text.truncate(item.text.floor_char_boundary(18_000));
        }
        Ok(report)
    }

    pub fn act(&mut self, task: &str, action: DeviceAction) -> Result<()> {
        ensure!((1..=200).contains(&task.len()), "Invalid conversation ID");
        let at = now()?;
        let n = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        let act = match action {
            DeviceAction::Send { id, text } => {
                ensure!(
                    !text.trim().is_empty() && text.len() <= 4000,
                    "Enter a message up to 4 KB"
                );
                json!({"what": "send-message", "task": task, "createdAt": at, "id": id, "text": text})
            }
            DeviceAction::Choice { request, index } => {
                ensure!(
                    (1..=200).contains(&request.len()) && index < 10,
                    "Invalid answer"
                );
                json!({"what": "reply-choice", "task": task, "request": request, "choice": index})
            }
            DeviceAction::Decide {
                request,
                approval,
                allow,
            } => {
                ensure!(
                    (1..=200).contains(&request.len()) && approval.len() == 43,
                    "Refresh the command before deciding"
                );
                json!({"what": if allow { "allow-once" } else { "refuse-approval" },
                    "task": task, "request": request, "token": approval})
            }
        };
        let reply = self
            .query(
                &json!({"kind": "act", "at": at, "n": n, "act": act}),
                |value| value["kind"] == "acted" && value["n"] == n,
            )
            .context("The host did not confirm this action. Refresh Chat before trying again.")?;
        ensure!(
            reply["ok"] == true,
            "{}",
            reply["message"]
                .as_str()
                .filter(|message| message.len() <= 1000)
                .unwrap_or("The host declined this action")
        );
        Ok(())
    }

    fn query(&mut self, request: &Value, matches: impl Fn(&Value) -> bool) -> Result<Value> {
        self.send(request)?;
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(note) = self.receive(deadline)?
                && matches(&note)
            {
                return Ok(note);
            }
        }
    }

    pub(crate) fn send(&mut self, request: &Value) -> Result<()> {
        self.initial_report = None;
        let mut request = request.clone();
        crate::stamp_device_protocol(&mut request);
        let packet = self.peer.seal(&request, &self.joined.roster, now()?)?;
        self.relay.send(packet)
    }

    pub(crate) fn receive(&mut self, deadline: Instant) -> Result<Option<Value>> {
        ensure!(Instant::now() < deadline, "The host did not reply");
        let Some(packet) = self.relay.next_packet()? else {
            return Ok(None);
        };
        if packet.from != self.remote {
            return Ok(None);
        }
        match self
            .peer
            .receive(&self.local, &self.joined.roster, now()?, packet)?
        {
            PeerMessage::Send(output) => {
                for packet in output {
                    self.relay.send(packet)?;
                }
                Ok(None)
            }
            PeerMessage::Application(note) => {
                crate::check_device_protocol(&note)?;
                Ok(Some(note))
            }
            PeerMessage::Ignore => Ok(None),
            PeerMessage::Roster(book) => {
                let at = now()?;
                let change = self
                    .joined
                    .update_roster(&self.local, &self.remote, *book, at);
                if !matches!(change, Ok(false)) {
                    (self.membership_changed)(&self.local, &self.joined, at)?;
                    change?;
                    bail!("The group membership changed. Refresh your devices.");
                }
                Ok(None)
            }
        }
    }
}

pub(crate) fn random_id<const N: usize>() -> Result<[u8; N]> {
    let mut random = [0; N];
    getrandom::fill(&mut random).map_err(|_| anyhow!("Could not prepare the device request"))?;
    Ok(random)
}

pub(crate) fn now() -> Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}
