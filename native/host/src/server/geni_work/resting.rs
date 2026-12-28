//! Conversations that no agent of Togle runs now: sessions that ended, and
//! the ones that agent programs keep themselves. Geni can read them. It never
//! sends to them and never stops them.
use super::{Host, log::now};
#[cfg(feature = "reach-setup")]
use crate::reach_setup::SharedFolder;
use crate::{credentials::redacted, geni::account::digest};
use anyhow::Result;
use std::cmp::Reverse;
#[cfg(not(feature = "reach-setup"))]
type SharedFolder = std::path::Path;
use togle_session::{
    AgentGroups, AgentProfile, Session,
    geni_work::Marks,
    goals::{GoalSession, GoalState, GoalTarget, SessionUpdate},
};

/// An older one is found in Sessions. As evidence it says little about now.
const RECENT: u64 = 14 * 24 * 60 * 60 * 1000;
const MOST: usize = 60;

impl Host {
    /// The newest ones, for everyone here or for the devices that see only
    /// one folder.
    pub(super) fn resting_sessions(&mut self, folder: Option<&SharedFolder>) -> Vec<SessionUpdate> {
        let now = now();
        let mut sessions = self.list_sessions();
        let Ok(groups) = self.groups.read() else {
            return Vec::new();
        };
        sessions.retain(|session| {
            session.ended
                && session.agent_item()
                && !groups.archived.contains(&session.id)
                && now.saturating_sub(session.updated_at) < RECENT
                && folder.is_none_or(|folder| shared(session, folder))
        });
        sessions.sort_by_key(|session| Reverse(session.updated_at));
        sessions
            .iter()
            .filter_map(|session| resting(session, groups).ok())
            .take(MOST)
            .collect()
    }
}

#[cfg(feature = "reach-setup")]
fn shared(session: &Session, folder: &SharedFolder) -> bool {
    crate::reach_setup::in_scope(session, folder)
}

#[cfg(not(feature = "reach-setup"))]
fn shared(_: &Session, _: &SharedFolder) -> bool {
    false
}

fn resting(session: &Session, groups: &AgentGroups) -> Result<SessionUpdate> {
    let agent = match (&session.cli, &session.imported) {
        (Some(profile), _) => profile.provider,
        (None, Some(source)) => source.provider,
        (None, None) => togle_session::Provider::Codex,
    };
    let account = session
        .cli
        .as_ref()
        .map(|profile| profile.name.as_str())
        .filter(|name| AgentProfile::valid_shared_name(name))
        .map(|name| redacted(name, 60));
    let state = if session.waiting > 0 {
        GoalState::Waiting
    } else if session.working {
        GoalState::Working
    } else {
        GoalState::Idle
    };
    let project = session.folder.file_name().and_then(|name| name.to_str());
    Ok(SessionUpdate {
        session: GoalSession {
            target: GoalTarget {
                host: None,
                session: session.id,
                // The number stays with the conversation. Its folder and
                // agent are part of the mark, so a link never leads to a
                // different one.
                version: digest(("resting", session.id, agent, &session.folder))?,
            },
            title: redacted(&groups.title(session), 110),
            project: redacted(project.unwrap_or("Project"), 96),
            agent,
            state,
            review: None,
            can_send: false,
        },
        detail: None,
        updated_at: session.updated_at,
        marks: Some(Box::new(Marks {
            account,
            resting: true,
            outside: session.outside,
            ..Marks::default()
        })),
    })
}
