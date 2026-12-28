mod details;
mod invite;
mod problem;
mod request;
mod standing;
mod task_launch;
mod way;
use crate::{
    Courier, Identity, JoinedDevice, PeerExchange, PeerMessage, RelayAuthorization, RelayEndpoint,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub use details::{DeviceYolo, SessionUsage, UsageLimit, YoloToken};
pub use invite::{DeviceInvite, InviteStep};
pub use problem::{NotShared, Refused};
use problem::{accepted, message};
pub use request::{AppSignIn, DevicePermission, DevicePrompt, DeviceRequest, DeviceReview};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_session::{AgentStatus, PairedQueue, TerminalNeed, whole::Refusal};
pub use way::{GaveWay, Patience, SessionListTimeout, Way};

#[derive(Clone, Deserialize)]
pub struct DeviceTask {
    pub key: String,
    pub title: String,
    pub folder: String,
    pub state: String,
    #[serde(default)]
    pub agent: String,
    #[serde(rename = "nativeProfileLabel", default)]
    pub profile_label: Option<String>,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: u64,
    #[serde(rename = "canRead", default)]
    pub can_read: bool,
    #[serde(default)]
    pub mine: bool,
    #[serde(rename = "canSend", default)]
    pub can_send: bool,
    #[serde(rename = "canStop", default)]
    pub can_stop: bool,
    /// Names the turn that Stop ends. An earlier host names none.
    #[serde(default)]
    turn: Option<String>,
    /// What the agent asks for on its own screen.
    #[serde(rename = "waitingFor", default)]
    waiting_for: Option<String>,
    #[serde(default)]
    pub pending: Vec<DeviceRequest>,
    /// It waits with a command that only its session shows. This device can
    /// say no.
    #[serde(
        default,
        rename = "nativeRefusal",
        deserialize_with = "details::refusal"
    )]
    pub refusal: Option<Refusal>,
    #[serde(rename = "remoteTerminal", default)]
    pub remote_terminal: bool,
    #[serde(rename = "nativePanes", default)]
    pub native_panes: Option<Vec<DevicePane>>,
    #[serde(default, rename = "nativeLinkedTask")]
    pub linked_task: bool,
    #[serde(default, rename = "nativeOpenTask")]
    pub open_task: Option<bool>,
    #[serde(default, rename = "nativeNotice")]
    pub notice: Option<togle_session::DeviceNotice>,
    /// Its agent runs in a window that Togle did not open, so other devices
    /// only read along.
    #[serde(default, rename = "nativeElsewhere")]
    pub elsewhere: bool,
    /// Someone archived it on its computer.
    #[serde(default, rename = "nativeArchived")]
    pub archived: bool,
    #[serde(default)]
    background: bool,
    /// The last words of the session, from a computer that shares no more.
    #[serde(default)]
    line: Option<String>,
    #[serde(default, deserialize_with = "details::yolo")]
    pub yolo: Option<DeviceYolo>,
    #[serde(flatten)]
    signs: standing::Signs,
}

impl DeviceTask {
    /// Whether the agent still waits with the request of this name.
    pub fn waits_with(&self, request: &str) -> bool {
        waits_with(self.pending.iter(), self.refusal.as_ref(), request)
    }

    /// A conversation that nobody runs now, as far as its computer knows.
    pub fn is_saved(&self) -> bool {
        self.can_read && !self.mine && !self.elsewhere && rests(&self.state)
    }
}

fn waits_with<'a>(
    mut pending: impl Iterator<Item = &'a DeviceRequest>,
    refusal: Option<&Refusal>,
    request: &str,
) -> bool {
    pending.any(|asked| asked.id == request)
        || refusal.is_some_and(|refusal| refusal.request == request)
}

/// A saved turn may retain its outcome. The owner and the continuation
/// offer still decide whether the conversation can actually reopen.
pub fn rests(state: &str) -> bool {
    matches!(
        reported_status(state),
        Some(AgentStatus::Stopped | AgentStatus::Idle | AgentStatus::Ready | AgentStatus::Failed)
    )
}

/// A newer host may add states. Unknown values must not turn known work
/// into idle or prevent the terminal from displaying its screen.
pub fn reported_status(state: &str) -> Option<AgentStatus> {
    let status = AgentStatus::from_report(state, false);
    (status.as_str() == state || matches!(state, "running" | "ended" | "error")).then_some(status)
}

#[derive(Clone, Deserialize)]
pub struct DevicePane {
    pub id: String,
    pub label: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct DeviceTasks {
    pub tasks: Vec<DeviceTask>,
    #[serde(default, rename = "nativeSessionPage")]
    pub history: Option<togle_session::SessionPage>,
    #[serde(default, rename = "nativeProjectTasks")]
    pub project_tasks: bool,
    #[serde(default, rename = "nativeProjectInbox")]
    pub project_inbox: bool,
    #[serde(default, rename = "nativeOpenInbox")]
    pub open_inbox: Option<usize>,
    #[serde(default, rename = "nativeProjectCalendar")]
    pub project_calendar: bool,
    #[serde(default, rename = "nativeAgentSetup")]
    pub agent_setup: bool,
    #[serde(default, rename = "nativeAgentUsage")]
    pub agent_usage: Option<togle_session::AgentUsage>,
    #[serde(default, rename = "nativeGeniQueries")]
    geni_queries: bool,
    /// Whether the limits of its accounts may show here.
    #[serde(default, rename = "agentUsage")]
    usage_shared: Option<bool>,
    /// What this phone may do there, only to show it. None from an older host.
    #[serde(default, rename = "nativeAccess", deserialize_with = "details::rights")]
    pub access: Option<togle_session::PairedPhone>,
}

/// A delayed reply for a different page must not replace the page someone
/// selected. Hosts without paging still provide their normal list.
pub fn matches_session_window(report: &Value, window: togle_session::SessionWindow) -> bool {
    report["nativeSessionPage"].is_null()
        || report["nativeSessionPage"]["page"].as_u64() == Some(u64::from(window.page))
}

/// Validate identity across the complete report before either client picks a
/// session. A duplicate root or a shell shared by two items is ambiguous even
/// when one of the rows would be hidden by a display filter.
pub fn session_rows(report: &Value) -> Result<&[Value]> {
    let rows = report["tasks"]
        .as_array()
        .filter(|rows| rows.len() <= 128)
        .context("Invalid paired session list")?;
    let mut seen = std::collections::BTreeSet::new();
    for row in rows {
        let key = row["key"].as_str().context("Missing session key")?;
        ensure!(
            !key.trim().is_empty()
                && key.len() <= 200
                && !key.chars().any(char::is_control)
                && seen.insert(key),
            "Invalid or repeated session key"
        );
        if !row["nativeProfileLabel"].is_null() {
            ensure!(
                row["nativeProfileLabel"]
                    .as_str()
                    .is_some_and(togle_session::AgentProfile::valid_shared_name),
                "Invalid account nickname"
            );
        }
        if row["nativePanes"].is_null() {
            continue;
        }
        let panes = row["nativePanes"]
            .as_array()
            .context("Invalid terminal list")?;
        ensure!(
            panes.len() < togle_session::MAX_TERMINAL_PANES
                && (panes.is_empty() || row["remoteTerminal"] == true),
            "Unexpected extra terminals"
        );
        for pane in panes {
            let id = pane["id"].as_str().context("Missing terminal key")?;
            let label = pane["label"].as_str().unwrap_or_default();
            ensure!(
                togle_session::SharedTerminalPane::valid_parts(id, label) && seen.insert(id),
                "Invalid or repeated terminal key"
            );
        }
    }
    Ok(rows)
}

impl DeviceTask {
    /// Its device does not answer. Old news can't say that an agent works or
    /// waits, and it lets nobody act.
    pub fn go_offline(&mut self) {
        self.state = "offline".into();
        self.can_stop = false;
        self.waiting_for = None;
        self.pending.clear();
        self.notice = None;
        if let Some(yolo) = &mut self.yolo {
            yolo.token = None;
        }
    }

    pub fn accepts_replies(&self) -> bool {
        self.mine && self.can_send && !self.elsewhere
    }
}

impl DeviceTasks {
    /// Someone can keep the limits of their accounts on that computer.
    pub fn shares_limits(&self) -> bool {
        self.usage_shared != Some(false)
    }

    fn from_reply(reply: Value) -> Result<Self> {
        session_rows(&reply)?;
        let can_act = reply["canAct"] != false;
        let mut tasks: DeviceTasks =
            serde_json::from_value(reply).context("The host sent an invalid session list")?;
        tasks.tasks.retain(|task| !task.background);
        if !tasks.project_inbox || tasks.open_inbox.is_some_and(|n| n > 40) {
            tasks.open_inbox = None;
        }
        ensure!(
            tasks
                .agent_usage
                .as_ref()
                .is_none_or(togle_session::AgentUsage::valid),
            "The host sent invalid agent usage"
        );
        for task in &mut tasks.tasks {
            task.can_read |= task.mine;
            if !can_act || task.elsewhere {
                task.mine = false;
                task.can_send = false;
                task.can_stop = false;
                task.pending.clear();
            }
            if task.elsewhere {
                task.remote_terminal = false;
                task.native_panes = None;
            }
            task.yolo = task.yolo.filter(|_| task.mine);
            task.notice = task.notice.filter(|notice| {
                tasks.geni_queries
                    && task.mine
                    && task.remote_terminal
                    && task.state == "waiting"
                    && task.key == notice.id.session.to_string()
                    && !task.agent.eq_ignore_ascii_case("terminal")
            });
            task.linked_task &= tasks.project_tasks;
            if !task.linked_task {
                task.open_task = None;
            }
        }
        ensure!(
            tasks.tasks.iter().all(|task| task.title.len() <= 2000
                && task.folder.len() <= 512
                && task.agent.len() <= 256
                && task.state.len() <= 64),
            "The host sent an invalid session"
        );
        Ok(tasks)
    }
}

#[derive(Clone, Deserialize)]
pub struct ProjectTasks {
    pub tasks: Vec<togle_session::PairedProjectTask>,
    pub scheduled: Vec<ProjectSchedule>,
    #[serde(default)]
    pub schedule_setup: Option<togle_session::schedules::Setup>,
    #[serde(default)]
    pub task_start: Option<togle_session::task_launch::Offer>,
    /// The goals in the shared folder. None from a host without them.
    #[serde(default)]
    pub plans: Option<togle_session::plans::Plans>,
    /// Present when this phone may add to-dos there.
    #[serde(default)]
    pub task_add: Option<togle_session::ProjectTaskOffer>,
}

pub use standing::Standing;
pub use togle_session::schedules::remote::ProjectSchedule;

pub use togle_session::group_reports::{
    ProjectCalendar, ProjectEvent, ProjectInbox, ProjectInboxAgent, ProjectInboxItem,
    ProjectPrepare,
};
/// Local dismissal stores an opaque key, never the shared Inbox text.
pub fn inbox_suggestion_key(item: &ProjectInboxItem, device: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut key = Sha256::new();
    for part in [device, &item.source, &item.title, &item.next] {
        key.update((part.len() as u64).to_be_bytes());
        key.update(part.as_bytes());
    }
    format!("{:x}", key.finalize())
}

#[derive(Default, Deserialize)]
pub struct DeviceChat {
    #[serde(default)]
    pub native_terminal: Option<bool>,
    #[serde(default, rename = "native_continue")]
    pub continuation: Option<togle_session::CliContinuation>,
    /// Its agent runs it without a window. Togle can open its screen.
    #[serde(default, rename = "native_background")]
    pub background: bool,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub working: Option<bool>,
    #[serde(default)]
    pub progress: Option<String>,
    pub task: String,
    pub activity: Vec<ChatLine>,
    #[serde(default, rename = "canSend")]
    pub can_send: Option<bool>,
    #[serde(default, rename = "canStop")]
    can_stop: Option<bool>,
    /// Names the turn that Stop ends. An earlier host names none.
    #[serde(default)]
    turn: Option<String>,
    /// Stop was pressed and the turn has not ended yet.
    #[serde(default, rename = "native_stopping")]
    pub stopping: bool,
    /// A new message would wait until the agent can take it.
    #[serde(default, rename = "native_holds")]
    pub holds: bool,
    #[serde(default, rename = "waitingFor")]
    waiting_for: Option<String>,
    /// The messages that the host holds for its agent.
    #[serde(default, deserialize_with = "readable_queue")]
    pub queue: Option<PairedQueue>,
    #[serde(default)]
    pub pending: Option<Vec<DeviceRequest>>,
    /// The agent waits with a command that only its session shows.
    #[serde(
        default,
        rename = "native_refusal",
        deserialize_with = "details::refusal"
    )]
    pub refusal: Option<Refusal>,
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
    #[serde(default)]
    pub native_quotes: bool,
    #[serde(default)]
    pub conversation: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "details::usage")]
    pub usage: Option<SessionUsage>,
    #[serde(default, deserialize_with = "details::prompt")]
    prompt: Option<ChatLine>,
}

/// A queue that this version cannot show must not hide the conversation.
fn readable_queue<'de, D: Deserializer<'de>>(input: D) -> Result<Option<PairedQueue>, D::Error> {
    let queue = serde_json::from_value(Value::deserialize(input)?);
    Ok(queue.ok().filter(PairedQueue::valid))
}

impl DeviceChat {
    /// The conversation of a session that this phone has not read yet.
    pub fn unread(task: &str) -> Self {
        Self {
            task: task.to_owned(),
            ..Self::default()
        }
    }

    /// This phone kept the conversation from an earlier visit. How its agent
    /// stands comes from the list of sessions, which is newer.
    pub fn follow_session(&mut self, row: &DeviceTask) {
        self.state = Some(row.state.clone());
        self.can_send = Some(row.can_send);
        self.can_stop = Some(row.can_stop);
        self.turn.clone_from(&row.turn);
        self.waiting_for.clone_from(&row.waiting_for);
        self.pending = Some(row.pending.clone());
        self.refusal.clone_from(&row.refusal);
        self.working = None;
        self.progress = None;
        self.stopping = false;
        self.queue = None;
    }

    /// Apply the current Chat report to this one session. Remote actions
    /// still need a current grant and the owning host's confirmation.
    pub fn update_session(&self, tasks: &mut [DeviceTask]) {
        let Some(row) = tasks
            .iter_mut()
            .find(|row| row.key == self.task && row.can_read)
        else {
            return;
        };
        let status = self
            .state
            .as_deref()
            .and_then(reported_status)
            .map(|status| {
                let pending = self
                    .pending
                    .as_ref()
                    .is_some_and(|requests| !requests.is_empty());
                AgentStatus::from_report(status.as_str(), pending)
            });
        if row.elsewhere {
            // Only the list of sessions says when someone closed it there.
            if let Some(status) = status.filter(|status| *status != AgentStatus::Stopped) {
                row.observe_status(status);
            }
            return;
        }
        if let Some(available) = self.native_terminal {
            row.remote_terminal = available;
            if !available {
                row.native_panes = None;
            }
        }
        if let Some(status) = status {
            row.observe_status(status);
            // Failed and ready can also be outcomes of a still-open CLI.
            // Only a current continuation offer identifies a saved turn.
            if status == AgentStatus::Stopped
                || (!self.background && self.continue_offer().is_some())
            {
                row.mine = false;
            } else if status != AgentStatus::Offline && self.can_send == Some(true) {
                row.mine = true;
            }
        }
        if let Some(send) = self.can_send {
            row.can_send = send;
        }
        if let Some(stop) = self.can_stop {
            row.can_stop = stop;
            row.turn.clone_from(&self.turn);
            row.waiting_for.clone_from(&self.waiting_for);
        }
        if let Some(pending) = &self.pending {
            row.pending.clone_from(pending);
            row.refusal.clone_from(&self.refusal);
        }
    }

    /// Whether the agent still waits with the request of this name.
    pub fn waits_with(&self, request: &str) -> bool {
        waits_with(
            self.pending.iter().flatten(),
            self.refusal.as_ref(),
            request,
        )
    }

    /// The agent works on a turn that this phone may end.
    pub fn can_stop(&self, row: Option<&DeviceTask>) -> bool {
        self.can_send != Some(false)
            && self
                .can_stop
                .unwrap_or_else(|| row.is_some_and(|row| row.can_stop && row.can_send))
    }

    /// Ends the turn that is on this page, and no later one.
    pub fn stop(&self, row: Option<&DeviceTask>) -> DeviceAction {
        let turn = match self.can_stop {
            Some(_) => self.turn.as_ref(),
            None => row.and_then(|row| row.turn.as_ref()),
        };
        DeviceAction::Stop {
            turn: turn.cloned(),
        }
    }

    /// What the agent asks for on its own screen, when no card here can
    /// answer it.
    pub fn asks(&self, row: Option<&DeviceTask>) -> Option<TerminalNeed> {
        let state = self.state.as_deref();
        let waits = state.or(row.map(|row| row.state.as_str())) == Some("waiting");
        let requests = self.pending.as_deref();
        let requests = requests.or(row.map(|row| row.pending.as_slice()));
        let reason = self.waiting_for.as_deref();
        let reason = reason.or(row.and_then(|row| row.waiting_for.as_deref()));
        (waits && requests.is_none_or(<[_]>::is_empty)).then(|| TerminalNeed::reported(reason))
    }

    pub fn continue_offer(&self) -> Option<&togle_session::CliContinuation> {
        let rests = self.working == Some(false) && self.state.as_deref().is_some_and(rests);
        self.continuation.as_ref().filter(|offer| {
            // An agent without a window goes on while its screen opens.
            (rests || self.background)
                && self.can_send == Some(false)
                && self.pending.as_ref().is_some_and(Vec::is_empty)
                && offer.valid_for(self.conversation.as_deref())
        })
    }

    /// Use the long-lived conversation identity for device-local state.
    /// Older hosts only provide the task key.
    pub fn draft_key(&self) -> String {
        Self::draft_key_for(&self.task, self.conversation.as_deref())
    }
    pub fn draft_key_for(task: &str, conversation: Option<&str>) -> String {
        conversation.map_or_else(|| task.to_owned(), |tag| format!("thread/{tag}"))
    }
    pub fn supports_quotes(&self) -> bool {
        // The original protocol supports the separate quote field.
        // Only early native hosts with receipts predate it.
        self.native_quotes || self.receipts.is_none()
    }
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

#[derive(Clone)]
pub enum DeviceAction {
    Continue(togle_session::CliContinuation),
    Send {
        id: String,
        /// When someone first sent it. The host refuses an old message, and
        /// it takes a repeated one only once.
        at: u64,
        text: String,
        quote: Option<togle_session::Quote>,
    },
    /// Ends the turn that the person saw.
    Stop {
        turn: Option<String>,
    },
    SendQueued {
        revision: String,
    },
    RemoveQueued {
        revision: String,
        index: usize,
    },
    Choice {
        request: String,
        index: usize,
    },
    Answer(togle_session::QuestionAnswer),
    Decide {
        request: String,
        approval: String,
        allow: bool,
    },
    /// Changes whether the agent may act without asking.
    Yolo {
        enabled: bool,
        token: YoloToken,
    },
}

impl DeviceAction {
    pub fn reply(text: String) -> Result<Self> {
        Self::reply_with_quote(text, None)
    }

    pub fn reply_with_quote(text: String, quote: Option<togle_session::Quote>) -> Result<Self> {
        let id = random_id::<12>()?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let at = now()?;
        Ok(Self::Send {
            id,
            at,
            text,
            quote,
        })
    }

    /// What the host reads. It checks every action again before it acts.
    fn request(self, task: &str, conversation: Option<&str>) -> Result<Value> {
        ensure!((1..=200).contains(&task.len()), "Invalid conversation ID");
        let queued = |revision: &str| {
            ensure!(
                PairedQueue::valid_revision(revision),
                "The queue changed. Check it and try again."
            );
            Ok(())
        };
        let mut act = match self {
            Self::Continue(offer) => {
                ensure!(
                    offer.valid_for(conversation),
                    "Refresh the saved session before continuing"
                );
                offer.action(task)
            }
            Self::Send {
                id,
                at,
                text,
                quote,
            } => {
                ensure!(
                    !text.trim().is_empty() && togle_session::quote::fits_reply(&text),
                    "Enter a message up to 4,000 characters"
                );
                togle_session::quote::send_message(task, &id, at, &text, quote.as_ref())
            }
            Self::Stop { turn } => togle_session::stop_turn(task, turn.as_deref()),
            Self::SendQueued { revision } => {
                queued(&revision)?;
                json!({"what": "manage-queue", "task": task, "revision": revision, "action": "send"})
            }
            Self::RemoveQueued { revision, index } => {
                queued(&revision)?;
                ensure!(
                    index < PairedQueue::MOST,
                    "That message is no longer queued."
                );
                json!({"what": "manage-queue", "task": task, "revision": revision,
                    "action": "remove", "index": index})
            }
            Self::Choice { request, index } => {
                ensure!(
                    (1..=200).contains(&request.len()) && index < 10,
                    "Invalid answer"
                );
                json!({"what": "reply-choice", "task": task, "request": request, "choice": index})
            }
            Self::Answer(answer) => {
                ensure!(
                    answer.valid(),
                    "Check the current question and your answer."
                );
                answer.action(task)
            }
            Self::Decide {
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
            Self::Yolo { enabled, token } => {
                let token = std::str::from_utf8(&token);
                let token = token.context("Check the session before trying again.")?;
                json!({"what": "set-yolo", "task": task, "enabled": enabled, "token": token})
            }
        };
        if let Some(tag) = conversation {
            act["conversation"] = json!(tag);
        }
        Ok(act)
    }
}

#[derive(Clone, Deserialize)]
pub struct ChatLine {
    #[serde(default)]
    pub queued: bool,
    #[serde(flatten)]
    pub meta: togle_session::ChatMeta,
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub attachments: Vec<ChatAttachment>,
    /// Another session wrote it. One that this version cannot read is left
    /// out, and the rest of the chat still shows.
    #[serde(default, deserialize_with = "sender")]
    pub sender: Option<Box<togle_session::collab::Party>>,
}

fn sender<'de, D>(line: D) -> Result<Option<Box<togle_session::collab::Party>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let sender = serde_json::Value::deserialize(line)?;
    let sender: Option<togle_session::collab::Party> = serde_json::from_value(sender).ok();
    Ok(sender.filter(|party| party.valid()).map(Box::new))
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
    pub quote: Option<&'a togle_session::Quote>,
    pub conversation: Option<&'a str>,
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
    idle_peers: BTreeMap<String, (Instant, PeerExchange)>,
    membership_changed: Changed,
    initial_report: Option<DeviceTasks>,
    /// A foreground request can share the open terminal's relay. Keep its
    /// in-flight receipts and unsolicited output on the terminal stream.
    pub(crate) terminal: Option<Box<crate::terminal::Listening>>,
    session_window: togle_session::SessionWindow,
    geni_queries: bool,
    way: Way,
}

const REGROUPED: &str = "Your group of devices changed. Refresh your devices.";

/// What came in from the relay for this device.
enum Arrived {
    Nothing,
    Note(Value),
    /// The managing computer changed the group. This connection has the new book.
    Membership,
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
        Self::connect_by(
            endpoint,
            local,
            joined,
            remote,
            account_access,
            Patience::default(),
            membership_changed,
        )
    }

    pub fn connect_by(
        endpoint: &RelayEndpoint,
        local: Identity,
        joined: JoinedDevice,
        remote: String,
        account_access: &str,
        patience: impl Into<Patience>,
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
        Self {
            local,
            joined,
            remote,
            relay,
            peer,
            idle_peers: BTreeMap::new(),
            membership_changed: Box::new(membership_changed),
            initial_report: None,
            terminal: None,
            session_window: Default::default(),
            geni_queries: false,
            way: Way::default(),
        }
        .establish(patience.into())
    }

    /// Switch the foreground peer on a single authenticated relay connection.
    /// Only live peer channels are kept. Every switch obtains a new capability
    /// report from that host, even when its existing channel is still ready.
    pub fn select_device(self, remote: String) -> Result<Self> {
        self.select_device_by(remote, Patience::default())
    }

    /// A request that gives way hands back the connection. It is turned to no
    /// device then, and the next one has to select its own.
    pub fn select_device_by(
        mut self,
        remote: String,
        patience: impl Into<Patience>,
    ) -> Result<Self> {
        let devices = self.relay.roster()?;
        let at = now()?;
        let available = |id: &str| {
            devices.iter().any(|device| {
                device.online
                    && device.device == id
                    && self
                        .joined
                        .roster
                        .trusted(id, at)
                        .is_some_and(|pass| pass.role == device.kind)
            })
        };
        ensure!(available(&remote), "This host is offline");
        self.idle_peers.retain(|id, (used, peer)| {
            used.elapsed() < Duration::from_secs(60) && peer.ready() && available(id)
        });
        let next = if let Some((_, peer)) = self.idle_peers.remove(&remote) {
            peer
        } else {
            let (peer, hello) = PeerExchange::begin(&self.local, &self.joined.roster, &remote, at)?;
            self.relay.send(hello)?;
            peer
        };
        let old = std::mem::replace(&mut self.peer, next);
        if old.ready() && available(&self.remote) {
            self.idle_peers
                .insert(self.remote.clone(), (Instant::now(), old));
        }
        self.remote = remote;
        self.initial_report = None;
        self.session_window = Default::default();
        self.geni_queries = false;
        self.establish(patience.into())
    }

    fn establish(mut self, patience: Patience) -> Result<Self> {
        let limit = patience.until;
        self.way = patience.way;
        let deadline = limit.unwrap_or_else(|| Instant::now() + Duration::from_secs(22));
        let mut sent = Instant::now();
        while !self.peer.ready() {
            if self.way.is_given() {
                return Ok(self);
            }
            self.receive(deadline)?;
            if !self.peer.ready() && sent.elapsed() >= Duration::from_secs(2) {
                let hello = self.peer.greet(&self.joined.roster, now()?)?;
                self.relay.send(hello)?;
                sent = Instant::now();
            }
        }
        // A read-only request establishes the wire version before sending any action.
        match self.session_report(limit) {
            Ok(report) => self.initial_report = Some(report),
            Err(error) if error.is::<GaveWay>() => {}
            Err(error) => return Err(error),
        }
        Ok(self)
    }

    /// Lets the next requests give way, or ends that.
    pub fn gives_way(&mut self, way: Way) {
        self.way = way;
    }

    /// The page is specific to this device. Reuse the handshake list only
    /// if it already covers the requested window or the host lacks paging.
    pub fn session_window(&mut self, window: togle_session::SessionWindow) {
        if let Some(report) = &self.initial_report
            && let Some(history) = report.history
            && (history.page != window.page
                || window.focus.is_some_and(|id| {
                    !report
                        .tasks
                        .iter()
                        .any(|row| row.key.parse::<u64>().ok() == Some(id))
                }))
        {
            self.initial_report = None;
        }
        self.session_window = window;
    }

    pub fn tasks(&mut self) -> Result<DeviceTasks> {
        match self.initial_report.take() {
            Some(report) => Ok(report),
            None => self.session_report(None),
        }
    }

    pub fn poll_tasks(&mut self, deadline: Instant) -> Result<DeviceTasks> {
        match self.initial_report.take() {
            Some(report) => Ok(report),
            None => self.session_report(Some(deadline)),
        }
    }

    fn session_report(&mut self, limit: Option<Instant>) -> Result<DeviceTasks> {
        let window = self.session_window;
        let request = json!({"kind": "want", "at": now()?, "greeting": true, "nativeAgentUsage": true, "nativeBadges": true,
            "nativeSessionWindow": window});
        let reply = self
            .query_by(&request, limit, |note| {
                note["kind"] == "tasks" && matches_session_window(note, window)
            })
            .map_err(|error| {
                if error.is::<way::ReplyTimeout>() {
                    error.context(SessionListTimeout)
                } else {
                    error
                }
            })?;
        let tasks = DeviceTasks::from_reply(reply)?;
        self.geni_queries = tasks.geni_queries;
        Ok(tasks)
    }

    pub fn project_tasks(&mut self) -> Result<ProjectTasks> {
        self.project_tasks_for_review(None)
    }
    pub fn project_tasks_for_review(&mut self, grant: Option<&str>) -> Result<ProjectTasks> {
        let mut report: ProjectTasks = self.project_report("project-tasks", grant)?;
        // A plan that this phone can't read is left out. The tasks still show.
        if let Some(plans) = &mut report.plans {
            plans.plans.retain(togle_session::plans::Plan::valid);
            plans.plans.truncate(togle_session::plans::LISTED);
        }
        ensure!(
            report.tasks.len() <= 32
                && report.scheduled.len() <= togle_session::schedules::JOB_LIMIT,
            "The project task list is too large"
        );
        let mut ids = std::collections::BTreeSet::new();
        ensure!(
            report
                .tasks
                .iter()
                .all(|task| task.valid() && ids.insert(task.id)),
            "Invalid shared project task"
        );
        ensure!(
            report.task_start.as_ref().is_none_or(|offer| offer.valid()),
            "Invalid project agent offer"
        );
        ensure!(
            togle_session::schedules::remote::valid(
                &report.scheduled,
                report.schedule_setup.as_ref()
            ),
            "Invalid project schedule"
        );
        Ok(report)
    }

    pub fn manage_schedule(
        &mut self,
        change: &togle_session::schedules::Manage,
    ) -> Result<Option<Box<togle_session::schedules::Create>>> {
        use togle_session::schedules::{ManagedReply, Management, Outcome};
        let inspect = matches!(&change.action, Management::Inspect);
        ensure!(change.job.target.valid(), "Invalid project schedule");
        let value = self.native_request("native-manage-schedule", serde_json::to_value(change)?)?;
        match serde_json::from_value::<ManagedReply>(value)? {
            ManagedReply::Draft(task)
                if inspect && task.grant == change.job.grant && task.validate().is_ok() =>
            {
                Ok(Some(task))
            }
            ManagedReply::Done(Outcome::Saved) if !inspect => Ok(None),
            ManagedReply::Done(outcome) => {
                outcome.check().map_err(anyhow::Error::msg)?;
                anyhow::bail!("The computer did not confirm that schedule.")
            }
            _ => anyhow::bail!("Could not load this schedule. Check the latest list."),
        }
    }

    pub fn create_schedule(&mut self, create: &togle_session::schedules::Create) -> Result<()> {
        ensure!(create.validate().is_ok(), "Invalid schedule");
        let reply = self.native_request("native-create-schedule", serde_json::to_value(create)?)?;
        serde_json::from_value::<togle_session::schedules::Outcome>(reply)?
            .check()
            .map_err(anyhow::Error::msg)
    }

    /// The runs of a schedule before the ones in its details. Its computer
    /// says there that it has some. None means that this device may no longer
    /// read them.
    pub fn earlier_runs(
        &mut self,
        query: &togle_session::schedules::RunsQuery,
    ) -> Result<Option<togle_session::schedules::Runs>> {
        ensure!(query.target.valid(), "Invalid project schedule");
        let reply = self.native_request("native-schedule-runs", serde_json::to_value(query)?)?;
        let runs: Option<togle_session::schedules::Runs> = serde_json::from_value(reply)?;
        ensure!(
            runs.as_ref().is_none_or(|runs| runs.valid()),
            "Invalid schedule runs"
        );
        Ok(runs)
    }

    pub fn change_schedule(&mut self, change: &togle_session::schedules::Change) -> Result<()> {
        ensure!(change.target.valid(), "Invalid project schedule");
        let response =
            self.native_request("native-schedule-change", serde_json::to_value(change)?)?;
        serde_json::from_value::<togle_session::schedules::Outcome>(response)?
            .check()
            .map_err(anyhow::Error::msg)
    }

    pub fn change_project_task(&mut self, change: &togle_session::ProjectTaskChange) -> Result<()> {
        ensure!(change.valid(), "Invalid task change");
        let response = self.native_request("native-task-change", serde_json::to_value(change)?)?;
        serde_json::from_value::<togle_session::ProjectTaskResult>(response)?
            .check()
            .map_err(anyhow::Error::msg)
    }

    /// Adds a to-do on a computer that offered it. No agent starts.
    pub fn add_project_task(
        &mut self,
        add: &togle_session::ProjectTaskAdd,
    ) -> Result<togle_session::ProjectTaskAddResult> {
        ensure!(
            add.valid(),
            "Check the task name and details, then try again."
        );
        let response = self.native_request("native-add-task", serde_json::to_value(add)?)?;
        let result: togle_session::ProjectTaskAddResult = serde_json::from_value(response)?;
        result.check().map_err(anyhow::Error::msg)?;
        Ok(result)
    }

    /// Reads or changes the goals of a computer. It checks the right to start
    /// work before any change.
    pub fn plans(
        &mut self,
        command: &togle_session::plans::Command,
    ) -> Result<togle_session::plans::Answer> {
        let response = self.native_request("native-plans", serde_json::to_value(command)?)?;
        let answer: togle_session::plans::Answer = serde_json::from_value(response)?;
        ensure!(answer.valid(), "The host sent an invalid plan");
        Ok(answer)
    }

    pub fn project_inbox(&mut self) -> Result<Vec<ProjectInboxItem>> {
        Ok(self.inbox()?.items)
    }

    pub fn inbox(&mut self) -> Result<ProjectInbox> {
        let report: ProjectInbox = self.project_report("project-inbox", None)?;
        ensure!(report.valid(), "Invalid Inbox report");
        Ok(report)
    }

    pub fn service_agent(
        &mut self,
        request: &togle_session::service_agents::Request,
    ) -> Result<togle_session::service_agents::Response> {
        ensure!(request.valid(), "Refresh the service review.");
        ensure!(
            self.joined
                .roster
                .trusted(&self.remote, now()?)
                .is_some_and(|pass| pass.role.can_host()),
            "Choose a computer or VPS."
        );
        let response = serde_json::from_value(
            self.native_request("native-service-agent", serde_json::to_value(request)?)?,
        )?;
        ensure!(request.accepts(&response), "Invalid service agent response");
        Ok(response)
    }

    pub fn inbox_chat(
        &mut self,
        request: &togle_session::DeviceInboxRequest,
    ) -> Result<togle_session::DeviceInboxResult> {
        let response = self.native_request("native-inbox", serde_json::to_value(request)?)?;
        Ok(serde_json::from_value(response)?)
    }

    pub fn project_calendar(&mut self) -> Result<ProjectCalendar> {
        let report: ProjectCalendar = self.project_report("project-calendar", None)?;
        ensure!(report.valid(), "Invalid shared calendar report");
        Ok(report)
    }

    fn project_report<T: serde::de::DeserializeOwned>(
        &mut self,
        kind: &str,
        review: Option<&str>,
    ) -> Result<T> {
        let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        let response = format!("{kind}-report");
        let mut request = json!({"kind": kind, "n": id, "at": now()?});
        if let Some(grant) = review {
            ensure!(
                kind == "project-tasks"
                    && grant.len() == 32
                    && grant.bytes().all(|b| b.is_ascii_hexdigit()),
                "Reopen Scheduled to review the worker."
            );
            request["nativeScheduleReview"] = json!(grant);
        }
        // A missing source should not stall every other Inbox or agenda.
        let limit = matches!(kind, "project-inbox" | "project-calendar")
            .then(|| Instant::now() + Duration::from_secs(5));
        let reply = self.query_by(&request, limit, |note| {
            note["kind"] == response && note["n"] == id
        })?;
        ensure!(
            reply["allowed"] == true,
            "This phone cannot view this part of the project"
        );
        serde_json::from_value(reply).context("The host returned an invalid project report")
    }

    pub fn agent_setup(&mut self, request: Value) -> Result<Value> {
        self.native_request("native-agent-setup", request)
    }

    pub fn prepare_meeting(
        &mut self,
        target: togle_session::group_reports::Preparation,
    ) -> Result<Value> {
        ensure!(target.valid(), "Refresh this meeting before preparing it.");
        self.native_request("native-meeting-chat", target.request())
    }

    /// Sends a calendar change that someone confirmed on its review, or asks
    /// what came of one.
    pub fn change_meeting(
        &mut self,
        request: &togle_session::planner::phone::DeviceMeetingChange,
    ) -> Result<togle_session::planner::phone::DeviceMeetingChanged> {
        let response =
            self.native_request("native-meeting-change", serde_json::to_value(request)?)?;
        Ok(serde_json::from_value(response)?)
    }

    pub fn geni(&mut self, request: Value) -> Result<Value> {
        ensure!(
            self.joined
                .roster
                .trusted(&self.remote, now()?)
                .is_some_and(|pass| pass.role.can_host()),
            "Choose a paired computer or VPS for Geni."
        );
        ensure!(
            self.geni_queries,
            "This host does not support Ask Geni on a phone"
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
        let limit = match kind {
            "native-service-agent" if note["request"]["confirm"].is_null() => {
                Some(Instant::now() + Duration::from_secs(8))
            }
            "native-geni" if note["request"]["operation"] == "status" => {
                Some(Instant::now() + Duration::from_secs(5))
            }
            _ => None,
        };
        let reply = self.query_by(&note, limit, |note| {
            note["kind"] == report && note["n"] == nonce
        })?;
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
        let (id, request) = chat_request(task, before)?;
        let reply = self.query(&request, |note| {
            note["kind"] == "phone-report" && note["n"] == id
        })?;
        chat_report(task, &reply)
    }

    /// `most` is the size that this device still takes, when it wants less
    /// than a computer may send.
    pub fn picture(
        &mut self,
        task: &str,
        picture: &str,
        most: Option<usize>,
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
                ensure!(
                    most.is_none_or(|most| chunk_size <= most),
                    "This image is too large"
                );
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
            quote,
            conversation,
            name,
            bytes,
        } = reply;
        let limit = Instant::now() + UPLOAD_TIMEOUT;
        let prepared = (|| -> Result<Value> {
            ensure!(
                (1..=200).contains(&task.len())
                    && id.len() == 24
                    && id.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && togle_session::quote::fits_reply(text)
                    && (quote.is_none() || !text.trim().is_empty())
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
            accepted(&self.act_until(begin, limit, &canceled)?)?;
            for (index, data) in bytes.chunks(PICTURE_CHUNK).enumerate() {
                let chunk = json!({"what": "attachment-chunk", "task": task, "id": id,
                    "transfer": transfer, "file": 0, "offset": index * PICTURE_CHUNK,
                    "data": URL_SAFE_NO_PAD.encode(data)});
                accepted(&self.act_until(chunk, limit, &canceled)?)?;
            }
            ensure!(
                !canceled() && Instant::now() < limit,
                "The image was not sent"
            );
            let mut act = togle_session::quote::send_message(task, id, now()?, text, quote);
            if let Some(tag) = conversation {
                act["conversation"] = json!(tag);
            }
            act["transfer"] = json!(transfer);
            act["attachments"] = offers;
            Ok(act)
        })();
        let act = match prepared {
            Ok(act) => act,
            Err(error) => return PictureSubmission::Rejected(error.to_string()),
        };
        before_commit();
        match self.act_until(act, limit, &canceled) {
            Ok(reply) if reply["ok"] == true => PictureSubmission::Queued,
            Ok(reply) if reply["image_rejected"] == true => {
                PictureSubmission::Rejected(message(&reply).into())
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
        self.act_in(task, None, action)
    }

    pub fn act_in(
        &mut self,
        task: &str,
        conversation: Option<&str>,
        action: DeviceAction,
    ) -> Result<()> {
        // What this device finds wrong itself never leaves it.
        let act = action
            .request(task, conversation)
            .map_err(|error| Refused(error.to_string()))?;
        let at = now()?;
        let n = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
        let reply = self
            .query(
                &json!({"kind": "act", "at": at, "n": n, "act": act}),
                |value| value["kind"] == "acted" && value["n"] == n,
            )
            .context("The computer did not confirm this action. Check the conversation before trying again.")?;
        accepted(&reply)
    }

    fn query(&mut self, request: &Value, matches: impl Fn(&Value) -> bool) -> Result<Value> {
        self.query_by(request, None, matches)
    }

    fn query_by(
        &mut self,
        request: &Value,
        limit: Option<Instant>,
        matches: impl Fn(&Value) -> bool,
    ) -> Result<Value> {
        if let Some(deadline) = limit {
            let packet = self.seal_request(request)?;
            self.relay.send_until(packet, deadline, &|| false)?;
        } else {
            self.send(request)?;
        }
        self.wait_for_response(
            matches,
            limit.unwrap_or_else(|| Instant::now() + Duration::from_secs(15)),
            &|| false,
        )
    }

    fn wait_for_response(
        &mut self,
        matches: impl Fn(&Value) -> bool,
        deadline: Instant,
        canceled: &impl Fn() -> bool,
    ) -> Result<Value> {
        loop {
            ensure!(!canceled(), "The request was canceled");
            if let Some(note) = self.receive(deadline)? {
                if matches(&note) {
                    ensure!(!canceled(), "The request was canceled");
                    return Ok(note);
                }
                if let Some(terminal) = &mut self.terminal {
                    terminal.overhear(&note)?;
                }
            }
        }
    }

    pub(crate) fn send(&mut self, request: &Value) -> Result<()> {
        let packet = self.seal_request(request)?;
        self.relay.send(packet)
    }

    fn seal_request(&mut self, request: &Value) -> Result<crate::EncryptedBox> {
        ensure!(!self.way.is_given(), GaveWay);
        self.initial_report = None;
        let mut request = request.clone();
        crate::stamp_device_protocol(&mut request);
        self.peer.seal(&request, &self.joined.roster, now()?)
    }

    /// Ends a `listen` that waits, from any thread.
    pub fn waker(&self) -> crate::Waker {
        self.relay.waker()
    }

    /// Sends a request and goes on at once.
    pub(crate) fn post(&mut self, request: &Value) -> Result<()> {
        let packet = self.seal_request(request)?;
        self.relay.post(packet)
    }

    /// How long until the relay takes so many messages more.
    pub(crate) fn room_in(&mut self, messages: usize) -> Duration {
        self.relay.spare_in(messages)
    }

    /// The next note of the host. None comes back once the time is over or
    /// someone called.
    pub(crate) fn listen(&mut self, limit: Duration) -> Result<Option<Value>> {
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let packet = self.relay.wait(left)?;
            while let Some(device) = self.relay.undelivered() {
                ensure!(device != self.remote, "This host is offline");
                self.idle_peers.remove(&device);
            }
            let Some(packet) = packet else {
                return Ok(None);
            };
            match self.open(packet)? {
                // A note of the host can wait behind the word of another
                // device. One that never stops can't hold this up for long.
                Arrived::Nothing if Instant::now() < end + Duration::from_secs(1) => {}
                Arrived::Nothing => return Ok(None),
                Arrived::Note(note) => return Ok(Some(note)),
                Arrived::Membership => bail!(REGROUPED),
            }
        }
    }

    pub(crate) fn receive(&mut self, deadline: Instant) -> Result<Option<Value>> {
        match self.arrive(deadline)? {
            Arrived::Nothing => Ok(None),
            Arrived::Note(note) => Ok(Some(note)),
            Arrived::Membership => bail!(REGROUPED),
        }
    }

    fn arrive(&mut self, deadline: Instant) -> Result<Arrived> {
        ensure!(!self.way.is_given(), GaveWay);
        ensure!(Instant::now() < deadline, way::ReplyTimeout);
        match self.relay.next_packet()? {
            Some(packet) => self.open(packet),
            None => Ok(Arrived::Nothing),
        }
    }

    fn open(&mut self, packet: crate::EncryptedBox) -> Result<Arrived> {
        let source = packet.from.clone();
        let selected = source == self.remote;
        let message = if selected {
            self.peer
                .receive(&self.local, &self.joined.roster, now()?, packet)?
        } else if let Some((_, peer)) = self.idle_peers.get_mut(&source) {
            match peer.receive(&self.local, &self.joined.roster, now()?, packet) {
                Ok(message) => message,
                Err(_) => {
                    self.idle_peers.remove(&source);
                    return Ok(Arrived::Nothing);
                }
            }
        } else {
            return Ok(Arrived::Nothing);
        };
        match message {
            PeerMessage::Send(output) => {
                for packet in output {
                    self.relay.send(packet)?;
                }
                Ok(Arrived::Nothing)
            }
            // A late reply from an idle device must never satisfy a foreground request.
            PeerMessage::Application(_) if !selected => Ok(Arrived::Nothing),
            PeerMessage::Application(note) => {
                crate::check_device_protocol(&note)?;
                Ok(Arrived::Note(note))
            }
            PeerMessage::Ignore => Ok(Arrived::Nothing),
            PeerMessage::Roster(book) => {
                let at = now()?;
                let change = self.joined.update_roster(&self.local, &source, *book, at);
                if !matches!(change, Ok(false)) {
                    self.idle_peers.clear();
                    (self.membership_changed)(&self.local, &self.joined, at)?;
                    change?;
                    return Ok(Arrived::Membership);
                }
                Ok(Arrived::Nothing)
            }
        }
    }
}

/// What asks a host for a page of a conversation, and the id of its answer.
pub(crate) fn chat_request(task: &str, before: Option<&str>) -> Result<(String, Value)> {
    ensure!((1..=200).contains(&task.len()), "Invalid conversation ID");
    let id = URL_SAFE_NO_PAD.encode(random_id::<16>()?);
    let mut query = json!({"kind": "session", "task": task, "view": "chat", "longReplies":true,"native_history": true, "native_drafts": true});
    if let Some(before) = before {
        query["before"] = json!(before);
    } else {
        query["native_receipts"] = json!(true);
        query["native_continue"] = json!(true);
        query["native_answers"] = json!(true);
    }
    let request = json!({"kind": "phone-read", "n": id, "at": now()?, "query": query});
    Ok((id, request))
}

/// The page in this answer, without what this device never shows.
pub(crate) fn chat_report(task: &str, reply: &Value) -> Result<DeviceChat> {
    let report = &reply["report"];
    if report["kind"] == "unavailable" {
        return Err(NotShared.into());
    }
    let mut report: DeviceChat =
        serde_json::from_value(report.clone()).context("The host sent an invalid conversation")?;
    ensure!(
        report.task == task,
        "The host returned a different conversation"
    );
    ensure!(
        report
            .conversation
            .as_ref()
            .is_none_or(|tag| tag.len() == 64 && tag.bytes().all(|b| b.is_ascii_hexdigit())),
        "The host returned an invalid conversation ID"
    );
    report.progress = report.progress.filter(|s| {
        !s.trim().is_empty() && s.encode_utf16().count() <= 600 && !s.chars().any(char::is_control)
    });
    report.activity.truncate(32);
    for item in &mut report.activity {
        item.text
            .truncate(togle_session::paired_text(&item.text).len());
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
pub(crate) mod tests {
    use super::*;
    use crate::{DeviceKind, roster::Roster};
    use std::net::TcpStream;
    use tungstenite::{Message, WebSocket};

    /// The computer that a phone is paired with, and the relay between them.
    pub(crate) struct Computer {
        relay: WebSocket<TcpStream>,
        own: Identity,
        roster: Roster,
        peer: PeerExchange,
    }

    impl Computer {
        /// What the phone says next. Its relay takes everything at once.
        pub fn hears(&mut self) -> Value {
            loop {
                if let Some(note) = self.next().unwrap() {
                    return note;
                }
            }
        }

        /// Takes what comes until the phone is gone.
        pub fn listens(&mut self) -> bool {
            self.next().is_ok()
        }

        fn next(&mut self) -> Result<Option<Value>> {
            let sent = self.relay.read()?.into_text()?;
            let sent: Value = serde_json::from_str(sent.as_ref())?;
            let taken = json!({"t": "ok", "id": sent["id"]});
            self.relay.send(Message::text(taken.to_string()))?;
            let packet = serde_json::from_value(sent["box"].clone())?;
            match self.peer.receive(&self.own, &self.roster, now()?, packet)? {
                PeerMessage::Application(note) => Ok(Some(note)),
                _ => Ok(None),
            }
        }

        pub fn says(&mut self, mut note: Value) {
            crate::stamp_device_protocol(&mut note);
            let sealed = self.peer.seal(&note, &self.roster, now().unwrap());
            self.sends(&sealed.unwrap());
        }

        /// A device that the phone does not know says something.
        pub fn strays(&mut self) {
            let packet = self.stray();
            self.sends(&packet);
        }

        /// It says so again and again until the phone is gone.
        fn floods(&mut self, longest: Duration) {
            let packet = json!({"t": "box", "box": self.stray()}).to_string();
            let begun = Instant::now();
            while begun.elapsed() < longest
                && self.relay.send(Message::text(packet.clone())).is_ok()
            {}
        }

        fn stray(&mut self) -> crate::EncryptedBox {
            let sealed = self.peer.seal(&json!({}), &self.roster, now().unwrap());
            let mut packet = sealed.unwrap();
            packet.from = "s".repeat(22);
            packet
        }

        fn sends(&mut self, packet: &crate::EncryptedBox) {
            let packet = json!({"t": "box", "box": packet});
            self.relay.send(Message::text(packet.to_string())).unwrap();
        }
    }

    /// A phone that already has its secure channel to a computer.
    pub(crate) fn paired() -> (DeviceReader, Computer) {
        let at = now().unwrap();
        let (own, phone) = (Identity::fixture(9), Identity::fixture(23));
        let book = || crate::roster::tests::fixture_at(&own, &phone, at).unwrap();
        let (roster, joined) = (book(), book());
        let (us, them) = (phone.public_keys().device, own.public_keys().device);
        let (mut far, hello) = PeerExchange::begin(&own, &roster, &us, at).unwrap();
        let (mut near, answer) = PeerExchange::begin(&phone, &joined, &them, at).unwrap();
        let mut sent = std::collections::VecDeque::from([(true, hello), (false, answer)]);
        while let Some((to_phone, packet)) = sent.pop_front() {
            let event = match to_phone {
                true => near.receive(&phone, &joined, at, packet).unwrap(),
                false => far.receive(&own, &roster, at, packet).unwrap(),
            };
            if let PeerMessage::Send(packets) = event {
                sent.extend(packets.into_iter().map(|packet| (!to_phone, packet)));
            }
        }
        assert!(near.ready() && far.ready());
        let (relay, socket) = crate::relay::tests::device(&us);
        let relay_pass =
            crate::relay::tests::pass(&own, &phone, DeviceKind::Phone, "account", at).unwrap();
        let reader = DeviceReader {
            local: phone,
            joined: JoinedDevice {
                roster: joined,
                relay_pass,
                acknowledgement: String::new(),
            },
            remote: them,
            relay,
            peer: near,
            idle_peers: BTreeMap::new(),
            membership_changed: Box::new(|_, _, _| Ok(())),
            initial_report: None,
            terminal: None,
            session_window: Default::default(),
            geni_queries: false,
            way: Way::default(),
        };
        let computer = Computer {
            relay: socket,
            own,
            roster,
            peer: far,
        };
        (reader, computer)
    }

    #[test]
    fn a_session_page_never_invents_capabilities_for_an_older_host() {
        let window = togle_session::SessionWindow {
            page: 2,
            focus: None,
        };
        let mut report = json!({"kind":"tasks","tasks":[]});
        assert!(matches_session_window(&report, window));
        assert!(
            DeviceTasks::from_reply(report.clone())
                .unwrap()
                .history
                .is_none()
        );
        report["nativeSessionPage"] = json!({"page":1,"more":true});
        assert!(!matches_session_window(&report, window));
        report["nativeSessionPage"] = json!({"page":2,"more":false});
        assert!(matches_session_window(&report, window));
        let page = DeviceTasks::from_reply(report.clone())
            .unwrap()
            .history
            .unwrap();
        assert!(page.can_show(0) && !page.can_show(3));
        report["nativeSessionPage"] = json!({"page":2,"more":"yes"});
        assert!(DeviceTasks::from_reply(report).is_err());
    }

    #[test]
    fn only_a_missing_session_reply_after_connecting_is_a_list_timeout() {
        let (mut reader, mut computer) = paired();
        reader
            .relay
            .set_idle_poll(Duration::from_millis(10))
            .unwrap();
        let device = std::thread::spawn(move || {
            assert_eq!(computer.hears()["kind"], "want");
            assert_eq!(computer.hears()["kind"], "want");
            computer.says(json!({"kind": "tasks", "tasks": []}));
            computer.listens();
        });
        let deadline = Instant::now() + Duration::from_millis(250);
        let error = reader.poll_tasks(deadline).err().expect("no list arrived");
        assert!(error.is::<SessionListTimeout>(), "{error}");
        assert!(reader.tasks().unwrap().tasks.is_empty());

        let (peer, _) = PeerExchange::begin(
            &reader.local,
            &reader.joined.roster,
            &reader.remote,
            now().unwrap(),
        )
        .unwrap();
        reader.peer = peer;
        let deadline = Some(Instant::now());
        let result = reader.establish(Patience::new(deadline, Way::default()));
        let error = result.err().expect("the handshake timed out");
        assert!(error.is::<way::ReplyTimeout>() && !error.is::<SessionListTimeout>());
        device.join().unwrap();
    }

    #[test]
    fn a_read_gives_way_and_its_connection_still_works() {
        let (mut reader, mut computer) = paired();
        let idle = Duration::from_millis(20);
        reader.relay.set_idle_poll(idle).unwrap();
        let device = std::thread::spawn(move || {
            assert_eq!(computer.hears()["kind"], "want");
            assert_eq!(computer.hears()["kind"], "want");
            computer.says(json!({"kind": "tasks", "tasks": []}));
            computer.listens();
        });
        let give = |way: &Way| {
            let way = way.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(60));
                way.give();
            })
        };
        let way = Way::default();
        reader.gives_way(way.clone());
        let begun = Instant::now();
        give(&way);
        let error = reader.tasks().err().expect("nobody answered");
        assert!(error.is::<GaveWay>(), "{error}");
        assert!(begun.elapsed() < Duration::from_secs(5), "it waited on");
        // Nothing goes out for a request that already gave way.
        assert!(reader.tasks().is_err_and(|error| error.is::<GaveWay>()));
        reader.gives_way(Way::default());
        assert!(reader.tasks().unwrap().tasks.is_empty());

        // The same goes for a device that never says hello.
        let at = now().unwrap();
        let (near, book) = (&reader.local, &reader.joined.roster);
        let (peer, _) = PeerExchange::begin(near, book, &reader.remote, at).unwrap();
        reader.peer = peer;
        let way = Way::default();
        give(&way);
        let mut reader = reader.establish(Patience::new(None, way)).unwrap();
        assert!(!reader.peer.ready());
        assert!(reader.tasks().is_err_and(|error| error.is::<GaveWay>()));
        drop(reader);
        device.join().unwrap();
    }

    #[test]
    fn a_device_that_never_stops_does_not_hold_up_a_listen() {
        let (mut reader, mut computer) = paired();
        let longest = Duration::from_secs(8);
        let device = std::thread::spawn(move || computer.floods(longest));
        let begun = Instant::now();
        assert!(reader.listen(Duration::ZERO).unwrap().is_none());
        assert!(begun.elapsed() < longest / 2, "it went on listening");
        drop(reader);
        device.join().unwrap();
    }

    #[test]
    fn a_session_from_outside_only_reads_along() {
        let tasks = DeviceTasks::from_reply(json!({"canAct":true,"tasks":[
            {"key":"7","title":"CLI","folder":"project","state":"stopped","agent":"claude",
             "nativeElsewhere":true,"mine":true,"canSend":true,"canStop":true,"canRead":true,
             "remoteTerminal":true,"nativePanes":[{"id":format!("pane/{}","a".repeat(22))}],
             "pending":[{"id":"1","kind":"question"}]}]}))
        .unwrap();
        let mut rows = tasks.tasks;
        let row = &rows[0];
        assert!(row.can_read && !row.accepts_replies() && !row.can_stop);
        assert!(!row.remote_terminal && row.native_panes.is_none() && row.pending.is_empty());
        assert_eq!(row.standing().state, "idle", "nobody stopped it");
        // Its conversation can't give this phone more than the list does.
        let chat: DeviceChat = serde_json::from_value(json!({"task":"7","activity":[],
            "state":"working","canSend":true,"canStop":true,"native_terminal":true}))
        .unwrap();
        chat.update_session(&mut rows);
        let row = &mut rows[0];
        assert_eq!(row.state, "working");
        assert!(!row.accepts_replies() && !row.can_stop && !row.remote_terminal);
        row.go_offline();
        assert!(row.elsewhere && !row.accepts_replies());
    }

    #[test]
    fn a_kept_conversation_stands_as_the_list_says() {
        let mut chat: DeviceChat = serde_json::from_value(json!({"task":"7","activity":[
            {"kind":"agent","text":"Done"}],"state":"working","working":true,"progress":"Testing",
            "canSend":true,"canStop":true,"native_stopping":true}))
        .unwrap();
        let mut row: DeviceTask = serde_json::from_value(json!({"key":"7","title":"CLI",
            "folder":"project","state":"waiting","waitingFor":"approval","mine":true,
            "canSend":true,"canRead":true,"pending":[{"id":"1","kind":"command"}]}))
        .unwrap();
        chat.follow_session(&row);
        assert_eq!(chat.state.as_deref(), Some("waiting"));
        assert!(chat.working.is_none() && chat.progress.is_none() && !chat.stopping);
        assert!(!chat.can_stop(Some(&row)) && chat.pending.as_ref().unwrap().len() == 1);
        assert_eq!(chat.activity[0].text, "Done");
        // Its computer went away. Someone may still write, and nothing else.
        row.go_offline();
        chat.follow_session(&row);
        assert_eq!(chat.state.as_deref(), Some("offline"));
        assert!(chat.asks(Some(&row)).is_none() && chat.pending.as_ref().unwrap().is_empty());
        assert!(row.accepts_replies() && !row.can_stop);
    }

    #[test]
    fn an_answer_stays_visible_while_the_host_reports_other_work() {
        let row = json!({"key":"7","state":"working","folder":"","title":"Agent","canRead":true});
        let mut rows: Vec<DeviceTask> = serde_json::from_value(json!([row])).unwrap();
        let report = json!({
            "task":"7","state":"working","working":true,"canSend":true,"activity":[],
            "pending":[{"id":"5","kind":"question","question":"Where?","nativeAnswer":"x".repeat(43)}]});
        let mut chat: DeviceChat = serde_json::from_value(report).unwrap();
        chat.update_session(&mut rows);
        assert_eq!(rows[0].state, "waiting");
        assert_eq!(rows[0].standing().says.as_deref(), Some("Question for you"));
        let question = &chat.pending.as_ref().unwrap()[0];
        let answer = DeviceAction::Answer(togle_session::QuestionAnswer {
            request: question.id.clone(),
            token: question.answer_token().unwrap().clone(),
            text: "Here".into(),
        });
        let wire = answer.request("7", Some("thread")).unwrap();
        assert_eq!(wire["what"], "reply-text");
        assert_eq!(wire["conversation"], "thread");
        assert_eq!(wire["request"], "5");
        chat.pending = Some(Vec::new());
        chat.update_session(&mut rows);
        assert_eq!(rows[0].standing().state, "working");
    }

    #[test]
    fn a_conversation_can_finish_or_fail_before_the_next_list() {
        let row = json!({"key":"7","state":"waiting","folder":"","title":"Agent","canRead":true,
            "pending":[{"id":"1","kind":"question","question":"Which one?"}]});
        let mut rows: Vec<DeviceTask> = serde_json::from_value(json!([row])).unwrap();
        for elsewhere in [false, true] {
            rows[0].elsewhere = elsewhere;
            for state in ["working", "ready", "failed", "watching"] {
                let chat: DeviceChat = serde_json::from_value(json!({
                    "task":"7", "activity":[], "state":state, "pending":[]
                }))
                .unwrap();
                chat.update_session(&mut rows);
                assert_eq!(rows[0].standing().state, state);
                assert!(!rows[0].accepts_replies());
            }
        }
        assert_eq!(reported_status("future-state"), None);
    }

    #[test]
    fn continue_requires_the_current_idle_saved_thread_and_updates_its_terminal() {
        let tag = "e".repeat(64);
        let mut report = json!({"task":"7","activity":[],"conversation":tag,
            "canSend":false,"state":"stopped","working":false,"pending":[],"native_terminal":false,
            "native_continue":{"token":"a".repeat(43),"conversation":tag}});
        let read = |json: Value| serde_json::from_value::<DeviceChat>(json).unwrap();
        let chat = read(report.clone());
        assert!(chat.continue_offer().is_some());
        let row = json!({"key":"7", "title":"CLI", "folder":"project","state":"idle",
            "remoteTerminal":true,"mine":true,"canSend":true,"canRead":true});
        let mut rows: Vec<DeviceTask> = serde_json::from_value(json!([row, {
            "key":"8","folder":"project","title":"CLI","state":"idle","canRead":true
        }]))
        .unwrap();
        chat.update_session(&mut rows);
        assert!(!rows[0].remote_terminal && !rows[0].mine && !rows[0].can_send);
        assert_eq!(rows[0].state, "stopped");
        assert_eq!(rows[1].state, "idle");
        // A reported outcome alone cannot close an open session. A valid
        // offer can arrive before the next list retires its old ownership.
        for state in ["idle", "ready", "failed"] {
            let mut saved = report.clone();
            saved["state"] = json!(state);
            let mut active = saved.clone();
            active["canSend"] = json!(true);
            let active = read(active);
            assert!(active.continue_offer().is_none());
            active.update_session(&mut rows);
            assert!(!rows[0].is_saved() && rows[0].accepts_replies());
            let saved = read(saved);
            assert!(saved.continue_offer().is_some());
            saved.update_session(&mut rows);
            assert_eq!(rows[0].state, state);
            assert!(rows[0].is_saved() && !rows[0].accepts_replies());
        }
        assert!(rows.iter().all(DeviceTask::is_saved));
        rows[1].elsewhere = true;
        assert!(!rows[1].is_saved());
        // One that runs without a window opens at any time.
        for (state, working) in [("working", true), ("waiting", false), ("idle", false)] {
            let mut open = report.clone();
            open["native_background"] = json!(true);
            (open["state"], open["working"]) = (json!(state), json!(working));
            assert!(read(open.clone()).continue_offer().is_some());
            open["canSend"] = json!(true);
            assert!(read(open).continue_offer().is_none());
        }
        for (field, value) in [
            ("state", json!("waiting")),
            ("state", json!("working")),
            ("state", json!("watching")),
            ("state", json!("offline")),
            ("state", json!("unknown")),
            ("working", json!(true)),
            ("pending", Value::Null),
            ("canSend", json!(true)),
            ("conversation", json!("b".repeat(64))),
        ] {
            let mut stale = report.clone();
            stale[field] = value;
            assert!(read(stale).continue_offer().is_none());
        }
        report["state"] = json!("idle");
        report["canSend"] = json!(true);
        report["native_terminal"] = json!(true);
        let resumed = read(report);
        assert!(resumed.continue_offer().is_none());
        resumed.update_session(&mut rows);
        assert!(rows[0].remote_terminal && rows[0].mine && rows[0].can_send);
        assert!(!rows[1].remote_terminal && !rows[1].mine);
    }

    #[test]
    fn stop_and_queue_actions_name_the_exact_turn_and_list() {
        let revision = "r".repeat(43);
        let act = |action: DeviceAction| action.request("17", Some("thread"));
        assert_eq!(
            act(DeviceAction::Stop { turn: None }).unwrap(),
            json!({"what":"stop","task":"17","conversation":"thread"})
        );
        let turn = Some("2".into());
        assert_eq!(
            act(DeviceAction::Stop { turn }).unwrap(),
            json!({"what":"stop","task":"17","turn":"2","conversation":"thread"})
        );
        let send = DeviceAction::SendQueued {
            revision: revision.clone(),
        };
        assert_eq!(
            act(send).unwrap(),
            json!({"what":"manage-queue","task":"17","revision":revision,"action":"send",
                "conversation":"thread"})
        );
        let remove = |revision: &str, index| DeviceAction::RemoveQueued {
            revision: revision.into(),
            index,
        };
        assert_eq!(
            act(remove(&revision, 2)).unwrap(),
            json!({"what":"manage-queue","task":"17","revision":revision,"action":"remove",
                "index":2,"conversation":"thread"})
        );
        assert!(act(remove("an old list", 0)).is_err());
        assert!(act(remove(&revision, PairedQueue::MOST)).is_err());
        // A repeated message keeps its name and its first time, so the host
        // takes it only once.
        let first = DeviceAction::reply("Run the tests".into()).unwrap();
        let again = first.clone();
        assert_eq!(act(first).unwrap(), act(again).unwrap());
    }

    #[test]
    fn a_report_offers_stop_and_its_queue_only_while_the_host_does() {
        let read = |json: Value| serde_json::from_value::<DeviceChat>(json).unwrap();
        let queue = json!({"revision":"q".repeat(43),"messages":["Run the tests"],"canSend":true});
        let turn = |action: DeviceAction| match action {
            DeviceAction::Stop { turn } => turn,
            _ => panic!("another action"),
        };
        let mut report = json!({"task":"7","activity":[],"canSend":true,"canStop":true,
            "turn":"2","native_stopping":true,"native_holds":true,"queue":queue,
            "state":"working","pending":[]});
        let chat = read(report.clone());
        assert!(chat.can_stop(None) && chat.stopping && chat.holds);
        assert!(chat.queue.as_ref().is_some_and(|queue| queue.can_send));
        assert!(chat.asks(None).is_none());
        let mut rows: Vec<DeviceTask> = serde_json::from_value(json!([{
            "key":"7","title":"CLI","folder":"project","state":"idle","mine":true,"canRead":true
        }]))
        .unwrap();
        chat.update_session(&mut rows);
        assert!(rows[0].can_stop);
        assert_eq!(turn(chat.stop(None)).as_deref(), Some("2"));
        // A page that the phone kept names the turn of the newer list.
        let mut kept = read(json!({"task":"7","activity":[],"canStop":true,"turn":"1"}));
        kept.follow_session(&rows[0]);
        assert_eq!(turn(kept.stop(None)).as_deref(), Some("2"));
        // The newest report decides, whatever the list said before.
        report["canStop"] = json!(false);
        report["queue"]["revision"] = json!("not a revision");
        report["state"] = json!("waiting");
        report["waitingFor"] = json!("approval");
        let chat = read(report.clone());
        assert!(!chat.can_stop(Some(&rows[0])) && chat.queue.is_none());
        assert_eq!(chat.asks(None), Some(TerminalNeed::Approval));
        report["canStop"] = json!(true);
        report["canSend"] = json!(false);
        assert!(!read(report.clone()).can_stop(None));
        // A card in the conversation answers it, so nobody needs the terminal.
        report["pending"] = json!([{"id":"ask","kind":"question","choices":["Yes"]}]);
        assert!(read(report).asks(None).is_none());
        // An older host reports the turn only in its list of sessions.
        let older = read(json!({"task":"7","activity":[]}));
        let row = json!({"key":"7","title":"CLI","folder":"project","state":"waiting",
            "mine":true,"canSend":true,"canStop":true,"turn":"3","waitingFor":"sign-in"});
        let row: DeviceTask = serde_json::from_value(row).unwrap();
        assert_eq!(turn(older.stop(Some(&row))).as_deref(), Some("3"));
        assert!(older.can_stop(Some(&row)) && !older.can_stop(None));
        assert_eq!(older.asks(Some(&row)), Some(TerminalNeed::SignIn));
    }

    #[test]
    fn reply_drafts_are_separated_if_a_host_reuses_a_task_number() {
        let mut chat: DeviceChat =
            serde_json::from_value(json!({"task":"7","activity":[]})).unwrap();
        assert!(chat.supports_quotes());
        assert_eq!(chat.draft_key(), "7");
        chat.receipts = Some(vec![]);
        assert!(!chat.supports_quotes());
        chat.native_quotes = true;
        assert!(chat.supports_quotes());
        chat.conversation = Some("a".repeat(64));
        let first = chat.draft_key();
        chat.conversation = Some("b".repeat(64));
        assert_ne!(chat.draft_key(), first);
    }

    #[test]
    fn paired_roots_and_extra_terminals_must_have_distinct_host_keys() {
        let shell = "pane/0123456789abcdefghijXY";
        let root = json!({"key":"15","title":"Same","agent":"codex","state":"waiting",
            "folder":"Same","mine":true,"remoteTerminal":true,
            "nativePanes":[{"id":shell,"label":"Terminal 2"}]});
        let other = json!({"key":"16","title":"Same","agent":"codex","state":"idle",
            "folder":"Same","mine":true,"remoteTerminal":true});
        let mut report = json!({"tasks":[root,other]});
        let valid = DeviceTasks::from_reply(report.clone()).unwrap();
        assert_eq!(valid.tasks.len(), 2);
        assert!(valid.tasks[0].can_read);
        for key in ["15", shell, "", " ", "16\n"] {
            report["tasks"][1]["key"] = json!(key);
            assert!(DeviceTasks::from_reply(report.clone()).is_err());
        }
        report["tasks"][1] = other;
        report["tasks"][1]["nativePanes"] = json!([{"id":shell}]);
        assert!(DeviceTasks::from_reply(report.clone()).is_err());
        report["tasks"][1]["nativePanes"] = json!([{"id":"not-a-pane"}]);
        assert!(DeviceTasks::from_reply(report).is_err());
    }

    #[test]
    fn a_review_link_requires_the_exact_waiting_master_and_both_controls() {
        let report = json!({
            "nativeGeniQueries": true, "canAct": true, "tasks": [{
                "key":"7", "title":"Agent", "agent":"claude", "folder":"Project",
                "state":"waiting", "mine":true, "canSend":false, "remoteTerminal":true,
                "nativeNotice":{"id":{"session":7,"request":3},"question":false,"unread":true}
            }]
        });
        let read = |report| DeviceTasks::from_reply(report).unwrap().tasks[0].notice;
        let link = read(report.clone()).unwrap();
        assert_eq!(link.id.session, 7);
        assert!(link.unread && !link.question);
        for field in ["nativeGeniQueries", "canAct"] {
            let mut denied = report.clone();
            denied[field] = json!(false);
            assert!(read(denied).is_none());
        }
        for (field, value) in [
            ("key", json!("8")),
            ("remoteTerminal", json!(false)),
            ("mine", json!(false)),
            ("state", json!("stopped")),
            ("agent", json!("terminal")),
        ] {
            let mut denied = report.clone();
            denied["tasks"][0][field] = value;
            assert!(read(denied).is_none());
        }
    }

    #[test]
    fn the_rights_of_this_phone_are_optional_and_never_cost_the_list() {
        let read = |access: Value| {
            let report = json!({"canAct": true, "tasks": [], "nativeAccess": access});
            DeviceTasks::from_reply(report).unwrap().access
        };
        let own = json!({"device": "pixel", "name": "Pixel 9", "chat": true, "terminal": true});
        let known = read(own.clone()).unwrap();
        assert!(known.chat && known.terminal && !known.yolo && known.geni.is_none());
        // A newer host can say more, and one that says it badly says nothing.
        let mut newer = own.clone();
        newer["cooking"] = json!(true);
        assert!(read(newer).is_some());
        let mut bad = own;
        bad["chat"] = json!("often");
        for unknown in [bad, json!(null), json!(7), json!({"name": "Pixel 9"})] {
            assert!(read(unknown).is_none());
        }
        let older = json!({"canAct": true, "tasks": []});
        assert!(DeviceTasks::from_reply(older).unwrap().access.is_none());
    }

    #[test]
    fn nicknames_are_optional_and_never_select_a_session() {
        let base = json!({"key":"2","title":"Export","state":"idle","agent":"codex","folder":"Shared","canRead":true});
        let mut reply = json!({"tasks":[base.clone(),base]});
        reply["tasks"][0]["key"] = json!("1");
        let legacy = DeviceTasks::from_reply(reply.clone()).unwrap();
        assert!(legacy.tasks.iter().all(|row| row.profile_label.is_none()));
        for row in reply["tasks"].as_array_mut().unwrap() {
            row["nativeProfileLabel"] = json!("Design · Team");
        }
        let list = DeviceTasks::from_reply(reply.clone()).unwrap();
        assert_eq!(
            list.tasks[1].profile_label.as_deref(),
            Some("Design · Team")
        );
        assert_ne!(list.tasks[0].key, list.tasks[1].key);
        for name in [
            json!(99),
            json!("account@example.com"),
            json!("Ac\nme"),
            json!("spoo\u{202e}f"),
            json!("😄".repeat(26)),
        ] {
            reply["tasks"][0]["nativeProfileLabel"] = name;
            assert!(DeviceTasks::from_reply(reply.clone()).is_err());
        }
    }

    #[test]
    fn background_work_and_ungranted_counts_stay_out_of_agents() {
        let mut report = json!({"tasks":[
            {"key":"7","title":"Session","agent":"codex","state":"waiting","folder":"Same",
             "canSend":true, "mine":true,"nativeLinkedTask":true,"nativeOpenTask":true},
            {"key":"8","title":"Job","agent":"codex","state":"waiting","folder":"Same","background":true}
        ], "nativeOpenInbox":7, "canAct":false});
        let denied = DeviceTasks::from_reply(report.clone()).unwrap();
        assert_eq!(denied.tasks.len(), 1);
        let task = &denied.tasks[0];
        assert!(!task.can_send && !task.mine && !task.linked_task && task.open_task.is_none());
        assert_eq!(denied.open_inbox, None);
        report["nativeProjectTasks"] = json!(true);
        report["nativeProjectInbox"] = json!(true);
        let allowed = DeviceTasks::from_reply(report).unwrap();
        assert_eq!(allowed.open_inbox, Some(7));
        assert_eq!(allowed.tasks[0].open_task, Some(true));
    }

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
