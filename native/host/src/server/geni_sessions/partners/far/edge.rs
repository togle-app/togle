//! Paired assignments. Every worker operation goes back to the lead.
//! No command, terminal permission or private history is transferred.
use super::super::name;
use super::*;
use crate::{cli::partner::TaskBinding, geni::collab::edges::Edge};
use anyhow::bail;
use sha2::{Digest, Sha256};
use togle_session::{
    collab::{check, message_id, own_id},
    paired_task::{Phase, Probe, Report, Scope, Stage},
    teams::Candidate,
};
pub(super) const UNVERIFIED: &str = "Paired task unverified. Check status before retrying.";
const WRONG: &str = "Paired task scope or payload changed.";
const EXPIRED: &str = "Paired task revoked or expired.";

pub(super) struct Live {
    pub device: String,
    binding: TaskBinding,
    chat: Option<String>,
    until: Instant,
}
pub(super) struct Attempt {
    binding: TaskBinding,
    joined: u64,
    chat: Option<String>,
    id: String,
}

impl Host {
    fn task_grant(&mut self, device: &str, joined: u64) -> Result<Option<String>> {
        self.reach_setup
            .standing()?
            .task_chat(&mut self.reach_setup.access, device, joined)
    }

    pub(super) fn worker_attempt(&mut self, v: &Visitor, id: u64) -> Result<String> {
        let binding = self.binding_for(id)?.context(EXPIRED)?;
        ensure!(!binding.automatic, EXPIRED);
        let chat = self.task_grant(&v.device, v.joined)?;
        let attempts = &mut self.leading.partners.far.attempts;
        let key = (v.device.clone(), id);
        if let Some(old) = attempts.get(&key)
            && old.joined == v.joined
            && old.chat == chat
            && old.binding.matches(&binding)
        {
            return Ok(old.id.clone());
        }
        let attempt = new_id()?;
        attempts.insert(
            key,
            Attempt {
                binding,
                joined: v.joined,
                chat,
                id: attempt.clone(),
            },
        );
        Ok(attempt)
    }

    pub(in crate::server::geni_sessions::partners) fn refresh_workers(&mut self, me: u64) -> bool {
        let ticket = self.leading.partners.far.directory.remove(&me);
        let answer = match ticket {
            Some(ticket) => self.far_answer(me, &ticket),
            None => self.directory_for(me, Duration::from_secs(2)),
        };
        if let Ok(Answer::Wait { ticket }) = answer {
            self.leading.partners.far.directory.insert(me, ticket);
            return true;
        }
        false
    }

    // Use a JSON-safe roster number tied to this exact paired launch.
    // The model addresses the worker by its ordinary session address.
    pub(in crate::server::geni_sessions::partners) fn remote_workers(
        &mut self,
        me: u64,
    ) -> Result<Vec<(Candidate, Key, String)>> {
        let mut out = vec![];

        for computer in self.computers() {
            let device = &computer.id;
            let Some((_, rows)) = self.leading.partners.far.seen.get(&(me, device.clone())) else {
                continue;
            };
            let origin = self.reach_setup.mail_origin()?;
            for row in rows {
                let Some(attempt) = row.attempt.as_ref().filter(|v| message_id(v)) else {
                    continue;
                };
                if !row.mailbox.accepts() || !row.mailbox_only || !row.can_reply {
                    continue;
                }
                let remote = key(device, row.party.key.session);
                let address = name(&remote);
                let digest = Sha256::digest(serde_json::to_vec(&(
                    &origin,
                    device,
                    computer.joined,
                    &remote,
                    attempt,
                ))?);
                let session = (1u64 << 52)
                    | u64::from_le_bytes(digest[..8].try_into().unwrap()) & ((1u64 << 52) - 1);
                ensure!(
                    !out.iter()
                        .any(|(c, _, _): &(Candidate, Key, String)| c.session == session
                            || c.address.as_ref() == Some(&address)),
                    WRONG
                );
                out.push((
                    Candidate {
                        session,
                        address: Some(address),
                        title: row.party.place(),
                        provider: row.party.provider,
                        account: None,
                        running: true,
                        tools: true,
                        enabled: false,
                        attached: false,
                    },
                    remote,
                    attempt.clone(),
                ));
            }
        }
        Ok(out)
    }

    fn live_member(&mut self, scope: &Scope, device: &str) -> Result<togle_session::teams::Member> {
        let t = self.roster(&scope.team)?;
        let worker = t
            .members
            .iter()
            .find(|m| m.address.as_ref() == Some(&name(&key(device, scope.worker))))
            .context(WRONG)?;
        ensure!(
            t.revision == scope.revision
                && t.leader()
                    .is_some_and(|m| m.session == scope.lead && m.level == scope.lead_level)
                && t.downward(scope.lead, worker.session)
                && worker.level == scope.worker_level
                && self
                    .leading
                    .partners
                    .book
                    .goals()?
                    .iter()
                    .any(|g| g.id == scope.goal
                        && g.revision == t.revision
                        && g.team == t.id
                        && (g.stage == togle_session::teams::Stage::Confirmed
                            // A direct task closes on completion. Its saved receipt
                            // must remain readable, without opening a new assignment.
                            || (g.channel == togle_session::teams::Channel::Direct
                                && g.stage == togle_session::teams::Stage::Finished
                                && g.activity.iter().any(|a| a.message == scope.work && a.result.is_some() && !a.revoked)))),
            EXPIRED
        );
        Ok(worker.clone())
    }

    pub(in crate::server::geni_sessions::partners) fn assign_paired(
        &mut self,
        me: u64,
        remote: Key,
        goal: &str,
        own: &str,
        text: &str,
    ) -> Result<Answer> {
        let device = remote.host.clone().context(WRONG)?;
        let work = format!(
            "m-{}",
            &format!("{:x}", Sha256::digest(serde_json::to_vec(&(me, own))?))[..16]
        );
        if let Some(existing) = self.leading.partners.book.edge_row(&work)? {
            ensure!(
                existing.leader
                    && existing.scope.lead == me
                    && existing.device == device
                    && existing.scope.worker == remote.session
                    && existing.scope.goal == goal
                    && existing.assignment.as_deref() == Some(text),
                WRONG
            );
            return self.paired_task(me, work, Phase::Offer, None);
        }
        let (c, _, attempt) = self
            .remote_workers(me)?
            .into_iter()
            .find(|(_, k, _)| *k == remote)
            .context(UNVERIFIED)?;
        let g = self
            .leading
            .partners
            .book
            .goals()?
            .iter()
            .find(|g| g.id == goal)
            .cloned()
            .context(WRONG)?;
        let t = self.roster(&g.team)?;
        let worker = t
            .member(c.session)
            .filter(|m| m.address == c.address)
            .context(WRONG)?;
        let scope = Scope {
            lead: me,
            worker: remote.session,
            team: g.team,
            goal: g.id,
            revision: g.revision,
            work: work.clone(),
            attempt,
            lead_level: t.leader().context(WRONG)?.level,
            worker_level: worker.level,
        };
        let member = self.live_member(&scope, &device)?;
        let joined = self
            .leading
            .partners
            .book
            .joined(&device)?
            .context(UNVERIFIED)?;
        ensure!(
            self.member_now(&remote)? && !self.leading.partners.book.off()?,
            UNVERIFIED
        );
        let row = Edge {
            leader: true,
            scope,
            origin: self.reach_setup.mail_origin()?,
            joined,
            device,
            stage: Stage::Pending,
            assignment: Some(text.into()),
            member: Some(member),
            signalled: false,
            result: None,
        };
        self.install_edge(row)?;
        self.paired_task(me, work, Phase::Offer, None)
    }
    fn install_edge(&mut self, row: Edge) -> Result<()> {
        let binding = self.binding_for(row.local())?.context(EXPIRED)?;
        ensure!(row.leader || !binding.automatic, EXPIRED);
        let live = Live {
            device: row.device.clone(),
            binding,
            chat: self.task_grant(&row.device, row.joined)?,
            until: Instant::now() + Duration::from_secs(3600),
        };
        let work = row.scope.work.clone();
        self.leading.partners.book.put_edge(None, row)?;
        self.leading.partners.far.edges.insert(work, live);
        Ok(())
    }
    pub(in crate::server::geni_sessions::partners) fn paired_task_ids(
        &mut self,
        me: u64,
    ) -> Result<Vec<String>> {
        let mut ids = vec![];
        for row in self.leading.partners.book.edge_rows()? {
            if !row.leader
                && row.local() == me
                && row.stage == Stage::Pending
                && self.fresh_edge(&row).is_ok()
            {
                ids.push(row.scope.work);
            }
        }
        Ok(ids)
    }
    // No task text or result is queued on another machine. A worker
    // must request the assignment, and the lead reads its own goal.
    pub(in crate::server::geni_sessions::partners) fn paired_notices(
        &mut self,
    ) -> Result<Vec<(u64, String, Option<String>)>> {
        let mut notices = vec![];
        for row in self.leading.partners.book.edge_rows()? {
            if !row.signalled
                && matches!(
                    (row.leader, row.stage),
                    (true, Stage::Completed) | (false, Stage::Pending)
                )
                && self
                    .leading
                    .partners
                    .far
                    .edges
                    .contains_key(&row.scope.work)
                && self.fresh_edge(&row).is_ok()
            {
                notices.push((
                    row.local(),
                    row.scope.work,
                    row.leader.then_some(row.scope.goal),
                ));
            }
        }
        Ok(notices)
    }
    pub(in crate::server::geni_sessions::partners) fn paired_results(
        &mut self,
        me: u64,
    ) -> Result<Vec<String>> {
        let mut ids = vec![];
        let mut goals = std::collections::BTreeSet::new();
        for (session, work, goal) in self.paired_notices()? {
            if session == me
                && let Some(goal) = goal
            {
                goals.insert(goal);
                ids.push(work);
            }
        }
        self.leading.partners.book.mark_edges(&ids, true)?;
        // Results remain queryable via goal_status even after an ambiguous check.
        for row in self.leading.partners.book.edge_rows()? {
            if row.leader
                && row.local() == me
                && row.stage == Stage::Completed
                && self.fresh_edge(&row).is_ok()
            {
                goals.insert(row.scope.goal);
            }
        }
        Ok(goals.into_iter().collect())
    }
    fn fresh_edge(&mut self, row: &Edge) -> Result<()> {
        let session = row.local();
        let live = self
            .leading
            .partners
            .far
            .edges
            .get(&row.scope.work)
            .context(EXPIRED)?;
        ensure!(
            live.device == row.device && live.until > Instant::now() && row.stage != Stage::Revoked,
            EXPIRED
        );
        let binding = live.binding.clone();
        let chat = live.chat.clone();
        ensure!(chat == self.task_grant(&row.device, row.joined)?, EXPIRED);
        if row.leader {
            ensure!(
                row.member.as_ref() == Some(&self.live_member(&row.scope, &row.device)?),
                EXPIRED
            );
        } else {
            let (local, _) = self.record(session).context(EXPIRED)?;
            ensure!(
                self.reach_setup
                    .standing()?
                    .agent_folder(&row.device, Some(row.joined))
                    .is_some_and(|folder| in_scope(&local, &folder)),
                EXPIRED
            );
        }
        let record = self
            .leading
            .partners
            .book
            .edge_row(&row.scope.work)?
            .context(EXPIRED)?;
        ensure!(
            record == *row
                && !self.leading.partners.book.off()?
                && !crate::server::active_sessions(&self.jobs).contains(&session)
                && self
                    .binding_for(session)?
                    .is_some_and(|now| binding.matches(&now)),
            EXPIRED
        );
        let peer = key(
            &row.device,
            if row.leader {
                row.scope.worker
            } else {
                row.scope.lead
            },
        );
        ensure!(
            self.leading.partners.book.joined(&row.device)? == Some(row.joined)
                && self.reach_setup.mail_origin()? == row.origin
                && self.member_now(&peer)?,
            EXPIRED
        );
        ensure!(row.scope.lead_level < row.scope.worker_level, WRONG);
        Ok(())
    }

    pub(in crate::server::geni_sessions::partners) fn revoke_edge(
        &mut self,
        work: &str,
    ) -> Result<Report> {
        let old = self.leading.partners.book.edge_row(work)?.context(WRONG)?;
        ensure!(old.stage != Stage::Completed, EXPIRED);
        let mut row = old.clone();
        if old.stage != Stage::Revoked {
            row.stage = Stage::Revoked;
            self.leading
                .partners
                .book
                .put_edge(Some(&old), row.clone())?;
        }
        self.leading.partners.far.edges.remove(work);
        Ok(row.report(false))
    }

    pub(in crate::server::geni_sessions::partners) fn paired_task(
        &mut self,
        me: u64,
        work: String,
        phase: Phase,
        text: Option<String>,
    ) -> Result<Answer> {
        let row = self.leading.partners.book.edge_row(&work)?.context(WRONG)?;
        ensure!(row.local() == me, WRONG);
        ensure!(matches!(phase, Phase::Complete) == text.is_some(), WRONG);
        if let Some(s) = &text {
            check(s).map_err(anyhow::Error::msg)?;
        }
        if row.leader && phase == Phase::Revoke {
            return Ok(Answer::PairedTask(self.revoke_edge(&work)?));
        }
        self.fresh_edge(&row)?;
        if row.leader {
            if phase == Phase::Status {
                let mut report = row.report(false);
                report.text = row.result;
                return Ok(Answer::PairedTask(report));
            }
            ensure!(phase == Phase::Offer, WRONG);
            if row.stage != Stage::Pending {
                return Ok(Answer::PairedTask(row.report(false)));
            }
        } else {
            ensure!(!matches!(phase, Phase::Revoke | Phase::Offer), WRONG);
        }
        let probe = Probe {
            nonce: new_id()?,
            scope: row.scope.clone(),
            phase,
            result: if phase == Phase::Complete { text } else { None },
        };
        let computers = self.computers();
        let computer = computers
            .iter()
            .find(|c| c.id == row.device && c.joined == row.joined)
            .context(UNVERIFIED)?;
        let ask = Ask::TaskV1 {
            probe: probe.clone(),
        };
        let read = self.ask_far(computer, ask).context(UNVERIFIED)?;
        self.keep_waiting(
            me,
            What::Task {
                device: row.device,
                probe,
                read,
            },
        )
    }

    // The caller device comes exclusively from the existing authenticated
    // Partners route. Matching numeric session IDs do not establish identity.
    pub(super) fn probe_edge(&mut self, visitor: &Visitor, probe: Probe) -> Result<FarSays> {
        ensure!(togle_session::collab::message_id(&probe.nonce), WRONG);
        let scope = &probe.scope;
        if probe.phase == Phase::Offer {
            ensure!(
                probe.result.is_none()
                    && scope.lead_level < scope.worker_level
                    && scope.worker_level <= 99
                    && scope.revision > 0
                    && own_id(&scope.team)
                    && own_id(&scope.goal)
                    && message_id(&scope.work)
                    && self.shows(visitor, scope.worker)
                    && !self.leading.partners.book.off()?
                    && self.worker_attempt(visitor, scope.worker)? == scope.attempt,
                WRONG
            );
            if self.leading.partners.book.edge_row(&scope.work)?.is_none() {
                let row = Edge {
                    leader: false,
                    scope: scope.clone(),
                    origin: self.reach_setup.mail_origin()?,
                    joined: visitor.joined,
                    device: visitor.device.clone(),
                    stage: Stage::Pending,
                    assignment: None,
                    member: None,
                    result: None,
                    signalled: false,
                };
                self.install_edge(row)?;
            }
        }
        let old = self
            .leading
            .partners
            .book
            .edge_row(&probe.scope.work)?
            .context(WRONG)?;
        ensure!(
            old.scope == probe.scope
                && old.device == visitor.device
                && old.joined == visitor.joined
                && old.leader != (probe.phase == Phase::Offer),
            WRONG
        );
        self.fresh_edge(&old)?;
        ensure!(
            (probe.phase == Phase::Complete) == probe.result.is_some(),
            WRONG
        );
        let mut row = old.clone();
        let mut body = false;
        match probe.phase {
            Phase::Offer => ensure!(old.stage == Stage::Pending, WRONG),
            Phase::Pickup => {
                ensure!(old.stage != Stage::Pending, UNVERIFIED);
                if old.stage == Stage::Offered {
                    row.stage = Stage::Picked;
                    body = true;
                }
            }
            Phase::Recover => {
                ensure!(old.stage == Stage::Picked, WRONG);
                body = true;
            }
            Phase::Confirm => {
                ensure!(matches!(old.stage, Stage::Picked | Stage::Confirmed), WRONG);
                row.stage = Stage::Confirmed;
            }
            Phase::Complete => {
                let result = probe.result.context(WRONG)?;
                check(&result).map_err(anyhow::Error::msg)?;
                if old.stage == Stage::Completed {
                    ensure!(old.result.as_ref() == Some(&result), WRONG)
                } else {
                    ensure!(old.stage == Stage::Confirmed, WRONG);
                    row.result = Some(result);
                    row.stage = Stage::Completed;
                }
            }
            Phase::Status => (),
            Phase::Revoke => bail!(WRONG),
        }
        if old != row {
            self.leading
                .partners
                .book
                .put_edge(Some(&old), row.clone())?;
        }
        Ok(FarSays::TaskV1 {
            nonce: probe.nonce,
            report: row.report(body),
        })
    }

    pub(super) fn probe_answer(&mut self, me: u64, probe: Probe, answer: Heard) -> Result<Answer> {
        let work = &probe.scope.work;
        let row = self
            .leading
            .partners
            .book
            .edge_row(work)?
            .context(EXPIRED)?;
        ensure!(row.local() == me && row.scope == probe.scope, WRONG);
        self.fresh_edge(&row)?;
        let (nonce, report) = match answer {
            Heard::Says(FarSays::TaskV1 { nonce, report }) => (nonce, report),
            Heard::Says(FarSays::Refused { text }) if [WRONG, EXPIRED].contains(&text.as_str()) => {
                if text == EXPIRED && !row.leader {
                    self.revoke_edge(work)?;
                }
                bail!("{text}")
            }
            _ => bail!(UNVERIFIED),
        };
        ensure!(
            nonce == probe.nonce && report.work == *work && report.valid(),
            UNVERIFIED
        );
        if row.leader {
            ensure!(
                probe.phase == Phase::Offer
                    && report.stage == Stage::Pending
                    && report.text.is_none(),
                UNVERIFIED
            );
            let mut accepted = row.clone();
            if row.stage == Stage::Pending {
                accepted.stage = Stage::Offered;
                self.leading
                    .partners
                    .book
                    .put_edge(Some(&row), accepted.clone())?;
            }
            return Ok(Answer::PairedTask(accepted.report(false)));
        }
        ensure!(
            report.text.is_none()
                || matches!(probe.phase, Phase::Pickup | Phase::Recover)
                    && report.stage == Stage::Picked,
            UNVERIFIED
        );
        ensure!(report.member.is_some() == report.text.is_some(), UNVERIFIED);
        if matches!(
            report.stage,
            Stage::Completed | Stage::Confirmed | Stage::Picked
        ) && row.stage == Stage::Pending
        {
            // A receipt is sufficient to suppress future notifications. The
            // actual result stays exclusively on the leader, even after loss.
            let mut next = row.clone();
            next.stage = Stage::Picked;
            self.leading.partners.book.put_edge(Some(&row), next)?;
        }
        Ok(Answer::PairedTask(report))
    }
}
