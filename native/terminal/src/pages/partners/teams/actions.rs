//! A single click can save a new roster and start its reviewed goal.
//! Never infer permission to start from a saved team or from a refresh.
use super::*;
use togle_session::collab::{check, clean};

pub(super) struct Saving {
    roster: Team,
    // Only Start team records a second step. A plain Save never does.
    pub(super) start: Option<(String, Vec<Candidate>)>,
}

impl Editor {
    pub(super) fn matching<'a>(&self, setup: &'a Setup) -> Option<&'a Team> {
        setup
            .teams
            .iter()
            .find(|t| t.id != self.team.id && t.same_roster(&self.team))
    }

    pub(super) fn active(&self, setup: &Setup) -> bool {
        setup
            .goals
            .iter()
            .any(|g| g.team == self.team.id && g.stage.open())
    }

    pub(super) fn roster_problem(&self, session: u64, setup: &Setup) -> Option<String> {
        let team = &self.team;
        if !self.unresolved.is_empty() {
            return Some("Resolve the unmatched names above.".into());
        }
        if team.member(session).is_none() {
            return Some("Include this session to manage its team.".into());
        }
        if team.members.len() < 2 {
            return Some("Add at least one more agent.".into());
        }
        if team.name.trim().is_empty() || team.name.chars().count() > 100 {
            return Some("Use a team name of 1 to 100 characters.".into());
        }
        if let Err(reason) = check(&team.name) {
            return Some(reason.into());
        }
        if team.revision != 0
            && !setup
                .teams
                .iter()
                .any(|t| t.id == team.id && t.revision == team.revision)
        {
            return Some("This team changed. Reopen it to review the latest version.".into());
        }
        for m in &team.members {
            let Some(c) = setup
                .candidates
                .iter()
                .find(|c| c.session == m.session && c.address == m.address)
            else {
                return Some("An agent is unavailable. Check the team before continuing.".into());
            };
            if team.leader() == Some(m) && c.address.is_some() {
                return Some("Choose a lead on this computer.".into());
            }
            if check(&m.role).is_err()
                || m.role.chars().count() > 100
                || check(&m.prompt).is_err()
                || m.prompt.chars().count() > 1500
            {
                return Some(format!("Check the role and instructions for {}.", c.title));
            }
            if let Mode::Manual { model, effort } = &m.mode
                && (check(model).is_err()
                    || model.chars().count() > 120
                    || check(effort).is_err()
                    || effort.chars().count() > 40)
            {
                return Some(format!("Check the model and effort for {}.", c.title));
            }
        }
        None
    }

    pub(super) fn launch_problem(&self, setup: &Setup) -> Option<String> {
        if let Err(reason) = check(&self.goal) {
            return Some(reason.into());
        }
        let lead = self.team.leader()?.session;
        let c = setup.candidates.iter().find(|c| c.session == lead)?;
        if !c.running || !c.tools || !c.enabled {
            return Some(format!("{} · {}", c.title, state(c)));
        }
        if setup.goals.iter().any(|g| {
            g.stage.open()
                && setup
                    .teams
                    .iter()
                    .any(|t| t.id == g.team && t.leader().is_some_and(|m| m.session == lead))
        }) {
            return Some(format!("{} already has an active goal.", c.title));
        }
        None
    }

    pub(super) fn save(&mut self, setup: &Setup, session: u64, start: bool) -> Option<Request> {
        if self.saving.is_some()
            || self.active(setup)
            || self.matching(setup).is_some()
            || self.roster_problem(session, setup).is_some()
            || start && (self.team.revision != 0 || self.launch_problem(setup).is_some())
        {
            return None;
        }
        let roster = self.team.clone();
        let start = start.then(|| {
            (
                self.goal.clone(),
                setup
                    .candidates
                    .iter()
                    .filter(|c| roster.member(c.session).is_some())
                    .cloned()
                    .collect(),
            )
        });
        self.saving = Some(Saving {
            roster: roster.clone(),
            start,
        });
        self.notice = None;
        Some(Request::SaveTeam {
            team: roster,
            automatic: false,
        })
    }

    pub(super) fn send(&mut self, setup: &Setup, session: u64) -> Option<Request> {
        if self.saving.is_some()
            || self.active(setup)
            || !setup.teams.contains(&self.team)
            || self.roster_problem(session, setup).is_some()
            || self.launch_problem(setup).is_some()
        {
            return None;
        }
        self.notice = None;
        Some(Request::StartGoal {
            team: self.team.id.clone(),
            revision: self.team.revision,
            id: self.operation.clone(),
            text: self.goal.clone(),
        })
    }

    // Called only after the write finished and the regular host refresh returned.
    // A missing acknowledgement, another revision or a changed profile stops here.
    pub(super) fn refreshed(
        &mut self,
        setup: &Setup,
        session: u64,
        problem: bool,
    ) -> Option<Request> {
        if let Some(g) = setup
            .goals
            .iter()
            .find(|g| g.id == self.operation && g.team == self.team.id)
        {
            if clean(&self.goal) == g.text {
                self.goal.clear()
            }
            self.operation = unique("goal");
            self.notice = None;
        }
        let pending = self.saving.take()?;
        let Some(saved) = setup.teams.iter().find(|t| {
            t.id == pending.roster.id
                && t.revision == pending.roster.revision + 1
                && t.members == pending.roster.members
                && t.name == pending.roster.name
                && self.team == pending.roster
        }) else {
            self.notice = Some("Couldn’t confirm the saved team. Your goal is still here.".into());
            return None;
        };
        self.team = saved.clone();
        self.notice = Some("Team saved. No goal sent.".into());
        let (goal, people) = pending.start?;
        if problem
            || goal != self.goal
            || people.len() != self.team.members.len()
            || people.iter().any(|old| {
                !setup.candidates.iter().any(|new| {
                    new.session == old.session
                        && new.address == old.address
                        && new.title == old.title
                        && new.provider == old.provider
                        && new.account == old.account
                })
            })
        {
            self.notice = Some("Check the saved team before sending your goal.".into());
            return None;
        }
        self.send(setup, session)
    }
}
