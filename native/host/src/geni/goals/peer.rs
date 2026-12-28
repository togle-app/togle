//! The computer that owns an agent resolves every session locally. A
//! manager can request status, evidence for explicit links, or one reviewed
//! handoff. The owner never forwards a request to another computer.
use super::{Sessions, act::Act, planning};
use crate::geni::account::digest;
use crate::reach_setup::{Peer, Setup};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use togle_native_reach::DeviceKind;
use togle_session::{
    FromDevice, PairedReply,
    checks::Worker,
    geni_work::Detail,
    goals::{CHANGED, GoalSession, GoalTarget, MAX_SOURCES, SessionUpdate},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub binding: String,
    pub phone: Option<Viewer>,
    pub query: Query,
}

impl Request {
    /// A headless host can originate ordinary mail. It cannot act as a
    /// desktop viewer, request history or give a progress grant.
    pub(crate) fn agent_mail(&self) -> bool {
        use togle_session::collab::Far;
        self.phone.is_none()
            && matches!(&self.query, Query::Partners { ask }
            if matches!(**ask, Far::Sessions { .. } | Far::Deliver { .. } | Far::Follow { .. }))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Viewer {
    pub device: String,
    pub membership: u64,
}

impl Viewer {
    pub fn sender(&self) -> FromDevice {
        FromDevice {
            device: self.device.clone(),
            membership: self.membership,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    pub session: u64,
    pub key: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Query {
    /// Geni sessions of the other computer.
    Team {
        request: Box<togle_session::team::Request>,
    },
    /// A session of the asking computer works with one here.
    Partners {
        ask: Box<togle_session::collab::Far>,
    },
    Updates {
        only: Option<u64>,
    },
    List {
        selected: Vec<Selection>,
        only: Option<u64>,
    },
    Inspect {
        selected: Vec<Selection>,
    },
    Deliver {
        target: GoalTarget,
        turn: String,
        name: String,
        text: String,
    },
    /// One session with its last messages, or those before a message.
    Read {
        target: GoalTarget,
        before: Option<String>,
    },
    /// One reviewed change in one session.
    Act {
        target: GoalTarget,
        turn: Option<String>,
        name: String,
        act: Act,
    },
    /// Agents that can take new work in the shared project.
    Workers,
    /// Starts one of them with its first message.
    Start {
        worker: String,
        text: String,
    },
    /// Saves a schedule for one of them, in the time zone of the person.
    Plan {
        worker: String,
        plan: Box<Plan>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    pub title: String,
    pub text: String,
    pub first_day: String,
    pub time: String,
    pub timezone: String,
    pub repeat: togle_session::Repeat,
}

/// A scheduled job of the shared project: its times, never its text.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Job {
    pub title: String,
    pub repeat: togle_session::Repeat,
    pub time: String,
    pub timezone: String,
    pub next_at: Option<i64>,
    pub paused: bool,
    pub last: Option<togle_session::JobState>,
}

impl Job {
    pub fn new(job: &togle_session::ScheduledJob) -> Self {
        let schedule = &job.schedule;
        Self {
            title: crate::credentials::redacted(&schedule.title, 120),
            repeat: schedule.repeat,
            time: schedule.time.clone(),
            timezone: schedule.timezone.clone(),
            next_at: job.next_at,
            paused: !job.enabled,
            last: job.latest.as_ref().map(|run| run.state),
        }
    }
}

impl Query {
    /// These need the whole host of the computer that owns the agents.
    pub fn work(&self) -> bool {
        matches!(
            self,
            Self::Read { .. }
                | Self::Act { .. }
                | Self::Workers
                | Self::Start { .. }
                | Self::Plan { .. }
                | Self::Team { .. }
                | Self::Partners { .. }
        )
    }
}

/// A request that is not older than a few seconds. Its number also keeps a
/// second delivery of the same change out.
pub(crate) struct Fresh<'a> {
    pub id: &'a str,
    pub at: u64,
    pub request: Request,
}

impl<'a> Fresh<'a> {
    pub fn read(note: &'a serde_json::Value, now: u64) -> Result<Self> {
        let id = note["n"].as_str().context(CHANGED)?;
        let at = note["at"].as_u64().context(CHANGED)?;
        ensure!(
            id.len() == 24
                && id.bytes().all(|b| b.is_ascii_hexdigit())
                && now.saturating_sub(at) <= 20_000
                && at <= now.saturating_add(10_000),
            CHANGED
        );
        Ok(Self {
            id,
            at,
            request: serde_json::from_value(note["request"].clone())?,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub row: GoalSession,
    pub key: String,
    pub turn: String,
    pub recent: Vec<(bool, String)>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Report {
    /// What became of a request about Geni sessions there.
    Team {
        response: Box<togle_session::team::Response>,
    },
    /// What this computer lets a session of the asking one know or do.
    Partners {
        says: Box<togle_session::collab::FarSays>,
    },
    Denied,
    Updates {
        terminal: bool,
        rows: Vec<SessionUpdate>,
        partial: bool,
    },
    Listed {
        terminal: bool,
        entries: Vec<Entry>,
    },
    Delivered {
        target: GoalTarget,
    },
    Session {
        terminal: bool,
        detail: Box<Detail>,
    },
    Acted {
        target: GoalTarget,
    },
    Workers {
        folder: String,
        workers: Vec<Worker>,
        jobs: Vec<Job>,
    },
    /// An agent that has not named itself yet has no target.
    Started {
        target: Option<GoalTarget>,
    },
    Planned,
    /// Why nothing happened, in words for a person.
    Refused {
        text: String,
    },
}

pub(crate) fn token(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) struct Access {
    group: String,
    action: String,
    pub terminal: bool,
}

impl Access {
    pub fn current(
        setup: &mut Setup,
        peer: &Peer<'_>,
        folder: &Path,
        request: &Request,
    ) -> Result<Self> {
        ensure!(
            peer.pass.role == DeviceKind::Computer && token(&request.binding),
            CHANGED
        );
        let book = peer.book;
        let grants = &mut setup.access;
        let (chat, action, mut terminal) = grants.goal_permission(book, peer.pass)?;
        let group = digest((
            &request.binding,
            book.owner().device.as_str(),
            &peer.pass.keys.device,
            peer.pass.membership(),
            folder,
            chat,
        ))?;
        let mut viewer = None;
        if let Some(phone) = &request.phone {
            let pass = book
                .trusted(&phone.device, peer.now)
                .filter(|pass| {
                    pass.role == DeviceKind::Phone && pass.membership() == phone.membership
                })
                .context(CHANGED)?;
            let (chat, permission, control) = grants.goal_permission(book, pass)?;
            terminal &= control;
            viewer = Some((phone, chat, permission));
        }
        let action = digest((&group, action, terminal, viewer))?;
        Ok(Self {
            group,
            action,
            terminal,
        })
    }
    fn link_key(&self, key: &str) -> Result<String> {
        digest((&self.group, key))
    }
    /// Another computer sees its own name for a version, never the local one.
    pub fn version(&self, version: &str) -> Result<String> {
        digest((&self.action, version))
    }
}

/// Whether the asking computer, and the phone it asks for, may start agents.
pub(crate) fn can_start(
    setup: &mut Setup,
    peer: &Peer<'_>,
    folder: &Path,
    request: &Request,
) -> Result<bool> {
    let book = peer.book;
    let mut passes = vec![peer.pass];
    if let Some(phone) = &request.phone {
        passes.push(
            book.trusted(&phone.device, peer.now)
                .filter(|pass| pass.membership() == phone.membership)
                .context(CHANGED)?,
        );
    }
    for pass in passes {
        if setup
            .access
            .task_access(book, pass, folder, false)?
            .is_none()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Sessions<'_> {
    /// Whether a paired computer may know about this agent at all.
    pub(crate) fn shared(
        &self,
        journal: &crate::cli::Journal,
        folder: &crate::reach_setup::SharedFolder,
    ) -> bool {
        let id = &journal.session.id;
        !self.groups.archived.contains(id)
            && !self.active_jobs.contains(id)
            && crate::reach_setup::in_scope(&journal.session, folder)
            && journal.session.agent_item()
    }

    /// Grants and the exact process are rechecked on the owner's host
    /// loop. A previous response is never an authorization to write.
    /// `resting` holds the shared conversations that no agent runs now.
    pub(crate) fn share_goals(
        &self,
        setup: &mut Setup,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        fresh: Fresh<'_>,
        resting: Vec<SessionUpdate>,
    ) -> Result<Report> {
        let Fresh { id, at, request } = fresh;
        let access = Access::current(setup, peer, folder, &request)?;
        let (selected, only, evidence) = match request.query {
            Query::Updates { only } => {
                let mut rows = Vec::new();
                for (id, journal) in self.journals {
                    if only.is_some_and(|n| n != *id) || !self.shared(journal, folder) {
                        continue;
                    }
                    let Some(mut item) = self.recent(journal, access.terminal, only.is_none())
                    else {
                        continue;
                    };
                    item.session.review = None;
                    rows.push(item);
                }
                let wanted =
                    |row: &SessionUpdate| only.is_none_or(|id| id == row.session.target.session);
                rows.extend(resting.into_iter().filter(wanted));
                for item in &mut rows {
                    item.session.target.version = access.version(&item.session.target.version)?;
                }
                let partial = super::sessions::bound(&mut rows);
                return Ok(Report::Updates {
                    terminal: access.terminal,
                    rows,
                    partial,
                });
            }
            Query::Deliver {
                target,
                turn,
                name,
                text,
            } => {
                ensure!(
                    access.terminal
                        && target.host.is_none()
                        && token(&turn)
                        && togle_session::assistant::valid(&name),
                    CHANGED
                );
                planning::clean_text(&text)?;
                let journal = self
                    .journals
                    .get(&target.session)
                    .filter(|journal| self.shared(journal, folder))
                    .context(CHANGED)?;
                let current = journal.goal_source(self.groups, |_| true, true)?;
                ensure!(
                    current.row.can_send
                        && current.turn == turn
                        && access.version(&current.row.target.version)? == target.version,
                    CHANGED
                );
                ensure!(
                    setup.access.reserve_reply(peer.pass, id, at, peer.now)?,
                    CHANGED
                );
                journal.send_paired(
                    format!(
                        "{}\n{}",
                        togle_session::assistant::on_behalf(&name),
                        text.trim()
                    ),
                    None,
                    PairedReply {
                        device: peer.pass.keys.device.clone(),
                        membership: peer.pass.membership(),
                        request: id.into(),
                    },
                )?;
                return Ok(Report::Delivered { target });
            }
            Query::List { selected, only } => (selected, only, false),
            Query::Inspect { selected } => {
                ensure!(!selected.is_empty(), CHANGED);
                (selected, None, true)
            }
            // `Host::goal_request` answers these.
            Query::Read { .. }
            | Query::Act { .. }
            | Query::Workers
            | Query::Start { .. }
            | Query::Plan { .. }
            | Query::Team { .. }
            | Query::Partners { .. } => anyhow::bail!(CHANGED),
        };
        let mut ids = BTreeSet::new();
        ensure!(
            selected.len() <= MAX_SOURCES
                && selected
                    .iter()
                    .all(|item| token(&item.key) && ids.insert(item.session)),
            CHANGED
        );
        let mut entries = vec![];
        for (id, journal) in self.journals {
            if !self.shared(journal, folder)
                || only.is_some_and(|n| n != *id)
                || (evidence && !ids.contains(id))
            {
                continue;
            }
            let original = selected.iter().find(|s| s.session == *id);
            let Ok(source) = journal.goal_source(
                self.groups,
                |raw| {
                    evidence
                        && original.is_some_and(|link| {
                            access.link_key(raw).is_ok_and(|key| link.key == key)
                        })
                },
                access.terminal,
            ) else {
                continue;
            };
            let key = access.link_key(&source.key)?;
            let linked = original.is_some_and(|item| item.key == key);
            if evidence && !linked {
                continue;
            }
            let mut row = source.row;
            row.target.version = access.version(&row.target.version)?;
            // Attention numbers are local. A remote blocker is opened
            // through another permission and PID check just like any row.
            row.review = None;
            entries.push((
                !linked,
                Entry {
                    row,
                    key,
                    turn: source.turn,
                    recent: source.recent,
                },
            ));
        }
        entries.sort_by_key(|(unlinked, entry)| {
            (
                *unlinked,
                entry.row.state != togle_session::goals::GoalState::Waiting,
            )
        });
        Ok(Report::Listed {
            terminal: access.terminal,
            entries: entries
                .into_iter()
                .take(96)
                .map(|(_, entry)| entry)
                .collect(),
        })
    }
}

impl std::fmt::Debug for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Denied => f.write_str("Access denied"),
            Self::Updates { rows, .. } => f
                .debug_struct("Shared updates")
                .field("count", &rows.len())
                .finish(),
            Self::Listed { entries, .. } => f
                .debug_struct("Shared agents")
                .field("count", &entries.len())
                .finish(),
            Self::Delivered { .. } => f.write_str("Handoff accepted"),
            Self::Session { .. } => f.write_str("Shared session"),
            Self::Acted { .. } => f.write_str("Change accepted"),
            Self::Workers { workers, .. } => f
                .debug_struct("Shared workers")
                .field("count", &workers.len())
                .finish(),
            Self::Started { .. } => f.write_str("Agent started"),
            Self::Planned => f.write_str("Schedule saved"),
            Self::Team { .. } => f.write_str("Geni sessions"),
            Self::Partners { .. } => f.write_str("Partner sessions"),
            Self::Refused { .. } => f.write_str("Change refused"),
        }
    }
}
