use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_session::{DeviceAgentRequest, DeviceAgentResult, Reply, SharedMessage, SharedSession};

pub struct Read {
    pub host: String,
    query: Query,
    reply: SyncSender<Result<Reply>>,
    pub requested: Instant,
    pub sent: bool,
}

enum Query {
    Sessions {
        include_setup: bool,
    },
    Chat {
        id: String,
        task: String,
    },
    Agent {
        id: String,
        operation: DeviceAgentRequest,
    },
}

struct Ticket {
    client: u64,
    answer: Receiver<Result<Reply>>,
    expires: Instant,
}

pub struct Reads {
    send: SyncSender<Read>,
    receive: Option<Receiver<Read>>,
    tickets: BTreeMap<u64, Ticket>,
    next: u64,
}

impl Default for Reads {
    fn default() -> Self {
        let (send, receive) = sync_channel(16);
        Self {
            send,
            receive: Some(receive),
            tickets: BTreeMap::new(),
            next: 0,
        }
    }
}

impl Reads {
    pub fn take(&mut self) -> Option<Receiver<Read>> {
        self.receive.take()
    }

    pub fn start(
        &mut self,
        client: u64,
        host: String,
        task: Option<String>,
        include_setup: bool,
    ) -> Result<u64> {
        let query = if let Some(task) = task {
            ensure!((1..=200).contains(&task.len()), "Invalid session ID");
            Query::Chat {
                task,
                id: request_id()?,
            }
        } else {
            Query::Sessions { include_setup }
        };
        self.enqueue(client, host, query)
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
        )
    }

    fn enqueue(&mut self, client: u64, host: String, query: Query) -> Result<u64> {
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
        self.next = self
            .next
            .checked_add(1)
            .context("Reconnect the workspace")?;
        self.send
            .try_send(Read {
                host,
                query,
                reply,
                requested: now,
                sent: false,
            })
            .map_err(|_| anyhow::anyhow!("The Dev relay is unavailable or busy"))?;
        self.tickets.insert(
            self.next,
            Ticket {
                client,
                answer,
                expires: now + Duration::from_secs(35),
            },
        );
        Ok(self.next)
    }

    pub fn result(&mut self, client: u64, ticket: u64) -> Result<Reply> {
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
                Err(TryRecvError::Empty) => return Ok(Reply::DeviceReadPending),
            }
        };
        self.tickets.remove(&ticket);
        result
    }

    pub fn disconnect(&mut self, client: u64) {
        self.tickets.retain(|_, ticket| ticket.client != client);
    }
}

pub(crate) fn request_id() -> Result<String> {
    let mut random = [0; 12];
    getrandom::fill(&mut random)
        .map_err(|_| anyhow::anyhow!("Could not prepare the device request"))?;
    Ok(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

impl Read {
    pub fn expired(&self) -> bool {
        self.requested.elapsed() > Duration::from_secs(32)
    }

    pub fn note(&self, at: u64) -> Value {
        match &self.query {
            Query::Sessions { .. } => json!({"kind": "want", "at": at, "greeting": true}),
            Query::Chat { id, task } => json!({"kind": "phone-read", "n": id, "at": at,
                "query": {"kind": "session", "task": task, "view": "chat"}}),
            Query::Agent { id, operation } => {
                json!({"kind":"native-agent-setup", "n": id, "at": at, "request":operation})
            }
        }
    }

    pub fn same_list(&self, other: &Self) -> bool {
        self.host == other.host
            && matches!(self.query, Query::Sessions { .. })
            && matches!(other.query, Query::Sessions { .. })
    }

    pub fn reset(&mut self) -> bool {
        if self.sent && matches!(&self.query, Query::Agent {operation, ..} if operation.mutates()) {
            let _ = self.reply.try_send(Err(anyhow::anyhow!(
                "The device did not confirm the action. Check its sessions before trying again."
            )));
            return false;
        }
        self.sent = false;
        true
    }

    pub fn receive(&self, note: &Value) -> bool {
        let result = match &self.query {
            Query::Sessions { include_setup } if note["kind"] == "tasks" => {
                session_list(note, *include_setup)
            }
            Query::Chat { id, task } if note["kind"] == "phone-report" && note["n"] == *id => {
                chat(&note["report"], task)
            }
            Query::Agent { id, .. }
                if note["kind"] == "native-agent-setup-report" && note["n"] == *id =>
            {
                serde_json::from_value::<DeviceAgentResult>(note["response"].clone())
                    .map(Reply::DeviceAgentResult)
                    .context("The paired host returned an invalid agent setup response")
            }
            _ => return false,
        };
        let _ = self.reply.try_send(result);
        true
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

fn chat(note: &Value, task: &str) -> Result<Reply> {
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
