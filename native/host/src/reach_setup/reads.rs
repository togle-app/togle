use super::drafts::PeerBinding;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::{check_device_protocol, stamp_device_protocol};
use togle_session::{
    DeviceAgentRequest, DeviceAgentResult, PairedChatAction, PairedChatDraft, Reply, SharedMessage,
    SharedSession,
};

mod chat;
mod terminal;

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
    Sessions {
        include_setup: bool,
    },
    Chat {
        id: String,
        task: String,
        rich: bool,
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
    Local(Box<Reply>),
    Terminal(terminal::Response),
}

struct Ticket {
    client: u64,
    answer: Receiver<Result<ReadReply>>,
    expires: Instant,
    draft: Option<DraftContext>,
    terminal: Option<terminal::Pending>,
}

pub(super) type DraftContext = (PeerBinding, String);

pub struct Reads {
    send: SyncSender<Read>,
    receive: Option<Receiver<Read>>,
    tickets: BTreeMap<u64, Ticket>,
    next: u64,
    terminals: BTreeMap<u64, terminal::Lease>,
}

impl Default for Reads {
    fn default() -> Self {
        let (send, receive) = sync_channel(16);
        Self {
            send,
            receive: Some(receive),
            tickets: BTreeMap::new(),
            next: 0,
            terminals: BTreeMap::new(),
        }
    }
}

impl Reads {
    pub fn take(&mut self) -> Option<Receiver<Read>> {
        self.receive.take()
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
            Query::Sessions { include_setup }
        };
        self.enqueue(client, host, query, binding)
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
        let draft = match &query {
            Query::Chat {
                task, rich: true, ..
            } => binding.clone().map(|peer| (peer, task.clone())),
            _ => None,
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
        self.tickets.insert(
            self.next,
            Ticket {
                client,
                answer,
                expires: now + Duration::from_secs(35),
                draft,
                terminal,
            },
        );
        Ok(self.next)
    }

    pub(super) fn result(
        &mut self,
        client: u64,
        ticket: u64,
    ) -> Result<(Reply, Option<DraftContext>)> {
        let request = self
            .tickets
            .get(&ticket)
            .filter(|request| request.client == client)
            .context("This device request is unavailable")?;
        let result = if request.expires <= Instant::now() {
            Err(anyhow::anyhow!("The paired host did not reply"))
        } else {
            match request.answer.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => {
                    Err(anyhow::anyhow!("The paired host disconnected"))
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
            ReadReply::Local(reply) => Ok((*reply, request.draft)),
            ReadReply::Terminal(_) => unreachable!("terminal ticket metadata"),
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
    chat::validate(&PairedChatAction::Send { text: text.into() })
}

impl Read {
    pub fn expired(&self) -> bool {
        self.requested.elapsed() > Duration::from_secs(32)
    }

    pub fn note(&self, at: u64) -> Value {
        let mut note = match &self.query {
            _ if self.reading_list() => json!({"kind": "want", "at": at, "greeting": true}),
            Query::Chat { id, task, rich } => chat::request(id, task, at, *rich),
            Query::ChatAction {
                id,
                task,
                conversation,
                ..
            } if !self.protocol_checked => {
                let mut request = chat::request(&format!("review-{id}"), task, at, false);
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

    pub fn receive(&mut self, note: &Value) -> Option<ReadProgress> {
        if !self.sent {
            return None;
        }
        if let Err(error) = check_device_protocol(note) {
            let _ = self.reply.try_send(Err(error.into()));
            return Some(ReadProgress::Complete);
        }
        if let Query::Terminal(operation) = &self.query {
            let response = operation.receive(note)?;
            let _ = self.reply.try_send(response.map(ReadReply::Terminal));
            return Some(ReadProgress::Complete);
        }
        if self.checking_protocol() && note["kind"] == "tasks" {
            if note["nativeAgentSetup"] != true {
                let _ = self
                    .reply
                    .try_send(Err(anyhow::anyhow!("This device cannot set up agents")));
                return Some(ReadProgress::Complete);
            }
            self.sent = false;
            self.protocol_checked = true;
            return Some(ReadProgress::Checked);
        }
        let result = match &self.query {
            Query::Sessions { include_setup } if note["kind"] == "tasks" => {
                session_list(note, *include_setup)
            }
            Query::Chat { id, task, rich }
                if note["kind"] == "phone-report" && note["n"] == *id =>
            {
                if *rich {
                    chat::view(&note["report"], task).map(Reply::PairedChat)
                } else {
                    shared_chat(&note["report"], task)
                }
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
                        "This conversation changed. Refresh Chat before sending."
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

fn session_list(note: &Value, include_setup: bool) -> Result<Reply> {
    let rows = note["tasks"]
        .as_array()
        .filter(|rows| rows.len() <= 128)
        .context("Invalid paired session list")?;
    let mut sessions = Vec::new();
    for row in rows {
        let text = |key: &str, limit| {
            row[key]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(limit)
                .collect::<String>()
        };
        let key = text("key", 201);
        if key.is_empty() || key.len() > 200 {
            continue;
        }
        sessions.push(SharedSession {
            key,
            title: text("title", 180),
            folder: text("folder", 180),
            state: text("state", 24),
            can_read: row["canRead"].as_bool().unwrap_or(row["mine"] == true),
            terminal: include_setup
                && note["nativeDesktopTerminal"] == true
                && row["remoteTerminal"] == true,
        });
    }
    if include_setup {
        Ok(Reply::PairedSessions {
            sessions,
            can_setup: note["nativeAgentSetup"] == true,
        })
    } else {
        Ok(Reply::DeviceSessions(sessions))
    }
}

fn shared_chat(note: &Value, task: &str) -> Result<Reply> {
    ensure!(
        note["task"] == task && note["kind"] == "session",
        "The host did not share that conversation"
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
                {"id": "2", "kind": "command", "command": "a".repeat(2401), "folder": "/test", "approval": "x".repeat(43)},
                {"id": "3", "kind": "command", "command": "git status", "folder": "/test"}
            ],
            "receipts": [{"id": "0123456789abcdef01234567", "state": "delivered", "cursor": "c28"}]
        }), "41").unwrap();
        assert!(view.can_send);
        assert_eq!(view.pending.len(), 1);
        assert!(matches!(
            view.pending[0].prompt,
            PairedChatPrompt::Question { .. }
        ));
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
