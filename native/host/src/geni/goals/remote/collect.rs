//! Accept one host's response at a time. A peer cannot supply another
//! computer's id, create a local notice, or substitute a project path.
use super::{Audience, Batch, Board, GoalComputer, Ready, Reply, Source, peer};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use togle_session::goals::{CHANGED, GoalState};

pub(super) fn readable(text: &str, max: usize) -> bool {
    text.chars().count() <= max
        && !text.chars().any(char::is_control)
        && !crate::credentials::contains_secret(text)
}

pub(super) fn bind(
    row: &mut togle_session::goals::GoalSession,
    computer: &GoalComputer,
    terminal: bool,
    assigned: &mut BTreeSet<u64>,
) -> Result<()> {
    ensure!(
        row.target.host.is_none()
            && row.review.is_none()
            && row.target.session != 0
            && assigned.insert(row.target.session)
            && peer::token(&row.target.version)
            && readable(&row.title, 110)
            && readable(&row.project, 96)
            && (!row.can_send || row.state == GoalState::Idle),
        CHANGED
    );
    row.target.host = Some(computer.id().into());
    let name = computer.name.trim();
    ensure!(!name.is_empty() && readable(name, 120), CHANGED);
    row.project = format!("{name} · {}", row.project);
    row.can_send &= terminal;
    Ok(())
}

fn checked(
    entries: Vec<peer::Entry>,
    computer: &GoalComputer,
    terminal: bool,
    board: &Board,
    evidence: bool,
) -> Result<Vec<Source>> {
    ensure!(entries.len() <= 96, CHANGED);
    let mut assigned = BTreeSet::new();
    entries
        .into_iter()
        .map(|entry| {
            let mut row = entry.row;
            bind(&mut row, computer, terminal, &mut assigned)?;
            ensure!(peer::token(&entry.key), CHANGED);
            if evidence {
                ensure!(
                    peer::token(&entry.turn)
                        && entry.recent.len() <= 2
                        && entry.recent.iter().all(|(_, text)| readable(text, 440)),
                    CHANGED
                );
            } else {
                ensure!(entry.recent.is_empty() && entry.turn.is_empty(), CHANGED);
            }
            let source = Source {
                row,
                folder: Default::default(),
                key: entry.key,
                turn: entry.turn,
                recent: entry.recent,
            };
            ensure!(!evidence || board.linked(&source), CHANGED);
            Ok(source)
        })
        .collect()
}

impl Batch {
    pub(super) fn collect(
        self,
        who: &Audience,
        board: &Board,
        computers: &[GoalComputer],
        evidence: bool,
        mut partial: bool,
    ) -> Result<Ready> {
        let mut sources = vec![];
        let mut owners = BTreeMap::new();
        for read in self.requests {
            if !computers.contains(&read.computer) {
                partial = true;
                continue;
            }
            let Some(peer::Report::Listed { terminal, entries }) = read.result else {
                partial = true;
                continue;
            };
            let terminal = terminal && who.terminal();
            let Ok(rows) = checked(entries, &read.computer, terminal, board, evidence) else {
                partial = true;
                continue;
            };
            sources.extend(rows);
            owners.insert(read.computer.id().to_owned(), (read.computer, terminal));
        }
        // A hidden link cannot reveal the rest of a mixed board or be
        // silently removed by a phone with narrower grants.
        if who.folder().is_some() {
            for link in &board.goal.links {
                if let Some(host) = &link.host {
                    ensure!(
                        sources
                            .iter()
                            .any(|s| s.row.target.host.as_ref() == Some(host)
                                && s.row.target.session == link.session
                                && s.key == link.key),
                        "Review this goal on the computer."
                    );
                }
            }
        }
        Ok(Ready {
            command: self.command,
            origin: self.origin,
            sources,
            owners,
            computers: !computers.is_empty(),
            partial,
        })
    }

    pub(super) fn confirm(mut self, computers: &[GoalComputer]) -> Result<Reply> {
        let unknown =
            "The computer did not confirm delivery. Check the original agent before sending again.";
        let read = self.requests.pop().context(unknown)?;
        ensure!(computers.contains(&read.computer), unknown);
        let Some(peer::Report::Delivered { mut target }) = read.result else {
            anyhow::bail!(unknown);
        };
        ensure!(
            target.host.is_none() && Some(&target) == self.delivery.as_ref(),
            unknown
        );
        target.host = Some(read.computer.id().into());
        Ok(Reply::Sent { target })
    }
}
