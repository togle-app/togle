//! A goal and the revision approved for it live in the encrypted rights
//! record. No attempt, edit or cancellation takes effect before a save.
use super::Book;
use anyhow::{Context, Result, ensure};
use togle_session::{
    collab::{check, own_id},
    teams::{Goal, Mode, Stage, Team},
};

impl Book {
    pub(crate) fn teams(&mut self) -> Result<&[Team]> {
        Ok(&self.rights()?.teams)
    }
    pub(crate) fn goals(&mut self) -> Result<&[Goal]> {
        Ok(&self.rights()?.goals)
    }

    pub(crate) fn save_team(&mut self, mut team: Team, enable: &[u64]) -> Result<()> {
        let mut rights = self.rights()?.clone();
        let valid = |s: &str, n| !s.trim().is_empty() && s.chars().count() <= n && check(s).is_ok();
        ensure!(
            own_id(&team.id) && valid(&team.name, 100) && (2..=6).contains(&team.members.len()),
            "Name a team with two to six members."
        );
        for (i, m) in team.members.iter().enumerate() {
            ensure!(
                m.session > 0 && team.members[..i].iter().all(|p| p.session != m.session),
                "Choose each session once."
            );
            ensure!(
                valid(&m.role, 100) && valid(&m.prompt, 1500) && m.level <= 99,
                "Check the role, instructions and level."
            );
            if let Mode::Manual { model, effort } = &m.mode {
                ensure!(
                    valid(model, 120) && valid(effort, 40),
                    "Choose a model and effort."
                );
            }
        }
        ensure!(
            !rights
                .teams
                .iter()
                .any(|other| team.id != other.id && team.same_roster(other)),
            "This team already exists. Open the saved team."
        );
        let previous = rights.teams.iter_mut().find(|t| t.id == team.id);
        ensure!(
            previous.as_ref().map_or(0, |t| t.revision) == team.revision,
            "The team changed. Reopen it."
        );
        team.revision = team.revision.checked_add(1).context("Revision limit")?;
        if let Some(old) = previous {
            // Pure renumbering changes no authority. All other edits retire
            // prior work permanently, including edits later changed back.
            let same = old.same_roster(&team)
                && old.leader().map(|m| m.session) == team.leader().map(|m| m.session)
                && old.members.iter().all(|a| {
                    let b = team.member(a.session).unwrap();
                    a.address == b.address
                        && a.role == b.role
                        && a.prompt == b.prompt
                        && a.mode == b.mode
                        && old.members.iter().all(|c| {
                            old.downward(a.session, c.session)
                                == team.downward(a.session, c.session)
                        })
                });
            if same {
                for g in &mut rights.goals {
                    if g.team == old.id && g.revision == old.revision {
                        g.revision = team.revision;
                    }
                }
            } else {
                for g in &mut rights.goals {
                    if g.team == old.id && g.stage.open() {
                        g.stage = Stage::Cancelled;
                    }
                }
            }
            *old = team;
        } else {
            ensure!(rights.teams.len() < 64, "Team limit reached.");
            rights.teams.push(team);
        }
        // A team edit, including one from an older client, cannot undo a
        // session's explicit pause.
        rights.automatic.extend(
            enable
                .iter()
                .copied()
                .filter(|id| !rights.pickup_paused.contains(id)),
        );
        self.keep_rights(rights)
    }
    /// True only on the original successful human request. An idempotent
    /// retry must not mint any new authority for an existing goal.
    pub(crate) fn start_goal(&mut self, goal: Goal) -> Result<bool> {
        ensure!(
            own_id(&goal.id) && goal.stage == Stage::Pending,
            "Invalid goal ID."
        );
        check(&goal.text).map_err(anyhow::Error::msg)?;
        let mut rights = self.rights()?.clone();
        if let Some(prev) = rights.goals.iter().find(|g| g.id == goal.id) {
            ensure!(
                prev.team == goal.team && prev.revision == goal.revision && prev.text == goal.text,
                "This goal ID has already been used."
            );
            return Ok(false);
        }
        ensure!(
            rights
                .teams
                .iter()
                .any(|t| t.id == goal.team && t.revision == goal.revision),
            "The team changed. Reopen it."
        );
        ensure!(
            !rights
                .goals
                .iter()
                .any(|g| g.team == goal.team && g.stage.open()),
            "Finish or cancel the active goal first."
        );
        ensure!(rights.goals.len() < 512, "Goal history is full.");
        rights.goals.push(goal);
        self.keep_rights(rights)?;
        Ok(true)
    }
    // Goal results and their idempotency keys are one encrypted write.
    pub(crate) fn finish(&mut self, id: &str, summary: Option<String>) -> Result<()> {
        let mut rights = self.rights()?.clone();
        let g = rights
            .goals
            .iter_mut()
            .find(|g| g.id == id)
            .context("Unknown goal.")?;
        let summary = summary.map(|s| togle_session::collab::clean(&s));
        if g.stage == Stage::Finished {
            ensure!(
                g.summary == summary,
                "This goal already has a different answer."
            );
            return Ok(());
        }
        ensure!(g.stage == Stage::Confirmed, "Confirm this goal first.");
        ensure!(
            g.activity
                .iter()
                .all(|row| row.revoked || row.result.is_some()),
            "Complete or revoke outstanding assignments first."
        );
        if let Some(answer) = &summary {
            check(answer).map_err(anyhow::Error::msg)?;
        }
        ensure!(summary.is_some(), "Include a final summary for the person.");
        g.summary = summary;
        g.stage = Stage::Finished;
        self.keep_rights(rights)
    }

    pub(crate) fn activity(
        &mut self,
        goal: &str,
        change: impl FnOnce(&mut Vec<togle_session::teams::Activity>) -> Result<()>,
    ) -> Result<()> {
        let mut rights = self.rights()?.clone();
        let g = rights
            .goals
            .iter_mut()
            .find(|g| g.id == goal && g.stage == Stage::Confirmed)
            .context("Goal no longer active.")?;
        change(&mut g.activity)?;
        ensure!(g.activity.len() <= 64, "Too many assignments in one goal.");
        self.keep_rights(rights)
    }

    pub(crate) fn transition(&mut self, ids: &[String], to: Stage) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut rights = self.rights()?.clone();
        for id in ids {
            let g = rights
                .goals
                .iter_mut()
                .find(|g| g.id == *id)
                .context("Unknown goal.")?;
            ensure!(
                matches!(
                    (g.stage, to),
                    (Stage::Pending, Stage::Signalled)
                        | (Stage::Signalled, Stage::Pending)
                        | (Stage::Pending | Stage::Signalled, Stage::Offered)
                        | (Stage::Offered | Stage::Confirmed, Stage::Confirmed)
                        | (
                            Stage::Offered | Stage::Confirmed | Stage::Finished,
                            Stage::Finished
                        )
                ) || to == Stage::Cancelled && (g.stage.open() || g.stage == to),
                "The goal is no longer available."
            );
            g.stage = to;
        }
        self.keep_rights(rights)
    }
}
