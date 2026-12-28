use super::{Signal, drafts::PeerBinding, files};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::{LiveTerminal, check_device_protocol, stamp_device_protocol};
use togle_session::{
    DeviceAgentRequest, DeviceAgentResult, PairedChatAction, PairedChatDraft, PairedProjectTask,
    Reply, SharedMessage, SharedSession,
};

mod chat;
mod follow;
#[cfg(feature = "geni-api")]
pub(crate) mod goals;
mod message;
mod services;
mod shell;
mod terminal;

pub use follow::{FOR_ANSWERS, Follows, Way};
use togle_session::group_reports::Request as ServiceRequest;

const PROJECT_TASK_READ_TIMEOUT: Duration = Duration::from_secs(12);
const FILES_TIMEOUT: Duration = Duration::from_secs(300);

pub struct Read {
    pub host: String,
    pub(super) binding: Option<PeerBinding>,
    query: Query,
    reply: SyncSender<Result<ReadReply>>,
    pub requested: Instant,
    pub sent: bool,
    protocol_checked: bool,
}

pub enum ReadProgress {
    Checked,
    Complete,
}

enum Query {
    #[cfg(feature = "geni-api")]
    Goal {
        id: String,
        request: Box<crate::geni::goals::peer::Request>,
    },
    Message(Box<message::Message>),
    Files(Box<files::Sending>),
    Shell(shell::Question),
    Sessions {
        include_setup: bool,
        window: togle_session::SessionWindow,
    },
    Service {
        id: String,
        request: Box<ServiceRequest>,
    },
    ProjectTasks {
        id: String,
    },
    AgentUsage {
        id: String,
    },
    Plans {
        id: String,
        command: Box<togle_session::plans::Command>,
    },
    TaskChange {
        id: String,
        change: togle_session::ProjectTaskChange,
    },
    Chat {
        id: String,
        task: String,
        rich: bool,
    },
    EarlierChat {
        id: String,
        task: String,
        before: String,
    },
    ChatAction {
        id: String,
        task: String,
        operation: PairedChatAction,
        conversation: Option<(String, String)>,
    },
    Agent {
        id: String,
        operation: DeviceAgentRequest,
    },
    Terminal(terminal::Operation),
}

#[derive(Debug)]
enum ReadReply {
    #[cfg(feature = "geni-api")]
    Goal(crate::geni::goals::peer::Report),
    Local(Box<Reply>),
    Terminal(Box<terminal::Response>),
}

struct Ticket {
    client: u64,
    answer: Receiver<Result<ReadReply>>,
    expires: Instant,
    context: Option<ReadContext>,
    terminal: Option<terminal::Pending>,
    /// The answer that `waits` found.
    arrived: Option<Result<ReadReply>>,
}

pub(super) enum ReadContext {
    Draft(PeerBinding, String),
    Workspace(PeerBinding),
}

pub struct Reads {
    send: SyncSender<Read>,
    receive: Option<Receiver<Read>>,
    tickets: BTreeMap<u64, Ticket>,
    next: u64,
    terminals: BTreeMap<u64, terminal::Lease>,
    follows: Follows,
    signal: Signal,
}

impl Reads {
    pub(super) fn new(signal: Signal) -> Self {
        let (send, receive) = sync_channel(16);
        Self {
            send,
            receive: Some(receive),
            tickets: BTreeMap::new(),
            next: 0,
            terminals: BTreeMap::new(),
            follows: Follows::default(),
            signal,
        }
    }

    /// What the device connection works on.
    pub(super) fn take(&mut self) -> Option<(Receiver<Read>, Follows)> {
        Some((self.receive.take()?, self.follows.clone()))
    }

    pub(super) fn start(
        &mut self,
        client: u64,
        host: String,
        task: Option<String>,
        include_setup: bool,
        rich_chat: bool,
        binding: Option<PeerBinding>,
    ) -> Result<u64> {
        let query = if let Some(task) = task {
            ensure!((1..=200).contains(&task.len()), "Invalid session ID");
            Query::Chat {
                task,
                id: request_id()?,
                rich: rich_chat,
            }
        } else {
            Query::Sessions {
                include_setup,
                window: Default::default(),
            }
        };
        self.enqueue(client, host, query, binding)
    }

    pub(super) fn history(
        &mut self,
        client: u64,
        binding: PeerBinding,
        window: togle_session::SessionWindow,
    ) -> Result<u64> {
        let query = Query::Sessions {
            include_setup: true,
            window,
        };
        self.enqueue(client, binding.remote.clone(), query, Some(binding))
    }

    /// Reads the turns before `before`, the first one that shows.
    pub(super) fn earlier_chat(
        &mut self,
        client: u64,
        binding: PeerBinding,
        task: String,
        before: String,
    ) -> Result<u64> {
        ensure!((1..=200).contains(&task.len()), "Invalid session ID");
        ensure!(chat::valid_cursor(&before), chat::NO_EARLIER);
        let id = request_id()?;
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::EarlierChat { id, task, before },
            Some(binding),
        )
    }

    pub(super) fn agent_usage(&mut self, client: u64, binding: PeerBinding) -> Result<u64> {
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::AgentUsage { id: request_id()? },
            Some(binding),
        )
    }

    pub(super) fn service(
        &mut self,
        client: u64,
        binding: PeerBinding,
        request: ServiceRequest,
    ) -> Result<u64> {
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::Service {
                id: request_id()?,
                request: Box::new(request),
            },
            Some(binding),
        )
    }

    pub(super) fn project_tasks(&mut self, client: u64, binding: PeerBinding) -> Result<u64> {
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::ProjectTasks { id: request_id()? },
            Some(binding),
        )
    }

    pub(super) fn plans(
        &mut self,
        client: u64,
        binding: PeerBinding,
        command: togle_session::plans::Command,
    ) -> Result<u64> {
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::Plans {
                id: request_id()?,
                command: Box::new(command),
            },
            Some(binding),
        )
    }

    pub(super) fn task_change(
        &mut self,
        client: u64,
        binding: PeerBinding,
        change: togle_session::ProjectTaskChange,
    ) -> Result<u64> {
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::TaskChange {
                id: request_id()?,
                change,
            },
            Some(binding),
        )
    }

    pub(super) fn message(
        &mut self,
        client: u64,
        binding: PeerBinding,
        request: togle_session::PairedMessage,
    ) -> Result<Reply> {
        let mut message = message::Message::new(
            request.task,
            request.text,
            request.image.as_deref(),
            request.conversation,
        )?;
        message.link_task = request.link_task;
        let message_id = Some(message.id.clone());
        let ticket = self.enqueue(
            client,
            binding.remote.clone(),
            Query::Message(Box::new(message)),
            Some(binding),
        )?;
        Ok(Reply::DeviceChatTicket { ticket, message_id })
    }

    pub fn chat_action(
        &mut self,
        client: u64,
        host: String,
        task: String,
        operation: PairedChatAction,
    ) -> Result<Reply> {
        ensure!((1..=200).contains(&task.len()), "Invalid session ID");
        chat::validate(&operation)?;
        let id = request_id()?;
        let message_id = matches!(operation, PairedChatAction::Send { .. }).then(|| id.clone());
        let ticket = self.enqueue(
            client,
            host,
            Query::ChatAction {
                id,
                task,
                operation,
                conversation: None,
            },
            None,
        )?;
        Ok(Reply::DeviceChatTicket { ticket, message_id })
    }

    pub fn agent(
        &mut self,
        client: u64,
        host: String,
        operation: DeviceAgentRequest,
    ) -> Result<u64> {
        self.enqueue(
            client,
            host,
            Query::Agent {
                id: request_id()?,
                operation,
            },
            None,
        )
    }

    pub(super) fn durable_reply(
        &mut self,
        client: u64,
        binding: PeerBinding,
        task: String,
        draft: &PairedChatDraft,
    ) -> Result<u64> {
        let pending = draft
            .pending
            .as_ref()
            .context("The saved reply is missing")?;
        self.enqueue(
            client,
            binding.remote.clone(),
            Query::ChatAction {
                id: pending.id.clone(),
                task,
                operation: PairedChatAction::Send {
                    text: pending.text.clone(),
                    quote: pending.quote.clone(),
                },
                conversation: Some((draft.runner.clone(), draft.conversation.clone())),
            },
            Some(binding),
        )
    }

    fn enqueue(
        &mut self,
        client: u64,
        host: String,
        query: Query,
        binding: Option<PeerBinding>,
    ) -> Result<u64> {
        ensure!(
            std::env::var_os("TOGLE_NATIVE_HEADLESS").is_none(),
            "Only a desktop can browse paired hosts"
        );
        ensure!(
            host.len() == 22
                && host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)),
            "Invalid device ID"
        );
        let now = Instant::now();
        self.tickets.retain(|_, request| request.expires > now);
        ensure!(
            self.tickets.len() < 16,
            "Too many device requests are waiting"
        );
        let (reply, answer) = sync_channel(1);
        let context = match &query {
            Query::Chat {
                task, rich: true, ..
            } => binding
                .clone()
                .map(|peer| ReadContext::Draft(peer, task.clone())),
            Query::Sessions { .. }
            | Query::Message(_)
            | Query::EarlierChat { .. }
            | Query::ProjectTasks { .. }
            | Query::Service { .. }
            | Query::TaskChange { .. }
            | Query::Plans { .. }
            | Query::AgentUsage { .. } => binding.clone().map(ReadContext::Workspace),
            _ => None,
        };
        let limit = if matches!(query, Query::Message(_)) {
            Duration::from_secs(115)
        } else if matches!(query, Query::Files(_)) {
            FILES_TIMEOUT + Duration::from_secs(5)
        } else if matches!(query, Query::ProjectTasks { .. } | Query::AgentUsage { .. })
            || matches!(&query, Query::Service{request,..} if request.reads())
        {
            PROJECT_TASK_READ_TIMEOUT
        } else {
            Duration::from_secs(35)
        };
        let terminal = if let Query::Terminal(operation) = &query {
            Some(operation.pending.clone())
        } else {
            None
        };
        self.next = self
            .next
            .checked_add(1)
            .context("Reconnect the workspace")?;
        self.send
            .try_send(Read {
                host,
                binding,
                query,
                reply,
                requested: now,
                sent: false,
                protocol_checked: false,
            })
            .map_err(|_| anyhow::anyhow!("The Dev relay is unavailable or busy"))?;
        self.signal.raise();
        self.tickets.insert(
            self.next,
            Ticket {
                client,
                answer,
                expires: now + limit,
                context,
                terminal,
                arrived: None,
            },
        );
        Ok(self.next)
    }

    pub(super) fn result(
        &mut self,
        client: u64,
        ticket: u64,
    ) -> Result<(Reply, Option<ReadContext>)> {
        let request = self
            .tickets
            .get_mut(&ticket)
            .filter(|request| request.client == client)
            .context("This device request is unavailable")?;
        let result = if let Some(result) = request.arrived.take() {
            result
        } else if request.expires <= Instant::now() {
            Err(anyhow::anyhow!("The other computer did not reply"))
        } else {
            match request.answer.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("The other computer disconnected"))
                }
                Err(TryRecvError::Empty) => return Ok((Reply::DeviceReadPending, None)),
            }
        };
        let request = self.tickets.remove(&ticket).expect("current device ticket");
        if let Some(terminal) = request.terminal {
            return self
                .finish_terminal(client, ticket, terminal, result)
                .map(|reply| (reply, None));
        }
        match result? {
            ReadReply::Local(reply) => Ok((*reply, request.context)),
            ReadReply::Terminal(_) => unreachable!("terminal ticket metadata"),
            #[cfg(feature = "geni-api")]
            ReadReply::Goal(_) => anyhow::bail!("Invalid device response"),
        }
    }

    /// Whether the device still has to answer. Then nobody needs the rest of
    /// the host to say so.
    pub(super) fn waits(&mut self, client: u64, ticket: u64) -> bool {
        let Some(request) = self.tickets.get_mut(&ticket) else {
            return false;
        };
        request.client == client
            && request.expires > Instant::now()
            && request.arrived.is_none()
            && match request.answer.try_recv() {
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
                Ok(result) => {
                    request.arrived = Some(result);
                    false
                }
            }
    }

    pub fn disconnect(&mut self, client: u64) {
        self.close_client_terminals(client);
        self.tickets.retain(|_, ticket| ticket.client != client);
    }
}

pub(crate) fn request_id() -> Result<String> {
    let mut random = [0; 12];
    getrandom::fill(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not prepare the device request"))?;
    Ok(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(super) fn validate_reply(text: &str) -> Result<()> {
    chat::validate(&PairedChatAction::Send {
        text: text.into(),
        quote: None,
    })
}

impl Read {
    pub(super) fn agent_mail(&self) -> bool {
        #[cfg(feature = "geni-api")]
        if let Query::Goal { request, .. } = &self.query {
            return request.agent_mail();
        }
        false
    }

    pub fn expired(&self) -> bool {
        #[cfg(feature = "geni-api")]
        if matches!(self.query, Query::Goal { .. }) {
            return goals::expired(self.requested);
        }
        let limit = if matches!(self.query, Query::Message(_)) {
            Duration::from_secs(110)
        } else if matches!(self.query, Query::Files(_)) {
            FILES_TIMEOUT
        } else if matches!(
            self.query,
            Query::ProjectTasks { .. } | Query::AgentUsage { .. }
        ) || matches!(&self.query, Query::Service{request,..} if request.reads())
        {
            PROJECT_TASK_READ_TIMEOUT
        } else {
            Duration::from_secs(32)
        };
        self.requested.elapsed() > limit
    }

    pub fn note(&self, at: u64) -> Value {
        let mut note = match &self.query {
            Query::Sessions {
                include_setup: true,
                window,
            } => {
                json!({"kind":"want","at":at,"greeting":true,"nativeGroups":true,
                    "nativeSessionWindow":window})
            }
            _ if self.reading_list() => {
                json!({"kind": "want", "at": at, "greeting": true,"nativeGroups":true})
            }
            Query::Message(message) => message.note(at),
            Query::Files(files) => files.note(at),
            Query::Shell(question) => question.note(at),
            #[cfg(feature = "geni-api")]
            Query::Goal { id, request } => {
                json!({"kind":"native-goal-sources","n":id,"at":at,"request":request})
            }
            Query::Service { id, request } => services::note(id, at, request),
            Query::ProjectTasks { id } => json!({"kind": "project-tasks", "n": id, "at": at}),
            Query::AgentUsage { id } => json!({"kind": "phone-read", "n": id, "at": at,
                "query": {"kind": "native-agent-usage"}}),
            Query::TaskChange { id, change } => {
                json!({"kind": "native-task-change", "n": id, "at": at, "request": change})
            }
            Query::Plans { id, command } => {
                json!({"kind": "native-plans", "n": id, "at": at, "request": command})
            }
            Query::Chat { id, task, rich } => chat::request(id, task, at, *rich),
            Query::EarlierChat { id, task, before } => chat::earlier(id, task, at, before),
            Query::ChatAction {
                id,
                task,
                conversation,
                operation,
            } if !self.protocol_checked => {
                let mut request = chat::request(&format!("review-{id}"), task, at, false);
                if matches!(operation, PairedChatAction::Send { quote: Some(_), .. }) {
                    request["query"]["native_receipts"] = json!(true);
                }
                if matches!(
                    operation,
                    PairedChatAction::Continue { .. } | PairedChatAction::TakeOver { .. }
                ) {
                    request["query"]["native_continue"] = json!(true);
                    request["query"]["native_drafts"] = json!(true);
                }
                if conversation.is_some() {
                    request["query"]["native_drafts"] = json!(true);
                }
                request
            }
            Query::ChatAction {
                id,
                task,
                operation,
                conversation,
            } => {
                let mut request = chat::action(id, task, at, operation);
                if let Some((_, tag)) = conversation {
                    request["act"]["conversation"] = json!(tag);
                }
                request
            }
            Query::Agent { id, operation } => {
                json!({"kind":"native-agent-setup", "n": id, "at": at, "request":operation})
            }
            Query::Terminal(operation) => operation.note(at),
            Query::Sessions { .. } => unreachable!("session requests read the list"),
        };
        stamp_device_protocol(&mut note);
        note
    }

    fn checking_protocol(&self) -> bool {
        !self.protocol_checked
            && matches!(&self.query, Query::Agent { operation, .. } if operation.mutates())
    }

    fn reading_list(&self) -> bool {
        self.checking_protocol() || matches!(self.query, Query::Sessions { .. })
    }

    pub fn same_list(&self, other: &Self) -> bool {
        self.host == other.host && self.reading_list() && other.reading_list()
    }

    pub fn reset(&mut self) -> bool {
        #[cfg(feature = "geni-api")]
        if self.sent && matches!(self.query, Query::Goal { .. }) {
            // Another channel cannot confirm or replay this handoff.
            return false;
        }
        if self.sent && matches!(&self.query, Query::Service{request,..} if !request.reads()) {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(
                "The device did not confirm this action. Review its latest update before trying again."
            )));
            return false;
        }
        if self.sent && matches!(self.query, Query::TaskChange { .. }) {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(
                "The device did not confirm your change. Refresh Tasks before trying again."
            )));
            return false;
        }
        if let Query::Files(files) = &self.query
            && (self.sent || files.started())
        {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(files::BROKEN)));
            return false;
        }
        if let Query::Message(message) = &self.query
            && (self.sent || message.started())
        {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(
                "The connection changed. Check the conversation before trying again."
            )));
            return false;
        }
        if self.sent && matches!(self.query, Query::Shell(_)) {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(shell::BROKEN)));
            return false;
        }
        if self.sent
            && (matches!(&self.query, Query::Terminal(_))
                || self.protocol_checked
                    && (matches!(&self.query, Query::ChatAction { .. })
                        || matches!(&self.query, Query::Agent {operation, ..} if operation.mutates())))
        {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(
                "The device did not confirm the action. Check its sessions before trying again."
            )));
            return false;
        }
        self.sent = false;
        self.protocol_checked = false;
        true
    }

    /// The terminal at its first screen, if this answer opens one that
    /// sends its screens by itself.
    pub(super) fn follows(
        &self,
        note: &Value,
        now: Instant,
    ) -> Option<(PeerBinding, LiveTerminal)> {
        match &self.query {
            Query::Terminal(operation) if self.sent => operation.follows(note, now),
            _ => None,
        }
    }

    pub fn receive(&mut self, note: &Value) -> Option<ReadProgress> {
        if !self.sent {
            return None;
        }
        if let Err(error) = check_device_protocol(note) {
            let _ = self.reply.try_send(Err(error.into()));
            return Some(ReadProgress::Complete);
        }
        #[cfg(feature = "geni-api")]
        if let Query::Goal { id, .. } = &self.query {
            if note["kind"] != "native-goal-sources-report" || note["n"] != *id {
                return None;
            }
            let result = serde_json::from_value(note["response"].clone())
                .map(ReadReply::Goal)
                .context("Invalid shared agent response.");
            let _ = self.reply.try_send(result);
            return Some(ReadProgress::Complete);
        }
        if let Query::Files(files) = &mut self.query {
            let answer = match files.receive(note)?.transpose() {
                None => {
                    self.sent = false;
                    return Some(ReadProgress::Checked);
                }
                Some(answer) => answer,
            };
            let reply = |paths| ReadReply::Local(Box::new(Reply::PairedTerminalFiles(paths)));
            let _ = self.reply.try_send(answer.map(reply));
            return Some(ReadProgress::Complete);
        }
        if let Query::Shell(question) = &self.query {
            let answer = question.receive(note)?;
            let reply = |reply| ReadReply::Local(Box::new(reply));
            let _ = self.reply.try_send(answer.map(reply));
            return Some(ReadProgress::Complete);
        }
        if let Query::Message(message) = &mut self.query {
            let progress = message.receive(note)?;
            if matches!(progress, Ok(false)) {
                self.sent = false;
                return Some(ReadProgress::Checked);
            }
            let answer = progress.map(|_| {
                let reply = if message.link_task
                    && togle_session::confirms_delivery(note["delivery"].as_str())
                    && let Some(id) = note["linkedTask"].as_u64().filter(|id| *id > 0)
                    && let Some(scope) = self
                        .binding
                        .as_ref()
                        .and_then(|binding| binding.project_tasks_scope().ok())
                {
                    Reply::PairedTaskCreated { id, scope }
                } else {
                    // A missing checklist receipt must not turn a confirmed
                    // message into a send error and invite a second delivery.
                    Reply::Ok
                };
                ReadReply::Local(Box::new(reply))
            });
            let _ = self.reply.try_send(answer);
            return Some(ReadProgress::Complete);
        }
        if let Query::Terminal(operation) = &self.query {
            let response = operation.receive(note)?;
            let _ = self
                .reply
                .try_send(response.map(|frame| ReadReply::Terminal(Box::new(frame))));
            return Some(ReadProgress::Complete);
        }
        if self.checking_protocol() && note["kind"] == "tasks" {
            if note["nativeAgentSetup"] != true {
                let _ = self
                    .reply
                    .try_send(Err(anyhow::anyhow!("This device cannot set up agents")));
                return Some(ReadProgress::Complete);
            }
            if let Query::Agent {
                operation: DeviceAgentRequest::Organize { revision, .. },
                ..
            } = &self.query
                && (note["canAct"] != true
                    || note["nativeGroupAccess"]["revision"].as_str() != Some(revision.as_str()))
            {
                let _ = self.reply.try_send(Err(anyhow::anyhow!(
                    "The shared groups or permissions changed. Refresh Sessions and try again."
                )));
                return Some(ReadProgress::Complete);
            }
            self.sent = false;
            self.protocol_checked = true;
            return Some(ReadProgress::Checked);
        }
        let result = match &self.query {
            Query::Sessions {
                include_setup,
                window,
            } if note["kind"] == "tasks" => {
                if !togle_native_reach::matches_session_window(note, *window) {
                    return None;
                }
                session_list(note, *include_setup)
            }
            Query::AgentUsage { id } if note["kind"] == "phone-report" && note["n"] == *id => {
                agent_usage_report(&self.host, &note["report"])
            }
            Query::TaskChange { id, .. }
                if note["kind"] == "native-task-change-report" && note["n"] == *id =>
            {
                serde_json::from_value::<togle_session::ProjectTaskResult>(note["response"].clone())
                    .context("The host returned an invalid task response")
                    .and_then(|result| result.check().map_err(anyhow::Error::msg))
                    .map(|()| Reply::Ok)
            }
            Query::Plans { id, .. }
                if note["kind"] == "native-plans-report" && note["n"] == *id =>
            {
                serde_json::from_value::<togle_session::plans::Answer>(note["response"].clone())
                    .ok()
                    .filter(togle_session::plans::Answer::valid)
                    .map(Reply::PairedPlans)
                    .context("The paired host returned an invalid plan")
            }
            Query::Service { id, request } if services::matches(id, request, note) => {
                services::reply(self.binding.as_ref(), request, note)
            }
            Query::ProjectTasks { id }
                if note["kind"] == "project-tasks-report" && note["n"] == *id =>
            {
                self.binding
                    .as_ref()
                    .context("The paired Tasks scope is unavailable")
                    .and_then(PeerBinding::project_tasks_scope)
                    .and_then(|scope| project_tasks_report(&self.host, scope, note))
            }
            Query::Chat { id, task, rich }
                if note["kind"] == "phone-report" && note["n"] == *id =>
            {
                if *rich {
                    chat::view(&note["report"], task)
                        .map(Box::new)
                        .map(Reply::PairedChat)
                } else {
                    shared_chat(&note["report"], task)
                }
            }
            Query::EarlierChat { id, task, .. }
                if note["kind"] == "phone-report" && note["n"] == *id =>
            {
                chat::page(&note["report"], task).map(Reply::PairedChatPage)
            }
            Query::ChatAction {
                id,
                task,
                operation,
                conversation,
            } if !self.protocol_checked
                && note["kind"] == "phone-report"
                && note["n"] == format!("review-{id}") =>
            {
                match chat::view(&note["report"], task).and_then(|view| {
                    ensure!(
                        conversation
                            .as_ref()
                            .is_none_or(|(runner, tag)| view.runner.as_ref() == Some(runner)
                                && view.conversation.as_ref() == Some(tag)),
                        "This conversation changed. Check it and send again."
                    );
                    chat::authorize(&view, operation)
                }) {
                    Ok(()) => {
                        self.sent = false;
                        self.protocol_checked = true;
                        return Some(ReadProgress::Checked);
                    }
                    Err(error) => Err(error),
                }
            }
            Query::ChatAction { id, .. }
                if self.protocol_checked && note["kind"] == "acted" && note["n"] == *id =>
            {
                chat::result(note)
            }
            Query::Agent { id, .. }
                if note["kind"] == "native-agent-setup-report" && note["n"] == *id =>
            {
                serde_json::from_value::<DeviceAgentResult>(note["response"].clone())
                    .map(Reply::DeviceAgentResult)
                    .context("The paired host returned an invalid agent setup response")
            }
            _ => return None,
        };
        let _ = self
            .reply
            .try_send(result.map(|reply| ReadReply::Local(Box::new(reply))));
        Some(ReadProgress::Complete)
    }
}

fn agent_usage_report(host: &str, value: &Value) -> Result<Reply> {
    ensure!(
        value["kind"] == "native-agent-usage",
        "The device did not return agent usage"
    );
    let report =
        serde_json::from_value::<Option<togle_session::AgentUsage>>(value["usage"].clone())?;
    ensure!(
        report.as_ref().is_none_or(togle_session::AgentUsage::valid),
        "The device returned invalid agent usage"
    );
    Ok(Reply::PairedAgentUsage {
        device: host.to_owned(),
        report,
    })
}

fn project_tasks_report(host: &str, scope: String, note: &Value) -> Result<Reply> {
    let allowed = note["allowed"]
        .as_bool()
        .context("Invalid project Tasks access status")?;
    let tasks = if allowed {
        let rows = note["tasks"]
            .as_array()
            .filter(|rows| rows.len() <= 32)
            .context("Invalid project Tasks report")?;
        let mut ids = BTreeSet::new();
        let mut tasks = Vec::with_capacity(rows.len());
        for row in rows {
            let task: PairedProjectTask = serde_json::from_value(row.clone())?;
            ensure!(
                task.valid() && ids.insert(task.id),
                "Invalid shared project task"
            );
            tasks.push(task);
        }
        Some(tasks)
    } else {
        None
    };
    // A computer without plans, or with ones that this build can't read, still
    // shows its tasks.
    let plans = allowed
        .then(|| serde_json::from_value::<togle_session::plans::Plans>(note["plans"].clone()))
        .and_then(Result::ok)
        .filter(togle_session::plans::Plans::valid);
    Ok(Reply::PairedProjectTasks {
        device: host.into(),
        scope,
        tasks,
        plans,
    })
}

fn session_list(note: &Value, include_setup: bool) -> Result<Reply> {
    let rows = togle_native_reach::session_rows(note)?;
    let mut sessions = Vec::new();
    for row in rows.iter().filter(|row| row["background"] != true) {
        let text = |key: &str, limit| {
            row[key]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(limit)
                .collect::<String>()
        };
        let group = if include_setup && !row["nativeGroup"].is_null() {
            let section = serde_json::from_value::<togle_session::SharedAgentGroup>(
                row["nativeGroup"].clone(),
            )?;
            let program = row["agent"].as_str().unwrap_or_default().trim();
            ensure!(
                section.valid() && !program.is_empty() && !program.eq_ignore_ascii_case("terminal"),
                "Invalid shared group"
            );
            Some(section)
        } else {
            None
        };
        sessions.push(SharedSession {
            key: text("key", 200),
            group,
            agent: text("agent", 32),
            profile_label: row["nativeProfileLabel"].as_str().map(str::to_owned),
            updated_at: row["updatedAt"].as_u64().unwrap_or_default(),
            waiting: row["pending"]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            title: text("title", 180),
            folder: text("folder", 180),
            state: text("state", 24),
            can_read: row["canRead"].as_bool().unwrap_or(row["mine"] == true),
            can_send: row["canSend"] == true,
            terminal: include_setup
                && note["nativeDesktopTerminal"] == true
                && row["remoteTerminal"] == true,
            elsewhere: row["nativeElsewhere"] == true,
            archived: row["nativeArchived"] == true,
            mine: row["mine"] == true,
        });
    }
    if include_setup {
        for row in &sessions {
            if let Some(group) = &row.group {
                let member = group.member.to_string();
                ensure!(
                    sessions
                        .iter()
                        .any(|other| other.key == member && other.group.as_ref() == Some(group)),
                    "Invalid shared group membership"
                );
            }
        }
        let group_access = if note["nativeAgentSetup"] == true
            && note["canAct"] == true
            && !note["nativeGroupAccess"].is_null()
        {
            let access: togle_session::GroupAccess =
                serde_json::from_value(note["nativeGroupAccess"].clone())?;
            ensure!(
                access.valid(&sessions)
                    && (access.projects.is_empty() || note["nativeDesktopTerminal"] == true),
                "Invalid shared group controls"
            );
            Some(access)
        } else {
            None
        };
        Ok(Reply::PairedSessions {
            sessions,
            history: serde_json::from_value(note["nativeSessionPage"].clone())?,
            group_access,
            can_setup: note["nativeAgentSetup"] == true,
            geni_sessions: note["nativeGeniSessions"] == true,
            can_usage: note["nativeUsageShared"].as_bool(),
            services: (note["nativeProjectCalendar"] == true || note["nativeProjectInbox"] == true)
                .then(|| togle_session::group_reports::Status {
                    inbox: (note["nativeProjectInbox"] == true)
                        .then(|| note["nativeOpenInbox"].as_u64().unwrap_or(0).min(40) as usize),
                    calendar: note["nativeProjectCalendar"] == true,
                }),
        })
    } else {
        Ok(Reply::DeviceSessions(sessions))
    }
}

fn shared_chat(note: &Value, task: &str) -> Result<Reply> {
    ensure!(
        note["task"] == task && note["kind"] == "session",
        "The other computer did not share that conversation"
    );
    let rows = note["activity"]
        .as_array()
        .context("The conversation is unavailable")?;
    let messages = rows
        .iter()
        .filter_map(|row| {
            let kind = row["kind"].as_str()?;
            let text = row["text"].as_str()?;
            matches!(kind, "you" | "agent").then(|| SharedMessage {
                user: kind == "you",
                text: text.chars().take(8000).collect(),
            })
        })
        .take(60)
        .collect();
    Ok(Reply::SharedChat(messages))
}

#[cfg(test)]
mod tests {
    use super::*;
    use togle_session::{PairedChatPrompt, PairedReplyState, SecretText};

    #[test]
    fn a_host_sharing_nothing_answers_both_clients_without_granting_access() -> Result<()> {
        use crate::reach_setup::broker::unshared_report;
        let (reply, answer) = sync_channel(1);
        let mut read = Read {
            host: "paired-host".into(),
            binding: None,
            query: Query::Sessions {
                include_setup: true,
                window: Default::default(),
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        let greeting = read.note(1_000);
        let mut empty = unshared_report(&greeting, 1_001).unwrap();
        togle_native_reach::stamp_device_protocol(&mut empty);
        togle_native_reach::check_device_protocol(&empty)?;
        assert!(matches!(read.receive(&empty), Some(ReadProgress::Complete)));
        let ReadReply::Local(reply) = answer.try_recv()?? else {
            panic!("expected local reply")
        };
        assert!(matches!(*reply, Reply::PairedSessions {
            ref sessions, can_setup: false, can_usage: Some(false),
            group_access: None, services: None, ..
        } if sessions.is_empty()));

        let hello = json!({"kind":"want", "greeting":true, "nativeAgentUsage":true,
            "nativeBadges":true, "nativeSessionWindow":{"page":0}});
        let phone = unshared_report(&hello, 1_001).unwrap();
        assert!(togle_native_reach::session_rows(&phone)?.is_empty());
        let report: togle_native_reach::DeviceTasks = serde_json::from_value(phone.clone())?;
        assert!(report.tasks.is_empty() && report.access.is_none());
        assert!(!report.agent_setup && !report.shares_limits());
        assert_eq!(phone["canAct"], false);
        for kind in ["terminal-request", "act", "phone-read", "tasks"] {
            assert!(unshared_report(&json!({"kind":kind}), 1_001).is_none());
        }
        Ok(())
    }

    #[test]
    fn history_reads_accept_only_the_requested_session_page() -> Result<()> {
        let (reply, answer) = sync_channel(1);
        let window = togle_session::SessionWindow {
            page: 2,
            focus: Some(9),
        };
        let mut read = Read {
            host: "fixture-host".into(),
            binding: None,
            query: Query::Sessions {
                include_setup: true,
                window,
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        assert_eq!(
            read.note(1000)["nativeSessionWindow"],
            json!({"page":2,"focus":9})
        );
        let mut result = json!({"kind":"tasks","nativeSessionPage":{"page":1,"more":true},"tasks":[
            {"key":"9","agent":"codex","title":"Older conversation","canRead":true,
             "remoteTerminal":true,"folder":"Shared project"}
        ]});
        assert!(read.receive(&result).is_none());
        assert!(matches!(answer.try_recv(), Err(TryRecvError::Empty)));
        result["nativeSessionPage"] = json!({"page":2,"more":false});
        assert!(matches!(
            read.receive(&result),
            Some(ReadProgress::Complete)
        ));
        let ReadReply::Local(value) = answer.try_recv()?? else {
            panic!("expected the local session list")
        };
        let Reply::PairedSessions {
            sessions,
            history: Some(page),
            ..
        } = *value
        else {
            panic!("expected a rich history report")
        };
        assert_eq!(page.page, 2);
        assert!(!page.more && page.can_show(1) && !page.can_show(3));
        assert_eq!(sessions[0].key, "9");
        assert!(sessions[0].can_read && !sessions[0].terminal);
        Ok(())
    }

    #[test]
    fn project_task_ticket_only_accepts_the_current_nonce_and_redacted_shape() -> Result<()> {
        let (reply, answer) = sync_channel(1);
        let binding = PeerBinding {
            account: "fixture".into(),
            owner: "fixture-owner".into(),
            local: "fixture-desktop".into(),
            local_membership: 1,
            remote: "fixture-host".into(),
            remote_membership: 2,
        };
        let scope = binding.project_tasks_scope()?;
        let mut read = Read {
            host: binding.remote.clone(),
            binding: Some(binding),
            query: Query::ProjectTasks {
                id: "live-nonce".into(),
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        assert_eq!(read.note(1000)["kind"], "project-tasks");
        assert!(
            read.receive(
                &json!({"kind":"project-tasks-report", "n":"old-nonce", "allowed":true, "tasks":[]})
            )
            .is_none()
        );
        assert!(matches!(answer.try_recv(), Err(TryRecvError::Empty)));
        assert!(matches!(read.receive(&json!({"kind":"project-tasks-report", "n":"live-nonce", "allowed":true,
            "tasks":[{"id":1,"title":"Shared task","done":false,"notes":"must stay private"}], "scheduled":[]})), Some(ReadProgress::Complete)));
        let ReadReply::Local(value) = answer.try_recv()?? else {
            panic!("expected local Tasks response")
        };
        let Reply::PairedProjectTasks {
            device,
            scope: returned_scope,
            tasks: Some(tasks),
            plans: None,
        } = *value
        else {
            panic!("expected paired Tasks")
        };
        assert_eq!(device, "fixture-host");
        assert_eq!(returned_scope, scope);
        assert_eq!(
            tasks,
            [PairedProjectTask {
                agents: Vec::new(),
                id: 1,
                title: "Shared task".into(),
                done: false,
                revision: None,
            }]
        );
        let denied = project_tasks_report(
            "fixture-host",
            scope.clone(),
            &json!({"allowed":false,"tasks":[{"id":1,"title":"Private","done":false}]}),
        )?;
        assert!(matches!(
            denied,
            Reply::PairedProjectTasks { tasks: None, .. }
        ));
        let duplicate = json!({"allowed":true,"tasks":[{"id":1,"title":"One","done":false},{"id":1,"title":"Two","done":false}]});
        assert!(project_tasks_report("fixture-host", scope.clone(), &duplicate).is_err());

        // Plans that this build can't read leave the tasks as they are.
        let plans = |plans: Value| {
            let note = json!({"allowed": true, "tasks": [], "plans": plans});
            let reply = project_tasks_report("fixture-host", scope.clone(), &note).unwrap();
            let Reply::PairedProjectTasks {
                tasks: Some(_),
                plans,
                ..
            } = reply
            else {
                panic!("expected Tasks")
            };
            plans
        };
        assert_eq!(plans(json!({"plans": []})), Some(Default::default()));
        assert_eq!(
            plans(json!({"plans": [{"id": "one", "phase": "later"}]})),
            None
        );
        assert_eq!(plans(Value::Null), None);
        Ok(())
    }

    #[test]
    fn a_change_of_a_plan_takes_only_its_own_answer() -> Result<()> {
        use togle_session::plans::{Answer, Command, Plans};
        let (reply, answer) = sync_channel(1);
        let mut read = Read {
            host: "fixture-host".into(),
            binding: None,
            query: Query::Plans {
                id: "live-nonce".into(),
                command: Box::new(Command::Pause {
                    id: "one-plan".into(),
                }),
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        let note = read.note(1000);
        assert_eq!(note["kind"], "native-plans");
        assert_eq!(note["request"], json!({"op": "pause", "id": "one-plan"}));
        let report = |id: &str| {
            json!({"kind": "native-plans-report", "n": id,
                "response": Answer::Plans(Plans::default())})
        };
        assert!(read.receive(&report("old-nonce")).is_none());
        assert!(matches!(
            read.receive(&report("live-nonce")),
            Some(ReadProgress::Complete)
        ));
        let ReadReply::Local(value) = answer.try_recv()?? else {
            panic!("expected a local answer")
        };
        assert!(matches!(*value, Reply::PairedPlans(Answer::Plans(_))));
        Ok(())
    }

    #[test]
    fn paired_desktop_does_not_open_jobs_or_ambiguous_master_keys() {
        let mut report = json!({"tasks":[{"key":"1","title":"Same"},
            {"key":"2","title":"Same","background":true}]});
        let Reply::PairedSessions { sessions, .. } = session_list(&report, true).unwrap() else {
            panic!("missing paired sessions");
        };
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].key, "1");
        report["tasks"][1]["key"] = json!("1");
        assert!(session_list(&report, true).is_err());
        assert!(session_list(&report, false).is_err());
    }

    #[test]
    fn paired_desktop_and_legacy_lists_keep_scoped_archive_flags() {
        let report = json!({"tasks":[
            {"key":"1","agent":"codex","title":"Same","nativeArchived":true},
            {"key":"2","agent":"codex","title":"Same"},
            {"key":"3","agent":"codex","nativeArchived":true,"background":true}
        ]});
        for with_setup in [false, true] {
            let rows = match session_list(&report, with_setup).unwrap() {
                Reply::PairedSessions { sessions, .. } | Reply::DeviceSessions(sessions) => {
                    sessions
                }
                _ => panic!("Expected a session directory"),
            };
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].key, "1");
            assert!(rows[0].archived);
            assert_eq!(rows[1].key, "2");
            assert!(!rows[1].archived);
        }
    }

    #[test]
    fn paired_groups_must_point_to_a_present_member_of_the_same_section() {
        let tag = json!({"member":4,"kind":"custom","name":"Review"});
        let mut report = json!({"tasks":[
            {"key":"4","agent":"claude","nativeGroup":tag.clone()},
            {"key":"5","agent":"claude","nativeGroup":tag.clone()}
        ]});
        let Reply::PairedSessions { sessions, .. } = session_list(&report, true).unwrap() else {
            unreachable!()
        };
        assert_eq!(sessions[0].group.as_ref().unwrap().name, "Review");
        let Reply::DeviceSessions(legacy) = session_list(&report, false).unwrap() else {
            unreachable!()
        };
        assert!(legacy.iter().all(|row| row.group.is_none()));
        for bad in [
            json!({"member":6,"kind":"custom","name":"Review"}),
            json!({"member":4,"kind":"project","name":"Other"}),
            json!({"member":4,"kind":"custom","name":"/unshared/root"}),
        ] {
            report["tasks"][1]["nativeGroup"] = bad;
            assert!(session_list(&report, true).is_err());
        }
        report["tasks"][1]["nativeGroup"] = tag;
        for program in ["TeRminal ", ""] {
            report["tasks"][0]["agent"] = json!(program);
            assert!(session_list(&report, true).is_err());
        }
        report["tasks"][0]["agent"] = json!("codex");
        report["tasks"][0]["background"] = json!(true);
        assert!(session_list(&report, true).is_err());
    }

    #[test]
    fn paired_terminal_requires_advertised_desktop_grant_and_session_scope() {
        let mut catalog = json!({"desktopReports": true, "tasks": [
            {"key": "47", "canRead": true, "remoteTerminal": true},
            {"key": "48", "canRead": true}
        ]});
        let visible = |note: &Value| {
            let Reply::PairedSessions { sessions, .. } = session_list(note, true).unwrap() else {
                panic!("paired sessions")
            };
            sessions
                .into_iter()
                .map(|row| row.terminal)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            visible(&catalog),
            [false, false],
            "an older remote host does not grant desktop Terminal"
        );
        catalog["nativeDesktopTerminal"] = json!(true);
        assert_eq!(visible(&catalog), [true, false]);
        let legacy: SharedSession = serde_json::from_value(json!({"key":"47", "title":"Fixture", "folder":"test", "state":"working", "can_read":true})).unwrap();
        assert!(
            !legacy.terminal,
            "an older local broker never enables the Terminal tab"
        );
    }

    #[test]
    fn paired_chat_controls_require_the_current_scoped_report_and_never_replay() {
        let (reply, answer) = sync_channel(1);
        let approval = "x".repeat(43);
        let mut read = Read {
            host: "fixture".into(),
            binding: None,
            query: Query::ChatAction {
                id: "fixture-action".into(),
                task: "1".into(),
                operation: PairedChatAction::Decide {
                    request: "4".into(),
                    approval: SecretText(approval.clone()),
                    allow: true,
                },
                conversation: None,
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };
        assert_eq!(read.note(1)["kind"], "phone-read");
        assert!(
            read.receive(&json!({"kind": "acted", "n": "fixture-action", "ok": true}))
                .is_none()
        );
        let mut report = json!({"kind": "phone-report", "n": "review-fixture-action", "report": {
            "kind": "session", "task": "1", "activity": [], "canSend": false, "pending": []
        }});
        assert!(matches!(
            read.receive(&report),
            Some(ReadProgress::Complete)
        ));
        assert!(answer.try_recv().unwrap().is_err());

        report["report"]["pending"] = json!([{"id": "4", "kind": "command",
            "command": "git status", "folder": "/fixture", "approval": "y".repeat(43)}]);
        assert!(matches!(
            read.receive(&report),
            Some(ReadProgress::Complete)
        ));
        assert!(answer.try_recv().unwrap().is_err());
        report["report"]["pending"][0]["approval"] = json!(approval);
        assert!(matches!(read.receive(&report), Some(ReadProgress::Checked)));
        assert_eq!(read.note(1)["act"]["what"], "allow-once");
        assert_eq!(read.note(1)["act"]["task"], "1");
        read.sent = true;
        assert!(!read.reset());
        assert!(answer.try_recv().unwrap().is_err());
    }

    #[test]
    fn rich_chat_keeps_only_supported_requests_and_current_device_receipts() {
        let view = chat::view(&json!({
            "kind": "session", "task": "41", "canSend": true,
            "activity": [{"kind": "you", "text": "Fixture", "cursor": "c28"}],
            "pending": [
                {"id": "1", "kind": "question", "question": "Continue?", "choices": ["Yes", "No"]},
                {"id": "2", "kind": "command", "command": "a".repeat(8001), "folder": "/test", "approval": "x".repeat(43)},
                {"id": "3", "kind": "command", "command": "git status", "folder": "/test"},
                {"id": "4", "kind": "edit", "files": ["a.rs\nb.rs"], "folder": "/test", "approval": "x".repeat(43)},
                {"id": "5", "kind": "edit", "files": ["a.rs"], "folder": "/test", "approval": "x".repeat(43)}
            ],
            "receipts": [{"id": "0123456789abcdef01234567", "state": "delivered", "cursor": "c28"}]
        }), "41").unwrap();
        assert!(view.can_send);
        assert_eq!(view.pending.len(), 2);
        assert!(matches!(
            view.pending[0].prompt,
            PairedChatPrompt::Question { .. }
        ));
        let decide = |approval: &str| PairedChatAction::Decide {
            request: "5".into(),
            approval: SecretText(approval.into()),
            allow: true,
        };
        assert!(chat::authorize(&view, &decide(&"x".repeat(43))).is_ok());
        assert!(chat::authorize(&view, &decide(&"y".repeat(43))).is_err());
        assert_eq!(view.receipts[0].state, PairedReplyState::Delivered);
        assert_eq!(view.receipts[0].cursor, view.messages[0].cursor);
        let operation = |index| PairedChatAction::Choice {
            request: "1".into(),
            index,
        };
        assert!(chat::authorize(&view, &operation(1)).is_ok());
        assert!(chat::authorize(&view, &operation(2)).is_err());
    }

    #[test]
    fn agent_changes_wait_for_a_compatible_device_report() {
        let (reply, answer) = sync_channel(1);
        let mut read = Read {
            host: "fixture".into(),
            binding: None,
            query: Query::Agent {
                id: "fixture-request".into(),
                operation: DeviceAgentRequest::Install {
                    provider: togle_session::Provider::Codex,
                },
            },
            reply,
            requested: Instant::now(),
            sent: true,
            protocol_checked: false,
        };

        assert_eq!(read.note(1)["kind"], "want");
        let unsupported = json!({"kind":"tasks", "nativeProtocol":2, "nativeAgentSetup":true});
        assert!(matches!(
            read.receive(&unsupported),
            Some(ReadProgress::Complete)
        ));
        assert!(
            answer
                .try_recv()
                .unwrap()
                .unwrap_err()
                .is::<togle_native_reach::DeviceUpdateRequired>()
        );
        assert_eq!(read.note(1)["kind"], "want");

        let mut compatible = json!({"kind":"tasks", "nativeAgentSetup":true});
        stamp_device_protocol(&mut compatible);
        assert!(matches!(
            read.receive(&compatible),
            Some(ReadProgress::Checked)
        ));
        assert_eq!(read.note(1)["kind"], "native-agent-setup");
        assert!(
            read.reset(),
            "a pending change needs a new probe after reconnect"
        );
        assert_eq!(read.note(1)["kind"], "want");
        read.sent = true;
        assert!(matches!(
            read.receive(&compatible),
            Some(ReadProgress::Checked)
        ));
        read.sent = true;
        assert!(!read.reset(), "an unconfirmed change must not be retried");
    }
}
