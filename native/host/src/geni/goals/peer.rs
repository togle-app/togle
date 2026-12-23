//! The computer that owns an agent resolves every session locally. A
//! manager can request status, evidence for explicit links, or one reviewed
//! handoff. The owner never forwards a request to another computer.
use super::{Sessions, planning};
use crate::geni::account::digest;
use crate::reach_setup::{Peer, Setup};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use togle_native_reach::DeviceKind;
use togle_session::{
    PairedReply,
    goals::{CHANGED, GoalSession, GoalTarget, MAX_SOURCES, SessionUpdate},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub binding: String,
    pub phone: Option<Viewer>,
    pub query: Query,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Viewer {
    pub device: String,
    pub membership: u64,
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
}

pub(super) fn token(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

struct Access {
    group: String,
    action: String,
    terminal: bool,
}

impl Access {
    fn current(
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
    fn version(&self, version: &str) -> Result<String> {
        digest((&self.action, version))
    }
}

impl Sessions<'_> {
    /// Grants and the exact process are rechecked on the owner's host
    /// loop. A previous response is never an authorization to write.
    pub(crate) fn share_goals(
        &self,
        setup: &mut Setup,
        folder: &Path,
        peer: &Peer<'_>,
        note: &serde_json::Value,
    ) -> Result<Report> {
        let id = note["n"].as_str().context(CHANGED)?;
        let at = note["at"].as_u64().context(CHANGED)?;
        ensure!(
            id.len() == 24
                && id.bytes().all(|b| b.is_ascii_hexdigit())
                && peer.now.saturating_sub(at) <= 20_000
                && at <= peer.now.saturating_add(10_000),
            CHANGED
        );
        let request: Request = serde_json::from_value(note["request"].clone())?;
        let access = Access::current(setup, peer, folder, &request)?;
        let eligible = |id: &u64, journal: &crate::cli::Journal| {
            !self.groups.archived.contains(id)
                && !self.active_jobs.contains(id)
                && crate::reach_setup::in_scope(&journal.session, folder)
                && journal.session.agent_item()
        };
        let (selected, only, evidence) = match request.query {
            Query::Updates { only } => {
                let mut rows = Vec::new();
                for (id, journal) in self.journals {
                    if only.is_some_and(|n| n != *id) || !eligible(id, journal) {
                        continue;
                    }
                    let Some(mut item) = self.recent(journal, access.terminal, only.is_none())
                    else {
                        continue;
                    };
                    item.session.review = None;
                    item.session.target.version = access.version(&item.session.target.version)?;
                    rows.push(item);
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
                    .filter(|j| eligible(&target.session, j))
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
            if !eligible(id, journal)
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
        }
    }
}
