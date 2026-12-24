//! Coordinate the single in-flight device request and its foreground session.
use super::connection::{connect_device_by, execute, reconnect_device, remote_operation};
use super::{
    Connection, Operation, Phone, Project, ProjectPage, ResumeView, Update, Vault,
    chat::is_offline, device_channel, geni, inbox, onboarding,
};
use anyhow::anyhow;
use eframe::egui;
use std::{
    sync::mpsc::{TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::{
    DeviceTasks, DeviceUpdateRequired, GaveWay, Patience, PictureSubmission, Way,
};
use togle_native_terminal::{
    agent_setup::{AgentSetup, DeviceAgentResult},
    ui::roster::UpdateHelp,
};
use togle_session::DeviceMeetingResult;

/// A device answers a look at its list in less time than this.
const SLOW: Duration = Duration::from_millis(1_500);

/// A device joined or left the group, or its rights changed. This phone has
/// the new list already.
const REGROUPED: &str = "The group membership changed. Refresh your devices.";

impl Phone {
    /// Someone waits for the one connection of this phone. A look at the list
    /// of another device gives way once that device is slow.
    pub(super) fn needs_connection(&self, device: &str) {
        if let Some((since, way)) = &self.look
            && since.elapsed() >= SLOW
            && self.asked.as_deref() != Some(device)
        {
            way.give();
        }
    }

    pub(super) fn run(&mut self, operation: Operation) {
        if self.pending.is_some() {
            return;
        }
        let asked = operation.target().map(str::to_owned);
        let looks = matches!(&operation, Operation::Sessions(_) | Operation::TaskFeed(..));
        let look = looks.then(|| (Instant::now(), Way::default()));
        let way = look
            .as_ref()
            .map(|(_, way)| way.clone())
            .unwrap_or_default();
        let window = asked.as_deref().map(|host| {
            let focus = match &operation {
                Operation::Resume(
                    _,
                    ResumeView::Chat(task) | ResumeView::Terminal { task, .. },
                ) => Some(task.as_str()),
                _ => self
                    .contact
                    .of()
                    .filter(|(device, _)| *device == host)
                    .map(|(_, task)| task),
            };
            self.agents.window(host, focus)
        });
        let service_request = match &operation {
            Operation::Project(host, _)
            | Operation::Inbox(host, _)
            | Operation::PrepareMeeting(host, _) => Some(host.clone()),
            _ => None,
        };
        let first_use = match &operation {
            Operation::Status => Some(onboarding::Request::Restore),
            Operation::Code(_) => Some(onboarding::Request::EmailCode),
            Operation::SignIn(..) => Some(onboarding::Request::VerifyCode),
            Operation::Pair(..) => Some(onboarding::Request::Pair),
            _ => None,
        };
        let chat_request = match &operation {
            Operation::Chat(host, task)
            | Operation::EarlierChat(host, task, _)
            | Operation::Act(host, task, ..)
            | Operation::Resume(
                host,
                ResumeView::Chat(task)
                | ResumeView::Terminal {
                    task,
                    return_to_chat: true,
                    ..
                },
            ) => Some((host.clone(), task.clone())),
            Operation::Picture(request) => Some((request.host.clone(), request.task.clone())),
            Operation::SendPicture(request) => {
                let attempt = &request.attempt;
                Some((attempt.host.clone(), attempt.task.clone()))
            }
            _ => None,
        };
        let view_request = match &operation {
            Operation::Project(_, page) => Some(ResumeView::Project(*page)),
            Operation::Inbox(..) => Some(ResumeView::Project(ProjectPage::Inbox)),
            Operation::TaskFeed(..) | Operation::TaskChange(..) => {
                Some(ResumeView::Project(ProjectPage::Tasks))
            }
            Operation::PrepareMeeting(..) => Some(ResumeView::Project(ProjectPage::Meetings)),
            Operation::Resume(_, view) => Some(view.clone()),
            _ => {
                let chat = chat_request.as_ref();
                chat.map(|(_, task)| ResumeView::Chat(task.clone()))
            }
        };
        let pairing = match &operation {
            Operation::Pair(request) => Some(request.attempt.clone()),
            _ => None,
        };
        let checking_agent_setup = matches!(&operation, Operation::Agent(..));
        let signing_out = matches!(&operation, Operation::SignOut);
        let (tx, rx) = sync_channel(1);
        let resumes = matches!(&operation, Operation::Resume(..));
        let related = self.terminal.as_ref().filter(|_| !resumes);
        let related = related.filter(|terminal| {
            let chat = chat_request.as_ref();
            chat.is_some_and(|(host, task)| terminal.matches(host, task))
        });
        let operation = if let Some(terminal) = related {
            match terminal.query(operation, tx.clone()) {
                None => {
                    self.pending = Some(rx);
                    self.asked = asked;
                    self.pairing = pairing;
                    self.view_request = view_request;
                    self.chat_request = chat_request;
                    self.error = None;
                    return;
                }
                Some(operation) => operation,
            }
        } else {
            operation
        };
        let resume_terminal = matches!(
            &operation,
            Operation::Resume(_, ResumeView::Terminal { .. })
        )
        .then(crate::foreground::generation);
        // A page stays that waits for what its device answers.
        if !self.awaits_terminal() {
            self.put_terminal_away();
        }
        let leaving = std::mem::take(&mut self.leaving);
        let mut connection = self.connection.take();
        let target = operation.target().map(str::to_owned);
        let turns = matches!(
            operation,
            Operation::TaskFeed(..)
                | Operation::Project(..)
                | Operation::ServiceSetup(..)
                | Operation::Geni(..)
                | Operation::GeniDiscover(..)
                | Operation::GeniPage(..)
                | Operation::Sessions(..)
                | Operation::Chat(..)
                | Operation::Act(..)
                | Operation::Invite(..)
        );
        let root = self.store.clone();
        let list_limit = match &operation {
            Operation::Sessions(host) => self.agents.list_retry_seconds(host),
            Operation::TaskFeed(host, ..) if self.agents.is_silent(host) => Some(6),
            _ => None,
        };
        let worker = std::thread::Builder::new()
            .name("togle-phone-devices".into())
            .spawn(move || {
                for stream in leaving {
                    connection = stream.join().ok().flatten().or(connection);
                }
                // Some requests turn it to their own device.
                let connection = connection
                    .filter(|connection| turns || target.as_ref() == Some(&connection.host));
                let discovery = match &operation {
                    Operation::GeniDiscover(host) => Some(host.clone()),
                    _=>None,
                };
                let result = if let Operation::Invite(owner, invite) = &operation {
                    let deadline = Some(Instant::now() + Duration::from_secs(10));
                    // The sheet shows a problem itself.
                    let added = invite.run(match connection {
                        Some(connection) if connection.host == *owner => Ok(connection.reader),
                        Some(connection) => {
                            connection.reader.select_device_by(owner.clone(), deadline)
                        }
                        None => connect_device_by(root.clone(), owner.clone(), deadline),
                    });
                    if added {
                        execute(root, Operation::Status).map(|update| (update, None))
                    } else {
                        Ok((Update::InviteClosed, None))
                    }
                } else if let Some(host) = operation.target().map(str::to_owned) {
                    (|| {
                        let started = Instant::now();
                        let review = matches!(&operation,Operation::ServiceSetup(query) if query.request.confirm.is_none());
                        // The other pages wait for this request as well.
                        let limit = match &operation {
                            Operation::Project(..) | Operation::GeniDiscover(..) => Some(5),
                            Operation::Chat(..) | Operation::EarlierChat(..) => Some(10),
                            Operation::Sessions(_) | Operation::TaskFeed(..) => list_limit,
                            _ => review.then_some(8),
                        };
                        let deadline = limit.map(|limit| started + Duration::from_secs(limit));
                        let patience = Patience::new(deadline, way.clone());
                        let mut connection = match connection {
                            Some(connection) if connection.host != host => {
                                let reader =
                                    connection.reader.select_device_by(host.clone(), patience)?;
                                Box::new(Connection { reader, host })
                            }
                            Some(mut connection) => {
                                connection.reader.gives_way(way);
                                connection
                            }
                            None => {
                                let reader = if let Some(generation) = resume_terminal {
                                    reconnect_device(root, &host, generation)?
                                } else {
                                    connect_device_by(root, host.clone(), patience)?
                                };
                                Box::new(Connection { reader, host })
                            }
                        };
                        let connected = started.elapsed();
                        if let Some(window) = window {
                            connection.reader.session_window(window);
                        }
                        let answer = remote_operation(&mut connection.reader, operation);
                        connection.reader.gives_way(Way::default());
                        let update = match answer {
                            Err(error) if error.is::<GaveWay>() => {
                                // Whoever comes next turns it to a device.
                                connection.host.clear();
                                Update::GaveWay
                            }
                            answer => answer?,
                        };
                        if super::device_channel() == "dev"
                            && matches!(
                                &update,
                                Update::Sessions(..) | Update::TaskFeed(..) | Update::Chat(..) | Update::ServiceSetup(..)
                            )
                        {
                            log::info!(
                                "Device read completed in {} ms (connect {} ms)",
                                started.elapsed().as_millis(),
                                connected.as_millis()
                            );
                        }
                        Ok((update, Some(connection)))
                    })()
                } else {
                    execute(root, operation).map(|update| (update, None))
                };
                // Discovery checks only availability. A failed peer must not
                // clear another host's conversation or block other choices.
                let result=match (result,discovery) {
                    (Err(_),Some(host))=>Ok((Update::GeniDiscovery(host,togle_session::DeviceGeniResult::Unavailable),None)),
                    (result,_)=>result,
                };
                let _ = tx.send(result);
            });
        if worker.is_ok() {
            self.services.request = service_request;
            self.pending = Some(rx);
            self.asked = asked;
            self.look = look;
            if let Some(request) = first_use {
                self.onboarding.started(request);
            }
            self.checking_agent_setup = checking_agent_setup;
            self.signing_out = signing_out;
            self.view_request = view_request;
            self.chat_request = chat_request;
            self.error = None;
        } else {
            self.error = Some("Could not start the device request".into());
        }
    }

    pub(super) fn run_geni(&mut self, ctx: &egui::Context, command: geni::Command) {
        if self.pending.is_some() {
            return;
        }
        let operation = match command {
            geni::Command::Master(host, link) => {
                if self.geni.notice_host() == Some(host.as_str()) && link.process.is_none() {
                    self.select_tab(ctx, super::navigation::Tab::Agents);
                    if let Some(device) = self.agents.open_master(
                        link.host.unwrap_or(host),
                        link.session,
                        link.terminal,
                    ) {
                        self.refresh_agent_report(device);
                    }
                    ctx.request_repaint();
                }
                return;
            }
            geni::Command::Review(host, id) => {
                if self.geni.live_host() == Some(host.as_str()) {
                    self.select_tab(ctx, super::navigation::Tab::Agents);
                    self.agents.review(host, id);
                    ctx.request_repaint();
                }
                return;
            }
            geni::Command::Discover(host) => Operation::GeniDiscover(host),
            geni::Command::Navigate(host, page) => Operation::GeniPage(host, page),
            geni::Command::Setup(query) => Operation::ServiceSetup(query),
            geni::Command::Request(host, request) => Operation::Geni(host, request),
        };
        let background = matches!(&operation, Operation::GeniDiscover(..))
            || matches!(&operation, Operation::ServiceSetup(query) if query.request.confirm.is_none())
            || matches!(
                &operation,
                Operation::Geni(
                    _,
                    togle_session::DeviceGeniRequest::Status
                        | togle_session::DeviceGeniRequest::Answer { .. }
                        | togle_session::DeviceGeniRequest::Work {
                            request: togle_session::geni_work::Request::Overview
                                | togle_session::geni_work::Request::Watch { .. }
                                | togle_session::geni_work::Request::Session { .. }
                                | togle_session::geni_work::Request::Sessions
                                | togle_session::geni_work::Request::Read { .. },
                            ..
                        }
                        | togle_session::DeviceGeniRequest::Goal {
                            command: togle_session::goals::GoalCommand::View
                                | togle_session::goals::GoalCommand::Resolve { .. }
                                | togle_session::goals::GoalCommand::Discover
                                | togle_session::goals::GoalCommand::Updates
                                | togle_session::goals::GoalCommand::Poll { .. },
                            ..
                        }
                        | togle_session::DeviceGeniRequest::History {
                            command: togle_session::geni_history::Command::Open { .. },
                            ..
                        }
                        | togle_session::DeviceGeniRequest::Memory {
                            command: togle_session::memory::Command::Open,
                            ..
                        }
                        | togle_session::DeviceGeniRequest::Models {
                            command: togle_session::models::ModelCommand::List { .. },
                            ..
                        }
                        | togle_session::DeviceGeniRequest::Skills {
                            command: togle_session::skills::SkillCommand::List,
                            ..
                        }
                        | togle_session::DeviceGeniRequest::ReadAttention { .. }
                )
            );
        self.run(operation);
        if self.pending.is_some() {
            self.geni_generation = Some(self.foreground_generation);
            self.geni.begin(background);
        } else if self.geni.setup.waiting() {
            self.geni.setup.failed();
        } else {
            self.geni.failed();
        }
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        if let Some(changed) = self.drafts_changed {
            let delay = Duration::from_millis(300);
            if changed.elapsed() >= delay {
                if !self.checkpoint_drafts() {
                    ctx.request_repaint_after(Duration::from_secs(6));
                }
            } else {
                ctx.request_repaint_after(
                    (changed + delay).saturating_duration_since(Instant::now()),
                );
            }
        }
        let Some(receiver) = &self.pending else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow!("The device request stopped")),
        };
        self.pending = None;
        self.signing_out = false;
        if self
            .pairing
            .take()
            .is_some_and(|attempt| attempt.canceled())
        {
            self.onboarding.finished(false);
            self.error = None;
            return;
        }
        if let Some(generation) = self.geni_generation.take() {
            self.geni.finished();
            if generation != self.foreground_generation {
                return;
            }
            if result.is_err() {
                if self.geni.setup.waiting() {
                    self.geni.setup.failed();
                } else {
                    self.geni.failed();
                }
                return;
            }
        }
        self.onboarding.finished(result.is_err());
        let asked = self.asked.take();
        self.look = None;
        let service_request = self.services.request.take();
        let view_request = self.view_request.take();
        let chat_request = self.chat_request.take();
        let checking_agent_setup = std::mem::take(&mut self.checking_agent_setup);
        let background = std::mem::take(&mut self.refresh_in_background);
        let update = match result {
            Ok((update, connection)) => {
                self.connection = connection;
                update
            }
            Err(error) => {
                if let Some(invite) = self.invite.as_ref().filter(|invite| invite.is_running()) {
                    invite.fail("Try creating a new invitation.");
                    return;
                }
                if let Some(viewer) = &mut self.picture {
                    viewer.failed();
                }
                if let Some(attempt) = self.picture_upload.take() {
                    let outcome = if attempt.is_committing() {
                        PictureSubmission::Unconfirmed
                    } else {
                        PictureSubmission::Rejected(error.to_string())
                    };
                    self.apply_picture_submission(attempt, outcome);
                }
                self.pictures.give_way();
                if let Some((host, _)) = &chat_request {
                    let unsent = self.outbox.lost(host);
                    self.unsent(unsent);
                }
                let regrouped = error.to_string() == REGROUPED;
                let outdated = error.is::<DeviceUpdateRequired>();
                if let Some(host) = &asked
                    && (outdated || is_offline(&error) && !checking_agent_setup)
                {
                    self.device_lost(host, outdated);
                }
                if self.resume_view.is_some() {
                    return;
                }
                if regrouped {
                    self.agents.fail_read();
                    self.refresh_group();
                    return;
                }
                let problem = asked.as_deref().map_or_else(
                    || error.to_string(),
                    |host| self.device_problem(host, &error),
                );
                let returned = self.return_failed(view_request.as_ref(), problem.clone());
                if let Some((host, task)) = &chat_request {
                    if self.contact.is_with(host, task) {
                        self.history.failed();
                        self.contact.failed(&error);
                    } else if !background {
                        self.error = Some(problem);
                    }
                    return;
                }
                if returned {
                    return;
                }
                if let Some(host) = service_request {
                    self.inbox.cancel_pending();
                    self.device_lost(&host, outdated);
                    self.services.feed.failed(&host, Instant::now());
                    if !background {
                        self.error=Some("Could not confirm the action. Check the original host before trying again.".into());
                    }
                    return;
                }
                // The card of the device says how it stands.
                let listed = matches!(&view_request, Some(ResumeView::Agents))
                    .then(|| asked.clone())
                    .flatten();
                if let Some(host) = self.agents.fail_read().or(listed) {
                    self.device_lost(&host, outdated);
                    if self.active.as_ref() == Some(&host) {
                        self.services = Default::default();
                    }
                    return;
                }
                if let Some(host) = self.task_feeds.reading_host().map(str::to_owned) {
                    self.device_lost(&host, outdated);
                }
                if self.task_feeds.failed(&problem) {
                    return;
                }
                self.error = Some(problem);
                if checking_agent_setup && outdated {
                    self.new_session = false;
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                }
                if checking_agent_setup {
                    self.setup_form.clear_sign_in();
                }
                if let Some(ResumeView::Project(page)) = view_request {
                    if page == ProjectPage::Meetings {
                        self.meetings = Default::default();
                    }
                    if page == ProjectPage::Tasks {
                        log::info!("Paired project Tasks unavailable");
                    }
                    if self
                        .project
                        .as_ref()
                        .is_some_and(|project| project.page() == page)
                    {
                        self.project = (page == ProjectPage::Tasks).then_some(Project::Tasks);
                        if background {
                            self.error = None;
                        }
                    }
                }
                return;
            }
        };
        if self.resume_view.is_some()
            && matches!(
                update,
                Update::Sessions(..)
                    | Update::Project(..)
                    | Update::MeetingPreparation(..)
                    | Update::Inbox(..)
                    | Update::TaskFeed(..)
                    | Update::TaskSaved(..)
                    | Update::ScheduleDraft(..)
                    | Update::TaskStarted(..)
                    | Update::Chat(..)
                    | Update::EarlierChat(..)
                    | Update::ChatUnshared(..)
                    | Update::Resumed { .. }
            )
        {
            // An in-flight refresh may have read the previous grant before the
            // app went away. It cannot restore the view.
            return;
        }
        match update {
            Update::Status {
                account,
                personal_tasks,
                devices,
                computers,
                drafts,
                picture_drafts,
                membership_saved,
                recovery_failed,
            } => {
                #[cfg(target_os = "android")]
                log::info!("Native workspace loaded");
                #[cfg(target_os = "ios")]
                eprintln!("Native workspace loaded");
                let scope = drafts.as_ref().map(|drafts| drafts.scope.clone());
                // What this phone kept belongs to one account and one group.
                let same = scope.is_some() && scope == self.drafts_scope;
                let listed = |host: &str| devices.iter().any(|(id, _)| id == host);
                if self
                    .contact
                    .of()
                    .is_some_and(|(host, _)| !same || !listed(host))
                {
                    self.leave_chat();
                }
                if !same {
                    self.discard_queued();
                } else if self.outgoing.iter().any(|reply| !listed(&reply.host)) {
                    self.outgoing.retain(|reply| listed(&reply.host));
                    self.checkpoint_drafts();
                }
                self.inbox = inbox::Inbox::default();
                self.services = Default::default();
                if let Some(page @ (Project::Meetings | Project::Inbox)) = &self.project {
                    // The page reads its devices again.
                    if same && self.resume_view.is_none() {
                        self.resume_view = Some(ResumeView::Project(page.page()));
                    }
                    self.project = None;
                }
                self.meetings = Default::default();
                // Someone may have written on this phone since the request
                // began, so its records come back only for another group.
                if !same {
                    self.drafts_changed = None;
                    self.drafts_scope = scope;
                    let kept = drafts.map(|drafts| drafts.restore(&devices));
                    let kept = kept.unwrap_or_default();
                    self.drafts = kept.drafts;
                    self.outgoing = kept.outgoing;
                    self.dismissed = kept.dismissed;
                }
                if !same || self.picture_drafts.is_none() {
                    self.picture_drafts = picture_drafts;
                }
                self.account = account;
                let kept = self.personal_tasks.as_ref().is_some_and(|here| {
                    let read = personal_tasks.as_ref();
                    here.available() && read.is_some_and(|read| read.scope() == here.scope())
                });
                if !kept {
                    self.personal_tasks = personal_tasks;
                }
                if self.account.is_some() {
                    self.onboarding.signed_in();
                } else {
                    self.account_open = false;
                    self.leave_chat();
                    self.resume_view = None;
                    self.geni.close();
                }
                self.agents.configure(&devices, &computers, same);
                self.geni.configure(
                    &Vault::new(self.store.clone()),
                    self.drafts_scope.as_ref(),
                    devices.clone(),
                );
                self.task_feeds.reset();
                self.devices = devices;
                if !self.devices.is_empty() {
                    self.onboarding.paired();
                }
                self.replacing_group = false;
                self.membership_saved = membership_saved;
                if recovery_failed {
                    self.error = Some(
                        "Could not restore the saved Beta pairing. Pair this phone again.".into(),
                    );
                }
                if self
                    .active
                    .as_ref()
                    .is_none_or(|active| !self.devices.iter().any(|(id, _)| active == id))
                {
                    let home = self.active.is_none();
                    self.active = self.devices.first().map(|(id, _)| id.clone());
                    self.resume_view = self.active.as_ref().map(|_| {
                        if home {
                            ResumeView::Home
                        } else {
                            ResumeView::Agents
                        }
                    });
                    self.tasks.clear();
                    self.project = None;
                    self.services = Default::default();
                    self.new_session = false;
                    self.agent_setup_allowed = false;
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                    #[cfg(target_os = "android")]
                    if home {
                        self.restore_dev_view(ctx);
                    }
                }
            }
            Update::GaveWay => {
                self.agents.gave_way();
                self.task_feeds.gave_way();
            }
            Update::CodeSent => self.onboarding.code_sent(),
            Update::GeniDiscovery(host, reply) => {
                self.geni
                    .discovered(&Vault::new(self.store.clone()), host, reply)
            }
            Update::Geni(host, request, reply) => {
                if let (
                    togle_session::DeviceGeniRequest::ReadAttention { ids: requested, .. },
                    togle_session::DeviceGeniResult::AttentionRead { ids: read },
                ) = (&request, &reply)
                {
                    self.agents.acknowledge(&host, requested, read);
                }
                self.geni.received(host, request, reply);
            }
            Update::GeniPage(host, page, report) => self.open_geni_page(ctx, host, page, report),
            Update::ServiceSetup(query, reply) => self.geni.setup.receive(&query, Some(reply)),
            Update::Sessions(host, report) => {
                self.agents.receive(&host, &report);
                self.outbox.listed(&host);
                if self.active.as_deref() == Some(&host) {
                    self.apply_sessions(report);
                }
            }
            Update::TaskFeed(host, sessions, report, suggestions) => {
                // An optional Inbox read may have timed out. Don't reuse that socket.
                if suggestions.is_none() {
                    self.connection = None;
                }
                if self
                    .task_feeds
                    .received(&host, report, suggestions, Instant::now())
                {
                    self.agents.receive(&host, &sessions);
                    if self.active.as_deref() == Some(&host) {
                        self.apply_sessions(sessions);
                    }
                }
            }
            Update::TaskStarted(host, receipt) => {
                let vault = Vault::new(self.store.clone());
                if self.task_feeds.saved(&host)
                    && let Some(confirmed) = super::task_list::agent_started(
                        ctx,
                        self.personal_tasks.as_mut(),
                        &host,
                        &receipt,
                        |data| vault.save(super::Record::PersonalTasks, data).is_ok(),
                    )
                    && matches!(self.project, Some(Project::Tasks))
                {
                    self.select_tab(ctx, super::navigation::Tab::Agents);
                    self.agents.started(&host, receipt.master);
                    self.run(Operation::Sessions(host));
                    if !confirmed {
                        self.error=Some("Agent started. Check its terminal and Tasks before sending anything again.".into());
                    }
                }
            }
            Update::ScheduleDraft(host, job, task, report) => {
                if self.task_feeds.inspected_schedule(&host, &job, *report)
                    && matches!(self.project, Some(Project::Tasks))
                    && let Err(message) = super::task_list::edit_schedule(
                        ctx,
                        self.personal_tasks.as_ref(),
                        host,
                        job,
                        *task,
                    )
                {
                    self.task_feeds.error = Some(message.into());
                }
            }
            Update::TaskSaved(host, edited) => {
                if self.task_feeds.saved(&host) && edited {
                    super::task_list::schedule_saved(ctx, self.personal_tasks.as_ref(), &host);
                }
            }
            Update::Inbox(host, request, result) => {
                if service_request.as_ref() == Some(&host)
                    && matches!(self.project, Some(Project::Inbox))
                {
                    match self.inbox.receive(&host, request, result) {
                        Ok(true) => self.services.feed.refresh(Some(&host)),
                        Ok(false) => {}
                        Err(message) => {
                            self.error = Some(message.into());
                            self.services.feed.failed(&host, Instant::now());
                            self.services.feed.refresh(Some(&host));
                        }
                    }
                }
            }
            Update::Project(host, sessions, report) => {
                if service_request.as_ref() == Some(&host) {
                    self.project_result(host, sessions, report);
                }
            }
            Update::MeetingPreparation(host, result) => {
                if service_request.as_ref() != Some(&host)
                    || !matches!(self.project, Some(Project::Meetings))
                {
                    return;
                }
                match result {
                    DeviceMeetingResult::Preparing => {
                        log::info!("Paired meeting preparation started");
                        self.services.feed.refresh(Some(&host));
                    }
                    DeviceMeetingResult::Unavailable => {
                        log::info!("Paired meeting preparation unavailable");
                        self.meetings.preparation_error(
                            "This device cannot use the meeting’s preparation sources.".into(),
                        );
                    }
                    DeviceMeetingResult::Error(error) => {
                        log::info!("Paired meeting preparation declined");
                        self.meetings.preparation_error(error);
                    }
                }
            }
            Update::Agent(result) => match result {
                DeviceAgentResult::Setup(setup) => {
                    log::info!("Paired agent setup loaded");
                    self.agent_setup = Some(setup);
                    self.setup_form.inventory_received();
                }
                DeviceAgentResult::Started(key) => {
                    self.new_session = false;
                    if self.resume_view.is_none()
                        && let Some(host) = self.active.clone()
                    {
                        self.agents.started(&host, key);
                        self.run(Operation::Sessions(host));
                    }
                }
                DeviceAgentResult::SignIn(sign_in) => self.setup_form.update_sign_in(sign_in),
                // The desktop folder picker owns these responses.
                DeviceAgentResult::Folders(_) | DeviceAgentResult::FolderCreated(_) => {}
                DeviceAgentResult::Unavailable | DeviceAgentResult::Arranged => {
                    log::info!("Paired agent setup unavailable");
                    self.agent_setup = None;
                    self.setup_form = AgentSetup::default();
                    self.agent_setup_allowed = false;
                    self.new_session = false;
                }
                DeviceAgentResult::Error(error) => {
                    self.setup_form.clear_sign_in();
                    self.error = Some(error);
                }
            },
            Update::Chat(host, chat) => {
                let open = self.contact.is_with(&host, &chat.task);
                if self.active.as_ref() == Some(&host) && open {
                    if self.chat.is_none() {
                        log::info!("Paired Chat loaded");
                    }
                    self.receive_chat(&host, *chat);
                }
            }
            Update::EarlierChat(host, page) => {
                if self.contact.is_with(&host, &page.task)
                    && let Some(chat) = &mut self.chat
                {
                    if !page.history_allowed {
                        chat.earlier = None;
                    }
                    self.history.answered(*page, chat);
                }
            }
            Update::ChatUnshared(host, task) => {
                if self.contact.is_with(&host, &task) {
                    self.chat_unshared();
                }
            }
            Update::Acted(problem) => self.press_answered(problem),
            Update::Picture(request, picture) if request.is_small() => {
                self.pictures.received(ctx, &request, picture);
            }
            Update::Picture(request, picture) => {
                if let Some(viewer) = &mut self.picture {
                    viewer.load(ctx, &request, picture);
                }
            }
            Update::PictureSent(attempt, outcome) => {
                self.picture_upload = None;
                self.apply_picture_submission(attempt, outcome);
                self.last_chat_check = None;
            }
            Update::InviteClosed => {}
            Update::Resumed {
                sessions,
                view,
                terminal,
            } => {
                let host = self.active.clone().unwrap_or_default();
                self.agents.receive(&host, &sessions);
                self.apply_sessions(sessions);
                if matches!(view_request, Some(ResumeView::Home)) {
                    self.open_phone_tasks();
                    return;
                }
                // Someone can leave a page before its device answers.
                let left = view_request.is_none();
                let view = view.filter(|chat| !left || self.contact.is_with(&host, &chat.task));
                let terminal =
                    terminal.filter(|_| matches!(view_request, Some(ResumeView::Terminal { .. })));
                let checked = match view {
                    Some(chat) => {
                        let read_only = chat.can_send == Some(false)
                            && chat.pending.as_ref().is_some_and(Vec::is_empty)
                            && !chat.history_allowed;
                        self.receive_chat(&host, *chat);
                        if read_only { "read-only Chat" } else { "Chat" }
                    }
                    None => {
                        let open = chat_request.as_ref();
                        if open.is_some_and(|(host, task)| self.contact.is_with(host, task)) {
                            self.chat_unshared();
                        }
                        "Agents"
                    }
                };
                let checked = if terminal.is_some() {
                    "Terminal"
                } else {
                    checked
                };
                log::info!("Paired view checked after returning: {checked}");
                if let Some((task, pane)) = terminal {
                    self.open_terminal(ctx, host, task, pane);
                }
            }
        }
    }

    /// A device does not answer, or its Togle can't talk with this one. What
    /// it said last stays on the screen, without what it granted.
    fn device_lost(&mut self, host: &str, outdated: bool) {
        if outdated {
            self.agents.needs_update(host);
            let kept = self.terminal.as_ref();
            if kept.is_some_and(|terminal| terminal.device() == host) {
                self.put_terminal_away();
            }
        } else {
            self.agents.unavailable(host);
        }
        if self.active.as_deref() == Some(host) {
            let report = self.agents.last_report(host);
            self.tasks = report
                .map(|report| report.tasks.clone())
                .unwrap_or_default();
            self.agent_setup_allowed = false;
        }
    }

    /// What went wrong with a device, in words that help.
    fn device_problem(&self, host: &str, error: &anyhow::Error) -> String {
        if error.is::<DeviceUpdateRequired>() {
            let help = UpdateHelp::of(device_channel());
            help.text(self.agents.is_server(host)).to_owned()
        } else if is_offline(error) {
            format!("{} is offline.", self.agents.host(host).name)
        } else {
            error.to_string()
        }
    }

    /// Reads the saved list of devices again. The pages stay meanwhile.
    fn refresh_group(&mut self) {
        self.connection = None;
        self.run_quietly(Operation::Status);
    }

    pub(super) fn apply_sessions(&mut self, report: DeviceTasks) {
        log::info!("Paired session list loaded");
        self.tasks = report.tasks;
        self.agent_setup_allowed = report.agent_setup;
        if !self.agent_setup_allowed {
            self.new_session = false;
            self.agent_setup = None;
            self.setup_form.clear_sign_in();
        }
    }
}
