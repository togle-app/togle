//! Coordinate the single in-flight device request and its foreground session.
use super::connection::{connect_device_by, execute, reconnect_device, remote_operation};
use super::{
    Answer, Connection, Operation, Phone, ProjectPage, ResumeView, Update, Vault, chat::is_offline,
    chat_draft::same_group, device_channel, geni, inbox, navigation::Tab, onboarding, task_list,
};
use anyhow::anyhow;
use eframe::egui;
use std::{
    sync::mpsc::{TryRecvError, sync_channel},
    time::{Duration, Instant},
};
use togle_native_reach::{
    AccountRefused, DeviceTasks, DeviceUpdateRequired, GaveWay, Patience, PictureSubmission, Way,
};
use togle_native_terminal::{lend, ui::roster::UpdateHelp};
use togle_session::{
    DeviceMeetingResult, group_reports::Page, planner::phone::DeviceMeetingChanged,
};

/// A device answers a look at its list in less time than this.
const SLOW: Duration = Duration::from_millis(1_500);

/// A device joined or left the group, or its rights changed. This phone has
/// the new list already.
const REGROUPED: &str = "Your group of devices changed. Refresh your devices.";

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
        let looks = matches!(
            &operation,
            Operation::Sessions(_) | Operation::TaskFeed(..) | Operation::Project(..)
        );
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
            Operation::Project(host, page) => Some((host.clone(), *page)),
            Operation::Inbox(host, _) => Some((host.clone(), Page::Inbox)),
            Operation::PrepareMeeting(host, _) | Operation::ChangeMeeting(host, _) => {
                Some((host.clone(), Page::Meetings))
            }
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
        // A page stays whatever this phone reads for it.
        let view_request = match &operation {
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
        let changing_meeting = matches!(&operation, Operation::ChangeMeeting(..));
        let signing_out = matches!(&operation, Operation::SignOut);
        let (tx, rx) = sync_channel(1);
        let resumes = matches!(&operation, Operation::Resume(..));
        // What the agent asks is read beside its terminal.
        let beside = self.terminal_visible
            && match (&operation, &self.terminal) {
                (Operation::Chat(host, task), Some(terminal)) => terminal.is(host, task),
                _ => false,
            };
        let related = self.terminal.as_ref().filter(|_| !resumes);
        let related = related.filter(|terminal| {
            let chat = chat_request.as_ref();
            chat.is_some_and(|(host, task)| terminal.matches(host, task))
        });
        let operation = if let Some(terminal) = related {
            match terminal.query(operation, tx.clone()) {
                None => {
                    self.request_generation = self.foreground_generation;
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
        if !beside && !self.awaits_terminal() {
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
                | Operation::Plans(..)
                | Operation::PlanSetup(..)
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
                            Operation::Chat(..)
                            | Operation::EarlierChat(..)
                            | Operation::EarlierRuns(..) => Some(10),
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
            self.request_generation = self.foreground_generation;
            self.pending = Some(rx);
            self.asked = asked;
            self.look = look;
            if let Some(request) = first_use {
                self.onboarding.started(request);
            }
            self.checking_agent_setup = checking_agent_setup;
            self.changing_meeting = changing_meeting;
            self.signing_out = signing_out;
            self.view_request = view_request;
            self.chat_request = chat_request;
            self.error = None;
        } else {
            self.error = Some("Could not start the device request".into());
        }
    }

    pub(super) fn run_geni(&mut self, ctx: &egui::Context, command: geni::Command) {
        match &command {
            geni::Command::Schedule(words) => return self.schedule_sentence(ctx, words.clone()),
            geni::Command::ViewSchedule => return self.view_schedules(ctx),
            geni::Command::OpenTask(task) => return self.open_todo_task(ctx, *task),
            geni::Command::Overview { activity } => return self.open_overview(ctx, *activity),
            geni::Command::Close => {
                let below = self.project.map_or(Tab::Agents, Tab::Project);
                return self.select_tab(ctx, below);
            }
            geni::Command::Settings { devices } => return self.open_geni_settings(*devices),
            geni::Command::Sessions => return self.browse_geni(ctx),
            geni::Command::Tools => {
                let connections = self.shared_connections();
                return self.geni.show_connections(connections);
            }
            geni::Command::NewTask { request, words } => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
                let tasks = self.personal_tasks.as_ref();
                let title = request.title.clone();
                if !task_list::write_task_titled(ctx, tasks, title, request.account) {
                    self.geni.keep_words(words);
                    self.error = Some(task_list::EDITING.into());
                }
                return;
            }
            geni::Command::PlanGoal(words) => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
                return self.plan_geni_goal(ctx, words);
            }
            geni::Command::Suggested => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
                return task_list::show_suggested(ctx, self.personal_tasks.as_ref());
            }
            geni::Command::Github => return self.open_github(ctx),
            geni::Command::Session { device, key, geni } => {
                return match key.parse() {
                    Ok(session) if *geni => {
                        self.select_tab(ctx, Tab::Agents);
                        self.team.open(session);
                    }
                    _ => self.open_listed(ctx, device.clone(), key),
                };
            }
            _ => {}
        }
        if self.pending.is_some() {
            return;
        }
        let operation = match command {
            geni::Command::Master(host, link) => {
                if self.geni.notice_host() == Some(host.as_str()) && link.process.is_none() {
                    self.select_tab(ctx, Tab::Agents);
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
                    self.select_tab(ctx, Tab::Agents);
                    self.agents.review(host, id);
                    ctx.request_repaint();
                }
                return;
            }
            geni::Command::Discover(host) => Operation::GeniDiscover(host),
            geni::Command::Navigate(host, page) => Operation::GeniPage(host, page),
            geni::Command::Setup(query) => Operation::ServiceSetup(query),
            geni::Command::Request(host, request) => Operation::Geni(host, request),
            geni::Command::Schedule(_)
            | geni::Command::ViewSchedule
            | geni::Command::OpenTask(_)
            | geni::Command::Overview { .. }
            | geni::Command::Close
            | geni::Command::Settings { .. }
            | geni::Command::Sessions
            | geni::Command::Tools
            | geni::Command::NewTask { .. }
            | geni::Command::PlanGoal(_)
            | geni::Command::Session { .. }
            | geni::Command::Suggested
            | geni::Command::Github => return,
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
        let notes = self.notes(&result);
        lend::taken(
            self,
            Some(notes),
            |phone, notes| {
                phone.answered(ctx, result);
                *notes = None;
            },
            |phone, notes| {
                if let Some(notes) = notes {
                    phone.answer_failed(ctx, notes);
                }
            },
        );
    }

    /// Works in what a computer said, or that it said nothing.
    pub(super) fn answered(&mut self, ctx: &egui::Context, result: Answer) {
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
        // What a computer said before the app went away may rest on rights
        // that ended since then.
        let late = asked.is_some() && self.request_generation != self.foreground_generation;
        self.look = None;
        let service_request = self.services.request.take();
        let view_request = self.view_request.take();
        let chat_request = self.chat_request.take();
        let checking_agent_setup = std::mem::take(&mut self.checking_agent_setup);
        let changing_meeting = std::mem::take(&mut self.changing_meeting);
        let background = std::mem::take(&mut self.refresh_in_background);
        let update = match result {
            Ok((update, connection)) => {
                self.connection = connection;
                update
            }
            Err(error) => {
                if self.team.flies() {
                    self.team.failed();
                    return;
                }
                if self.checks.flies() {
                    let told = self.checks.failed(Instant::now());
                    self.told_about_checks(told);
                    return;
                }
                if let Some(invite) = self.invite.as_ref().filter(|invite| invite.is_running()) {
                    invite.fail("Try creating a new invitation.");
                    return;
                }
                if let Some(viewer) = &mut self.picture {
                    viewer.failed();
                }
                if changing_meeting {
                    // The dialog says that the calendar may have the change.
                    self.meetings.change_lost();
                    self.services.refresh(Page::Meetings, asked.as_deref());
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
                    && (outdated || is_offline(&error))
                {
                    self.device_lost(host, outdated);
                }
                if self.resume_view.is_some() || late {
                    self.goals.interrupted();
                    self.prefs.profiles.interrupted();
                    return;
                }
                if regrouped {
                    self.goals.interrupted();
                    self.prefs.profiles.interrupted();
                    self.agents.fail_read();
                    self.refresh_group();
                    return;
                }
                let problem = asked.as_deref().map_or_else(
                    || error.to_string(),
                    |host| self.device_problem(host, &error),
                );
                if checking_agent_setup {
                    self.fail_new_session(asked.as_deref(), problem);
                    return;
                }
                if self.goals.failed(&problem) || self.prefs.profiles.failed(&problem) {
                    return;
                }
                let returned = self.return_failed(view_request.as_ref(), problem.clone());
                if let Some((host, task)) = &chat_request {
                    self.today.listener().received(host, task, None);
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
                if let Some((host, page)) = service_request {
                    self.services.failed(page, &host);
                    let open = self.inbox.selected();
                    if page == Page::Inbox && open.is_some_and(|(device, _)| device == host) {
                        self.inbox.cancel_pending();
                    }
                    if !background {
                        self.error=Some("Could not confirm the action. Check the original computer before trying again.".into());
                    }
                    return;
                }
                // The card of the device says how it stands.
                let listed = matches!(&view_request, Some(ResumeView::Agents))
                    .then(|| asked.clone())
                    .flatten();
                if let Some(host) = self.agents.fail_read().or(listed) {
                    self.device_lost(&host, outdated);
                    if error.is::<togle_native_reach::SessionListTimeout>() {
                        self.agents.mark_list_timeout(&host);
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
                return;
            }
        };
        if (self.resume_view.is_some() || late)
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
                    | Update::TaskAdded(..)
                    | Update::Chat(..)
                    | Update::EarlierChat(..)
                    | Update::EarlierRuns(..)
                    | Update::ChatUnshared(..)
                    | Update::Resumed { .. }
                    | Update::Plans(..)
                    | Update::PlanSetup(..)
            )
        {
            self.goals.interrupted();
            self.prefs.profiles.interrupted();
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
                elsewhere,
                recovery_failed,
            } => {
                #[cfg(target_os = "android")]
                log::info!("Native workspace loaded");
                #[cfg(target_os = "ios")]
                eprintln!("Native workspace loaded");
                let scope = drafts.as_ref().map(|drafts| drafts.scope.clone());
                let lost = drafts.as_ref().is_some_and(|drafts| drafts.lost);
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
                    let unsent = self.outbox.away();
                    self.unsent(unsent);
                    // What waits for its computers goes with the account. It
                    // stays while a pairing ends and until the next one.
                    let old = self.drafts_scope.as_ref();
                    let other = old.zip(scope.as_ref());
                    let moved = other.is_some_and(|(old, new)| !same_group(old, new));
                    if account.is_none() || account != self.account || moved {
                        self.discard_queued();
                    }
                } else if self.outgoing.iter().any(|reply| !listed(&reply.host)) {
                    self.outgoing.retain(|reply| listed(&reply.host));
                    self.checkpoint_drafts();
                }
                if same && self.inbox.keep(listed) {
                    self.checkpoint_drafts();
                }
                // The page stays and reads its computers again, except in
                // another group.
                self.services.configure(&devices, same);
                if same {
                    self.task_feeds.ask_again();
                } else {
                    self.meetings = Default::default();
                    self.checks = Default::default();
                    self.task_feeds.reset();
                    self.today = Default::default();
                    self.goals = Default::default();
                    self.team = Default::default();
                    self.device_in_front = None;
                    self.project = Some(ProjectPage::Today);
                }
                // Someone may have written on this phone since the request
                // began, so its records come back only for another group.
                if !same {
                    // All of them are here before they change place. A failure
                    // in between must not save an empty phone over them.
                    let kept = drafts.map(|drafts| drafts.restore(&devices));
                    let kept = kept.unwrap_or_default();
                    let letters = inbox::Inbox::restore(kept.letters, listed);
                    self.drafts_changed = None;
                    self.drafts_scope = scope;
                    self.drafts = kept.drafts;
                    self.outgoing = kept.outgoing;
                    self.dismissed = kept.dismissed;
                    self.inbox = letters;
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
                    self.close_settings();
                    self.leave_chat();
                    self.resume_view = None;
                    self.geni.close();
                }
                self.agents.configure(&devices, &computers, same);
                self.geni
                    .configure(&self.store, self.drafts_scope.as_ref(), devices.clone());
                self.devices = devices;
                if !self.devices.is_empty() {
                    self.onboarding.paired();
                }
                self.replacing_group = false;
                self.membership_saved = membership_saved;
                self.onboarding.elsewhere = elsewhere;
                if recovery_failed {
                    self.error = Some(
                        "Could not restore the saved Beta pairing. Pair this phone again.".into(),
                    );
                } else if lost {
                    self.error = Some(
                        "This phone could not read its drafts and unsent messages. Please write them again."
                            .into(),
                    );
                }
                if self
                    .active
                    .as_ref()
                    .is_none_or(|active| !self.devices.iter().any(|(id, _)| active == id))
                {
                    let home = self.active.is_none();
                    self.active = self.devices.first().map(|(id, _)| id.clone());
                    let opens = self.active.as_ref().filter(|_| home);
                    self.resume_view = opens.map(|_| ResumeView::Home);
                    self.tasks.clear();
                    self.new_session = None;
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
                self.geni.discovered(&self.store, host, reply);
            }
            Update::Geni(host, request, reply) => {
                if let (
                    togle_session::DeviceGeniRequest::ReadAttention { ids: requested, .. },
                    togle_session::DeviceGeniResult::AttentionRead { ids: read },
                ) = (&request, &reply)
                {
                    self.agents.acknowledge(&host, requested, read);
                }
                if self.team.flies() {
                    self.team.received(reply);
                } else {
                    self.geni.received(host, request, reply);
                }
            }
            Update::GeniPage(host, page, report) => self.open_geni_page(ctx, host, page, report),
            Update::ServiceSetup(query, reply) => {
                if self.checks.flies() {
                    // An answer from before the app went away offers nothing.
                    let now = Instant::now();
                    let told = if late && query.request.confirm.is_none() {
                        self.checks.failed(now)
                    } else {
                        self.checks.received(reply, now)
                    };
                    self.told_about_checks(told);
                } else {
                    self.geni.setup.receive(&query, Some(reply));
                }
            }
            Update::Sessions(host, report) => self.sessions_received(&host, report),
            Update::TaskFeed(host, sessions, report, suggestions) => {
                // An optional Inbox read may have timed out. Don't reuse that socket.
                if suggestions.is_none() {
                    self.connection = None;
                }
                if self
                    .task_feeds
                    .received(&host, report, suggestions, Instant::now())
                {
                    self.sessions_received(&host, sessions);
                }
            }
            Update::TaskAdded(host, add, result) => {
                if self.task_feeds.saved(&host) {
                    self.task_added(ctx, &host, &add, result);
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
                    && self.project == Some(ProjectPage::Tasks)
                {
                    self.select_tab(ctx, Tab::Agents);
                    self.agents.started(&host, receipt.master);
                    self.run(Operation::Sessions(host));
                    if !confirmed {
                        self.error=Some("Agent started. Check its terminal and Tasks before sending anything again.".into());
                    }
                }
            }
            Update::ScheduleDraft(host, job, task, report) => {
                if self.task_feeds.inspected_schedule(&host, &job, *report)
                    && self.project == Some(ProjectPage::Tasks)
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
                if asked.as_ref() == Some(&host) {
                    match self.inbox.receive(&host, request, result) {
                        Ok(true) => self.services.refresh(Page::Inbox, Some(&host)),
                        Ok(false) => {}
                        Err(message) => {
                            self.error = Some(message.into());
                            self.services.failed(Page::Inbox, &host);
                            self.services.refresh(Page::Inbox, Some(&host));
                        }
                    }
                    if self.inbox.changed() {
                        self.checkpoint_drafts();
                    }
                }
            }
            Update::Project(host, page, sessions, report) => {
                if asked.as_ref() == Some(&host) {
                    self.project_result(&host, page, sessions, report);
                }
            }
            Update::Plans(host, answer) => self.plans_answered(ctx, &host, *answer),
            Update::PlanSetup(host, result) => {
                if self.prefs.profiles.waits_for(&host) {
                    let name = self.agents.host(&host).name.to_owned();
                    self.prefs.profiles.take(&name, *result);
                } else {
                    self.plan_setup(&host, *result)
                }
            }
            Update::MeetingChange(host, result) => {
                if asked.as_ref() != Some(&host) {
                    return;
                }
                // After a refusal the open review learns what changed: the
                // meeting that is there now, or its newer version.
                if matches!(
                    result,
                    DeviceMeetingChanged::Saved(_) | DeviceMeetingChanged::Refused(_)
                ) {
                    log::info!("Paired calendar change answered");
                    self.services.refresh(Page::Meetings, Some(&host));
                    self.services.refresh(Page::Inbox, Some(&host));
                }
                if let Some(effect) = self.meetings.answered(&host, result) {
                    self.follow_meeting(ctx, effect);
                }
            }
            Update::MeetingPreparation(host, result) => {
                if asked.as_ref() != Some(&host) || self.project != Some(ProjectPage::Meetings) {
                    return;
                }
                match result {
                    DeviceMeetingResult::Preparing => {
                        log::info!("Paired meeting preparation started");
                        self.services.refresh(Page::Meetings, Some(&host));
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
            Update::Agent(answer) => {
                log::info!("Paired agent setup answered");
                if let Some(host) = &asked {
                    self.answer_new_session(host, answer);
                }
            }
            Update::Chat(host, chat) => {
                let terminal = self.terminal.as_mut();
                if let Some(terminal) = terminal.filter(|page| page.is(&host, &chat.task)) {
                    terminal.heard(&chat);
                }
                let open = self.contact.is_with(&host, &chat.task);
                if self.active.as_ref() == Some(&host) && open {
                    if self.chat.is_none() {
                        log::info!("Paired Chat loaded");
                    }
                    self.receive_chat(&host, *chat);
                } else {
                    let task = chat.task.clone();
                    self.today.listener().received(&host, &task, Some(&chat));
                }
            }
            Update::EarlierRuns(host, job, runs) => {
                self.task_feeds.received_runs(&host, job, runs);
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
                self.today.listener().received(&host, &task, None);
                if self.contact.is_with(&host, &task) {
                    self.chat_unshared();
                }
            }
            Update::Acted(problem) => {
                self.press_answered(problem);
                // Its next list shows what became of the press.
                if let Some(host) = &asked {
                    self.task_feeds.refresh_host(host);
                }
            }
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
                self.sessions_received(&host, sessions);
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
        self.services.lost(host, Instant::now());
        self.task_feeds.lost(host);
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
        }
    }

    /// What went wrong with a device, in words that help.
    fn device_problem(&self, host: &str, error: &anyhow::Error) -> String {
        if error.is::<DeviceUpdateRequired>() {
            let help = UpdateHelp::of(device_channel());
            help.text(self.agents.is_server(host)).to_owned()
        } else if let Some(reason) = error.downcast_ref::<AccountRefused>() {
            reason.to_string()
        } else if is_offline(error) {
            format!("{} is offline.", self.agents.host(host).name)
        } else {
            error.to_string()
        }
    }

    /// Reads the saved list of devices again. The pages stay meanwhile.
    pub(super) fn refresh_group(&mut self) {
        self.connection = None;
        self.run_quietly(Operation::Status);
    }

    pub(super) fn apply_sessions(&mut self, report: DeviceTasks) {
        log::info!("Paired session list loaded");
        self.tasks = report.tasks;
    }
}
