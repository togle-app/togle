use crate::{
    Courier, Identity, JoinedDevice, PeerExchange, PeerMessage, RelayAuthorization, RelayEndpoint,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
    #[serde(default, rename = "nativeGeniQueries")]
    geni_queries: bool,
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
    #[serde(default)]
    pub native_image_upload: bool,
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
    #[serde(default)]
    pub attachments: Vec<ChatAttachment>,
}

#[derive(Clone, Deserialize)]
pub struct ChatAttachment {
    pub name: String,
    pub picture: Option<String>,
}

#[derive(PartialEq, Eq)]
pub enum PictureFormat {
    Png,
    Jpeg,
}

pub struct DevicePicture {
    pub format: PictureFormat,
    pub bytes: Vec<u8>,
}

const PICTURE_CHUNK: usize = 96 * 1024;
const MAX_PICTURE_BYTES: usize = 8 * 1024 * 1024;
const PICTURE_TIMEOUT: Duration = Duration::from_secs(30);
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(45);

pub enum PictureSubmission {
    Queued,
    Rejected(String),
    Unconfirmed,
}

pub struct PictureReply<'a> {
    pub task: &'a str,
    pub id: &'a str,
    pub text: &'a str,
    pub name: &'a str,
    pub bytes: &'a [u8],
}

fn picture_id(id: &str) -> bool {
    id.len() == 43
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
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
    geni_queries: bool,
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
            geni_queries: false,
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
        let report = connected.session_report()?;
        connected.geni_queries = report.geni_queries;
        connected.initial_report = Some(report);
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

    pub fn geni(&mut self, request: Value) -> Result<Value> {
        ensure!(
            self.joined
                .roster
                .trusted(&self.remote, now()?)
                .is_some_and(|pass| pass.role == crate::DeviceKind::Computer),
            "Ask Geni needs a paired computer"
        );
        ensure!(
            self.geni_queries,
            "This desktop does not support Ask Geni on a phone"
        );
        self.native_request("native-geni", request)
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
            if item.kind == "you" {
                item.attachments.truncate(8);
                item.attachments.retain_mut(|attachment| {
                    attachment.name.retain(|ch| {
                        !ch.is_control()
                            && !matches!(ch, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                    });
                    attachment
                        .name
                        .truncate(attachment.name.floor_char_boundary(80));
                    attachment.picture.as_deref().is_some_and(picture_id)
                });
            } else {
                item.attachments.clear();
            }
        }
        Ok(report)
    }

    pub fn picture(
        &mut self,
        task: &str,
        picture: &str,
        canceled: impl Fn() -> bool,
    ) -> Result<DevicePicture> {
        ensure!(
            (1..=200).contains(&task.len()) && picture_id(picture),
            "Invalid conversation picture"
        );
        let mut bytes = Vec::new();
        let mut format = None;
        let mut size = 0;
        let transfer_deadline = Instant::now() + PICTURE_TIMEOUT;
        loop {
            let offset = bytes.len();
            let reply = self.act_until(
                json!({"what": "attachment-picture", "task": task,
                "picture": picture, "offset": offset}),
                transfer_deadline,
                &canceled,
            )?;
            ensure!(reply["ok"] == true, "This image is unavailable");
            let (chunk_format, chunk_size, chunk) = picture_chunk(&reply["picture"], offset)?;
            if format.is_none() {
                format = Some(chunk_format);
                size = chunk_size;
                bytes.reserve_exact(size);
            } else {
                ensure!(
                    format.as_ref() == Some(&chunk_format) && size == chunk_size,
                    "The image changed while it was loading"
                );
            }
            bytes.extend(chunk);
            if bytes.len() == size {
                return Ok(DevicePicture {
                    format: format.expect("image chunk was validated"),
                    bytes,
                });
            }
        }
    }

    pub fn send_picture(
        &mut self,
        reply: PictureReply<'_>,
        canceled: impl Fn() -> bool,
        before_commit: impl FnOnce(),
    ) -> PictureSubmission {
        let PictureReply {
            task,
            id,
            text,
            name,
            bytes,
        } = reply;
        let limit = Instant::now() + UPLOAD_TIMEOUT;
        let prepared = (|| -> Result<Value> {
            ensure!(
                (1..=200).contains(&task.len())
                    && id.len() == 24
                    && id.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && text.len() <= 4000
                    && (1..=80).contains(&name.len())
                    && (1..=MAX_PICTURE_BYTES).contains(&bytes.len()),
                "The image draft is invalid"
            );
            let transfer = random_id::<12>()?
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let offers = json!([{"name": name, "size": bytes.len(), "digest": URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))}]);
            let begin = json!({"what": "attachment-begin", "task": task, "id": id,
                "transfer": transfer, "files": offers});
            action_accepted(&self.act_until(begin, limit, &canceled)?)?;
            for (index, data) in bytes.chunks(PICTURE_CHUNK).enumerate() {
                let chunk = json!({"what": "attachment-chunk", "task": task, "id": id,
                    "transfer": transfer, "file": 0, "offset": index * PICTURE_CHUNK,
                    "data": URL_SAFE_NO_PAD.encode(data)});
                action_accepted(&self.act_until(chunk, limit, &canceled)?)?;
            }
            ensure!(
                !canceled() && Instant::now() < limit,
                "The image was not sent"
            );
            Ok(
                json!({"what": "send-message", "task": task, "id": id, "createdAt": now()?,
                "text": text, "transfer": transfer, "attachments": offers}),
            )
        })();
        let act = match prepared {
            Ok(act) => act,
            Err(error) => return PictureSubmission::Rejected(error.to_string()),
        };
        before_commit();
        match self.act_until(act, limit, &canceled) {
            Ok(reply) if reply["ok"] == true => PictureSubmission::Queued,
            Ok(reply) if reply["image_rejected"] == true => {
                PictureSubmission::Rejected(action_message(&reply).into())
            }
            _ => PictureSubmission::Unconfirmed,
        }
    }

    fn act_until(
        &mut self,
        act: Value,
        limit: Instant,
        canceled: &impl Fn() -> bool,
    ) -> Result<Value> {
        let n = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        let request = json!({"kind": "act", "at": now()?, "n": n, "act": act});
        let deadline = (Instant::now() + Duration::from_secs(10)).min(limit);
        let packet = self.seal_request(&request)?;
        self.relay.send_until(packet, deadline, canceled)?;
        self.wait_for_response(
            |value| value["kind"] == "acted" && value["n"] == n,
            deadline,
            canceled,
        )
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
        action_accepted(&reply)
    }

    fn query(&mut self, request: &Value, matches: impl Fn(&Value) -> bool) -> Result<Value> {
        self.send(request)?;
        self.wait_for_response(matches, Instant::now() + Duration::from_secs(15), &|| false)
    }

    fn wait_for_response(
        &mut self,
        matches: impl Fn(&Value) -> bool,
        deadline: Instant,
        canceled: &impl Fn() -> bool,
    ) -> Result<Value> {
        loop {
            ensure!(!canceled(), "The request was canceled");
            if let Some(note) = self.receive(deadline)?
                && matches(&note)
            {
                ensure!(!canceled(), "The request was canceled");
                return Ok(note);
            }
        }
    }

    pub(crate) fn send(&mut self, request: &Value) -> Result<()> {
        let packet = self.seal_request(request)?;
        self.relay.send(packet)
    }

    fn seal_request(&mut self, request: &Value) -> Result<crate::EncryptedBox> {
        self.initial_report = None;
        let mut request = request.clone();
        crate::stamp_device_protocol(&mut request);
        self.peer.seal(&request, &self.joined.roster, now()?)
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

fn action_accepted(reply: &Value) -> Result<()> {
    ensure!(reply["ok"] == true, "{}", action_message(reply));
    Ok(())
}

fn action_message(reply: &Value) -> &str {
    reply["message"]
        .as_str()
        .filter(|message| message.len() <= 1000)
        .unwrap_or("The host declined this action")
}

fn picture_chunk(value: &Value, offset: usize) -> Result<(PictureFormat, usize, Vec<u8>)> {
    let format = match value["type"].as_str() {
        Some("image/png") => PictureFormat::Png,
        Some("image/jpeg") => PictureFormat::Jpeg,
        _ => bail!("This image is unavailable"),
    };
    let size = value["size"]
        .as_u64()
        .filter(|size| (1..=MAX_PICTURE_BYTES as u64).contains(size))
        .context("This image is too large")? as usize;
    let data = value["data"]
        .as_str()
        .filter(|data| data.len() <= PICTURE_CHUNK * 4 / 3)
        .context("This image is unavailable")?;
    let bytes = URL_SAFE_NO_PAD.decode(data).context("Invalid image data")?;
    ensure!(
        offset < size && bytes.len() == PICTURE_CHUNK.min(size - offset),
        "Incomplete image data"
    );
    Ok((format, size, bytes))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_chunks_validate_format_size_and_payload_before_decoding() {
        let reply = json!({"type": "image/jpeg", "size": PICTURE_CHUNK + 3, "data": "AQID"});
        let (format, size, bytes) = picture_chunk(&reply, PICTURE_CHUNK).unwrap();
        assert!(format == PictureFormat::Jpeg);
        assert_eq!((size, bytes), (PICTURE_CHUNK + 3, vec![1, 2, 3]));
        assert!(picture_chunk(&reply, 0).is_err());
        assert!(picture_chunk(&reply, size).is_err());
        for (field, value) in [
            ("size", json!(MAX_PICTURE_BYTES + 1)),
            ("size", json!(0)),
            ("type", json!("image/svg+xml")),
            ("data", json!("@@@@")),
            ("data", json!("a".repeat(PICTURE_CHUNK * 4 / 3 + 1))),
        ] {
            let mut invalid = reply.clone();
            invalid[field] = value;
            assert!(picture_chunk(&invalid, PICTURE_CHUNK).is_err());
        }
    }
}
