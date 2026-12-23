//! Latest updates uses the same per-viewer network queue as goals, without
//! opening a goal or sharing its title, links, planning context or drafts.
use super::{Audience, Batch, Command, GoalComputer, Pending, Read, Reply, Setup, collect, peer};
use crate::geni::goals::Sessions;
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use togle_session::goals::{CHANGED, GoalState, GoalTarget, SessionUpdate, UPDATE_LIMIT};

fn report(command: &Command) -> bool {
    matches!(command, Command::Updates | Command::Open { at: None, .. })
}

impl Pending {
    pub(in crate::geni::goals) fn browsing(&self, who: &Audience, command: &Command) -> bool {
        if let Command::Resolve { ticket } = command {
            return self
                .0
                .get(who)
                .is_some_and(|batch| &batch.ticket == ticket && report(&batch.command));
        }
        report(command)
    }

    pub(super) fn activity(
        &mut self,
        who: &Audience,
        mut batch: Batch,
        sessions: &Sessions<'_>,
        setup: &Setup,
        computers: &[GoalComputer],
    ) -> Result<Reply> {
        let target = match &batch.command {
            Command::Updates => None,
            Command::Open { target, at: None } if target.host.is_some() => Some(target),
            _ => anyhow::bail!(CHANGED),
        };
        if batch.ticket.is_empty() {
            let wanted = computers
                .iter()
                .filter(|peer| target.is_none_or(|row| row.host.as_deref() == Some(peer.id())));
            for computer in wanted {
                if batch.requests.len() >= 16 {
                    batch.partial = true;
                    break;
                }
                let only = target.map(|t| t.session);
                match computer.start(setup, peer::Query::Updates { only }) {
                    Ok(wait) => batch.requests.push(Read {
                        computer: computer.clone(),
                        wait,
                        result: None,
                    }),
                    Err(_) => batch.partial = true,
                }
            }
            if !batch.requests.is_empty() {
                return self.start(who, batch);
            }
        }
        let mut rows = vec![];
        for read in batch.requests {
            if !computers.contains(&read.computer) {
                batch.partial = true;
                continue;
            }
            let Some(peer::Report::Updates {
                terminal,
                rows: mut shared,
                partial,
            }) = read.result
            else {
                batch.partial = true;
                continue;
            };
            let terminal = terminal && who.terminal();
            if validate(&mut shared, &read.computer, terminal, target).is_err() {
                batch.partial = true;
                continue;
            }
            if let Some(target) = target {
                ensure!(
                    !partial && shared.len() == 1 && shared[0].session.target == *target,
                    CHANGED
                );
                return Ok(Reply::Located {
                    target: target.clone(),
                    terminal,
                    process: None,
                });
            }
            batch.partial |= partial;
            rows.extend(shared);
        }
        ensure!(target.is_none(), CHANGED);
        Ok(sessions.updates(who, rows, batch.partial))
    }
}

pub(super) fn validate(
    rows: &mut [SessionUpdate],
    computer: &GoalComputer,
    terminal: bool,
    target: Option<&GoalTarget>,
) -> Result<()> {
    ensure!(rows.len() <= 256, CHANGED);
    let mut assigned = BTreeSet::new();
    let now = crate::reach_setup::now().context(CHANGED)?;
    for (index, entry) in rows.iter_mut().enumerate() {
        let row = &mut entry.session;
        collect::bind(row, computer, terminal, &mut assigned)?;
        entry.updated_at = entry.updated_at.min(now);
        entry.marks.take_if(|marks| !marks.valid());
        if let Some(marks) = &mut entry.marks
            && !terminal
        {
            marks.read_only();
        }
        if let Some(text) = &entry.detail {
            ensure!(
                target.is_none()
                    && index < UPDATE_LIMIT
                    && row.state == GoalState::Idle
                    && text.len() <= 240
                    && collect::readable(text, 240),
                CHANGED
            );
        }
    }
    Ok(())
}
