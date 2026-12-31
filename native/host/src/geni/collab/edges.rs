//! Durable assignment records. The leader owns the only result.
use super::Book;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use togle_session::paired_task::{Report, Scope, Stage};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Edge {
    pub leader: bool,
    pub scope: Scope,
    pub device: String,
    pub joined: u64,
    pub origin: String,
    pub stage: Stage,
    pub assignment: Option<String>,
    pub member: Option<togle_session::teams::Member>,
    pub signalled: bool,
    // The sole counted effect. Saving the result and finishing are atomic.
    pub result: Option<String>,
}
impl Edge {
    pub fn local(&self) -> u64 {
        if self.leader {
            self.scope.lead
        } else {
            self.scope.worker
        }
    }
    pub fn report(&self, body: bool) -> Report {
        Report {
            member: if body { self.member.clone() } else { None },
            work: self.scope.work.clone(),
            stage: self.stage,
            count: u8::from(self.result.is_some()),
            text: if body { self.assignment.clone() } else { None },
        }
    }
}

impl Book {
    pub(crate) fn mark_edges(&mut self, ids: &[String], signalled: bool) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut rights = self.rights()?.clone();
        for id in ids {
            let row = rights
                .edges
                .get_mut(id)
                .ok_or_else(|| anyhow::anyhow!("Unknown task."))?;
            row.signalled = signalled;
        }
        self.keep_rights(rights)
    }
    pub(crate) fn edge_rows(&mut self) -> Result<Vec<Edge>> {
        Ok(self.rights()?.edges.values().cloned().collect())
    }
    pub(crate) fn edge_row(&mut self, work: &str) -> Result<Option<Edge>> {
        Ok(self.rights()?.edges.get(work).cloned())
    }
    pub(crate) fn put_edge(&mut self, before: Option<&Edge>, next: Edge) -> Result<()> {
        let mut rights = self.rights()?.clone();
        let work = next.scope.work.clone();
        ensure!(rights.edges.get(&work) == before, "Paired task changed.");
        if let Some(old) = before {
            ensure!(
                old.scope == next.scope
                    && old.leader == next.leader
                    && old.device == next.device
                    && old.joined == next.joined
                    && old.origin == next.origin
                    && !matches!(old.stage, Stage::Completed | Stage::Revoked)
                    && (old.assignment.is_none() || old.assignment == next.assignment),
                "Paired task changed."
            );
        } else {
            ensure!(
                rights.edges.len() < 128 && next.stage == Stage::Pending,
                "Paired task limit."
            );
        }
        ensure!(
            next.result.is_some() == (next.stage == Stage::Completed),
            "Incomplete paired result."
        );
        if next.leader {
            let goal = rights
                .goals
                .iter_mut()
                .find(|g| {
                    g.id == next.scope.goal
                        && g.team == next.scope.team
                        && (g.revision == next.scope.revision || next.stage == Stage::Revoked)
                        && g.stage == togle_session::teams::Stage::Confirmed
                })
                .ok_or_else(|| anyhow::anyhow!("Goal closed."))?;
            if before.is_none() {
                ensure!(goal.activity.len() < 64, "Goal full.");
                let m = next
                    .member
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Missing role."))?;
                goal.activity.push(togle_session::teams::Activity {
                    waiting_for_input: false,
                    message: work.clone(),
                    role: m.role.clone(),
                    worker: m.address.clone().unwrap_or_default(),
                    task: next.assignment.clone().unwrap_or_default(),
                    result: None,
                    revoked: false,
                    patch: None,
                });
            }
            let row = goal
                .activity
                .iter_mut()
                .find(|r| r.message == work)
                .ok_or_else(|| anyhow::anyhow!("Missing activity."))?;
            row.result = next.result.clone();
            row.revoked = next.stage == Stage::Revoked;
            Self::settle_direct(goal);
        }
        rights.edges.insert(work, next);
        self.keep_rights(rights)
    }
}
