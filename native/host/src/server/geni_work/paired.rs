//! Requests of paired devices. A computer asks about the agents here, changes
//! one after a review there, or starts one. A phone uses the same pages and
//! reviews as a window, within what its owner allowed.
use super::{Host, Request, Response, Viewer, agents, question::Row, review::check_message, told};
use crate::{
    geni::{
        account::digest,
        goals::{
            Sessions,
            act::Act,
            peer::{self, Access, Fresh, Query, Report},
        },
    },
    reach_setup::{Peer, shared_schedule, shared_schedules},
    server::{geni_sessions::PartnerVisitor, schedule_offer::repeated},
    workspace::PhoneJob,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use togle_session::{
    AgentProfile, DeviceGeniRequest, DeviceGeniResult, PairedReply, Schedule, WorkspaceView,
    geni_work::Detail,
    goals::{CHANGED, GoalTarget, SessionUpdate},
};

const YOLO: &str = "Change YOLO on the computer that runs the agent.";
const WORKERS: usize = 32;

impl Host {
    /// A question of a paired computer about the agents here. Its report has
    /// the versions that only this computer can read back.
    pub(in crate::server) fn goal_request(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<Report> {
        let fresh = Fresh::read(note, peer.now)?;
        if !fresh.request.query.work() {
            let resting = if matches!(fresh.request.query, Query::Updates { .. }) {
                self.resting_sessions(Some(folder))
            } else {
                Vec::new()
            };
            let sessions = Sessions {
                journals: &self.cli,
                groups: self.groups.read()?,
                active_jobs: crate::server::active_sessions(&self.jobs),
            };
            let delivers = matches!(fresh.request.query, Query::Deliver { .. });
            if delivers && self.control.read_only().is_some() {
                return Ok(Report::Denied);
            }
            let mut report =
                sessions.share_goals(&mut self.reach_setup, folder, peer, fresh, resting)?;
            if let Report::Updates { rows, .. } = &mut report {
                self.mark_rows(rows)?;
            }
            return Ok(report);
        }
        if matches!(fresh.request.query, Query::Partners { .. }) {
            return self.partner_request_from_device(Some(folder), peer, fresh);
        }
        let access = Access::current(&mut self.reach_setup, peer, folder, &fresh.request)?;
        let may_start =
            peer::can_start(&mut self.reach_setup, peer, folder, &fresh.request).unwrap_or(false);
        let from_phone = fresh.request.phone.is_some();
        // Agents that a person here lets only read get nothing from another
        // computer either.
        if let Query::Act { .. } | Query::Start { .. } = &fresh.request.query
            && let Some(why) = self.control.read_only()
        {
            return Ok(refused(why));
        }
        let Fresh { id, at, request } = fresh;
        match request.query {
            Query::Team { request: team } => {
                if team.writes() {
                    self.once(peer, id, at)?;
                }
                let phone = request.phone.as_ref();
                let response = self.goal_team(folder, peer, phone, access.terminal, *team);
                Ok(Report::Team {
                    response: Box::new(response),
                })
            }
            Query::Read { target, before } => {
                let mut detail =
                    self.shared_detail(folder, &target, access.terminal, before.as_deref())?;
                detail.session.review = None;
                detail.session.target.version = access.version(&detail.session.target.version)?;
                ensure!(detail.session.target == target, CHANGED);
                Ok(Report::Session {
                    terminal: access.terminal,
                    detail: Box::new(detail),
                })
            }
            Query::Act {
                target,
                turn,
                name,
                act,
            } => {
                ensure!(
                    access.terminal && togle_session::assistant::valid(&name),
                    CHANGED
                );
                if matches!(act, Act::Yolo { .. }) {
                    return Ok(refused(YOLO));
                }
                // Only an agent that runs here takes a message.
                ensure!(self.cli.contains_key(&target.session), CHANGED);
                let detail = self.shared_detail(folder, &target, true, None)?;
                ensure!(
                    access.version(&detail.session.target.version)? == target.version,
                    CHANGED
                );
                if act.needs_turn() && detail.marks.turn != turn {
                    return Ok(refused("The session changed since this review opened."));
                }
                if matches!(act, Act::Send { .. }) && !detail.marks.takes {
                    return Ok(refused("This session cannot take a message now."));
                }
                if let Some(text) = act.text()
                    && let Err(error) = check_message(text)
                {
                    return Ok(refused(&error.to_string()));
                }
                self.once(peer, id, at)?;
                let origin = PairedReply {
                    device: peer.pass.keys.device.clone(),
                    membership: peer.pass.membership(),
                    request: id.into(),
                };
                let mut devices = vec![peer.sender()];
                devices.extend(request.phone.as_ref().map(peer::Viewer::sender));
                Ok(
                    match self.carry_out(target.session, &act, &name, Some(origin), devices) {
                        Ok(()) => Report::Acted { target },
                        Err(error) => refused(&error.to_string()),
                    },
                )
            }
            Query::Workers => {
                ensure!(may_start, CHANGED);
                self.shared_workers(folder, peer, request.phone.as_ref())
            }
            Query::Start { worker, text } => {
                ensure!(may_start, CHANGED);
                if let Err(error) = check_message(&text) {
                    return Ok(refused(&error.to_string()));
                }
                let folder = agents::project(folder).context(CHANGED)?;
                self.once(peer, id, at)?;
                Ok(match self.start_worker(&folder, &worker, text) {
                    Ok(target) => Report::Started {
                        target: target
                            .map(|target| -> Result<GoalTarget> {
                                Ok(GoalTarget {
                                    version: access.version(&target.version)?,
                                    ..target
                                })
                            })
                            .transpose()?,
                    },
                    Err(error) => refused(&error.to_string()),
                })
            }
            Query::Plan { worker, plan } => {
                // The phone's own schedule form asks its own permission.
                ensure!(may_start && !from_phone, CHANGED);
                self.save_shared_plan(folder, peer, (id, at), &worker, *plan)
            }
            _ => anyhow::bail!(CHANGED),
        }
    }

    /// Tells what only this computer knows about its agents: which of them lead
    /// others, and that none takes a message while they only read.
    fn mark_rows(&mut self, rows: &mut [SessionUpdate]) -> Result<()> {
        let leads = self.leading.leads()?;
        let read_only = self.control.read_only().is_some();
        for row in rows {
            if leads.contains(&row.session.target.session) {
                row.marks.get_or_insert_default().leads = true;
            }
            if read_only {
                row.session.can_send = false;
                if let Some(marks) = &mut row.marks {
                    marks.takes = false;
                }
            }
        }
        Ok(())
    }

    /// Ordinary messages have a dedicated route that carries neither PTY
    /// access nor the ability to read chat history. Only a computer in this
    /// enrollment can originate them. The caller is never named by the body.
    pub(in crate::server) fn partner_request_from_device(
        &mut self,
        folder: Option<&crate::reach_setup::SharedFolder>,
        peer: &Peer<'_>,
        fresh: Fresh<'_>,
    ) -> Result<Report> {
        use togle_session::collab::Far;
        let Fresh { id, at, request } = fresh;
        ensure!(
            (peer.pass.role == togle_native_reach::DeviceKind::Computer
                || (peer.pass.role == togle_native_reach::DeviceKind::Server
                    && request.agent_mail()))
                && request.phone.is_none()
                && peer::token(&request.binding),
            CHANGED
        );
        let Query::Partners { ask } = &request.query else {
            anyhow::bail!(CHANGED)
        };
        let scoped = folder
            .and_then(|folder| Access::current(&mut self.reach_setup, peer, folder, &request).ok());
        if matches!(**ask, Far::Progress { .. } | Far::Allow { .. }) {
            ensure!(scoped.is_some(), CHANGED);
        }
        if ask.writes() {
            self.once(peer, id, at)?;
        }
        let visitor = PartnerVisitor {
            device: peer.pass.keys.device.clone(),
            joined: peer.pass.membership(),
            name: peer.pass.name.clone(),
            folder: scoped.as_ref().and(folder.cloned()),
            terminal: scoped.is_some_and(|a| a.terminal),
        };
        Ok(Report::Partners {
            says: Box::new(self.serve_partner(&visitor, (**ask).clone())),
        })
    }

    /// A change is accepted once, however often its request arrives.
    fn once(&mut self, peer: &Peer<'_>, id: &str, at: u64) -> Result<()> {
        let access = &mut self.reach_setup.access;
        ensure!(access.reserve_reply(peer.pass, id, at, peer.now)?, CHANGED);
        Ok(())
    }

    /// A session of the shared project, whether an agent runs it now or not.
    fn shared_detail(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        target: &GoalTarget,
        terminal: bool,
        before: Option<&str>,
    ) -> Result<Detail> {
        ensure!(target.host.is_none(), CHANGED);
        let id = target.session;
        if let Some(journal) = self.cli.get(&id) {
            let sessions = Sessions {
                journals: &self.cli,
                groups: self.groups.read()?,
                active_jobs: crate::server::active_sessions(&self.jobs),
            };
            ensure!(sessions.shared(journal, folder), CHANGED);
            return sessions.detail(id, terminal, before);
        }
        let same = |update: &SessionUpdate| update.session.target.session == id;
        let update = self
            .resting_sessions(Some(folder))
            .into_iter()
            .find(same)
            .context(CHANGED)?;
        self.read_resting(&Row::new(update, crate::computer::label()), before)
    }

    fn shared_workers(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        phone: Option<&peer::Viewer>,
    ) -> Result<Report> {
        let usage = match phone {
            Some(phone) => match peer.book.trusted(&phone.device, peer.now) {
                Some(pass) => self.reach_setup.access.project(
                    peer.book,
                    pass,
                    folder,
                    WorkspaceView::AgentUsage,
                )?,
                None => false,
            },
            None => true,
        };
        let jobs =
            self.reach_setup
                .access
                .project(peer.book, peer.pass, folder, WorkspaceView::Tasks)?;
        let place = agents::project(folder).context(CHANGED)?;
        let choices = self.check_workers(&place, None)?.choices;
        let mut workers: Vec<_> = choices
            .into_iter()
            .filter(|choice| {
                !choice.busy
                    && AgentProfile::valid_shared_name(&choice.profile.name)
                    && choice.worker.name.len() <= 246
            })
            .map(|choice| {
                let mut worker = choice.worker;
                worker.remaining = worker.remaining.filter(|_| usage);
                worker
            })
            .take(WORKERS)
            .collect();
        crate::server::checks::label_workers(&mut workers);
        let scheduled = self.workspace.scheduled_jobs((peer.now / 1000) as i64);
        let shared = match jobs {
            true => shared_schedules(&scheduled.jobs, folder),
            false => Vec::new(),
        };
        Ok(Report::Workers {
            folder: agents::name_of(&place),
            workers,
            jobs: shared.into_iter().map(peer::Job::new).collect(),
        })
    }

    /// A job for one of the agents here. This computer keeps it and runs it
    /// while the one that asked is off.
    fn save_shared_plan(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        request: (&str, u64),
        worker: &str,
        plan: peer::Plan,
    ) -> Result<Report> {
        let Some(offer) = self.schedule_offer(folder, peer)? else {
            return Ok(refused(
                "This computer does not allow new schedules. Turn on Schedule new tasks for this device under Settings → Devices & access.",
            ));
        };
        let Some(profile) = offer.profiles.get(worker) else {
            return Ok(refused("This agent changed. Review the schedule again."));
        };
        let device = &peer.pass.keys.device;
        let owner = PhoneJob {
            device: device.clone(),
            profile: profile.clone(),
            binding: digest((device, &offer.setup.grant, worker))?,
        };
        let schedule = Schedule {
            title: plan.title,
            instructions: plan.text,
            profile: profile.clone(),
            folder: folder.to_path_buf(),
            first_day: plan.first_day,
            time: plan.time,
            timezone: plan.timezone,
            repeat: plan.repeat,
            service: None,
            meeting: None,
        };
        let now = (peer.now / 1000) as i64;
        let report = self.workspace.scheduled_jobs(now);
        let mut existing = report
            .jobs
            .iter()
            .filter(|job| shared_schedule(job, folder));
        if existing.any(|job| repeated(job, &schedule)) {
            return Ok(refused("This job is already scheduled there."));
        }
        let (id, at) = request;
        self.once(peer, id, at)?;
        Ok(match self.workspace.save_phone_job(owner, schedule, now) {
            Ok(_) => Report::Planned,
            Err(error) => refused(&error.to_string()),
        })
    }

    /// Pages, reviews and the progress of an answer for a phone.
    pub(in crate::server) fn device_work(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        note: &Value,
    ) -> Result<DeviceGeniResult> {
        let device = &peer.pass.keys.device;
        let Some(grant) = self.reach_setup.geni_epoch(folder, peer)? else {
            self.geni_work.forget(device);
            return Ok(DeviceGeniResult::Denied);
        };
        let DeviceGeniRequest::Work { scope, request } =
            serde_json::from_value(note["request"].clone()).context("Invalid Ask Geni request")?
        else {
            anyhow::bail!("Invalid Ask Geni request");
        };
        let connection = self.geni.connection()?.context;
        if scope.grant != grant || connection.as_ref() != Some(&scope.connection) {
            return Ok(DeviceGeniResult::Denied);
        }
        let at = note["at"].as_u64().context("Missing request time")?;
        ensure!(
            peer.now.saturating_sub(at) <= 35_000 && at <= peer.now.saturating_add(10_000),
            "The Ask Geni request expired"
        );
        if let Request::Watch { ticket } = &request {
            let progress = self
                .paired_geni
                .progress(&scope, peer, ticket)
                .context("This question is no longer open.")?;
            return Ok(DeviceGeniResult::Work {
                data: Response::Progress { progress },
            });
        }
        if request.writes() {
            let id = note["n"].as_str().context("Missing request ID")?;
            self.once(peer, id, at)
                .map_err(|_| told("This request was already received."))?;
        }
        let viewer = Viewer::Phone {
            device: device.clone(),
            grant,
            folder: folder.to_owned(),
        };
        let data = self.work_request(viewer, &scope.connection, folder, request)?;
        Ok(DeviceGeniResult::Work { data })
    }

    /// A question of a phone that may read agent work here.
    pub(in crate::server) fn device_work_job(
        &mut self,
        folder: &crate::reach_setup::SharedFolder,
        peer: &Peer<'_>,
        words: &str,
    ) -> Result<Option<crate::geni::work::Job>> {
        let connection = self.geni.connection()?.context;
        let (Some(grant), Some(context)) = (self.reach_setup.geni_epoch(folder, peer)?, connection)
        else {
            return Ok(None);
        };
        let viewer = Viewer::Phone {
            device: peer.pass.keys.device.clone(),
            grant,
            folder: folder.to_owned(),
        };
        self.work_job(viewer, &context, folder, words).map(Some)
    }
}

fn refused(text: &str) -> Report {
    Report::Refused {
        text: crate::credentials::redacted(text, 240),
    }
}

/// The conversation that a paired device wants to read, so its record can
/// load before the host is locked.
pub(in crate::server) fn wanted(note: &Value) -> Option<u64> {
    let query = match note["kind"].as_str()? {
        "native-goal-sources" if note["request"]["query"]["op"] == "read" => {
            &note["request"]["query"]["target"]
        }
        "native-geni" if note["request"]["request"]["op"] == "session" => {
            &note["request"]["request"]["target"]
        }
        _ => return None,
    };
    query["host"].is_null().then(|| query["session"].as_u64())?
}
