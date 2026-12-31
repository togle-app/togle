use super::*;
use togle_session::teams::{
    Candidate, Channel, Context as TaskContext, Exchange, Goal, GoalMail, LedTeam, PrivateWork,
    RoomCommand, RoomInfo, Setup, Stage, Team,
};

impl Host {
    fn available_member(&mut self, session: u64) -> Result<bool> {
        let groups = self.groups.read()?.clone();
        Ok(self.stands(&groups, session)
            && !self.profile_hidden(session)
            && !crate::server::active_sessions(&self.jobs).contains(&session))
    }

    pub(super) fn setup(&mut self, session: u64) -> Result<Setup> {
        self.team_setup(Some(session), None, None, None)
    }

    pub(super) fn team_rooms(
        &mut self,
        selected: Option<&str>,
        lead: Option<u64>,
        before: Option<&str>,
    ) -> Result<Response> {
        let mut setup = self.team_setup(None, selected, lead, before)?;
        let current = selected.or_else(|| setup.teams.first().map(|t| t.id.as_str()));
        let older = setup.goals.len() > 24;
        setup.goals.truncate(24);
        let mut info = RoomInfo::default();
        let mut active = false;
        let book = &mut self.leading.partners.book;
        if let Some(team) = setup.teams.iter().find(|t| Some(t.id.as_str()) == current) {
            let lead = team.leader().map(|m| m.session);
            let mut preceding = None;
            for g in book.goals()?.iter().filter(|g| g.stage.open()) {
                if g.channel == Channel::Direct {
                    if g.team == team.id && !g.activity.is_empty() {
                        active = true;
                        info.direct.push(PrivateWork {
                            id: g.id.clone(),
                            roles: g
                                .activity
                                .iter()
                                .filter(|a| !a.revoked && a.result.is_none())
                                .map(|a| a.role.clone())
                                .collect(),
                        });
                    }
                    continue;
                }
                if g.team == team.id {
                    active = true;
                    if g.stage == Stage::Pending
                        && let Some(other) = preceding
                    {
                        info.waiting.push((g.id.clone(), String::from(other)));
                    }
                }
                if preceding.is_none()
                    && let Some(other) = setup
                        .teams
                        .iter()
                        .find(|t| t.id == g.team && t.leader().map(|m| m.session) == lead)
                {
                    preceding = Some(other.name.as_str());
                }
            }
            let now = now_millis();
            for g in &setup.goals {
                // A missing signal can leave a post pending forever. A quiet
                // reminder is neither a receipt nor a reason to resend the post.
                if matches!(g.stage, Stage::Pending | Stage::Offered | Stage::Signalled)
                    && g.sent_at.map_or_else(
                        || book.reminders_spent(&format!("t:{}", g.id)),
                        |at| now.saturating_sub(at) >= 60_000,
                    )
                {
                    info.attention.push(g.id.clone());
                }
            }
        }
        Ok(Response::TeamRooms {
            setup: Box::new(setup),
            info: Box::new(info),
            older,
            active,
        })
    }

    fn team_setup(
        &mut self,
        member: Option<u64>,
        selected: Option<&str>,
        _lead: Option<u64>,
        before: Option<&str>,
    ) -> Result<Setup> {
        let groups = self.groups.read()?.clone();
        let mut setup = Setup {
            teams: self
                .leading
                .partners
                .book
                .teams()?
                .iter()
                .filter(|t| member.is_none_or(|s| t.member(s).is_some()))
                .cloned()
                .collect(),
            ..Default::default()
        };
        let current = match selected {
            Some(id) => setup.teams.iter().find(|t| t.id == id),
            None => setup.teams.first(),
        };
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
        if let Some(session) = member
            .or(_lead)
            .or_else(|| current.and_then(|t| t.leader()).map(|m| m.session))
            .or_else(|| {
                setup
                    .candidates
                    .iter()
                    .find(|c| c.running && c.tools)
                    .map(|c| c.session)
            })
            && self.available_member(session)?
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
        let all = book.goals()?;
        let end = match before {
            Some(cursor) => all
                .iter()
                .position(|g| {
                    g.id == cursor
                        && g.channel != Channel::Direct
                        && current.is_some_and(|t| t.id == g.team)
                })
                .context("Reopen the team to refresh its history.")?,
            None => all.len(),
        };
        setup.goals = all[..end]
            .iter()
            .rev()
            .filter(|g| {
                g.channel != Channel::Direct
                    && if member.is_some() {
                        setup
                            .teams
                            .iter()
                            .any(|t| t.id == g.team && t.revision == g.revision)
                    } else {
                        // The owner's room survives a roster edit. New agents
                        // receive context only for their own revision.
                        current.is_some_and(|t| t.id == g.team)
                    }
            })
            .take(if member.is_some() { 64 } else { 25 })
            .cloned()
            .collect();
        for g in &mut setup.goals {
            self.leading.partners.show_proposal(g);
            if let Some(s) = member.or_else(|| current.and_then(|t| t.leader()).map(|m| m.session))
            {
                self.show_input_wait(s, g);
            }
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
        for g in self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .filter(|g| g.stage.open())
            .cloned()
            .collect::<Vec<_>>()
        {
            if g.stage.open() && g.channel != Channel::Direct && g.id != id {
                ensure!(
                    self.roster(&g.team)?.leader().map(|m| m.session)
                        != self.roster(&team)?.leader().map(|m| m.session),
                    "This lead already has an active goal."
                );
            }
        }
        let created = self.leading.partners.book.start_goal(Goal {
            sent_at: Some(now_millis()),
            channel: Channel::Legacy,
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

    pub(super) fn room_message(
        &mut self,
        team: String,
        revision: u64,
        id: String,
        text: String,
    ) -> Result<Response> {
        let roster = self.roster(&team)?;
        ensure!(
            revision == roster.revision,
            "The team changed. Review it before sending."
        );
        let text = clean(&text);
        // Owner controls are local. They still work with a stopped lead
        // and with messaging paused, without typing into any terminal.
        if RoomCommand::parse(&text).is_none() {
            let lead = roster.leader().context(GONE)?;
            ensure!(
                lead.address.is_none() && self.available_member(lead.session)?,
                GONE
            );
            ensure!(
                !self.leading.partners.book.off()?,
                "Agent messaging is off. Your draft is still here."
            );
        }
        self.leading.partners.book.start_goal(Goal {
            sent_at: Some(now_millis()),
            channel: Channel::Room,
            id,
            revision,
            team,
            text,
            stage: Stage::Pending,
            summary: None,
            activity: Vec::new(),
        })?;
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

    // Only one as-yet-unread request per lead can be signalled. A
    // check_messages call offers one. Do not pre-mark the rest delivered.
    fn next_for_leads(&mut self, waking: bool) -> Result<Vec<(u64, Goal)>> {
        let mut pending = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for g in self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .filter(|g| matches!(g.stage, Stage::Pending | Stage::Signalled | Stage::Offered))
            .cloned()
            .collect::<Vec<_>>()
        {
            let team = self.roster(&g.team)?;
            let lead = team.leader().context(GONE)?.session;
            // An offered body is never delivered twice. After bounded
            // reminders its receipt is still recoverable by ID, but cannot
            // permanently block a later request to this lead.
            if (g.stage == Stage::Offered || waking && g.stage == Stage::Signalled)
                && self
                    .leading
                    .partners
                    .book
                    .reminders_spent(&format!("t:{}", g.id))
            {
                continue;
            }
            if team.revision == g.revision
                && seen.insert(lead)
                && (waking || g.stage != Stage::Offered)
            {
                pending.push((lead, g));
            }
        }
        Ok(pending)
    }

    pub(super) fn goal_wakes(&mut self) -> Result<Vec<(u64, Goal)>> {
        let mut pending = Vec::new();
        for (lead, g) in self.next_for_leads(true)? {
            if self.available_member(lead)? && self.leading.partners.book.automatic(lead)? {
                pending.push((lead, g));
            }
        }
        Ok(pending)
    }

    pub(super) fn unconfirmed_goals(&mut self, me: u64) -> Result<Vec<String>> {
        let mut ids = Vec::new();
        for g in self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .filter(|g| g.stage == Stage::Offered)
            .cloned()
            .collect::<Vec<_>>()
        {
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
            Some(self.goal_entry(&t, lead, g.clone())?)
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

    fn goal_entry(
        &mut self,
        t: &Team,
        lead: &togle_session::teams::Member,
        g: Goal,
    ) -> Result<GoalMail> {
        let mut recent = Vec::new();
        if g.channel == Channel::Room {
            let all = self.leading.partners.book.goals()?;
            let before = all
                .iter()
                .position(|p| p.id == g.id)
                .context(UNKNOWN_MESSAGE)?;
            let mut budget = 16000usize;
            for p in all[..before]
                .iter()
                .rev()
                .filter(|p| {
                    p.team == g.team
                        && p.revision == g.revision
                        && p.channel == Channel::Room
                        && p.stage != Stage::Cancelled
                })
                .take(6)
            {
                let bytes = p.text.len() + p.summary.as_ref().map_or(0, String::len);
                if bytes > budget {
                    break;
                }
                budget -= bytes;
                recent.push(Exchange {
                    message: p.text.clone(),
                    reply: p.summary.clone(),
                });
            }
            recent.reverse();
        }
        Ok(GoalMail {
            channel: g.channel,
            team_name: t.name.clone(),
            recent,
            context: TaskContext {
                team: g.team,
                revision: g.revision,
                goal: g.id,
                member: lead.clone(),
            },
            text: g.text,
            members: member_addresses(t),
        })
    }

    pub(super) fn teams_led(&mut self, me: u64) -> Result<Vec<LedTeam>> {
        if self.leading.partners.book.off()? || !self.available_member(me)? {
            return Ok(Vec::new());
        }
        Ok(self
            .leading
            .partners
            .book
            .teams()?
            .iter()
            .filter(|t| {
                t.leader()
                    .is_some_and(|m| m.session == me && m.address.is_none())
            })
            .map(|t| LedTeam {
                id: t.id.clone(),
                name: t.name.clone(),
                revision: t.revision,
                members: member_addresses(t),
            })
            .collect())
    }

    pub(super) fn offer_goals(&mut self, me: u64) -> Result<Vec<GoalMail>> {
        let mut rows = Vec::new();
        if self.leading.partners.book.off()? || !self.available_member(me)? {
            return Ok(rows);
        }
        for (session, g) in self.next_for_leads(false)? {
            if session != me {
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
            rows.push(self.goal_entry(&t, lead, g)?);
            break;
        }
        self.leading.partners.book.transition(
            &rows
                .iter()
                .map(|g| g.context.goal.clone())
                .collect::<Vec<_>>(),
            Stage::Offered,
        )?;
        if !rows.is_empty()
            && let Some(j) = self.cli.get(&me)
        {
            j.received_agent_work();
        }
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
            t.revision == g.revision
                && (!root
                    || t.leader().is_some_and(|lead| lead.session == from
                        || (g.channel == Channel::Legacy
                            && t.member(from).is_some_and(|m| m.level == lead.level)))),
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

fn member_addresses(t: &Team) -> Vec<(String, String, u8)> {
    t.members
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
        .collect()
}
