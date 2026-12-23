//! A fetch belongs to one caller, grant, assistant selection and board
//! revision. The host never waits on a network round trip under its lock.
use super::{Audience, Board, Source, peer};
use crate::reach_setup::{GoalComputer, GoalRead, Setup};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use togle_session::{
    PairedReply,
    goals::{CHANGED, GoalCommand as Command, GoalResult as Reply, GoalTarget},
};

mod activity;
mod collect;
mod fleet;
pub(crate) use fleet::{Fleet, Ordered, Reading};

pub(super) enum Scope<'a> {
    Goal(&'a Board),
    Activity(&'a togle_session::GeniConnection, &'a super::Sessions<'a>),
}

pub(crate) struct Pairing<'a> {
    pub setup: &'a Setup,
    pub origin: Option<PairedReply>,
}

#[derive(Default)]
pub(in crate::geni) struct Pending(BTreeMap<Audience, Batch>);

struct Read {
    computer: GoalComputer,
    wait: GoalRead,
    result: Option<peer::Report>,
}

struct Batch {
    ticket: String,
    started: Instant,
    revision: String,
    command: Command,
    origin: Option<PairedReply>,
    requests: Vec<Read>,
    delivery: Option<GoalTarget>,
    partial: bool,
}

pub(super) struct Ready {
    pub command: Command,
    pub origin: Option<PairedReply>,
    pub sources: Vec<Source>,
    pub computers: bool,
    pub partial: bool,
    owners: BTreeMap<String, (GoalComputer, bool)>,
}

pub(super) enum Step {
    Finished(Reply),
    Ready(Ready),
}

impl Ready {
    pub fn terminal(&self, target: &GoalTarget) -> bool {
        target
            .host
            .as_ref()
            .and_then(|key| self.owners.get(key))
            .is_some_and(|(_, terminal)| *terminal)
    }

    pub fn owner(&self, target: &GoalTarget) -> Result<GoalComputer> {
        let (host, terminal) = self
            .owners
            .get(target.host.as_ref().context(CHANGED)?)
            .context(CHANGED)?;
        ensure!(*terminal, CHANGED);
        Ok(host.clone())
    }
}

impl Batch {
    fn poll(&mut self) -> bool {
        let mut complete = true;
        for request in &mut self.requests {
            if request.result.is_none() {
                request.result = request.wait.poll();
            }
            complete &= request.result.is_some();
        }
        complete
    }
}

impl Pending {
    pub(in crate::geni) fn disconnect(&mut self, client: u64) {
        self.0.remove(&Audience::Desktop(client));
    }
    pub(super) fn revoke(&mut self, id: &str) {
        self.0
            .retain(|audience, _| !matches!(audience,Audience::Phone{device,..} if device==id));
    }
    pub(in crate::geni) fn delivering(&self) -> bool {
        self.0
            .values()
            .any(|job| job.delivery.is_some() && job.started.elapsed() < Duration::from_secs(10))
    }

    fn start(&mut self, who: &Audience, mut batch: Batch) -> Result<Reply> {
        ensure!(
            self.0.len() < 12 || self.0.contains_key(who),
            "Too many open agent lists."
        );
        let ticket = super::super::new_context()?;
        batch.ticket = ticket.clone();
        self.0.insert(who.clone(), batch);
        Ok(Reply::Checking { ticket })
    }

    pub(super) fn prepare(
        &mut self,
        who: &Audience,
        scope: Scope<'_>,
        command: Command,
        pair: Pairing<'_>,
    ) -> Result<Step> {
        self.0
            .retain(|_, job| job.started.elapsed() < Duration::from_secs(20));
        let revision = match scope {
            Scope::Goal(board) => board.at()?,
            Scope::Activity(connection, _) => crate::geni::account::digest((
                "updates",
                &connection.context,
                &connection.assistant,
            ))?,
        };
        let phone = match who {
            Audience::Phone { device, .. } => Some(device.as_str()),
            Audience::Desktop(_) => None,
        };
        let mut batch = if let Command::Resolve { ticket } = &command {
            let batch = self
                .0
                .get_mut(who)
                .filter(|b| &b.ticket == ticket && b.revision == revision)
                .context(CHANGED)?;
            if !batch.poll() {
                return Ok(Step::Finished(Reply::Checking {
                    ticket: ticket.clone(),
                }));
            }
            self.0.remove(who).context(CHANGED)?
        } else {
            if self.0.get(who).is_some_and(|job| {
                job.delivery.is_some() && job.started.elapsed() < Duration::from_secs(10)
            }) {
                anyhow::bail!("Check the pending handoff first.");
            }
            self.0.remove(who);
            Batch {
                ticket: String::new(),
                started: Instant::now(),
                revision,
                command,
                origin: pair.origin,
                requests: vec![],
                delivery: None,
                partial: false,
            }
        };
        let computers = pair.setup.goal_computers(phone).unwrap_or_default();
        let board = match scope {
            Scope::Activity(_, sessions) => {
                return self
                    .activity(who, batch, sessions, pair.setup, &computers)
                    .map(Step::Finished);
            }
            Scope::Goal(board) => board,
        };
        if batch.delivery.is_some() {
            return batch.confirm(&computers).map(Step::Finished);
        }
        let discover = matches!(batch.command, Command::Discover);
        let mut hosts = board
            .goal
            .links
            .iter()
            .filter_map(|link| link.host.as_deref())
            .collect::<BTreeSet<_>>();
        if let Command::Save { sources, .. } = &batch.command {
            ensure!(sources.len() <= togle_session::goals::MAX_SOURCES, CHANGED);
            hosts.extend(sources.iter().filter_map(|target| target.host.as_deref()));
        }
        if let Command::Open { target, .. } = &batch.command
            && let Some(host) = &target.host
        {
            hosts.insert(host);
        }
        let evidence = matches!(
            batch.command,
            Command::Plan { .. } | Command::Poll { .. } | Command::Send { .. }
        );
        let mut partial = batch.partial
            || hosts
                .iter()
                .any(|id| !computers.iter().any(|peer| peer.id() == *id));
        if batch.ticket.is_empty() {
            let mut wanted = computers
                .iter()
                .filter(|peer| discover || hosts.contains(peer.id()))
                .collect::<Vec<_>>();
            wanted.sort_by_key(|peer| !hosts.contains(peer.id()));
            partial |= wanted.len() > 16;
            for computer in wanted.into_iter().take(16) {
                let selected = board
                    .goal
                    .links
                    .iter()
                    .filter(|link| link.host.as_deref() == Some(computer.id()))
                    .map(|item| peer::Selection {
                        session: item.session,
                        key: item.key.clone(),
                    })
                    .collect::<Vec<_>>();
                let operation = if evidence {
                    peer::Query::Inspect { selected }
                } else {
                    peer::Query::List {
                        selected,
                        only: None,
                    }
                };
                match computer.start(pair.setup, operation) {
                    Ok(wait) => batch.requests.push(Read {
                        computer: computer.clone(),
                        wait,
                        result: None,
                    }),
                    Err(_) => partial = true,
                }
            }
            if !batch.requests.is_empty() {
                batch.partial = partial;
                return self.start(who, batch).map(Step::Finished);
            }
        }
        batch
            .collect(who, board, &computers, evidence, partial)
            .map(Step::Ready)
    }

    pub(super) fn deliver(
        &mut self,
        who: &Audience,
        setup: &Setup,
        revision: String,
        computer: GoalComputer,
        query: peer::Query,
    ) -> Result<Reply> {
        let peer::Query::Deliver { target, .. } = &query else {
            anyhow::bail!(CHANGED);
        };
        let delivery = Some(target.clone());
        let ticket = super::super::new_context()?;
        ensure!(
            self.0.len() < 12 || self.0.contains_key(who),
            "Too many open agent lists."
        );
        let wait = computer.start(setup, query)?;
        self.0.insert(
            who.clone(),
            Batch {
                ticket: ticket.clone(),
                started: Instant::now(),
                command: Command::View,
                revision,
                origin: None,
                requests: vec![Read {
                    computer,
                    wait,
                    result: None,
                }],
                delivery,
                partial: false,
            },
        );
        Ok(Reply::Checking { ticket })
    }
}
