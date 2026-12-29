//! Ownership of task-linked Codex sessions. Discovery is read-only. Even a
//! saved finder copy does not authorize opening a second writer.
use super::Host;
use crate::cli::{
    self, found,
    recovery::{Proof, Scan},
};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;
use togle_session::{Chat, Provider};

impl Host {
    fn check_task(&mut self, id: u64) -> Result<Proof> {
        self.scan_task(id, &mut Scan::default())
    }

    fn scan_task(&mut self, id: u64, scan: &mut Scan) -> Result<Proof> {
        cli::recovery::find(
            &self.data,
            id,
            self.groups.read()?,
            &self.threads,
            scan,
            |session| self.workspace.task_for_agent(session).map(|task| task.id),
        )
    }

    pub(super) fn find_tasks(&mut self) {
        let ids: Vec<_> = self
            .saved
            .iter()
            .filter(|row| {
                row.id < found::BASE
                    && row.ended
                    && !row.can_resume
                    && !self.threads.contains_key(&row.id)
                    && row
                        .cli
                        .as_ref()
                        .is_some_and(|p| p.provider == Provider::Codex)
            })
            .map(|row| row.id)
            .collect();
        let mut owners = BTreeMap::new();
        let mut scan = Scan::default();
        for id in ids {
            if let Ok(proof) = self.scan_task(id, &mut scan) {
                *owners.entry(proof.alias).or_insert(0) += 1;
                self.repairs.insert(id, proof);
            }
            if scan.exhausted() {
                self.repairs.clear();
                return;
            }
        }
        self.repairs.retain(|_, proof| owners[&proof.alias] == 1);
        for row in &mut self.saved {
            if self.repairs.contains_key(&row.id) {
                row.can_resume = true;
                // Like a saved first reminder, this needs an explicit click.
                row.queued_start = true;
            }
        }
    }

    pub(super) fn reserved_aliases(&self) -> impl Iterator<Item = u64> + '_ {
        self.repairs
            .values()
            .map(|proof| proof.alias)
            .chain(self.threads.iter().filter_map(|(&owner, t)| {
                (owner < found::BASE && t.provider == Provider::Codex)
                    .then(|| found::number(t.provider, &t.profile, &t.thread))
            }))
    }

    pub(super) fn reserved_alias(&self, id: u64) -> bool {
        found::is(id) && self.reserved_aliases().any(|reserved| reserved == id)
    }

    /// Used before both a takeover (which could stop a writer) and a start.
    pub(super) fn check_owner(&mut self, id: u64) -> Result<()> {
        ensure!(
            !self.reserved_alias(id),
            "Continue from the original task session."
        );
        if (found::is(id)
            && self
                .account_of(id)
                .is_some_and(|p| p.provider == Provider::Codex))
            || self.repairs.contains_key(&id)
            || self
                .threads
                .get(&id)
                .is_some_and(|t| t.provider == Provider::Codex)
        {
            ensure!(
                !self.groups.read()?.archived.contains(&id),
                "Restore the archived session before continuing."
            );
        }
        Ok(())
    }

    pub(super) fn recovered_start(
        &mut self,
        id: u64,
    ) -> Result<(crate::process::Process, cli::Journal)> {
        let proof = self
            .check_task(id)
            .map_err(|_| anyhow::anyhow!(togle_session::CODEX_REVIEW))?;
        ensure!(
            self.repairs.get(&id) == Some(&proof)
                && !self.cli.contains_key(&proof.alias)
                && !self.sessions.contains_key(&proof.alias),
            "The original Codex session changed."
        );
        self.ensure_job_idle(id)?;
        let root = self.data.clone();
        let opened = proof.start(&root, id, |home, profile, thread| {
            self.ensure_thread_free(home, profile, thread)
        })?;
        self.threads.insert(id, proof.thread());
        self.repairs.remove(&id);
        Ok(opened)
    }

    pub(super) fn task_history(&self, id: u64, chat: &mut Chat) {
        if self.reserved_alias(id) {
            chat.can_resume = false;
            chat.notice = Some("Continue from the original task session.".into());
        } else if self.repairs.contains_key(&id) {
            chat.can_resume = !self.groups.archived(id);
            chat.notice = Some(if chat.can_resume {
                togle_session::CODEX_VERIFIED.into()
            } else {
                "Restore this session to continue.".into()
            });
        } else if !chat.can_resume
            && !chat.messages.is_empty()
            && self.saved.iter().any(|row| {
                row.id == id
                    && row
                        .cli
                        .as_ref()
                        .is_some_and(|p| p.provider == Provider::Codex)
            })
            && self.workspace.task_for_agent(id).is_some()
        {
            chat.notice = Some(togle_session::CODEX_REVIEW.into());
        }
    }
}

#[cfg(all(test, feature = "geni-api"))]
mod tests;
