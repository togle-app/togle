//! One active goal per workspace and assistant account. Every operation
//! rechecks the caller, selection and live CLI bindings on the host loop.
use super::{AskMode, Geni};
use crate::cli::{Journal, goals::Source};
use anyhow::{Context, Result, ensure};
use planning::Plan;
use std::{collections::BTreeMap, path::Path};
use storage::Board;
use togle_session::goals::{CHANGED, GoalCommand, GoalResult};

pub(crate) mod act;
#[cfg(feature = "reach-setup")]
pub(crate) mod peer;
pub(crate) mod planning;
#[cfg(feature = "reach-setup")]
pub(crate) mod remote;
pub(crate) use planning::schema as plan_schema;
mod sessions;
mod storage;
pub(super) fn take_over(record: &super::storage::Record) -> Result<()> {
    storage::Saved::read(record).map(drop)
}
#[cfg(test)]
pub(super) fn reopen(geni: &Geni) -> Result<()> {
    storage::Board::open(geni, &geni.connection()?, &Audience::Desktop(0)).map(|_| ())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Audience {
    Desktop(u64),
    #[cfg(feature = "reach-setup")]
    Phone {
        device: String,
        channel: String,
        grant: String,
        folder: crate::reach_setup::SharedFolder,
        terminal: bool,
    },
}

impl Audience {
    pub(crate) fn folder(&self) -> Option<&Path> {
        match self {
            Self::Desktop(_) => None,
            #[cfg(feature = "reach-setup")]
            Self::Phone { folder, .. } => Some(folder),
        }
    }

    /// The only folder this audience may see, or `None` for every project.
    fn limit(&self) -> Option<&Path> {
        #[cfg(feature = "reach-setup")]
        if matches!(self, Self::Phone { folder, .. } if folder.everything) {
            return None;
        }
        self.folder()
    }

    pub(crate) fn terminal(&self) -> bool {
        match self {
            Self::Desktop(_) => true,
            #[cfg(feature = "reach-setup")]
            Self::Phone { terminal, .. } => *terminal,
        }
    }

    fn allowed(&self, journal: &Journal) -> bool {
        match self {
            Self::Desktop(_) => journal.session.agent_item(),
            #[cfg(feature = "reach-setup")]
            Self::Phone { folder, .. } => crate::reach_setup::in_scope(&journal.session, folder),
        }
    }
}

/// The server passes its own live journals and titles. A wire request
/// never supplies the file location, project, provider or activity.
pub(crate) struct Sessions<'a> {
    pub journals: &'a BTreeMap<u64, Journal>,
    pub groups: &'a togle_session::AgentGroups,
    pub active_jobs: std::collections::BTreeSet<u64>,
}

#[derive(Default)]
pub(super) struct Plans(BTreeMap<Audience, Plan>);

impl Plans {
    pub(super) fn busy(&self) -> bool {
        self.0.values().any(Plan::busy)
    }
    pub(super) fn disconnect(&mut self, client: u64) {
        self.0.remove(&Audience::Desktop(client));
    }
}

impl Geni {
    #[cfg(feature = "reach-setup")]
    pub(crate) fn revoke_goals(&mut self, id: &str) {
        self.shared.revoke(id);
        self.plans
            .0
            .retain(|audience, _| !matches!(audience,Audience::Phone{device,..} if device == id));
    }

    /// The title of the saved goal and the sessions that belong to it, if
    /// this audience may see all of it.
    pub(crate) fn goal_brief(
        &self,
        audience: &Audience,
    ) -> Option<(String, Vec<togle_session::goals::GoalTarget>)> {
        let connection = self.connection().ok()?;
        let goal = Board::open(self, &connection, audience).ok()?.goal;
        let members = goal
            .links
            .iter()
            .map(|link| togle_session::goals::GoalTarget {
                host: link.host.clone(),
                session: link.session,
                version: String::new(),
            })
            .collect();
        Some((goal.title?, members))
    }

    pub(crate) fn goal(
        &mut self,
        audience: Audience,
        context: Option<&str>,
        command: GoalCommand,
        sessions: Sessions<'_>,
        #[cfg(feature = "reach-setup")] pairing: remote::Pairing<'_>,
        profiles: &mut crate::codex::Profiles,
    ) -> Result<GoalResult> {
        let connection = match self.connection() {
            Ok(connection) => connection,
            // Linux desktops may lack a running keyring. Only a local window
            // without an account may use the separate offline board. Never
            // fall back from an account-bound request or a phone grant.
            Err(_)
                if context.is_none()
                    && audience.folder().is_none()
                    && super::selection(&self.root)?.profile.is_none()
                    && matches!(
                        command,
                        GoalCommand::View
                            | GoalCommand::Discover
                            | GoalCommand::Resolve { .. }
                            | GoalCommand::Updates
                            | GoalCommand::Open { .. }
                            | GoalCommand::Save { .. }
                            | GoalCommand::Clear { .. }
                    ) =>
            {
                togle_session::GeniConnection {
                    available: true,
                    memory: true,
                    history: true,
                    chat_model: None,
                    assistant: None,
                    model: None,
                    profile: None,
                    context: None,
                    storage: None,
                    unavailable: false,
                }
            }
            Err(error) => return Err(error),
        };
        ensure!(
            context == connection.context.as_deref(),
            "The Geni connection changed. Open Ask Geni again."
        );
        // A phone can still browse authorized agents if the desktop has a
        // private goal spanning multiple projects. Never open that board
        // just to read this project's updates.
        if let GoalCommand::Open { target, at: None } = &command
            && target.host.is_none()
        {
            return sessions.locate(&audience, target, None);
        }
        #[cfg(not(feature = "reach-setup"))]
        if matches!(command, GoalCommand::Updates) {
            return Ok(sessions.updates(&audience, Vec::new(), false));
        }
        #[cfg(feature = "reach-setup")]
        if self.shared.browsing(&audience, &command) {
            let scope = remote::Scope::Activity(&connection, &sessions);
            return match self.shared.prepare(&audience, scope, command, pairing)? {
                remote::Step::Finished(reply) => Ok(reply),
                remote::Step::Ready(_) => anyhow::bail!(CHANGED),
            };
        }
        let mut board = Board::open(self, &connection, &audience)?;
        let at = board.at()?;
        self.plans.0.retain(|_, plan| plan.current());
        #[cfg(feature = "reach-setup")]
        let setup = pairing.setup;
        #[cfg(feature = "reach-setup")]
        let (command, mut remote) = {
            // No stale request can start an evidence read.
            if let GoalCommand::Plan { at: epoch }
            | GoalCommand::Poll { at: epoch, .. }
            | GoalCommand::Send { at: epoch, .. } = &command
            {
                ensure!(epoch == &at && board.goal.title.is_some(), CHANGED);
            }
            match self
                .shared
                .prepare(&audience, remote::Scope::Goal(&board), command, pairing)?
            {
                remote::Step::Finished(reply) => return Ok(reply),
                remote::Step::Ready(mut data) => (
                    std::mem::replace(&mut data.command, GoalCommand::View),
                    data,
                ),
            }
        };
        if let GoalCommand::Open {
            target,
            at: Some(expected),
        } = &command
        {
            ensure!(expected == &at, CHANGED);
            if target.host.is_none() {
                return sessions.locate(&audience, target, Some(&board));
            }
            #[cfg(feature = "reach-setup")]
            if remote
                .sources
                .iter()
                .any(|source| source.row.target == *target && board.linked(source))
            {
                return Ok(GoalResult::Located {
                    target: target.clone(),
                    terminal: remote.terminal(target),
                    process: None,
                });
            }
            anyhow::bail!(CHANGED);
        }
        let planning = match &command {
            GoalCommand::View
            | GoalCommand::Discover
            | GoalCommand::Resolve { .. }
            | GoalCommand::Updates
            | GoalCommand::Open { .. } => false,
            GoalCommand::Save { at: expected, .. } | GoalCommand::Clear { at: expected } => {
                ensure!(*expected == at, CHANGED);
                false
            }
            GoalCommand::Plan { at: expected }
            | GoalCommand::Poll { at: expected, .. }
            | GoalCommand::Send { at: expected, .. } => {
                ensure!(*expected == at && board.goal.title.is_some(), CHANGED);
                true
            }
        };
        let sources = sessions.inspect(&board, &audience, planning);
        #[cfg(feature = "reach-setup")]
        let sources = {
            let mut rows = sources;
            rows.append(&mut remote.sources);
            rows
        };

        match command {
            GoalCommand::Updates | GoalCommand::Open { .. } | GoalCommand::Resolve { .. } => {
                anyhow::bail!(CHANGED)
            }
            GoalCommand::View | GoalCommand::Discover => (),
            GoalCommand::Save {
                title,
                sources: targets,
                ..
            } => {
                board.store(Some(title.trim().to_owned()), &targets, &sources)?;
                self.plans.0.retain(|_, plan| plan.at != at);
            }
            GoalCommand::Clear { .. } => {
                board.store(None, &[], &sources)?;
                self.plans.0.retain(|_, plan| plan.at != at);
            }
            GoalCommand::Plan { .. } => {
                ensure!(context.is_some(), "Connect an AI model to plan next steps.");
                ensure!(
                    self.plans.0.get(&audience).is_none_or(|plan| !plan.busy()),
                    "Geni is still planning."
                );
                ensure!(
                    self.plans.0.len() < 12 || self.plans.0.contains_key(&audience),
                    "Geni is busy."
                );
                let message = planning::message(
                    board.goal.title.as_deref().context(CHANGED)?,
                    board.goal.links.len() - sources.len(),
                    &sources,
                )?;
                let ticket = super::new_context()?;
                let answer = self.start(
                    vec![message],
                    AskMode::Goal,
                    context,
                    profiles,
                    Default::default(),
                )?;
                self.plans.0.insert(
                    audience,
                    Plan::new(at, ticket.clone(), &sources, answer.answer),
                );
                return Ok(GoalResult::Started { ticket });
            }
            GoalCommand::Poll { ticket, .. } => {
                let plan = self
                    .plans
                    .0
                    .get_mut(&audience)
                    .filter(|plan| plan.ticket == ticket && plan.at == at)
                    .context(CHANGED)?;
                return plan.poll(&sources);
            }
            GoalCommand::Send {
                ticket,
                target,
                text,
                ..
            } => {
                let plan = self
                    .plans
                    .0
                    .get_mut(&audience)
                    .filter(|plan| plan.ticket == ticket && plan.at == at)
                    .context(CHANGED)?;
                let source = sources
                    .iter()
                    .find(|source| source.row.target == target)
                    .context(CHANGED)?;
                #[cfg(feature = "reach-setup")]
                if target.host.is_some() {
                    let computer = remote.owner(&target)?;
                    let name = connection.assistant.as_ref().context(CHANGED)?.name.clone();
                    plan.consume(source, &text)?;
                    let query = peer::Query::Deliver {
                        target: togle_session::goals::GoalTarget {
                            host: None,
                            ..target
                        },
                        turn: source.turn.clone(),
                        name,
                        text,
                    };
                    return self.shared.deliver(&audience, setup, at, computer, query);
                }
                ensure!(target.host.is_none(), CHANGED);
                let journal = sessions.journals.get(&target.session).context(CHANGED)?;
                // Validate the original text before prepending attribution.
                // A leading slash or shortcut must still be rejected.
                plan.consume(source, &text)?;
                let text = connection
                    .assistant
                    .as_ref()
                    .context(CHANGED)?
                    .handoff(&text);
                match audience {
                    Audience::Desktop(_) => journal.send(text, None, None)?,
                    #[cfg(feature = "reach-setup")]
                    Audience::Phone { .. } => {
                        journal.send_paired(text, None, remote.origin.context(CHANGED)?)?
                    }
                }
                return Ok(GoalResult::Sent { target });
            }
        }
        let view = board.view(sources)?;
        #[cfg(feature = "reach-setup")]
        let view = togle_session::goals::GoalView {
            computers: remote.computers,
            partial: remote.partial,
            ..view
        };
        Ok(GoalResult::View { view })
    }
}
