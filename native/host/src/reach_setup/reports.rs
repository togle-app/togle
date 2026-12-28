mod approvals;
mod continuation;
mod groups;
pub(crate) use groups::organize::{Decision as GroupDecision, authorize};
mod inbox;
mod pictures;
mod project;
// The device key of these tests stays in the credential store of Windows.
#[cfg(all(test, target_os = "windows"))]
mod deciding;
#[cfg(all(test, target_os = "windows"))]
mod repeated;
mod scope;
mod uploads;
pub(super) use approvals::sees;
#[cfg(feature = "geni-api")]
pub(crate) use project::shared_schedules;
#[cfg(any(feature = "geni-api", test))]
pub(crate) use project::shared_tasks;
pub(crate) use project::{
    ViewGrant, change_task, project_report, request_id as project_request_id, shared_schedule,
};
use scope::state;
pub(crate) use scope::{in_scope, scope_sessions};

use super::{access::Access, broker::shares, files, vault::Vault};
pub(crate) use crate::credentials::redacted;
use crate::server::SessionState;
use crate::{chat_history::display, cli, codex};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use pictures::{Location, Pictures, Scope};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use togle_native_reach::{DeviceKind, Pass, Roster};
use togle_session::{
    Chat, ChatMessage, ChatPage, Delivery, Outside, PairedQueue, PairedReply, Service, ServiceRows,
    Session, WorkspaceView,
};
use uploads::Uploads;

const REQUEST_WINDOW: u64 = 60_000;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Query {
    Want {
        at: u64,
        #[serde(default, rename = "nativeAgentUsage")]
        usage: bool,
        #[serde(default, rename = "nativeBadges")]
        badges: bool,
        #[serde(default, rename = "nativeGroups")]
        groups: bool,
        #[serde(default, rename = "nativeSessionWindow")]
        window: Option<togle_session::SessionWindow>,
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
    NativeAgentUsage,
    Session {
        task: String,
        #[serde(default)]
        native_history: bool,
        #[serde(default)]
        native_receipts: bool,
        #[serde(default)]
        native_drafts: bool,
        #[serde(default)]
        native_continue: bool,
        #[serde(default)]
        native_answers: bool,
        #[serde(default, rename = "longReplies")]
        long_replies: bool,
        before: Option<String>,
    },
}

pub struct Shared<'a> {
    pub folder: &'a crate::reach_setup::SharedFolder,
    pub workspace: &'a crate::workspace::Workspace,
    pub meter: &'a mut crate::usage::Meter,
    pub sessions: Vec<Session>,
    pub groups: Option<&'a togle_session::AgentGroups>,
    pub cli: &'a BTreeMap<u64, cli::Journal>,
    pub notices: BTreeMap<u64, togle_session::DeviceNotice>,
    pub terminals: Option<&'a BTreeMap<u64, SessionState>>,
}

impl Shared<'_> {
    fn agent_usage(
        &mut self,
        access: &mut Access,
        peer: &Peer<'_>,
    ) -> Result<Option<togle_session::AgentUsage>> {
        if !access.project(peer.book, peer.pass, self.folder, WorkspaceView::AgentUsage)? {
            return Ok(None);
        }
        let mut report = self.meter.look();
        for profile in &mut report.profiles {
            profile.name = redacted(&profile.name, 60);
        }
        Ok(report.valid().then_some(report))
    }

    fn agent(&self, session: u64) -> Option<&cli::Journal> {
        self.cli
            .get(&session)
            .filter(|agent| in_scope(&agent.session, self.folder))
    }

    // Chat polls more often than the Sessions list. Both must be able to
    // open a resumed master, or a surviving shell, without changing pages.
    fn available_terminals(&self, session: &Session) -> Option<&BTreeMap<u64, SessionState>> {
        self.terminals.filter(|terminals| {
            terminals
                .get(&session.id)
                .is_some_and(|state| !state.process.ended())
                || super::terminal::retained_master(terminals, session)
                || self
                    .cli
                    .get(&session.id)
                    .is_some_and(|agent| !agent.live().ended)
        })
    }

    fn chat_session(&self, id: u64) -> Option<&Session> {
        self.sessions.iter().find(|session| {
            session.id == id
                && (session.codex_profile.is_some() || session.terminal_history())
                && in_scope(session, self.folder)
        })
    }

    fn attachment_agent(&self, id: u64, role: DeviceKind) -> Result<&cli::Journal> {
        self.chat_session(id)
            .context("This conversation is outside the shared folder")?;
        let agent = self
            .agent(id)
            .context("Open an active Chat to attach an image")?;
        ensure!(
            self.terminals.is_some(),
            "Terminal input access is required"
        );
        ensure!(
            matches!(role, DeviceKind::Phone | DeviceKind::Computer) && agent.accepts_image(),
            "This conversation cannot accept an image now"
        );
        Ok(agent)
    }
}

/// Who sent a request, before anything about it is checked.
pub struct Caller<'a> {
    pub book: &'a Roster,
    pub device: &'a str,
    pub connection: &'a str,
}

pub struct Peer<'a> {
    pub book: &'a Roster,
    pub pass: &'a Pass,
    pub now: u64,
    pub connection: &'a str,
}

#[derive(Default)]
pub struct Control {
    approvals: approvals::Approvals,
    continuations: BTreeMap<(String, u64), continuation::Offer>,
    pictures: Pictures,
    uploads: Uploads,
    files: files::Inbox,
}

/// The same message came before, and no agent has a clear record of it.
#[derive(Debug)]
struct Unconfirmed;

impl std::fmt::Display for Unconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Delivery could not be confirmed. Check the conversation on your computer.")
    }
}

impl std::error::Error for Unconfirmed {}

impl Control {
    pub fn clear(&mut self, device: &str) {
        self.continuations.retain(|(peer, _), _| peer != device);
        self.pictures.clear(device);
        self.uploads.clear(device);
        self.files.clear(device);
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
        Query::Want { at, .. } | Query::PhoneRead { at, .. } | Query::Act { at, .. } => *at,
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
            if files::handles(&act) {
                let received = control.terminal_files(&shared, &peer, can_act, &act);
                return Ok(Some(match received {
                    Ok(paths) => {
                        let mut reply = json!({"kind": "acted", "n": n, "ok": true, "at": now});
                        if let Some(paths) = paths {
                            reply["paths"] = json!(paths);
                        }
                        reply
                    }
                    Err(error) => {
                        json!({"kind": "acted", "n": n, "ok": false, "message": error.to_string(),
                        "at": now})
                    }
                }));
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
                    control.dispatch(access, &shared, &peer, act, at)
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
                    let certain = !error.is::<Unconfirmed>() && !error.is::<cli::Typed>();
                    if image_reply && certain {
                        reply["image_rejected"] = json!(true);
                    }
                    reply
                }
            }
        }
        Query::Want {
            usage,
            badges,
            groups,
            window,
            ..
        } => {
            let badges = badges && peer.pass.role == DeviceKind::Phone;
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
            let geni_queries = cfg!(feature = "geni-api") && peer.pass.role == DeviceKind::Phone;
            let mut tasks = Vec::new();
            let page = scope::page(
                &mut shared.sessions,
                shared.folder,
                shared.terminals,
                window,
            );
            // The phone only needs to know that a task exists. Its title
            // and current membership are fetched on demand under the Tasks
            // grant. An out-of-project link excludes the entire task.
            let linked = if project_tasks
                && shared.terminals.is_some()
                && peer.pass.role == DeviceKind::Phone
            {
                project::linked_tasks(shared.workspace, &shared.sessions, shared.folder)
            } else {
                Default::default()
            };
            let visible = &shared.sessions[..page.recent];
            let sections = if groups && peer.pass.role == DeviceKind::Computer {
                shared
                    .groups
                    .map(|library| groups::visible(library, visible, shared.folder))
                    .unwrap_or_default()
            } else {
                Default::default()
            };
            let extra = page.extra.iter().map(|&index| &shared.sessions[index]);
            for session in visible.iter().chain(extra) {
                let changed = if session.terminal_history() {
                    codex::dev_home()
                        .ok()
                        .and_then(|home| cli::last_change(&home, session.id))
                } else if session.codex_profile.is_some() {
                    codex::last_change(session.id)
                } else {
                    None
                };
                let title = shared
                    .groups
                    .and_then(|groups| groups.titles.get(&session.id));
                let mut row = task(
                    session,
                    title.map(String::as_str),
                    session.updated_at.min(now).max(activity_time(changed, now)),
                );
                if let Some(group) = sections.get(&session.id) {
                    row["nativeGroup"] = json!(group);
                }
                if shared
                    .groups
                    .is_some_and(|groups| groups.archived.contains(&session.id))
                {
                    row["nativeArchived"] = json!(true);
                }
                if session.agent_item()
                    && let Some(open) = linked.get(&session.id)
                {
                    row["nativeLinkedTask"] = json!(true);
                    if badges {
                        row["nativeOpenTask"] = json!(open);
                    }
                }
                if can_act
                    && shared.terminals.is_some()
                    && let Some(agent) = shared.agent(session.id)
                {
                    let (chat, status) = agent.chat_status();
                    row["state"] = json!(status.as_str());
                    row["mine"] = json!(!chat.disconnected);
                    if badges
                        && !chat.disconnected
                        && let Some(notice) = shared.notices.get(&session.id)
                    {
                        row["nativeNotice"] = json!(notice);
                    }
                    // Its queue takes what the CLI cannot take right now.
                    row["canSend"] = json!(!chat.disconnected);
                    if chat.can_interrupt {
                        row["canStop"] = json!(true);
                        row["turn"] = json!(chat.queue.turn);
                    }
                    let need = chat.asks.or_else(|| approvals::need(&chat.pending));
                    if let Some(need) = need.filter(|_| !chat.disconnected) {
                        row["waitingFor"] = json!(need.words());
                    }
                    let approvals = &control.approvals;
                    row["pending"] = json!(approvals.offer(
                        &peer,
                        shared.folder,
                        session.id,
                        &chat.pending,
                        false
                    ));
                    let refusal =
                        approvals.refusal(&peer, shared.folder, session.id, &chat.pending);
                    if let Some(refusal) = refusal {
                        row["nativeRefusal"] = json!(refusal);
                    }
                }
                if let Some(terminals) = shared.available_terminals(session) {
                    row["remoteTerminal"] = json!(true);
                    row["nativePanes"] = json!(super::terminal::panes(terminals, session.id));
                }
                tasks.push(row);
            }
            let mut reply = json!({"kind": "tasks", "at": now, "canAct": can_act, "phoneReports": true,
                "desktopReports": true, "nativeProjectTasks": project_tasks, "nativeProjectInbox": inbox,
                "nativeProjectCalendar": calendar, "nativeAgentSetup": agent_setup,
                "nativeGeniQueries": geni_queries,
                "nativeDesktopTerminal": desktop_terminal, "tasks": tasks});
            if let Some(history) = page.history {
                reply["nativeSessionPage"] = json!(history);
            }
            if can_act && shared.terminals.is_some() {
                reply["fileActions"] = json!(true);
            }
            if groups && peer.pass.role == DeviceKind::Computer {
                if let Some(library) = shared.groups
                    && let Some(authority) = groups::organize::authority(
                        access,
                        &peer,
                        shared.folder,
                        library,
                        visible,
                        &sections,
                    )?
                {
                    reply["nativeGroupAccess"] = json!(authority.access);
                }
                // Advertise the permission without reading profile totals.
                // Each actual read checks this grant again.
                reply["nativeUsageShared"] = json!(access.project(
                    peer.book,
                    peer.pass,
                    shared.folder,
                    WorkspaceView::AgentUsage
                )?);
            }
            if badges {
                reply["nativeBadges"] = json!(true);
            }
            // A computer with the chat grant may ask about Geni sessions here.
            if cfg!(feature = "geni-api") && peer.pass.role == DeviceKind::Computer && can_act {
                reply["nativeGeniSessions"] = json!(true);
            }
            if (badges || groups && peer.pass.role == DeviceKind::Computer) && inbox {
                reply["nativeOpenInbox"] =
                    json!(inbox::Inbox::shared(shared.workspace, shared.folder).open());
            }
            if usage
                && peer.pass.role == DeviceKind::Phone
                && let Some(report) = shared.agent_usage(access, &peer)?
            {
                reply["nativeAgentUsage"] = serde_json::to_value(report)?;
            }
            reply
        }
        Query::PhoneRead {
            n,
            query: ReadQuery::NativeAgentUsage,
            ..
        } => {
            ensure!(receipt(&n), "Invalid usage request");
            json!({"kind": "phone-report", "n": n, "at": now,
                "report": {"kind": "native-agent-usage", "usage": shared.agent_usage(access, &peer)?}})
        }
        Query::PhoneRead {
            n,
            query:
                ReadQuery::Session {
                    task,
                    native_history,
                    native_receipts,
                    native_drafts,
                    native_continue,
                    native_answers,
                    long_replies,
                    before,
                },
            ..
        } => {
            ensure!(receipt(&n), "Invalid chat request");
            let Some((id, shared_session)) = task
                .parse::<u64>()
                .ok()
                .and_then(|id| shared.chat_session(id).map(|session| (id, session)))
            else {
                // Do not distinguish a private session from a missing one or
                // strand the sender waiting for a reply that will never come.
                return Ok(Some(json!({"kind": "phone-report", "n": n,
                    "report": {"kind": "unavailable"}})));
            };
            let agent = shared.agent(id);
            let runner = if let Some(profile) = &shared_session.cli {
                profile.provider.key()
            } else if shared_session.terminal_history() {
                "archive"
            } else {
                "codex"
            };
            let history_allowed = native_history && can_act;
            let scope = Scope::new(&peer, shared.folder);
            let mut attachments = |message: &ChatMessage| {
                let Some(agent) = agent else {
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
            // Phones and computers use the same opaque conversation identity.
            // A numeric task key alone is insufficient after a host restore.
            // Local drafts stay attached to this conversation even while
            // reply access is disabled. Neither draft text nor a grant is shared.
            let identity = if native_drafts
                && matches!(peer.pass.role, DeviceKind::Computer | DeviceKind::Phone)
            {
                paired_conversation_id(shared_session, agent).ok()
            } else {
                None
            };
            if let Some(before) = &before {
                let mut report = json!({"kind": "session", "task": task, "runner": runner,
                    "activity": [], "usage": {"readings": [], "limits": []}, "history_allowed": history_allowed});
                if let Some(tag) = identity {
                    report["conversation"] = json!(tag);
                }
                if history_allowed {
                    match read_earlier(agent, shared_session, before) {
                        Ok(page) => {
                            let shown = Shown {
                                cursors: true,
                                long: long_replies,
                                work: native_drafts,
                            };
                            let (items, start) =
                                activity(&page.messages, Vec::new(), shown, attachments);
                            let recent = &page.messages[start..];
                            report["activity"] = Value::Array(items);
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
            let (chat, status) = if let Some(agent) = &agent {
                agent.chat_status()
            } else if shared_session.terminal_history() {
                (
                    cli::saved_chat(&codex::dev_home()?, id)?,
                    shared_session.agent_status(),
                )
            } else {
                (codex::saved_chat(id)?, shared_session.agent_status())
            };
            let shown = Shown {
                cursors: history_allowed,
                long: long_replies,
                work: native_drafts,
            };
            let mut report = conversation(&task, &chat, runner, shown, &mut attachments);
            if native_continue {
                report["native_terminal"] =
                    json!(shared.available_terminals(shared_session).is_some());
            }
            // Its agent runs it without a window, so opening its screen stops
            // nothing.
            let background = shared_session.outside == Some(Outside::Background);
            if background {
                report["native_background"] = json!(true);
            }
            if let Some(tag) = identity {
                if native_continue
                    && can_act
                    && shared.terminals.is_some()
                    && task == id.to_string()
                    && let Some(takeover) =
                        control.offer_takeover(&peer, &scope, shared_session, &tag)
                {
                    report["native_takeover"] = json!(takeover);
                }
                if native_continue
                    && can_act
                    && shared.terminals.is_some()
                    && chat.disconnected
                    && chat.can_resume
                    && (background || !chat.working)
                    && !chat.ready
                    && chat.pending.is_empty()
                    && task == id.to_string()
                    && let Some(offer) = control.offer_continuation(
                        &peer,
                        &scope,
                        shared_session,
                        shared.cli.get(&id),
                        &tag,
                    )
                {
                    report["native_continue"] = json!(offer);
                }
                report["conversation"] = json!(tag);
            }
            let can_send = can_act
                && !chat.disconnected
                && (!shared_session.terminal_history() || shared.terminals.is_some());
            let queue = agent
                .filter(|_| can_send)
                .and_then(cli::Journal::paired_queue);
            if can_act && native_receipts {
                report["receipts"] = json!(reply_receipts(&chat, peer.pass, queue.is_some()));
                report["native_quotes"] = json!(true);
            }
            // The queue takes what the CLI cannot take right now.
            report["canSend"] = json!(can_send);
            report["canStop"] = json!(can_send && chat.can_interrupt);
            // A device names this turn when it stops it.
            if can_send && let Some(turn) = &chat.queue.turn {
                report["turn"] = json!(turn);
            }
            report["native_stopping"] = json!(can_send && chat.queue.stopping);
            report["native_holds"] = json!(chat.queue.holds);
            let need = chat.asks.or_else(|| approvals::need(&chat.pending));
            if can_send && let Some(need) = need {
                report["waitingFor"] = json!(need.words());
            }
            if let Some(queue) = queue {
                report["queue"] = json!(PairedQueue {
                    messages: queue
                        .messages
                        .iter()
                        .map(|text| match display::queued(text) {
                            text if text.is_empty() => "Picture".into(),
                            text => text,
                        })
                        .collect(),
                    ..queue
                });
            }
            // This observation belongs to the exact conversation above.
            report["state"] = json!(status.as_str());
            if can_send
                && matches!(peer.pass.role, DeviceKind::Phone | DeviceKind::Computer)
                && chat.queue.accepts
            {
                report["native_image_upload"] = json!(true);
            }
            report["pending"] = json!(if can_send && shared.terminals.is_some() {
                let approvals = &control.approvals;
                let answers = native_answers
                    && runner == "codex"
                    && matches!(peer.pass.role, DeviceKind::Phone | DeviceKind::Computer);
                approvals.offer(&peer, shared.folder, id, &chat.pending, answers)
            } else {
                Vec::new()
            });
            if can_send
                && shared.terminals.is_some()
                && let Some(refusal) =
                    control
                        .approvals
                        .refusal(&peer, shared.folder, id, &chat.pending)
            {
                report["native_refusal"] = json!(refusal);
            }
            json!({"kind": "phone-report", "n": n, "report": report})
        }
    };
    Ok(Some(result))
}

fn service_source(job: &togle_session::ScheduledJob) -> String {
    if job.schedule.profile == crate::workspace::PHONE_PROFILE {
        return redacted(&job.schedule.title, 120);
    }
    let profile = crate::local::profile(togle_session::Provider::Codex, &job.schedule.profile)
        .map_or_else(|_| job.schedule.title.clone(), |profile| profile.name);
    let service = job
        .schedule
        .service
        .map_or("Service", |service| service.label());
    redacted(&format!("{service} · {profile}"), 120)
}

/// Says of one shared event that its meeting runs now. What is said in it
/// stays here.
#[cfg_attr(not(feature = "voice"), allow(dead_code))]
#[cfg(any(test, feature = "voice"))]
pub(crate) fn mark_live(report: &mut Value, meeting: &togle_session::Meeting) {
    let key = match &meeting.calendar {
        Some(link) => event_key(link.job, &link.event),
        None => togle_session::planner::phone::saved_key(meeting.id),
    };
    let rows = report["items"].as_array_mut().into_iter().flatten();
    for row in rows.filter(|row| row["key"] == key.as_str()) {
        row["live"] = json!(true);
    }
}

/// The desktop can compare its local event with a shared occurrence without
/// transmitting an invitation or a provider identifier to another device.
pub fn event_key(job: u64, remote: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"togle:shared-calendar-event:v1");
    hash.update(job.to_be_bytes());
    hash.update(remote.as_bytes());
    format!("{:x}", hash.finalize())
}

fn calendar_view(
    workspace: &crate::workspace::Workspace,
    folder: &crate::reach_setup::SharedFolder,
    mut report: Value,
    now: i64,
) -> Value {
    let schedule = workspace.scheduled_jobs(now);
    let zone = schedule
        .timezone
        .parse::<chrono_tz::Tz>()
        .unwrap_or(chrono_tz::UTC);
    report["today"] = json!(schedule.today);
    report["timezone"] = json!(schedule.timezone);
    let mut rows = Vec::new();
    let mut checks = Vec::new();
    for (job, snapshot) in workspace.service_snapshots() {
        let ServiceRows::Calendar { events, .. } = &snapshot.rows else {
            continue;
        };
        if job.schedule.service != Some(Service::Calendar) || !shares(folder, &job.schedule.folder)
        {
            continue;
        }
        let source = service_source(job);
        if checks.len() < 40 {
            checks.push((job, snapshot, source.clone()));
        }
        rows.extend(
                        events
                            .iter()
                            .filter(|event| event.end >= now)
                            .take(40)
                            .filter_map(|event| {
                                let start = chrono::DateTime::from_timestamp(event.start, 0)?.with_timezone(&zone);
                                let when = start
                                    .format("%a, %b %-d · %H:%M %Z")
                                    .to_string();
                                let preparation = workspace
                                    .shared_preparation(job.id, &event.remote)
                                    .map(|text| {
                                        text.chars()
                                            .filter(|ch| {
                                                !ch.is_control() || matches!(*ch, '\t' | '\n')
                                            })
                                            .collect::<String>()
                                    });
                                let prepare = workspace.calendar_preparation(job.id, &event.remote, folder)
                                    .map(|(meeting, version, state)| json!({
                                        "meeting": meeting, "version": version,
                                        "working": state.is_some_and(|state| state.active()),
                                        "ready_for_review": state == Some(togle_session::JobState::Finished) && preparation.is_none(),
                                        "failed": matches!(state, Some(togle_session::JobState::Failed | togle_session::JobState::Interrupted)),
                                    }));
                                Some(json!({
                                    "title": redacted(&event.title, 200), "source": source,
                                    "calendar": job.id, "key": event_key(job.id,&event.remote), "day": start.date_naive().to_string(),
                                    "time": start.format("%-I:%M %p").to_string(),
                                    "minutes": event.end.saturating_sub(event.start).max(0) / 60,
                                    "start": event.start, "when": when, "preparation": preparation, "prepare": prepare,
                                }))
                            }),
                    );
    }
    rows.sort_by_key(|row| row["start"].as_i64());
    rows.truncate(40);
    let checks = checks
        .into_iter()
        .filter_map(|(job, snapshot, source)| {
            let label = if rows.iter().any(|row| row["calendar"] == job.id) {
                source
            } else {
                Service::Calendar.label().into()
            };
            workspace.check_status(job, label, snapshot)
        })
        .collect::<Vec<_>>();
    if !checks.is_empty() {
        report["checks"] = json!(checks);
    }
    report["items"] = Value::Array(rows);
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
        quote: Option<togle_session::Quote>,
    },
    /// An earlier version names no turn.
    Stop {
        turn: Option<String>,
    },
    ReplyChoice {
        choice: usize,
    },
    ReplyText(togle_session::QuestionAnswer),
    AllowOnce {
        token: String,
    },
    RefuseApproval {
        token: String,
    },
    EndCommands {
        turn: Option<String>,
    },
    ManageQueue {
        revision: String,
        action: QueueAct,
        index: Option<usize>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum QueueAct {
    Send,
    Remove,
}

impl Control {
    /// Files for a terminal that this device can type into. They become
    /// files here, and the device pastes their paths itself.
    fn terminal_files(
        &mut self,
        shared: &Shared<'_>,
        peer: &Peer<'_>,
        can_act: bool,
        act: &Value,
    ) -> Result<Option<Vec<String>>> {
        let open = read_id(act, "task").filter(|id| {
            shared
                .terminals
                .and_then(|terminals| terminals.get(id))
                .is_some_and(|state| in_scope(&state.process.session, shared.folder))
        });
        let session = open
            .filter(|_| can_act)
            .context("This device is not accepting files for this session.")?;
        let sender = files::Sender {
            device: peer.pass.keys.device.clone(),
            revision: peer.book.revision(),
            session,
        };
        let root = codex::dev_home()?;
        self.files.receive(&root, sender, peer.now, act)
    }

    fn dispatch(
        &mut self,
        access: &mut Access,
        shared: &Shared<'_>,
        peer: &Peer<'_>,
        act: Value,
        at: u64,
    ) -> Result<Option<&'static str>> {
        let session = read_id(&act, "task").context("Unknown shared conversation")?;
        let agent = shared
            .agent(session)
            .context("This conversation is unavailable or outside the shared folder")?;
        let decides = matches!(
            act["what"].as_str(),
            Some("reply-choice" | "reply-text" | "allow-once" | "refuse-approval")
        );
        ensure!(
            shared.terminals.is_some(),
            if decides {
                approvals::NO_ACCESS
            } else {
                "Terminal input access is required"
            }
        );
        if let Some(tag) = act.get("conversation") {
            ensure!(
                tag.as_str()
                    .is_some_and(|tag| paired_conversation_id(&agent.session, Some(agent))
                        .is_ok_and(|current| current == tag)),
                "This conversation changed. Check it and send again."
            );
        }
        ensure!(
            ((act["attachments"].is_null() && act["quote"].is_null())
                || act["what"] == "send-message")
                && act["ifLogin"].is_null(),
            "This host cannot accept that type of reply"
        );
        let (id, created_at, text, quote) = match RemoteAct::deserialize(&act)
            .context("Use the agent terminal for this action")?
        {
            RemoteAct::SendMessage {
                id,
                created_at,
                text,
                quote,
            } => (id, created_at, text, quote),
            RemoteAct::Stop { turn } => {
                agent.stop_turn(turn.as_deref(), at)?;
                return Ok(None);
            }
            RemoteAct::ReplyChoice { choice } => {
                let choice = approvals::Decision::Choice(choice);
                self.approvals
                    .decide(peer, shared.folder, agent, &act, choice)?;
                agent.person_acts();
                return Ok(None);
            }
            RemoteAct::ReplyText(answer) => {
                let codex = agent
                    .session
                    .cli
                    .as_ref()
                    .is_some_and(|profile| profile.provider == togle_session::Provider::Codex);
                ensure!(
                    codex
                        && shared.chat_session(session).is_some()
                        && matches!(peer.pass.role, DeviceKind::Phone | DeviceKind::Computer)
                        && !agent.live().ended,
                    approvals::NO_ACCESS
                );
                let decision = approvals::Decision::Answer(&answer);
                self.approvals
                    .decide(peer, shared.folder, agent, &act, decision)?;
                agent.person_acts();
                return Ok(None);
            }
            RemoteAct::AllowOnce { token } => {
                let yes = approvals::Decision::Approve(&token);
                self.approvals
                    .decide(peer, shared.folder, agent, &act, yes)?;
                return Ok(None);
            }
            RemoteAct::RefuseApproval { token } => {
                let no = approvals::Decision::Refuse(&token);
                self.approvals
                    .decide(peer, shared.folder, agent, &act, no)?;
                return Ok(None);
            }
            RemoteAct::EndCommands { turn } => {
                agent.end_commands_of(turn.as_deref(), at)?;
                return Ok(None);
            }
            RemoteAct::ManageQueue {
                revision,
                action,
                index,
            } => {
                let index = match action {
                    QueueAct::Send => None,
                    QueueAct::Remove => Some(index.context("That message is no longer queued.")?),
                };
                agent.change_paired_queue(&revision, index)?;
                return Ok(None);
            }
        };
        ensure!(
            (!text.trim().is_empty() || (quote.is_none() && !act["attachments"].is_null()))
                && togle_session::quote::fits_reply(&text)
                && text
                    .chars()
                    .all(|ch| !ch.is_control() || matches!(ch, '\t' | '\n' | '\r')),
            "Enter a message up to 4,000 characters"
        );
        let origin = PairedReply {
            device: peer.pass.keys.device.clone(),
            membership: peer.pass.membership(),
            request: id,
        };
        let delivery = |waits| Ok(Some(if waits { "queued" } else { "sent" }));
        // The answer to a repeated message is the one that got lost.
        if let Some(waits) = agent.waits(&origin) {
            return delivery(waits);
        }
        ensure!(agent.chat().queue.accepts, PairedQueue::FULL);
        let image = if act["attachments"].is_null() {
            None
        } else {
            shared.attachment_agent(session, peer.pass.role)?;
            Some(self.uploads.finish(peer, shared.folder, session, &act)?)
        };
        if !access.reserve_reply(peer.pass, &origin.request, created_at, peer.now)? {
            return Err(Unconfirmed.into());
        }
        let reply = origin.clone();
        let taken = if let Some((name, bytes)) = image {
            agent.reply_image(text, quote, reply, name, &bytes)
        } else {
            agent.reply(text, quote, reply, None)
        };
        match taken {
            Ok(waits) => {
                agent.person_acts();
                delivery(waits)
            }
            Err(error) => {
                if !error.is::<cli::Typed>() {
                    access.release_reply(peer.pass, &origin.request)?;
                }
                Err(error)
            }
        }
    }
}

pub(crate) fn read_id(value: &Value, key: &str) -> Option<u64> {
    let text = value[key].as_str()?;
    let id: u64 = text.parse().ok()?;
    (id.to_string() == text).then_some(id)
}

// Polling a session list must not make old sessions "Recent". A missing
// activity time is unknown. The client treats zero as outside the time filter.
fn activity_time(changed: Option<std::time::SystemTime>, now: u64) -> u64 {
    changed
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
        .min(now)
}

fn task(session: &Session, custom_title: Option<&str>, updated_at: u64) -> Value {
    let folder = session
        .folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Project");
    let title = custom_title
        .filter(|_| session.agent_item())
        .or(session.label.as_deref())
        .unwrap_or("Project terminal");
    // Another agent has only its own name.
    let program = session
        .program
        .as_ref()
        .map(|program| redacted(&program.name, 40));
    let mut result = json!({"key": session.id.to_string(), "title": redacted(title, 150), "folder": redacted(folder, 120),
        "agent": if let Some(cli) = &session.cli { cli.provider.key() } else if let Some(program) = &program { program } else if session.codex_profile.is_some() { "codex" } else if session.terminal_history() { "archive" } else { "terminal" },
        "state": state(session), "line": "", "pending": [], "mine": false, "commandsRunning": session.commands_running,
        "updatedAt": updated_at,
        "canRead": session.codex_profile.is_some() || session.terminal_history()});
    // Never send a profile path, sign-in identifier or a local profile ID.
    if session.agent_item()
        && let Some(profile) = &session.cli
        && profile.name != profile.id
        && togle_session::AgentProfile::valid_shared_name(&profile.name)
        && redacted(&profile.name, 200) == profile.name
    {
        result["nativeProfileLabel"] = json!(profile.name);
    }
    if session.elsewhere() {
        result["nativeElsewhere"] = json!(true);
    }
    result
}

fn read_earlier(agent: Option<&cli::Journal>, session: &Session, cursor: &str) -> Result<ChatPage> {
    ensure!(cursor.len() <= 172, "Invalid conversation cursor");
    let before = String::from_utf8(URL_SAFE_NO_PAD.decode(cursor)?)?;
    if let Some(agent) = agent {
        agent.earlier(&before)
    } else if session.terminal_history() {
        cli::earlier_saved_chat(&codex::dev_home()?, session.id, &before)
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
    let location = pictures.locate(peer.now, &Scope::new(peer, shared.folder), id, picture)?;
    let history_allowed = location.history_allowed && can_act;
    let messages = if let Some(before) = &location.before {
        if !history_allowed {
            return None;
        }
        read_earlier(Some(agent), session, before).ok()?.messages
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
    let source = agent.shared_picture_asset(&message.id, location.image)?;
    pictures.chunk(picture, &source, offset as usize)
}

fn cursor(messages: &[ChatMessage]) -> Option<String> {
    messages
        .first()
        .map(|message| URL_SAFE_NO_PAD.encode(&message.id))
}

/// `listed` says that the report also shows the messages that wait. Their
/// words stand there, so their receipts come without them.
fn reply_receipts(chat: &Chat, pass: &Pass, listed: bool) -> Vec<Value> {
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
            let stuck = queued.withheld || queued.state == Delivery::Unconfirmed;
            let state = if stuck { "unconfirmed" } else { "queued" };
            let mut receipt = json!({"id": reply.request, "state": state});
            if !listed || !queued.waits() {
                receipt["text"] = json!(redacted(&queued.text, 2400));
            }
            receipts.push(receipt);
        }
    }
    receipts
}

fn activity_text(text: &str) -> String {
    display::shared(text, 2400, 2400)
}

/// How much of each message another device gets.
#[derive(Clone, Copy, Default)]
struct Shown {
    /// Names every message, for a device that may read the ones before.
    cursors: bool,
    long: bool,
    /// Work without an answer. Older clients would show an empty bubble.
    work: bool,
}

/// What waits in the agent's own queue. It comes last in the conversation.
fn taken(chat: &Chat) -> Vec<Value> {
    let rows = &chat.queue.taken;
    let rows = &rows[rows.len().saturating_sub(12)..];
    rows.iter()
        .map(|row| {
            let mut shared = json!({"kind": "you", "text": display::queued(&row.text),
                "delivery": "sent", "queued": true});
            if row.at > 0 {
                shared["at"] = json!(row.at);
            }
            shared
        })
        .collect()
}

fn activity(
    messages: &[ChatMessage],
    taken: Vec<Value>,
    shown: Shown,
    mut attachments: impl FnMut(&ChatMessage) -> Vec<Value>,
) -> (Vec<Value>, usize) {
    // Keep a contiguous suffix. Reserve room for receipts, prompts and
    // the encrypted relay envelope.
    const BUDGET: usize = 115 * 1024;
    let size = |row: &Value| serde_json::to_vec(row).map_or(BUDGET, |data| data.len() + 1);
    let count = if shown.cursors { 24 } else { 16 } - taken.len().min(12);
    let mut rows = Vec::new();
    let mut bytes = 2 + taken.iter().map(size).sum::<usize>();
    let mut start = messages.len();
    for message in messages.iter().rev().take(count) {
        let attachments = attachments(message);
        let work = shown.work && !message.user && !message.meta.steps.is_empty();
        if message.text.is_empty() && attachments.is_empty() && !work {
            start -= 1;
            continue;
        }
        let text = if shown.long {
            let limit = if message.user {
                togle_session::PAIRED_MESSAGE_UNITS
            } else {
                togle_session::PAIRED_REPLY_UNITS
            };
            display::shared(&message.text, limit * 3, limit)
        } else {
            activity_text(&message.text)
        };
        let mut row = json!({"kind": if message.user { "you" } else { "agent" },
                "text": text});
        if let Some(at) = message.meta.at {
            row["at"] = json!(at);
        }
        if message.user
            && let Some(state) = message.meta.delivery
        {
            row["delivery"] = json!(state);
        }
        if let Some(sender) = &message.sender {
            row["sender"] = json!(sender);
        }
        if !message.user && !message.meta.steps.is_empty() {
            row["nativeSteps"] = json!(message.meta.steps);
        }
        if shown.cursors {
            row["cursor"] = json!(URL_SAFE_NO_PAD.encode(&message.id));
        }
        if !attachments.is_empty() {
            row["attachments"] = json!(attachments);
        }
        let size = size(&row);
        if !rows.is_empty() && bytes + size > BUDGET {
            break;
        }
        bytes += size;
        start -= 1;
        rows.push(row);
    }
    rows.reverse();
    rows.extend(taken);
    (rows, start)
}

fn paired_conversation_id(session: &Session, agent: Option<&cli::Journal>) -> Result<String> {
    let root = codex::dev_home()?;
    let material = match agent {
        Some(active) => cli::paired_conversation_material(&root, session.id, Some(active))?,
        None if session.terminal_history() => {
            cli::paired_conversation_material(&root, session.id, None)?
        }
        None => codex::paired_conversation_material(session.id)?,
    };
    Vault::new(&root)?.paired_conversation_id(&material)
}

fn conversation(
    task: &str,
    chat: &Chat,
    runner: &str,
    shown: Shown,
    attachments: impl FnMut(&ChatMessage) -> Vec<Value>,
) -> Value {
    let (items, start) = activity(&chat.messages, taken(chat), shown, attachments);
    let recent = &chat.messages[start..];
    let mut report = json!({"kind": "session", "task": task, "runner": runner,
        "activity": items, "usage": {"readings": [], "limits": []}});
    report["working"] = json!(chat.working);
    if chat.working
        && let Some(progress) = &chat.progress
    {
        report["progress"] = json!(progress);
    }
    if shown.cursors {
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_decision_never_turns_into_a_message() {
        let mut act = serde_json::json!({
            "what": "send-message", "id":"reply-1", "createdAt":100, "text":"yes"
        });
        assert!(RemoteAct::deserialize(&act).is_ok());
        // A decision without its token, and one that this host doesn't know.
        for kind in [
            "reply-choice",
            "reply-text",
            "allow-once",
            "refuse-approval",
            "approve-command",
        ] {
            act["what"] = serde_json::json!(kind);
            assert!(RemoteAct::deserialize(&act).is_err());
        }
        act["what"] = serde_json::json!("allow-once");
        act["token"] = serde_json::json!("T".repeat(43));
        let allow = RemoteAct::deserialize(&act);
        assert!(matches!(allow, Ok(RemoteAct::AllowOnce { .. })));
    }

    #[test]
    fn negotiated_chat_pagination_preserves_both_ends_and_never_skips_a_card() {
        let messages = (0..9)
            .map(|i| ChatMessage {
                id: format!("turn-{i}"),
                user: false,
                images: Vec::new(),
                meta: togle_session::ChatMeta::saved(100 + i, false),
                text: format!(
                    "Opening {i}\npassword=hidden\n{}\nConclusion {i}",
                    "文".repeat(19_900)
                ),
                sender: None,
            })
            .collect::<Vec<_>>();
        let full = Shown {
            cursors: true,
            long: true,
            work: true,
        };
        let mut end = messages.len();
        while end > 0 {
            let (rows, start) = activity(&messages[..end], Vec::new(), full, |_| vec![]);
            assert!(!rows.is_empty() && rows.len() == end - start);
            assert!(serde_json::to_vec(&rows).unwrap().len() <= 115 * 1024);
            for (index, row) in rows.iter().enumerate() {
                let i = start + index;
                let text = row["text"].as_str().unwrap();
                assert_eq!(
                    text.encode_utf16().count(),
                    togle_session::PAIRED_REPLY_UNITS
                );
                assert!(
                    text.starts_with(&format!("Opening {i}"))
                        && text.ends_with(&format!("Conclusion {i}"))
                );
                assert!(!text.contains("hidden"));
                assert_eq!(row["cursor"], URL_SAFE_NO_PAD.encode(&messages[i].id));
                assert_eq!(row["at"], 100 + i);
            }
            assert_eq!(
                cursor(&messages[start..end]).as_deref(),
                rows[0]["cursor"].as_str()
            );
            end = start;
        }
        let (legacy, _) = activity(
            &messages,
            Vec::new(),
            Shown {
                long: false,
                ..full
            },
            |_| vec![],
        );
        assert!(
            legacy
                .iter()
                .all(|row| row["text"].as_str().unwrap().len() <= 2400)
        );
    }

    #[test]
    fn paired_progress_replaces_in_place_without_changing_message_cursors() {
        let mut chat: Chat = serde_json::from_value(json!({
            "ready":false, "working":true, "disconnected":false,
            "pending":[], "queued":[], "draft":{"text":"","version":0},
            "messages":[{"id":"question","user":true,"text":"Review","images":[]}]
        }))
        .unwrap();
        let read = |chat: &Chat| {
            conversation(
                "17",
                chat,
                "codex",
                Shown {
                    cursors: true,
                    long: true,
                    work: true,
                },
                |_| vec![],
            )
        };
        chat.progress = Some("Reading files".into());
        let first = read(&chat);
        assert_eq!(first["progress"], "Reading files");
        assert_eq!(first["activity"].as_array().unwrap().len(), 1);
        chat.progress = Some("Checking the results".into());
        let next = read(&chat);
        assert_eq!(next["progress"], "Checking the results");
        assert_eq!(first["activity"], next["activity"]);
        chat.working = false;
        let done = read(&chat);
        assert!(done.get("progress").is_none());
        assert_eq!(next["activity"], done["activity"]);
    }

    #[test]
    fn work_without_an_answer_goes_only_to_a_device_that_can_show_it() {
        let mut meta = togle_session::ChatMeta::saved(100, false);
        meta.steps.commands = 2;
        let running = ChatMessage {
            id: "turn-1".into(),
            user: false,
            images: Vec::new(),
            meta,
            text: String::new(),
            sender: None,
        };
        let messages = [running];
        let shown = Shown {
            work: true,
            ..Shown::default()
        };
        let (rows, _) = activity(&messages, Vec::new(), shown, |_| vec![]);
        assert_eq!(rows[0]["nativeSteps"]["commands"], 2);
        let (rows, start) = activity(&messages, Vec::new(), Shown::default(), |_| vec![]);
        assert!(rows.is_empty() && start == 0);
    }

    #[test]
    fn long_replies_keep_the_end_without_exposing_clipped_credentials() {
        let answer = format!(
            "{}\npassword = {}\n{}Done",
            "Note".repeat(100),
            "x".repeat(2700),
            "🌱".repeat(602)
        );
        let preview = super::activity_text(&answer);
        assert!(preview.starts_with("Note") && preview.ends_with("Done"));
        assert!(preview.contains("\n\n…\n\n"));
        assert!(preview.len() <= 2400);
        assert!(!preview.contains("xxx"));
        let private = format!("password = {}\nDone", "x".repeat(2800));
        assert_eq!(super::activity_text(&private), "••••\nDone");
    }

    #[test]
    fn reading_a_session_does_not_advance_its_activity_time() {
        let saved = std::time::UNIX_EPOCH + std::time::Duration::from_secs(100);
        assert_eq!(super::activity_time(Some(saved), 100_001), 100_000);
        assert_eq!(super::activity_time(Some(saved), 200_000_000), 100_000);
        assert_eq!(super::activity_time(None, 200_000_000), 0);
        assert_eq!(super::activity_time(Some(saved), 94_000), 94_000);
    }
    use super::*;

    #[test]
    fn calendar_reports_require_explicit_sharing_of_current_preparation() -> Result<()> {
        use togle_session::{
            CalendarEvent, JobState, MeetingCalendar, Repeat, Schedule, planner::EXCERPT,
        };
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
            folder: &std::path::Path,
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
                &crate::reach_setup::SharedFolder::test(&folder),
                &[],
                ViewGrant {
                    terminal: false,
                    allowed,
                    edit_epoch: None,
                    meetings: false,
                    schedule_epoch: None,
                },
                at as u64 * 1000,
                json!({"n":"calendarFixture","at":at * 1000}),
                WorkspaceView::Calendar,
            )
        };
        let calendar_report = report(&workspace, true)?;
        let schedule = workspace.scheduled_jobs(at);
        assert_eq!(calendar_report["timezone"], schedule.timezone);
        assert_eq!(calendar_report["today"], schedule.today);
        let item = &calendar_report["items"][0];
        assert_eq!(item["minutes"], 50);
        assert_eq!(item["calendar"], calendar.id);
        assert_eq!(item["start"], at + 600);
        assert!(item["time"].as_str().is_some_and(|time| !time.is_empty()));
        assert_eq!(item["day"], workspace.scheduled_jobs(at + 600).today);
        assert!(item.get("remote").is_none());
        assert!(item["preparation"].is_null());
        assert!(report(&workspace, true)?["items"][0]["meeting_chat"].is_null());
        assert!(
            workspace
                .share_preparation(meeting.id, meeting.version, true, None)
                .is_err()
        );
        let current = workspace.meeting(meeting.id)?;
        let shared = workspace.share_preparation(current.id, current.version, true, None)?;
        let brief = |workspace: &crate::workspace::Workspace| -> Result<Value> {
            Ok(report(workspace, true)?["items"][0]["preparation"].clone())
        };
        assert_eq!(brief(&workspace)?, "Decide on the timeline\n••••");
        // The reviewed text takes the place of the brief, and only while its version is the current one.
        let mut review = |version, share, text: &str| {
            workspace.share_preparation(meeting.id, version, share, Some(text.to_owned()))
        };
        assert!(review(current.version, true, "Agree on Friday").is_err());
        assert!(review(shared.version, true, "  ").is_err());
        assert!(review(shared.version, true, &"a".repeat(EXCERPT + 1)).is_err());
        let excerpt = review(shared.version, true, " Agree on Friday ")?;
        assert_eq!(excerpt.shared_text.as_deref(), Some("Agree on Friday"));
        assert_eq!(brief(&workspace)?, "Agree on Friday");
        let private = workspace.share_preparation(meeting.id, excerpt.version, false, None)?;
        assert!(!private.share_preparation && private.shared_text.is_none());
        assert!(brief(&workspace)?.is_null());
        let shared = workspace.share_preparation(
            meeting.id,
            private.version,
            true,
            Some("Agree on Friday".into()),
        )?;
        assert!(report(&workspace, false)?.get("items").is_none());
        // BRF-05, BRF-06: a new brief takes the reviewed text back, and nobody
        // shares the old one while an agent writes.
        let (id, folder_now) = (shared.id, folder.clone());
        let profile = || "project-profile".into();
        let job = workspace.prepare_meeting(id, shared.version, profile(), folder_now)?;
        let (_, mut run) = workspace.claim(job.id, job.version, at, false, None)?;
        workspace.withdraw_preparation(id)?;
        assert!(brief(&workspace)?.is_null());
        let writing = workspace.meeting(id)?;
        assert!(writing.shared_text.is_none() && writing.preparation.is_some());
        let old = workspace.share_preparation(id, writing.version, true, None);
        let old = old.unwrap_err().to_string();
        assert!(old.starts_with("A new brief is being prepared."), "{old}");
        run.state = JobState::Finished;
        workspace.publish_preparation(id, run, "Agree on the new date")?;
        assert!(brief(&workspace)?.is_null());
        let ready = workspace.meeting(id)?;
        let new = workspace.share_preparation(id, ready.version, true, None)?;
        assert_eq!(brief(&workspace)?, "Agree on the new date");
        prepare(&mut workspace, &folder, &new, at)?;
        assert!(brief(&workspace)?.is_null());
        assert!(workspace.meeting(meeting.id)?.shared_text.is_none());
        assert!(report(&workspace, true)?["items"][0]["prepare"].is_null());
        let current = workspace.meeting(meeting.id)?;
        let paired_preparation = workspace.allow_device_preparation(
            current.id,
            current.version,
            Some("a".repeat(64)),
        )?;
        assert_eq!(
            report(&workspace, true)?["items"][0]["prepare"]["meeting"],
            paired_preparation.id
        );
        assert!(
            workspace
                .paired_preparation(
                    &paired_preparation,
                    &crate::reach_setup::SharedFolder::test(&folder.join("other-project"))
                )
                .is_none()
        );
        let changed = workspace.set_meeting_sources(
            paired_preparation.id,
            paired_preparation.version,
            Vec::new(),
        )?;
        assert!(!changed.device_preparation);
        assert!(report(&workspace, true)?["items"][0]["prepare"].is_null());
        // LIV-03: a device learns that the meeting runs and nothing else.
        let mut rows = report(&workspace, true)?;
        let before = rows.clone();
        mark_live(
            &mut rows,
            &togle_session::Meeting::new(99, "Other".into(), None),
        );
        assert_eq!(rows, before);
        mark_live(&mut rows, &workspace.meeting(meeting.id)?);
        assert_eq!(rows["items"][0]["live"], true);
        rows["items"][0].as_object_mut().unwrap().remove("live");
        assert_eq!(rows, before);
        workspace.add_meeting_exchange(
            meeting.id,
            "Private question".into(),
            "Private answer".into(),
            "fixture-connection".into(),
            false,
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
            serde_json::from_value(json!({"id": 1, "pid": 0, "folder": shared,
                "cli":{"provider":"claude", "name":"Shared CLI", "id":"default"}
            }))?,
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
        let build = workspace.save_job(None, None, schedule.clone(), 1_797_811_200)?;
        let missed = Some(togle_session::schedules::MISSED.to_owned());
        workspace.claim(build.id, build.version, 1_797_811_200, false, missed)?;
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
                            urgent: true,
                            next: "Review the summary".into(),
                            sender: Some("Kim".into()),
                            thread: Some("opaque".into()),
                            draft: Some("A private draft".into()),
                            meeting: Some(togle_session::planner::MeetingRequest {
                                id: "asks".into(),
                                guests: vec!["kim@example.com".into()],
                                ..Default::default()
                            }),
                            ..Default::default()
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
            &crate::reach_setup::SharedFolder::test(&shared),
            &sessions,
            ViewGrant {
                terminal: false,
                allowed: false,
                edit_epoch: None,
                meetings: false,
                schedule_epoch: None,
            },
            1000,
            request.clone(),
            WorkspaceView::Tasks,
        )?;
        assert_eq!(denied["allowed"], false);
        assert!(denied.get("tasks").is_none());
        let report = project_report(
            &workspace,
            &crate::reach_setup::SharedFolder::test(&shared),
            &sessions,
            ViewGrant {
                terminal: true,
                allowed: true,
                edit_epoch: None,
                meetings: false,
                schedule_epoch: None,
            },
            1000,
            request,
            WorkspaceView::Tasks,
        )?;
        assert_eq!(report["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(report["tasks"][0]["title"], "Shared task");
        assert_eq!(report["tasks"][0]["agents"], json!(["1"]));
        assert!(!report.to_string().contains("Shared CLI"));
        assert_eq!(report["scheduled"].as_array().unwrap().len(), 1);
        assert_eq!(report["scheduled"][0]["title"], "Project build");
        assert!(report["scheduled"][0].get("details").is_none());
        let epoch = "b".repeat(32);
        let controlled = project_report(
            &workspace,
            &crate::reach_setup::SharedFolder::test(&shared),
            &sessions,
            ViewGrant {
                terminal: false,
                allowed: true,
                edit_epoch: None,
                meetings: false,
                schedule_epoch: Some(epoch.clone()),
            },
            1000,
            json!({"kind":"project-tasks","n":"fixture","at":1000}),
            WorkspaceView::Tasks,
        )?;
        let details = &controlled["scheduled"][0]["details"];
        assert_eq!(details["target"]["grant"], epoch);
        assert!(details["target"]["version"].as_u64().is_some_and(|v| v > 0));
        assert_eq!(details["history"][0]["state"], "skipped");
        let reason = &details["reasons"][0];
        assert_eq!(reason["words"], togle_session::schedules::MISSED);
        assert_eq!(reason["at"], details["history"][0]["at"]);
        assert!(!controlled.to_string().contains("Unshared job prompt"));
        assert!(!controlled.to_string().contains("Private notes"));
        let encoded = report.to_string();
        assert!(!encoded.contains("Private notes"));
        assert!(!encoded.contains("Unshared job prompt"));
        let inbox_request = json!({"kind": "project-inbox", "n": "fixture", "at": 1000});
        let denied_inbox = project_report(
            &workspace,
            &crate::reach_setup::SharedFolder::test(&shared),
            &[],
            ViewGrant {
                terminal: false,
                allowed: false,
                edit_epoch: None,
                meetings: false,
                schedule_epoch: None,
            },
            1000,
            inbox_request.clone(),
            WorkspaceView::Inbox,
        )?;
        assert!(denied_inbox.get("items").is_none());
        let inbox = project_report(
            &workspace,
            &crate::reach_setup::SharedFolder::test(&shared),
            &[],
            ViewGrant {
                terminal: false,
                allowed: true,
                edit_epoch: None,
                meetings: false,
                schedule_epoch: None,
            },
            1000,
            inbox_request.clone(),
            WorkspaceView::Inbox,
        )?;
        assert_eq!(inbox["items"].as_array().unwrap().len(), 1);
        assert_eq!(inbox["items"][0]["title"], "Shared Inbox row");
        assert_eq!(
            inbox::Inbox::shared(&workspace, &crate::reach_setup::SharedFolder::test(&shared))
                .open(),
            1
        );
        assert_eq!(
            project::linked_tasks(
                &workspace,
                &sessions,
                &crate::reach_setup::SharedFolder::test(&shared)
            ),
            BTreeMap::from([(1, true)])
        );
        assert!(inbox["items"][0].get("draft").is_none());
        // A device that may open the letter also sees how its reply starts.
        let row = &inbox["items"][0];
        assert_eq!(row["sender"], "Kim");
        assert_eq!(row["id"], "opaque");
        assert_eq!(
            (&row["seen"], &row["snoozed"]),
            (&json!(false), &Value::Null)
        );
        assert!(row.get("access").is_none() && row.get("reply").is_none());
        // Checks that nobody ended wait for someone to resume them.
        let checks = |workspace: &crate::workspace::Workspace| {
            let shared =
                inbox::Inbox::shared(workspace, &crate::reach_setup::SharedFolder::test(&shared));
            shared.report(workspace, json!({}), None, false)["checks"][0].clone()
        };
        let row = checks(&workspace);
        let job = workspace.service_snapshots().next().unwrap().0.id;
        assert_eq!(row["job"], job);
        assert_ne!(
            row["enabled"],
            row.get("paused").cloned().unwrap_or(json!(false))
        );
        let opened = |workspace: &crate::workspace::Workspace, epoch| {
            let shared =
                inbox::Inbox::shared(workspace, &crate::reach_setup::SharedFolder::test(&shared));
            shared.report(workspace, json!({}), epoch, false)["items"][0].clone()
        };
        // CAL-07: without the calendar it only learns that the letter asks.
        assert!(row.get("meeting").is_none());
        let asks = &opened(&workspace, Some("grant"))["meeting"];
        assert_eq!(*asks, json!({"id": "asks"}));
        let access = &opened(&workspace, Some("grant"))["access"];
        let target = serde_json::from_value(access["target"].clone())?;
        workspace.write_inbox_reply(target, 0, "Hi Kim,\nFriday works.".into(), at)?;
        assert!(opened(&workspace, None).get("reply").is_none());
        let reply = &opened(&workspace, Some("grant"))["reply"];
        assert_eq!(reply, "Hi Kim, Friday works.");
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
            &crate::reach_setup::SharedFolder::test(&shared),
            &[],
            ViewGrant {
                terminal: false,
                allowed: true,
                edit_epoch: None,
                meetings: false,
                schedule_epoch: None,
            },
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
