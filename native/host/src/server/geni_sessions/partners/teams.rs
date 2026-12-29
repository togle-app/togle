use super::*;
use togle_session::teams::{Candidate, Context as TaskContext, Goal, GoalMail, Setup, Stage, Team};

impl Host {
    fn available_member(&mut self, session: u64) -> Result<bool> {
        let groups = self.groups.read()?.clone();
        Ok(self.stands(&groups, session)
            && !self.profile_hidden(session)
            && !crate::server::active_sessions(&self.jobs).contains(&session))
    }

    pub(super) fn setup(&mut self, session: u64) -> Result<Setup> {
        let groups = self.groups.read()?.clone();
        let mut setup = Setup::default();
        let ids: std::collections::BTreeSet<_> = self
            .cli
            .keys()
            .copied()
            .chain(self.saved.iter().map(|row| row.id))
            .collect();
        for id in ids {
            if !self.available_member(id)? {
                continue;
            }
            let Some(known) = self.known_here(&groups, id) else {
                continue;
            };
            let j = self.cli.get(&id);
            setup.candidates.push(Candidate {
                address: None,
                session: id,
                title: known.agent.title,
                account: known.agent.account,
                provider: known.agent.provider,
                running: known.running,
                tools: j.is_some_and(|j| j.accepts_agent_mail()),
                attached: j.is_some_and(|j| j.has_pickup()),
                enabled: self.leading.partners.book.automatic(id)?,
            });
        }
        #[cfg(feature = "reach-setup")]
        {
            setup.checking_paired = self.refresh_workers(session);
            for (candidate, _, _) in self.remote_workers(session)? {
                if !setup
                    .candidates
                    .iter()
                    .any(|c| c.session == candidate.session)
                {
                    setup.candidates.push(candidate);
                }
            }
        }
        let book = &mut self.leading.partners.book;
        setup.teams = book
            .teams()?
            .iter()
            .filter(|t| t.member(session).is_some())
            .cloned()
            .collect();
        setup.goals = book
            .goals()?
            .iter()
            .rev()
            .filter(|g| {
                setup
                    .teams
                    .iter()
                    .any(|t| t.id == g.team && t.revision == g.revision)
            })
            .take(64)
            .cloned()
            .collect();
        for g in &mut setup.goals {
            self.leading.partners.show_proposal(g);
            self.show_input_wait(session, g);
        }
        Ok(setup)
    }

    fn resolve_members(&mut self, team: &mut Team, creating: bool) -> Result<()> {
        let lead = team.leader().context(GONE)?.session;
        ensure!(self.available_member(lead)?, GONE);
        #[cfg(feature = "reach-setup")]
        let peers = self.remote_workers(lead)?;
        for m in &mut team.members {
            #[cfg(feature = "reach-setup")]
            if let Some((c, _, _)) = peers.iter().find(|(c, _, _)| c.session == m.session) {
                ensure!(
                    m.session != lead
                        && !self.available_member(m.session)?
                        && (creating && m.address.is_none() || m.address == c.address),
                    GONE
                );
                m.address = c.address.clone();
                continue;
            }
            ensure!(
                m.address.is_none() && self.available_member(m.session)?,
                GONE
            );
        }
        Ok(())
    }

    pub(super) fn save_local_team(&mut self, mut team: Team, automatic: bool) -> Result<Response> {
        self.resolve_members(&mut team, true)?;
        let mut enable = Vec::new();
        for m in &team.members {
            if m.address.is_some() {
                continue;
            }
            if automatic
                && self
                    .record(m.session)
                    .and_then(|(s, _)| s.cli)
                    .is_some_and(|p| {
                        matches!(
                            p.provider,
                            togle_session::Provider::Codex | togle_session::Provider::Claude
                        )
                    })
            {
                enable.push(m.session);
            }
        }
        self.leading.partners.book.save_team(team, &enable)?;
        Ok(Response::Done)
    }

    pub(super) fn start_local_goal(
        &mut self,
        team: String,
        revision: u64,
        id: String,
        text: String,
    ) -> Result<Response> {
        let mut roster = self.roster(&team)?;
        self.resolve_members(&mut roster, false)?;
        for g in self.leading.partners.book.goals()?.to_vec() {
            if g.stage.open() && g.id != id {
                ensure!(
                    self.roster(&g.team)?.leader().map(|m| m.session)
                        != self.roster(&team)?.leader().map(|m| m.session),
                    "This lead already has an active goal."
                );
            }
        }
        let created = self.leading.partners.book.start_goal(Goal {
            id: id.clone(),
            team: team.clone(),
            revision,
            text: clean(&text),
            stage: Stage::Pending,
            summary: None,
            activity: Vec::new(),
        })?;
        if created {
            self.leading
                .partners
                .proposals
                .insert(id, assignments::Proposal::new(team, revision));
        }
        Ok(Response::Done)
    }

    pub(super) fn roster(&mut self, id: &str) -> Result<Team> {
        self.leading
            .partners
            .book
            .teams()?
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .context("Unknown team.")
    }

    pub(super) fn goal_wakes(&mut self) -> Result<Vec<(u64, Goal)>> {
        let mut pending = Vec::new();
        for g in self.leading.partners.book.goals()?.to_vec() {
            if !matches!(g.stage, Stage::Pending | Stage::Signalled) {
                continue;
            }
            let team = self.roster(&g.team)?;
            let lead = team.leader().context(GONE)?.session;
            if self.available_member(lead)? && self.leading.partners.book.automatic(lead)? {
                pending.push((lead, g));
            }
        }
        Ok(pending)
    }

    pub(super) fn unconfirmed_goals(&mut self, me: u64) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        for g in self.leading.partners.book.goals()?.to_vec() {
            if g.stage == Stage::Offered
                && self
                    .roster(&g.team)?
                    .leader()
                    .is_some_and(|m| m.session == me)
            {
                ids.push(g.id);
            }
        }
        Ok(ids)
    }

    pub(super) fn goal_status(
        &mut self,
        me: u64,
        goal: String,
        recover: bool,
        confirm: bool,
    ) -> Result<Answer> {
        ensure!(
            !(recover && confirm)
                && !self.leading.partners.book.off()?
                && self.available_member(me)?,
            UNKNOWN_MESSAGE
        );
        let mut g = self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .find(|g| g.id == goal)
            .cloned()
            .context(UNKNOWN_MESSAGE)?;
        let t = self.roster(&g.team)?;
        ensure!(t.revision == g.revision, UNKNOWN_MESSAGE);
        let lead = t
            .leader()
            .filter(|m| m.session == me)
            .context(UNKNOWN_MESSAGE)?;
        let entry = if recover {
            ensure!(
                g.stage == Stage::Offered && self.cli.get(&me).is_some_and(|j| j.agent_can_read()),
                UNKNOWN_MESSAGE
            );
            Some(Self::goal_entry(&t, lead, g.clone()))
        } else {
            None
        };
        let stage = if confirm {
            self.leading
                .partners
                .book
                .transition(std::slice::from_ref(&goal), Stage::Confirmed)?;
            Stage::Confirmed
        } else {
            g.stage
        };
        self.leading.partners.show_proposal(&mut g);
        self.show_input_wait(me, &mut g);
        Ok(Answer::GoalState {
            goal,
            stage,
            entry,
            summary: g.summary,
            activity: g.activity,
        })
    }

    fn goal_entry(t: &Team, lead: &togle_session::teams::Member, g: Goal) -> GoalMail {
        GoalMail {
            context: TaskContext {
                team: g.team,
                revision: g.revision,
                goal: g.id,
                member: lead.clone(),
            },
            text: g.text,
            members: t
                .members
                .iter()
                .map(|m| {
                    (
                        m.address
                            .clone()
                            .unwrap_or_else(|| name(&Key::here(m.session))),
                        m.role.clone(),
                        m.level,
                    )
                })
                .collect(),
        }
    }

    pub(super) fn offer_goals(&mut self, me: u64) -> Result<Vec<GoalMail>> {
        let mut rows = Vec::new();
        if self.leading.partners.book.off()? || !self.available_member(me)? {
            return Ok(rows);
        }
        for g in self.leading.partners.book.goals()?.to_vec() {
            if !matches!(g.stage, Stage::Pending | Stage::Signalled) {
                continue;
            }
            let t = self.roster(&g.team)?;
            let lead = t.leader().context(GONE)?;
            if lead.session != me {
                continue;
            }
            if !self.cli.get(&me).is_some_and(|j| j.agent_can_read()) {
                continue;
            }
            rows.push(Self::goal_entry(&t, lead, g));
            break;
        }
        self.leading.partners.book.transition(
            &rows
                .iter()
                .map(|g| g.context.goal.clone())
                .collect::<Vec<_>>(),
            Stage::Offered,
        )?;
        Ok(rows)
    }

    pub(super) fn finish_goal(
        &mut self,
        me: u64,
        id: String,
        summary: Option<String>,
    ) -> Result<Answer> {
        let g = self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .find(|g| g.id == id)
            .cloned()
            .context(UNKNOWN_MESSAGE)?;
        ensure!(
            self.roster(&g.team)?.revision == g.revision
                && self
                    .roster(&g.team)?
                    .leader()
                    .is_some_and(|m| m.session == me)
                && self.available_member(me)?,
            UNKNOWN_MESSAGE
        );
        ensure!(
            !self.leading.partners.book.off()?
                && self.cli.get(&me).is_some_and(|j| j.agent_can_read()),
            GONE
        );
        self.leading.partners.book.finish(&id, summary)?;
        Ok(Answer::Confirmed { message: id })
    }

    pub(super) fn edge(&mut self, id: &str, from: u64, to: u64, root: bool) -> Result<TaskContext> {
        let g = self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .find(|g| g.id == id && g.stage == Stage::Confirmed)
            .cloned()
            .context("Confirm the goal before delegating.")?;
        let t = self.roster(&g.team)?;
        ensure!(
            !self.leading.partners.book.off()?
                && self.available_member(from)?
                && self.available_member(to)?,
            GONE
        );
        ensure!(
            !root
                || t.member(from)
                    .zip(t.leader())
                    .is_some_and(|(a, b)| a.level == b.level),
            "Only a lead can start a task."
        );
        ensure!(
            t.downward(from, to),
            "Delegate only to larger level numbers in this team. Peers can discuss."
        );
        Ok(TaskContext {
            goal: g.id,
            team: g.team,
            revision: g.revision,
            member: t.member(to).context(GONE)?.clone(),
        })
    }
}
