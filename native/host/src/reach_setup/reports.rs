mod pictures;
mod uploads;

use super::{access::Access, vault::Vault};
use crate::server::SessionState;
use crate::{
    acp,
    codex::{self, Codex},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use pictures::{Location, Pictures, Scope};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;
use togle_native_reach::{DeviceKind, Pass, Roster};
use togle_session::{
    Chat, ChatMessage, ChatPage, ChatRequest, Delivery, PairedReply, Prompt, Question, Service,
    ServiceRows, Session, WorkspaceView,
};
use uploads::Uploads;

const REQUEST_WINDOW: u64 = 60_000;
static FORMATTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|$)|\b(?:(?:sk|pk|rk|gh[pousr]|github_pat|glpat|hf|npm|pypi)[-_][A-Za-z0-9_-]{16,}|xox[aboprs][-_][A-Za-z0-9_-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{16,}|whsec_[A-Za-z0-9+/=]{20,}|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|GOCSPX-[A-Za-z0-9_-]{20,}|eyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})"
).expect("credential formats are constant")
});
static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?i)\b(?:password|passwd|pwd|secret|token|(?:api|access|private|signing)[-_]?key|client[-_]?secret|service[-_]?role[-_]?key|authorization|cookie)"?[ \t]*(?:=|:)|\b(?:bearer|basic)[ \t]+[A-Za-z0-9._~+/=-]{16,}|https://(?:hooks\.slack\.com/services/|(?:discord|discordapp)\.com/api/webhooks/)|\b(?:Account|SharedAccess)Key=|\b[A-Za-z][A-Za-z0-9+.-]*://[^\s/:@]*:[^\s/@]+@|\b(?:curl|mysql|mysqldump|mysqladmin|docker)\b[^\r\n]{0,200}?(?:--password|--user|[ \t]-[pu])[ \t=]+"#
).expect("credential labels are constant")
});

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Query {
    Want {
        at: u64,
    },
    PhoneRead {
        n: String,
        at: u64,
        query: ReadQuery,
    },
    Act {
        n: String,
        at: u64,
        act: Value,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum ReadQuery {
    Session {
        task: String,
        #[serde(default)]
        native_history: bool,
        #[serde(default)]
        native_receipts: bool,
        #[serde(default)]
        native_drafts: bool,
        before: Option<String>,
    },
}

pub struct Shared<'a> {
    pub folder: &'a Path,
    pub sessions: Vec<Session>,
    pub active: &'a BTreeMap<u64, Codex>,
    pub acp: &'a BTreeMap<u64, acp::Agent>,
    pub terminals: Option<&'a BTreeMap<u64, SessionState>>,
}

enum Agent<'a> {
    Codex(&'a Codex),
    Acp(&'a acp::Agent),
}

impl Agent<'_> {
    fn session(&self) -> &Session {
        match self {
            Self::Codex(agent) => &agent.session,
            Self::Acp(agent) => &agent.session,
        }
    }

    fn chat(&self) -> Chat {
        match self {
            Self::Codex(agent) => agent.chat(),
            Self::Acp(agent) => agent.chat(),
        }
    }

    fn earlier(&self, before: &str) -> Result<ChatPage> {
        match self {
            Self::Codex(agent) => agent.earlier(before),
            Self::Acp(agent) => agent.earlier(before),
        }
    }

    fn send(&self, text: String, origin: PairedReply) -> Result<()> {
        match self {
            Self::Codex(agent) => agent.send_paired(&text, origin),
            Self::Acp(agent) => agent.send_paired(text, origin),
        }
    }

    fn decide(&self, request: u64, allow: bool) -> Result<()> {
        match self {
            Self::Codex(agent) => agent.decide(request, allow),
            Self::Acp(agent) => agent.decide(request, allow),
        }
    }
}

impl Shared<'_> {
    fn agent(&self, session: u64) -> Option<Agent<'_>> {
        self.active
            .get(&session)
            .map(Agent::Codex)
            .or_else(|| self.acp.get(&session).map(Agent::Acp))
            .filter(|agent| in_scope(agent.session(), self.folder))
    }

    fn chat_session(&self, id: u64) -> Option<&Session> {
        self.sessions.iter().find(|session| {
            session.id == id
                && (session.codex_profile.is_some() || session.acp)
                && in_scope(session, self.folder)
        })
    }

    fn attachment_agent(&self, id: u64, role: DeviceKind) -> Result<&Codex> {
        self.chat_session(id)
            .context("This conversation is outside the shared folder")?;
        let Some(Agent::Codex(agent)) = self.agent(id) else {
            anyhow::bail!("Open an active Native Codex Chat to attach an image");
        };
        ensure!(
            role == DeviceKind::Phone && agent.accepts_paired_image(),
            "This conversation cannot accept an image now"
        );
        Ok(agent)
    }
}

pub struct Peer<'a> {
    pub book: &'a Roster,
    pub pass: &'a Pass,
    pub now: u64,
    pub connection: &'a str,
}

#[derive(Default)]
pub struct Control {
    reviews: BTreeMap<(String, u64, u64), Review>,
    pictures: Pictures,
    uploads: Uploads,
}

struct Review {
    token: String,
    revision: u64,
    until: u64,
}

#[derive(Debug)]
struct ReplyAlreadyReceived;

impl std::fmt::Display for ReplyAlreadyReceived {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("This message was already received. Check Chat for delivery.")
    }
}

impl std::error::Error for ReplyAlreadyReceived {}

impl Control {
    pub fn clear(&mut self, device: &str) {
        self.reviews.retain(|(peer, _, _), _| peer != device);
        self.pictures.clear(device);
        self.uploads.clear(device);
    }
}

pub fn response(
    access: &mut Access,
    control: &mut Control,
    mut shared: Shared<'_>,
    peer: Peer<'_>,
    request: Value,
) -> Result<Option<Value>> {
    let Ok(query) = serde_json::from_value(request) else {
        return Ok(None);
    };
    let now = peer.now;
    let at = match &query {
        Query::Want { at } | Query::PhoneRead { at, .. } | Query::Act { at, .. } => *at,
    };
    ensure!(
        now.saturating_sub(at) <= REQUEST_WINDOW && at <= now.saturating_add(10_000),
        "The paired device request expired"
    );
    let can_act = access.allowed(peer.book, peer.pass)?;
    control.uploads.expire(now, peer.book.revision());
    let result = match query {
        Query::Act { n, act, .. } => {
            ensure!(receipt(&n), "Invalid device action ID");
            if act["what"] == "attachment-picture" {
                let picture = chat_picture(&mut control.pictures, &shared, &peer, can_act, &act);
                return Ok(Some(json!({"kind": "acted", "n": n, "ok": true,
                    "picture": picture, "at": now})));
            }
            let image_reply = act["what"] == "send-message" && !act["attachments"].is_null();
            let dispatch = if can_act {
                if matches!(
                    act["what"].as_str(),
                    Some("attachment-begin" | "attachment-chunk")
                ) {
                    (|| {
                        let id = read_id(&act, "task").context("Unknown shared conversation")?;
                        shared.attachment_agent(id, peer.pass.role)?;
                        control.uploads.receive(&peer, shared.folder, id, &act)?;
                        Ok(None)
                    })()
                } else {
                    control.dispatch(access, &shared, &peer, act)
                }
            } else {
                Err(anyhow::anyhow!("This phone can only view shared sessions"))
            };
            match dispatch {
                Ok(delivery) => {
                    json!({"kind": "acted", "n": n, "ok": true, "delivery": delivery, "at": now})
                }
                Err(error) => {
                    let mut reply = json!({"kind": "acted", "n": n, "ok": false, "message": error.to_string(), "at": now});
                    if image_reply && !error.is::<ReplyAlreadyReceived>() {
                        reply["image_rejected"] = json!(true);
                    }
                    reply
                }
            }
        }
        Query::Want { .. } => {
            let desktop_terminal =
                peer.pass.role == DeviceKind::Computer && access.terminal(peer.book, peer.pass)?;
            let project_tasks =
                access.project(peer.book, peer.pass, shared.folder, WorkspaceView::Tasks)?;
            let inbox =
                access.project(peer.book, peer.pass, shared.folder, WorkspaceView::Inbox)?;
            let calendar =
                access.project(peer.book, peer.pass, shared.folder, WorkspaceView::Calendar)?;
            let agent_setup = access.project(
                peer.book,
                peer.pass,
                shared.folder,
                WorkspaceView::AgentSetup,
            )?;
            let mut tasks = Vec::new();
            shared
                .sessions
                .retain(|session| in_scope(session, shared.folder));
            shared
                .sessions
                .sort_by_key(|session| std::cmp::Reverse(session.id));
            for session in shared.sessions.iter().take(60) {
                let mut row = task(session, now);
                if can_act && let Some(agent) = shared.agent(session.id) {
                    let chat = agent.chat();
                    row["mine"] = json!(chat.ready && !chat.disconnected);
                    row["canSend"] = json!(chat.ready && !chat.disconnected);
                    row["pending"] =
                        json!(control.pending(session.id, &peer, shared.folder, chat.pending));
                }
                if let Some(terminals) = shared.terminals
                    && (terminals
                        .get(&session.id)
                        .is_some_and(|state| !state.process.ended())
                        || shared
                            .active
                            .get(&session.id)
                            .is_some_and(|agent| agent.thread().is_ok())
                        || shared
                            .acp
                            .get(&session.id)
                            .is_some_and(|agent| !agent.live().ended))
                {
                    row["remoteTerminal"] = json!(true);
                    row["nativePanes"] = json!(terminals.iter().filter(|(_, state)| {
                        state.process.session.parent == Some(session.id) && !state.process.ended()
                    }).map(|(id, state)| json!({
                        "id": super::terminal::pane_key(*id), "label": state.process.session.label
                    })).collect::<Vec<_>>());
                }
                tasks.push(row);
            }
            json!({"kind": "tasks", "at": now, "canAct": can_act, "phoneReports": true,
                "desktopReports": true, "nativeProjectTasks": project_tasks, "nativeProjectInbox": inbox,
                "nativeProjectCalendar": calendar, "nativeAgentSetup": agent_setup,
                "nativeDesktopTerminal": desktop_terminal, "tasks": tasks})
        }
        Query::PhoneRead {
            n,
            query:
                ReadQuery::Session {
                    task,
                    native_history,
                    native_receipts,
                    native_drafts,
                    before,
                },
            ..
        } => {
            ensure!(receipt(&n) && task.len() <= 20, "Invalid chat request");
            let Ok(id) = task.parse::<u64>() else {
                return Ok(None);
            };
            let shared_session = shared
                .chat_session(id)
                .context("This conversation is outside the shared folder")?;
            let agent = shared.agent(id);
            let runner = if shared_session.acp { "acp" } else { "codex" };
            let history_allowed = native_history && can_act;
            let scope = Scope::new(&peer, shared.folder);
            let mut attachments = |message: &ChatMessage| {
                let Some(Agent::Codex(agent)) = agent.as_ref() else {
                    return Vec::new();
                };
                if !message.user {
                    return Vec::new();
                }
                message
                    .images
                    .iter()
                    .enumerate()
                    .take(4)
                    .filter_map(|(index, image)| {
                        agent.shared_picture_asset(&message.id, image.id)?;
                        let picture = control.pictures.offer(
                            now,
                            &scope,
                            Location {
                                session: id,
                                before: before.clone(),
                                history_allowed,
                                message: message.id.clone(),
                                image: image.id,
                            },
                        )?;
                        Some(json!({"name": format!("Image {}", index + 1), "picture": picture}))
                    })
                    .collect::<Vec<_>>()
            };
            if let Some(before) = &before {
                let mut report = json!({"kind": "session", "task": task, "runner": runner,
                    "activity": [], "usage": {"readings": [], "limits": []}, "history_allowed": history_allowed});
                if history_allowed {
                    match read_earlier(agent.as_ref(), shared_session, before) {
                        Ok(page) => {
                            let start = page.messages.len().saturating_sub(24);
                            let recent = &page.messages[start..];
                            report["activity"] = json!(activity(recent, true, attachments));
                            if start > 0 || page.earlier {
                                report["earlier"] = json!(cursor(recent));
                            }
                        }
                        Err(_) => {
                            report["history_notice"] =
                                json!("This part of Chat is no longer available.");
                        }
                    }
                }
                return Ok(Some(
                    json!({"kind": "phone-report", "n": n, "report": report}),
                ));
            }
            let chat = if let Some(agent) = &agent {
                agent.chat()
            } else if shared_session.acp {
                acp::saved_chat(&codex::dev_home()?, id)?
            } else {
                codex::saved_chat(id)?
            };
            let mut report = conversation(&task, &chat, runner, history_allowed, &mut attachments);
            if native_drafts
                && peer.pass.role == DeviceKind::Computer
                && let Ok(tag) = paired_conversation_id(shared_session, agent.as_ref())
            {
                report["conversation"] = json!(tag);
            }
            if can_act && native_receipts {
                report["receipts"] = json!(reply_receipts(&chat, peer.pass));
            }
            report["canSend"] = json!(can_act && chat.ready && !chat.disconnected);
            if can_act
                && peer.pass.role == DeviceKind::Phone
                && chat.ready
                && !chat.disconnected
                && matches!(agent, Some(Agent::Codex(_)))
            {
                report["native_image_upload"] = json!(true);
            }
            report["pending"] = json!(if can_act {
                control.pending(id, &peer, shared.folder, chat.pending)
            } else {
                Vec::new()
            });
            json!({"kind": "phone-report", "n": n, "report": report})
        }
    };
    Ok(Some(result))
}

pub fn project_report(
    workspace: &crate::workspace::Workspace,
    folder: &Path,
    sessions: &[Session],
    allowed: bool,
    now: u64,
    request: Value,
    view: WorkspaceView,
) -> Result<Value> {
    let id = request["n"]
        .as_str()
        .filter(|n| receipt(n))
        .context("Invalid project request")?;
    let at = request["at"]
        .as_u64()
        .context("Missing project request time")?;
    ensure!(
        now.saturating_sub(at) <= REQUEST_WINDOW && at <= now.saturating_add(10_000),
        "The project request expired"
    );
    let kind = match view {
        WorkspaceView::Tasks => "project-tasks-report",
        WorkspaceView::Inbox => "project-inbox-report",
        WorkspaceView::Calendar => "project-calendar-report",
        WorkspaceView::AgentSetup => anyhow::bail!("Invalid project report"),
    };
    let base = json!({"kind": kind, "n": id, "allowed": allowed});
    if !allowed {
        return Ok(base);
    }
    if view != WorkspaceView::Tasks {
        return Ok(service_view(
            workspace,
            folder,
            base,
            view,
            (now / 1000) as i64,
        ));
    }
    let tasks = workspace
        .tasks()
        .into_iter()
        .filter(|task| {
            !task.sessions.is_empty()
                && task.sessions.iter().all(|id| {
                    sessions
                        .iter()
                        .any(|session| session.id == *id && in_scope(session, folder))
                })
        })
        .take(32)
        .map(|task| {
            json!({
                "id": task.id, "title": redacted(&task.title, 180), "done": task.done,
            })
        })
        .collect::<Vec<_>>();
    let jobs = workspace.scheduled_jobs((now / 1_000) as i64).jobs.into_iter().filter(|job| {
        job.schedule.service.is_none() && job.schedule.meeting.is_none()
            && job.schedule.folder.canonicalize().is_ok_and(|path| path.starts_with(folder))
    }).take(24).map(|job| json!({
        "title": redacted(&job.schedule.title, 180), "enabled": job.enabled, "next": job.next_at,
        "state": job.latest.map(|run| run.state),
    })).collect::<Vec<_>>();
    let mut report = base;
    report["tasks"] = json!(tasks);
    report["scheduled"] = json!(jobs);
    Ok(report)
}

fn service_view(
    workspace: &crate::workspace::Workspace,
    folder: &Path,
    mut report: Value,
    view: WorkspaceView,
    now: i64,
) -> Value {
    let jobs = workspace
        .scheduled_jobs(now)
        .jobs
        .into_iter()
        .filter(|job| {
            let matches = match view {
                WorkspaceView::Inbox => matches!(
                    job.schedule.service,
                    Some(Service::Email | Service::Slack | Service::Jira)
                ),
                WorkspaceView::Calendar => job.schedule.service == Some(Service::Calendar),
                WorkspaceView::Tasks | WorkspaceView::AgentSetup => false,
            };
            matches
                && job
                    .schedule
                    .folder
                    .canonicalize()
                    .is_ok_and(|path| path.starts_with(folder))
        });
    let mut rows = Vec::new();
    for job in jobs {
        let Some(service) = job.schedule.service else {
            continue;
        };
        let profile = crate::local::profile(togle_session::Provider::Codex, &job.schedule.profile)
            .map_or_else(|_| job.schedule.title.clone(), |profile| profile.name);
        let source = redacted(&format!("{} · {profile}", service.label()), 120);
        for snapshot in workspace.service_report(job.id) {
            match snapshot.rows {
                ServiceRows::Inbox { items } if view == WorkspaceView::Inbox => {
                    rows.extend(items.into_iter().take(20).map(|item| {
                        json!({
                            "title": redacted(&item.title, 200), "source": source,
                            "next": redacted(&item.next, 360), "urgent": item.urgent,
                        })
                    }));
                }
                ServiceRows::Calendar { events, .. } if view == WorkspaceView::Calendar => {
                    let zone = job
                        .schedule
                        .timezone
                        .parse::<chrono_tz::Tz>()
                        .unwrap_or(chrono_tz::UTC);
                    rows.extend(
                        events
                            .into_iter()
                            .filter(|event| event.end >= now)
                            .take(40)
                            .filter_map(|event| {
                                let start = chrono::DateTime::from_timestamp(event.start, 0)?;
                                let when = start
                                    .with_timezone(&zone)
                                    .format("%a, %b %-d · %H:%M %Z")
                                    .to_string();
                                let preparation = workspace
                                    .shared_preparation(job.id, &event.remote)
                                    .map(|text| {
                                        redacted(text, 1_500)
                                            .chars()
                                            .filter(|ch| {
                                                !ch.is_control() || matches!(*ch, '\t' | '\n')
                                            })
                                            .collect::<String>()
                                    });
                                let prepare = workspace.calendar_preparation(job.id, &event.remote, folder)
                                    .map(|(meeting, state)| json!({
                                        "meeting": meeting,
                                        "working": state.is_some_and(|state| state.active()),
                                        "ready_for_review": state == Some(togle_session::JobState::Finished) && preparation.is_none(),
                                        "failed": matches!(state, Some(togle_session::JobState::Failed | togle_session::JobState::Interrupted)),
                                    }));
                                Some(json!({
                                    "title": redacted(&event.title, 200), "source": source,
                                    "start": event.start, "when": when, "preparation": preparation, "prepare": prepare,
                                }))
                            }),
                    );
                }
                _ => {}
            }
        }
    }
    if view == WorkspaceView::Calendar {
        rows.sort_by_key(|row| row["start"].as_i64());
    } else {
        rows.sort_by_key(|row| row["urgent"] != true);
    }
    rows.truncate(40);
    report["items"] = json!(rows);
    report
}

#[derive(Deserialize)]
#[serde(
    tag = "what",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum RemoteAct {
    SendMessage {
        id: String,
        created_at: u64,
        text: String,
    },
    ReplyChoice {
        request: u64,
        choice: usize,
    },
    AllowOnce {
        request: u64,
        token: String,
    },
    RefuseApproval {
        request: u64,
        token: String,
    },
}

impl Control {
    fn pending(
        &mut self,
        session: u64,
        peer: &Peer<'_>,
        root: &Path,
        requests: Vec<ChatRequest>,
    ) -> Vec<Value> {
        self.reviews
            .retain(|_, review| review.until > peer.now && review.revision == peer.book.revision());
        requests
            .into_iter()
            .filter_map(|request| {
                let id = request.id.to_string();
                let question = single_question(&request);
                let command = command_review(&request, root);
                if question.is_none() && command.is_none() {
                    return None;
                }
                let key = (peer.pass.keys.device.clone(), session, request.id);
                if !self.reviews.contains_key(&key) {
                    if self.reviews.len() >= 2048 {
                        return None;
                    }
                    let mut random = [0; 32];
                    getrandom::fill(&mut random).ok()?;
                    self.reviews.insert(
                        key.clone(),
                        Review {
                            token: URL_SAFE_NO_PAD.encode(random),
                            revision: peer.book.revision(),
                            until: peer.now.saturating_add(REQUEST_WINDOW),
                        },
                    );
                }
                if let Some(question) = question {
                    Some(
                        json!({"kind": "question", "id": id, "question": question.text,
                        "choices": question.options}),
                    )
                } else {
                    let (command, folder) = command?;
                    Some(json!({"kind": "command", "id": id, "command": command,
                        "folder": folder, "approval": self.reviews.get(&key)?.token}))
                }
            })
            .collect()
    }

    fn dispatch(
        &mut self,
        access: &mut Access,
        shared: &Shared<'_>,
        peer: &Peer<'_>,
        mut act: Value,
    ) -> Result<Option<&'static str>> {
        let session = read_id(&act, "task").context("Unknown shared conversation")?;
        let agent = shared
            .agent(session)
            .context("This conversation is unavailable or outside the shared folder")?;
        if let Some(tag) = act.get("conversation") {
            ensure!(
                tag.as_str().is_some_and(|tag| paired_conversation_id(
                    agent.session(),
                    Some(&agent)
                )
                .is_ok_and(|current| current == tag)),
                "This conversation changed. Refresh Chat before sending."
            );
        }
        ensure!(
            (act["attachments"].is_null() || act["what"] == "send-message")
                && act["quote"].is_null()
                && act["ifLogin"].is_null(),
            "This host cannot accept that type of reply"
        );
        // The Reach wire encodes request and task IDs as strings.
        if let Some(request) = read_id(&act, "request") {
            act["request"] = json!(request);
        }
        let operation = RemoteAct::deserialize(&act).context("This phone action is unavailable")?;
        let request_id = match operation {
            RemoteAct::SendMessage {
                id,
                created_at,
                text,
            } => {
                ensure!(
                    (!text.trim().is_empty() || !act["attachments"].is_null())
                        && text.len() <= 4000
                        && text
                            .chars()
                            .all(|ch| !ch.is_control() || matches!(ch, '\t' | '\n' | '\r')),
                    "Enter a message up to 4 KB"
                );
                ensure!(agent.chat().ready, "This agent is not ready");
                let image = if act["attachments"].is_null() {
                    None
                } else {
                    let codex = shared.attachment_agent(session, peer.pass.role)?;
                    Some((
                        codex,
                        self.uploads.finish(peer, shared.folder, session, &act)?,
                    ))
                };
                if !access.reserve_reply(peer.pass, &id, created_at, peer.now)? {
                    return Err(ReplyAlreadyReceived.into());
                }
                let origin = PairedReply {
                    device: peer.pass.keys.device.clone(),
                    membership: peer.pass.membership(),
                    request: id,
                };
                if let Some((codex, (name, bytes))) = image {
                    codex.send_paired_image(&text, origin, name, &bytes)?;
                } else {
                    agent.send(text, origin)?;
                }
                return Ok(Some("queued"));
            }
            RemoteAct::ReplyChoice { request, .. }
            | RemoteAct::AllowOnce { request, .. }
            | RemoteAct::RefuseApproval { request, .. } => request,
        };
        let chat = agent.chat();
        let pending = chat
            .pending
            .iter()
            .find(|pending| pending.id == request_id)
            .context("This request was already resolved")?;
        let key = (peer.pass.keys.device.clone(), session, request_id);
        let review = self
            .reviews
            .get(&key)
            .filter(|review| review.revision == peer.book.revision() && review.until > peer.now)
            .context("Refresh Chat and review the current request")?;
        match operation {
            RemoteAct::ReplyChoice { choice, .. } => {
                let Agent::Codex(agent) = agent else {
                    anyhow::bail!("Answer this question in the ACP session");
                };
                let question =
                    single_question(pending).context("Read this question in desktop Chat")?;
                let option = question.options.get(choice).context("Unknown answer")?;
                self.reviews.remove(&key);
                agent.answer(request_id, vec![(question.id.clone(), option.clone())])?;
            }
            RemoteAct::AllowOnce { ref token, .. }
            | RemoteAct::RefuseApproval { ref token, .. } => {
                command_review(pending, shared.folder)
                    .context("Review this command on the host")?;
                ensure!(
                    review.token == *token,
                    "Refresh Chat and review the current command"
                );
                self.reviews.remove(&key);
                agent.decide(request_id, matches!(operation, RemoteAct::AllowOnce { .. }))?;
            }
            RemoteAct::SendMessage { .. } => unreachable!("reply handled before review"),
        }
        Ok(None)
    }
}

pub(crate) fn read_id(value: &Value, key: &str) -> Option<u64> {
    let text = value[key].as_str()?;
    let id: u64 = text.parse().ok()?;
    (id.to_string() == text).then_some(id)
}

fn single_question(request: &ChatRequest) -> Option<&Question> {
    let Prompt::Questions { questions } = &request.prompt else {
        return None;
    };
    let [question] = questions.as_slice() else {
        return None;
    };
    (!question.secret
        && !question.text.trim().is_empty()
        && question.text == redacted(&question.text, 1000)
        && (1..=10).contains(&question.options.len())
        && question
            .options
            .iter()
            .all(|choice| !choice.trim().is_empty() && *choice == redacted(choice, 200)))
    .then_some(question)
}

fn command_review<'a>(request: &'a ChatRequest, root: &Path) -> Option<(&'a str, &'a str)> {
    let Prompt::Command {
        command,
        folder,
        approve: true,
        deny: true,
    } = &request.prompt
    else {
        return None;
    };
    (!command.trim().is_empty()
        && *command == redacted(command, 2400)
        && *folder == redacted(folder, 400)
        && Path::new(folder)
            .canonicalize()
            .is_ok_and(|folder| folder.starts_with(root)))
    .then_some((command, folder))
}

pub(crate) fn in_scope(session: &Session, root: &Path) -> bool {
    !session.sign_in
        && session.imported.is_none()
        && session.parent.is_none()
        && session.background_job.is_none()
        && session
            .folder
            .canonicalize()
            .is_ok_and(|folder| folder.starts_with(root))
}

fn task(session: &Session, observed_at: u64) -> Value {
    let folder = session
        .folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Project");
    let title = session.label.as_deref().unwrap_or("Project terminal");
    let state = if session.waiting > 0 {
        "waiting"
    } else if session.working {
        "working"
    } else if session.ended {
        "stopped"
    } else {
        "idle"
    };
    json!({"key": session.id.to_string(), "title": redacted(title, 150), "folder": redacted(folder, 120),
        "agent": if session.codex_profile.is_some() { "codex" } else if session.acp { "acp" } else { "terminal" },
        "state": state, "line": "", "pending": [], "mine": false, "commandsRunning": false,
        "updatedAt": observed_at,
        "canRead": session.codex_profile.is_some() || session.acp})
}

fn read_earlier(agent: Option<&Agent<'_>>, session: &Session, cursor: &str) -> Result<ChatPage> {
    ensure!(cursor.len() <= 172, "Invalid conversation cursor");
    let before = String::from_utf8(URL_SAFE_NO_PAD.decode(cursor)?)?;
    if let Some(agent) = agent {
        agent.earlier(&before)
    } else if session.acp {
        acp::earlier_saved_chat(&codex::dev_home()?, session.id, &before)
    } else {
        anyhow::bail!("Open the saved conversation on the host to view its earlier messages");
    }
}

fn chat_picture(
    pictures: &mut Pictures,
    shared: &Shared<'_>,
    peer: &Peer<'_>,
    can_act: bool,
    request: &Value,
) -> Option<Value> {
    let id = request["task"].as_str()?.parse::<u64>().ok()?;
    let picture = request["picture"].as_str()?;
    let offset = request["offset"].as_u64()?;
    if picture.len() != 43 || offset >= codex::images::MAX_BYTES {
        return None;
    }
    let session = shared.chat_session(id)?;
    let agent = shared.agent(id)?;
    let Agent::Codex(codex) = &agent else {
        return None;
    };
    let location = pictures.locate(peer.now, &Scope::new(peer, shared.folder), id, picture)?;
    let history_allowed = location.history_allowed && can_act;
    let messages = if let Some(before) = &location.before {
        if !history_allowed {
            return None;
        }
        read_earlier(Some(&agent), session, before).ok()?.messages
    } else {
        agent.chat().messages
    };
    let size = if history_allowed { 24 } else { 16 };
    let visible = &messages[messages.len().saturating_sub(size)..];
    let message = visible
        .iter()
        .find(|message| message.user && message.id == location.message)?;
    if !message
        .images
        .iter()
        .take(4)
        .any(|image| image.id == location.image)
    {
        return None;
    }
    let source = codex.shared_picture_asset(&message.id, location.image)?;
    pictures.chunk(picture, &source, offset as usize)
}

fn cursor(messages: &[ChatMessage]) -> Option<String> {
    messages
        .first()
        .map(|message| URL_SAFE_NO_PAD.encode(&message.id))
}

fn reply_receipts(chat: &Chat, pass: &Pass) -> Vec<Value> {
    let owns = |reply: &PairedReply| {
        reply.device == pass.keys.device && reply.membership == pass.membership()
    };
    let mut receipts = Vec::new();
    for sent in &chat.delivered_replies {
        if owns(&sent.origin) {
            receipts.push(json!({"id": sent.origin.request, "state": "delivered",
                "cursor": URL_SAFE_NO_PAD.encode(&sent.message)}));
        }
    }
    for queued in &chat.queued {
        if let Some(reply) = queued.paired_reply.as_ref().filter(|reply| owns(reply)) {
            let state = if queued.state == Delivery::Unconfirmed {
                "unconfirmed"
            } else {
                "queued"
            };
            receipts.push(json!({"id": reply.request, "state": state,
                "text": redacted(&queued.text, 2400)}));
        }
    }
    receipts
}

fn activity(
    messages: &[ChatMessage],
    include_id: bool,
    mut attachments: impl FnMut(&ChatMessage) -> Vec<Value>,
) -> Vec<Value> {
    messages
        .iter()
        .filter_map(|message| {
            let attachments = attachments(message);
            if message.text.is_empty() && attachments.is_empty() {
                return None;
            }
            let mut row = json!({"kind": if message.user { "you" } else { "agent" },
                "text": redacted(&message.text, 2400)});
            if include_id {
                row["cursor"] = json!(URL_SAFE_NO_PAD.encode(&message.id));
            }
            if !attachments.is_empty() {
                row["attachments"] = json!(attachments);
            }
            Some(row)
        })
        .collect()
}

fn paired_conversation_id(session: &Session, agent: Option<&Agent<'_>>) -> Result<String> {
    let root = codex::dev_home()?;
    let material = match agent {
        Some(Agent::Codex(active)) => {
            codex::paired_conversation_material(session.id, Some(active))?
        }
        Some(Agent::Acp(active)) => {
            acp::paired_conversation_material(&root, session.id, Some(active))?
        }
        None if session.acp => acp::paired_conversation_material(&root, session.id, None)?,
        None => codex::paired_conversation_material(session.id, None)?,
    };
    Vault::new(&root)?.paired_conversation_id(&material)
}

fn conversation(
    task: &str,
    chat: &Chat,
    runner: &str,
    history_allowed: bool,
    attachments: impl FnMut(&ChatMessage) -> Vec<Value>,
) -> Value {
    let start = chat
        .messages
        .len()
        .saturating_sub(if history_allowed { 24 } else { 16 });
    let recent = &chat.messages[start..];
    let mut report = json!({"kind": "session", "task": task, "runner": runner,
        "activity": activity(recent, history_allowed, attachments), "usage": {"readings": [], "limits": []}});
    if history_allowed {
        report["history_allowed"] = json!(true);
        if start > 0 || chat.earlier {
            report["earlier"] = json!(cursor(recent));
        }
    }
    report
}

fn receipt(message: &str) -> bool {
    (1..=40).contains(&message.len())
        && message
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

pub(crate) fn redacted(text: &str, limit: usize) -> String {
    let masked = FORMATTED.replace_all(text, "••••");
    let mut cleaned = String::new();
    for line in masked.lines() {
        if !cleaned.is_empty() {
            cleaned.push('\n');
        }
        if LABEL.is_match(line) {
            cleaned.push_str("••••");
        } else {
            cleaned.push_str(line);
        }
        if cleaned.len() >= limit {
            cleaned.truncate(cleaned.floor_char_boundary(limit));
            break;
        }
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_reports_require_explicit_sharing_of_current_preparation() -> Result<()> {
        use togle_session::{CalendarEvent, JobState, MeetingCalendar, Repeat, Schedule};
        let root = tempfile::tempdir()?;
        let folder = root.path().canonicalize()?;
        let mut workspace = crate::workspace::Workspace::load(root.path())?;
        let at = 1_797_811_200;
        let calendar = workspace.save_job(
            None,
            None,
            Schedule {
                title: "Calendar fixture".into(),
                instructions: "Read calendar".into(),
                profile: "project-profile".into(),
                folder: folder.clone(),
                first_day: "2026-12-21".into(),
                time: "09:00".into(),
                timezone: "UTC".into(),
                repeat: Repeat::Daily,
                service: Some(Service::Calendar),
                meeting: None,
            },
            at,
        )?;
        let (_, mut update) = workspace.claim(calendar.id, calendar.version, at, false, None)?;
        update.state = JobState::Finished;
        workspace.publish_service_check(
            calendar.id,
            update,
            &crate::services::Check::new(Service::Calendar, calendar.id, at)?,
            crate::services::Checked {
                rows: ServiceRows::Calendar {
                    complete: true,
                    events: vec![CalendarEvent {
                        remote: "event-fixture".into(),
                        title: "Planning".into(),
                        start: at + 600,
                        end: at + 3600,
                    }],
                },
                binding: Some("calendar-fixture".into()),
            },
            at,
        )?;
        let meeting = workspace.save_meeting(
            None,
            None,
            String::new(),
            None,
            Some(MeetingCalendar {
                job: calendar.id,
                event: "event-fixture".into(),
            }),
        )?;
        fn prepare(
            workspace: &mut crate::workspace::Workspace,
            folder: &Path,
            meeting: &togle_session::Meeting,
            at: i64,
        ) -> Result<()> {
            let job = workspace.prepare_meeting(
                meeting.id,
                meeting.version,
                "project-profile".into(),
                folder.into(),
            )?;
            let (_, mut run) = workspace.claim(job.id, job.version, at, false, None)?;
            run.state = JobState::Finished;
            workspace.publish_preparation(
                meeting.id,
                run,
                "Decide on the timeline\napi_key = private-value",
            )
        }
        prepare(&mut workspace, &folder, &meeting, at)?;
        let report = |workspace: &crate::workspace::Workspace, allowed| {
            project_report(
                workspace,
                &folder,
                &[],
                allowed,
                at as u64 * 1000,
                json!({"n":"calendarFixture","at":at * 1000}),
                WorkspaceView::Calendar,
            )
        };
        assert!(report(&workspace, true)?["items"][0]["preparation"].is_null());
        assert!(report(&workspace, true)?["items"][0]["meeting_chat"].is_null());
        assert!(
            workspace
                .share_preparation(meeting.id, meeting.version, true)
                .is_err()
        );
        let current = workspace.meeting(meeting.id)?;
        let shared = workspace.share_preparation(current.id, current.version, true)?;
        assert_eq!(
            report(&workspace, true)?["items"][0]["preparation"],
            "Decide on the timeline\n••••"
        );
        assert!(report(&workspace, false)?.get("items").is_none());
        prepare(&mut workspace, &folder, &shared, at)?;
        assert!(report(&workspace, true)?["items"][0]["preparation"].is_null());
        assert!(report(&workspace, true)?["items"][0]["prepare"].is_null());
        let current = workspace.meeting(meeting.id)?;
        let paired_preparation =
            workspace.allow_device_preparation(current.id, current.version, true)?;
        assert_eq!(
            report(&workspace, true)?["items"][0]["prepare"]["meeting"],
            paired_preparation.id
        );
        assert!(
            workspace
                .paired_preparation(&paired_preparation, &folder.join("other-project"))
                .is_none()
        );
        let changed = workspace.set_meeting_sources(
            paired_preparation.id,
            paired_preparation.version,
            Vec::new(),
        )?;
        assert!(!changed.device_preparation);
        assert!(report(&workspace, true)?["items"][0]["prepare"].is_null());
        workspace.add_meeting_exchange(
            meeting.id,
            "Private question".into(),
            "Private answer".into(),
            "fixture-connection".into(),
        )?;
        let event = &report(&workspace, true)?["items"][0];
        assert!(event.get("meeting_chat").is_none() && event.get("captions").is_none());
        assert!(!event.to_string().contains("Private answer"));
        Ok(())
    }

    #[test]
    fn shared_chat_masks_credential_formats_and_labeled_lines_before_truncation() {
        let text = redacted(
            "Useful context\napi_key = actual-value\nuse sk-proj-0000000000000000 to verify\n",
            200,
        );
        assert_eq!(text, "Useful context\n••••\nuse •••• to verify");
    }

    #[test]
    fn project_report_requires_a_grant_and_hides_unscoped_links_and_service_jobs() -> Result<()> {
        let root = tempfile::tempdir()?;
        let shared = root.path().join("shared");
        let private = root.path().join("private");
        std::fs::create_dir(&shared)?;
        std::fs::create_dir(&private)?;
        let shared = shared.canonicalize()?;
        let mut workspace = crate::workspace::Workspace::load(root.path())?;
        let sessions = [
            serde_json::from_value(json!({"id": 1, "pid": 0, "folder": shared}))?,
            serde_json::from_value(json!({"id": 2, "pid": 0, "folder": private}))?,
        ];
        for (title, links) in [
            ("Shared task", &[1][..]),
            ("Mixed accounts", &[1, 2]),
            ("Unlinked", &[]),
        ] {
            let mut task =
                workspace.save_task(None, None, title.into(), "Private notes".into(), false)?;
            for link in links {
                task = workspace.link_session(
                    task.id,
                    task.version,
                    task.links_version,
                    *link,
                    true,
                )?;
            }
        }
        let mut schedule = togle_session::Schedule {
            title: "Project build".into(),
            instructions: "Unshared job prompt".into(),
            profile: "profile-1".into(),
            folder: shared.clone(),
            first_day: "2026-12-21".into(),
            time: "09:00".into(),
            timezone: "UTC".into(),
            repeat: togle_session::Repeat::Daily,
            service: None,
            meeting: None,
        };
        workspace.save_job(None, None, schedule.clone(), 1_797_811_200)?;
        schedule.title = "Company email".into();
        schedule.service = Some(togle_session::Service::Email);
        let at = 1_797_811_200;
        let mailbox = workspace.save_job(None, None, schedule.clone(), at)?;
        let publish = |workspace: &mut crate::workspace::Workspace,
                       job: &togle_session::ScheduledJob,
                       title: &str| {
            let (_, mut run) = workspace.claim(job.id, job.version, at, false, None)?;
            run.state = togle_session::JobState::Finished;
            let check = crate::services::Check::new(Service::Email, job.id, at)?;
            workspace.publish_service_check(
                job.id,
                run,
                &check,
                crate::services::Checked {
                    rows: ServiceRows::Inbox {
                        items: vec![togle_session::InboxItem {
                            title: title.into(),
                            sender: None,
                            due: None,
                            urgent: true,
                            next: "Review the summary".into(),
                            draft: Some("A private draft".into()),
                        }],
                    },
                    binding: Some("fixture-account".into()),
                },
                at,
            )
        };
        publish(&mut workspace, &mailbox, "Shared Inbox row")?;
        schedule.folder = private.clone();
        let private_mailbox = workspace.save_job(None, None, schedule.clone(), at)?;
        publish(&mut workspace, &private_mailbox, "Private Inbox row")?;
        let request = json!({"kind": "project-tasks", "n": "fixture", "at": 1000});
        let denied = project_report(
            &workspace,
            &shared,
            &sessions,
            false,
            1000,
            request.clone(),
            WorkspaceView::Tasks,
        )?;
        assert_eq!(denied["allowed"], false);
        assert!(denied.get("tasks").is_none());
        let report = project_report(
            &workspace,
            &shared,
            &sessions,
            true,
            1000,
            request,
            WorkspaceView::Tasks,
        )?;
        assert_eq!(report["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(report["tasks"][0]["title"], "Shared task");
        assert_eq!(report["scheduled"].as_array().unwrap().len(), 1);
        assert_eq!(report["scheduled"][0]["title"], "Project build");
        let encoded = report.to_string();
        assert!(!encoded.contains("Private notes"));
        assert!(!encoded.contains("Unshared job prompt"));
        let inbox_request = json!({"kind": "project-inbox", "n": "fixture", "at": 1000});
        let denied_inbox = project_report(
            &workspace,
            &shared,
            &[],
            false,
            1000,
            inbox_request.clone(),
            WorkspaceView::Inbox,
        )?;
        assert!(denied_inbox.get("items").is_none());
        let inbox = project_report(
            &workspace,
            &shared,
            &[],
            true,
            1000,
            inbox_request.clone(),
            WorkspaceView::Inbox,
        )?;
        assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
        assert_eq!(inbox["items"][0]["title"], "Shared Inbox row");
        assert!(inbox["items"][0].get("draft").is_none());
        let current = workspace
            .scheduled_jobs(at)
            .jobs
            .into_iter()
            .find(|job| job.id == private_mailbox.id)
            .unwrap();
        schedule.folder = shared.clone();
        workspace.save_job(Some(current.id), Some(current.version), schedule, at)?;
        let inbox = project_report(
            &workspace,
            &shared,
            &[],
            true,
            1000,
            inbox_request,
            WorkspaceView::Inbox,
        )?;
        assert_eq!(
            inbox["items"].as_array().unwrap().len(),
            1,
            "Moving a schedule must not expose an old feed"
        );
        Ok(())
    }
}
