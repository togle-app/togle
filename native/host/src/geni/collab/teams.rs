//! A goal and the revision approved for it live in the encrypted rights
//! record. No attempt, edit or cancellation takes effect before a save.
use super::{Book, Rights};
use anyhow::{Context, Result, ensure};
use togle_session::{
    collab::{check, own_id},
    teams::{Channel, Goal, Mode, RoomCommand, Stage, Team},
};

impl Rights {
    /// A direct request is prepared and assigned in the same host call.
    /// A failure before the first assignment can leave only this final
    /// reservation. No room message or accepted assignment is removed.
    pub(super) fn drop_unassigned(&mut self) -> bool {
        if self.goals.last().is_some_and(|g| {
            g.channel == Channel::Direct && g.stage == Stage::Confirmed && g.activity.is_empty()
        }) {
            self.goals.pop();
            return true;
        }
        false
    }
}

impl Book {
    pub(crate) fn discard_unassigned(&mut self) -> Result<()> {
        let mut rights = self.rights()?.clone();
        if rights.drop_unassigned() {
            self.keep_rights(rights)?;
        }
        Ok(())
    }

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
                    if g.stage.open() && g.team == old.id && g.revision == old.revision {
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
            own_id(&goal.id)
                && goal.stage == Stage::Pending
                && matches!(goal.channel, Channel::Room | Channel::Legacy),
            "Invalid goal ID."
        );
        self.add_request(goal)
    }

    /// Called only after resolving a standing lead and a specific lower
    /// member. Direct requests are never offered as messages in a room.
    pub(crate) fn start_direct(&mut self, team: &Team, id: String, text: &str) -> Result<()> {
        self.add_request(Goal {
            sent_at: None,
            channel: Channel::Direct,
            id,
            team: team.id.clone(),
            revision: team.revision,
            text: text.to_owned(),
            stage: Stage::Confirmed,
            summary: None,
            activity: Vec::new(),
        })?;
        Ok(())
    }

    fn add_request(&mut self, mut goal: Goal) -> Result<bool> {
        check(&goal.text).map_err(anyhow::Error::msg)?;
        let mut rights = self.rights()?.clone();
        if let Some(prev) = rights.goals.iter().find(|g| g.id == goal.id) {
            ensure!(
                prev.team == goal.team
                    && prev.revision == goal.revision
                    && (prev.channel == goal.channel
                        || prev.channel == Channel::Notice && goal.channel == Channel::Room)
                    && prev.text == goal.text,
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
            goal.channel != Channel::Legacy
                || !rights
                    .goals
                    .iter()
                    .any(|g| g.team == goal.team && g.channel != Channel::Direct && g.stage.open()),
            "Finish or cancel the active goal first."
        );
        if goal.channel == Channel::Room
            && let Some(command) = RoomCommand::parse(&goal.text)
        {
            // The reply and any revocation share one write and one ID.
            // A lost response to Stop must never stop the next request.
            goal.channel = Channel::Notice;
            goal.stage = Stage::Finished;
            goal.summary = Some(control(&mut rights.goals, &goal, command));
        } else {
            ensure!(
                rights.goals.iter().filter(|g| g.stage.open()).count() < 512,
                "Too many requests are still open. Your message was not sent."
            );
        }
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
        Self::settle_direct(g);
        self.keep_rights(rights)
    }

    pub(super) fn settle_direct(g: &mut Goal) {
        if g.channel == Channel::Direct
            && !g.activity.is_empty()
            && g.activity.iter().all(|a| a.result.is_some() || a.revoked)
        {
            g.stage = Stage::Finished;
        }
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

fn control(goals: &mut [Goal], post: &Goal, command: RoomCommand) -> String {
    let mut open: Vec<_> = goals
        .iter_mut()
        .filter(|g| {
            g.team == post.team
                && g.stage.open()
                && (g.channel != Channel::Direct || !g.activity.is_empty())
        })
        .collect();
    if open.is_empty() {
        return "Nothing is running or waiting in this team.".into();
    }
    if command == RoomCommand::Status {
        let mut reply = Vec::new();
        for g in open.iter().take(6) {
            let roles: Vec<_> = g
                .activity
                .iter()
                .filter(|a| !a.revoked && a.result.is_none())
                .map(|a| a.role.as_str())
                .collect();
            let who = if roles.is_empty() {
                "Lead".to_owned()
            } else {
                roles.join(", ").chars().take(100).collect()
            };
            let what = if g.channel == Channel::Direct {
                "a private request".into()
            } else {
                let mut words: String = g
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(88)
                    .collect();
                if g.text.chars().count() > 88 {
                    words.push('…');
                }
                words
            };
            let state = match g.stage {
                Stage::Confirmed => "In progress",
                Stage::Offered => "Awaiting confirmation",
                _ => "Queued",
            };
            let time = match post
                .sent_at
                .zip(g.sent_at)
                .map(|(now, at)| now.saturating_sub(at) / 60_000)
            {
                Some(0) => " · sent just now".into(),
                Some(minutes) => format!(" · sent {minutes} min ago"),
                None => String::new(),
            };
            reply.push(format!("{state} · {who} · {what}{time}"));
        }
        if open.len() > 6 {
            reply.push(format!("And {} more.", open.len() - 6));
        }
        return reply.join("\n");
    }
    if command == RoomCommand::Stop && open.len() > 1 {
        return "Which request? Choose Stop or Remove beside the one you mean. Everything is still running or queued.".into();
    }
    let mut started = false;
    for g in &mut open {
        started |= matches!(g.stage, Stage::Confirmed | Stage::Offered);
        g.stage = Stage::Cancelled;
    }
    if started {
        "Stopped further delegation. Commands already running may finish.".into()
    } else {
        "Removed from the queue.".into()
    }
}
