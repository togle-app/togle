//! Connect the Tasks screen to local storage, paired reports and the
//! conversation of a task's agent.
use super::{
    Operation, Phone, ProjectPage, Record, Vault, checks,
    connection::restore_personal_tasks,
    geni::Scheduling,
    navigation::Tab,
    task_feeds::Edit,
    task_list::{self, LinkedTask, SessionLink, TaskList},
};
use eframe::egui::{self, Context, Ui};
use std::time::{Duration, Instant};
use togle_native_reach::DeviceTask;
use togle_native_terminal::{
    pages::{
        route::warning,
        tasks::{self as page, Conversation, Detail, TasksAction},
    },
    ui::{Symbol, TaskStatus, assistant::TodoProgress, thread::thread_side},
    view,
};
use togle_session::{
    PairedProjectTask, Service,
    group_reports::{Page, ProjectInboxAgent, Report},
};

/// How long a sentence waits for the computers before it goes by what they
/// said last.
const SETTLES: Duration = Duration::from_secs(10);

impl Phone {
    /// Capture the active master before hiding Terminal or Chat. The
    /// selected shell and a cached stream in the background aren't targets.
    pub(super) fn visible_task_link(&self, ctx: &egui::Context) -> Option<task_list::SessionLink> {
        let host = self.active.as_ref()?;
        let personal = self.personal_tasks.as_ref();
        let (session, action) = if self.terminal_visible {
            let terminal = self.terminal.as_ref()?;
            let (device, task) = terminal.session();
            if &device != host {
                return None;
            }
            (task.key, terminal.task_action(ctx, personal))
        } else if self.project != Some(ProjectPage::Tasks) && !self.geni.open {
            let (_, open) = self.contact.of()?;
            let task = self.tasks.iter().find(|task| task.key == open)?;
            (
                task.key.clone(),
                task_list::session_action(ctx, personal, host, task),
            )
        } else {
            return None;
        };
        (action == Some(task_list::SessionAction::Open)).then(|| task_list::SessionLink {
            host: host.clone(),
            session,
        })
    }

    /// Both Chat and every terminal tab link the agent's root on this host.
    /// Save before leaving so a storage error cannot strand the active view.
    pub(super) fn session_task(
        &mut self,
        ctx: &egui::Context,
        host: String,
        task: togle_native_reach::DeviceTask,
        action: task_list::SessionAction,
    ) {
        if self.active.as_ref() != Some(&host)
            || (self.pending.is_some() && !self.refresh_in_background)
            || task_list::session_action(ctx, self.personal_tasks.as_ref(), &host, &task)
                != Some(action)
        {
            return;
        }
        if action == task_list::SessionAction::Make {
            let vault = Vault::new(self.store.clone());
            let link = task_list::SessionLink {
                host: host.clone(),
                session: task.key.clone(),
            };
            if !self.personal_tasks.as_mut().is_some_and(|personal| {
                personal.link_session(&task.title, link, |data| {
                    vault.save(Record::PersonalTasks, data).is_ok()
                })
            }) {
                let message = "Could not save the task on this phone. Try again.";
                if let Some(terminal) = self.terminal.as_mut().filter(|_| self.terminal_visible) {
                    terminal.show_notice(message);
                } else {
                    self.error = Some(message.into());
                }
                return;
            }
        }
        if self.terminal_visible {
            self.leave_terminal();
        }
        self.leave_chat();
        self.open_page(ProjectPage::Tasks);
        task_list::select_review(
            ctx,
            self.personal_tasks.as_ref(),
            Some(task_list::SessionLink {
                host,
                session: task.key,
            }),
        );
    }

    /// The task whose page shows the conversation of its agent, with that
    /// agent and the name of the computer that it works on.
    pub(super) fn reviewed(&self, ctx: &Context) -> Option<(LinkedTask, DeviceTask, String)> {
        if self.project != Some(ProjectPage::Tasks) {
            return None;
        }
        let task = LinkedTask::current(ctx, &self.task_feeds, self.personal_tasks.as_ref())?;
        let SessionLink { host, session } = &task.link;
        let agent = self.agents.task_agent(host, session)?.clone();
        let (_, name) = self.devices.iter().find(|(id, _)| id == host)?;
        let name = name.clone();
        Some((task, agent, name))
    }

    pub(super) fn show_phone_tasks(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) {
        if self.active.is_none() && unpaired(ui) {
            self.project = Some(ProjectPage::Today);
            return;
        }
        self.show_task_transfer(ui.ctx());
        if self.show_lead_choice(ui) {
            return;
        }
        self.task_feeds
            .roles(|device| self.agents.is_server(device));
        self.follow_checks(ui.ctx());
        self.show_check_status(ui.ctx());
        let managing = TaskList::load(ui.ctx(), self.personal_tasks.as_ref()).managing();
        let linked = self.reviewed(ui.ctx()).filter(|_| !managing);
        if let Some((task, agent, host)) = linked
            && self.show_linked_task(ui, frame, task, agent, &host)
        {
            return;
        }
        // A revoked link, stale session report or device change must remove
        // the transcript before the list can be drawn.
        if self.contact.is_open() {
            self.leave_chat();
        }
        self.show_task_list(ui);
    }

    /// The page of a task with its agent's conversation on it.
    fn show_linked_task(
        &mut self,
        ui: &mut Ui,
        frame: &eframe::Frame,
        task: LinkedTask,
        agent: DeviceTask,
        host: &str,
    ) -> bool {
        let link = task.link.clone();
        let same = self.contact.is_with(&link.host, &link.session);
        if self.contact.is_open() && !(same && agent.can_read) {
            self.leave_chat();
        }
        if self.active.as_ref() != Some(&link.host) {
            let Some(report) = self.agents.last_report(&link.host).cloned() else {
                return false;
            };
            self.select_device(link.host.clone(), report);
        }
        if agent.can_read {
            self.open_conversation(&link.host, &link.session);
        }
        let status = if task.done {
            TaskStatus::Resolved
        } else {
            let active = self.chat.as_ref().filter(|chat| chat.task == link.session);
            let state = active
                .and_then(|chat| chat.state.as_deref())
                .unwrap_or(&agent.state);
            let pending = active
                .and_then(|chat| chat.pending.as_deref())
                .unwrap_or(&agent.pending);
            TaskStatus::linked(state, !pending.is_empty())
        };
        let enabled = !self.task_feeds.saving()
            && self.picture_upload.is_none()
            && self.picker.is_none()
            && (self.pending.is_none() || self.refresh_in_background);
        let ctx = ui.ctx().clone();
        let mut view = TaskList::load(&ctx, self.personal_tasks.as_ref());
        let mut query = view.query().to_owned();
        let list = view.list(
            &mut query,
            &self.task_feeds,
            self.personal_tasks.as_ref(),
            &|host, key| self.agents.task_agent(host, key),
        );
        let server = self.agents.is_server(&link.host);
        let agent_of = Some((link.host.as_str(), link.session.as_str()));
        let geni = task_list::to_geni(&self.task_feeds, agent_of, task.shared());
        let may = (enabled, geni.is_some());
        let mut head = view.linked_page(&task, &agent, (host, server), status, may);
        if let Some((host, id)) = task.shared() {
            task_list::plan_first(&mut head, &self.task_feeds, host, id);
        }
        let problem = self.task_feeds.error.as_deref().or_else(|| {
            let personal = self.personal_tasks.as_ref()?;
            personal.save_error()
        });
        if let Some(problem) = problem {
            head.warning = Some(problem.to_owned());
        }
        let key = head.key.clone();
        let mut away = false;
        let draw = |ui: &mut Ui, shown: Conversation<'_>| {
            let mut task = page::Task {
                text: shown.text,
                turns: shown.turns,
                choices: shown.choices,
                progress: shown.progress,
                foot: shown.foot,
                ..head
            };
            task.warning = task.warning.take().or(shown.warning);
            let seen = task_list::draw(ui, list, Detail::Task(Box::new(task)), true);
            away = page::away(&seen, &key);
            seen.actions
        };
        let actions = if agent.can_read {
            self.task_conversation(ui, frame, task.done, draw)
        } else {
            draw(ui, Conversation::default())
        };
        view.keep_query(query);
        view.watched(away);
        let vault = Vault::new(self.store.clone());
        let mut save = |data: &str| vault.save(Record::PersonalTasks, data).is_ok();
        let mut navigation = None;
        let mut opens = false;
        for action in actions {
            match action {
                TasksAction::Back => {
                    view.back();
                    self.leave_chat();
                }
                TasksAction::Agent => {
                    let feeds = &self.task_feeds;
                    let agent_of = Some((link.host.as_str(), link.session.as_str()));
                    match task_list::to_geni(feeds, agent_of, task.shared()) {
                        Some(geni) => navigation = Some(geni),
                        None => opens = true,
                    }
                }
                TasksAction::Latest => view.latest(),
                TasksAction::Decide if enabled => {
                    task.toggle(
                        &ctx,
                        &mut self.task_feeds,
                        self.personal_tasks.as_mut(),
                        false,
                        save,
                    );
                }
                action => {
                    let personal = self.personal_tasks.as_mut();
                    let agents = &self.agents;
                    let agent = |host: &str, key: &str| agents.task_agent(host, key);
                    let feeds = &self.task_feeds;
                    let chosen = view.apply(&ctx, action, feeds, personal, &agent, &mut save);
                    navigation = chosen.or(navigation);
                }
            }
            ctx.request_repaint();
        }
        if task.undo {
            let words = if task.done {
                "Task marked as done"
            } else {
                "Task reopened"
            };
            let seen = view::toast(&ctx, true, words, Some(("Undo", true)), false);
            match seen.actions.first() {
                Some(true) => task.toggle(
                    &ctx,
                    &mut self.task_feeds,
                    self.personal_tasks.as_mut(),
                    true,
                    save,
                ),
                Some(false) => task.keep(&ctx),
                None => {}
            }
        }
        let agents = &self.agents;
        let chosen = view.dialogs(
            &ctx,
            &self.task_feeds,
            self.personal_tasks.as_mut(),
            &|host, key| agents.task_agent(host, key),
            &mut save,
        );
        view.store(&ctx, self.personal_tasks.as_ref());
        if opens {
            self.open_task_agent(&ctx, link);
            // Back from its conversation leads to the agents, not here.
            if self.project.is_none() {
                task.leave(&ctx, self.personal_tasks.as_ref());
            }
        }
        self.follow_tasks(&ctx, chosen.or(navigation));
        self.show_goals(&ctx);
        true
    }

    fn show_task_list(&mut self, ui: &mut egui::Ui) {
        let vault = Vault::new(self.store.clone());
        let navigation = task_list::show(
            ui,
            &self.task_feeds,
            self.personal_tasks.as_mut(),
            |host, key| self.agents.task_agent(host, key),
            |data| vault.save(Record::PersonalTasks, data).is_ok(),
        );
        self.follow_tasks(ui.ctx(), navigation);
        self.show_goals(ui.ctx());
    }

    /// Brings the checks of background agents from the Inbox and the calendars
    /// to Scheduled.
    fn follow_checks(&mut self, ctx: &Context) {
        let agents = &self.agents;
        let selected = task_list::open_source(ctx, self.personal_tasks.as_ref());
        let found = |page| checks::of(self.services.feed(page), |one| agents.is_server(one));
        let mut sources = found(Page::Inbox);
        sources.extend(found(Page::Meetings));
        self.task_feeds.checks = self.checks.follow(&sources, selected.as_ref());
    }

    /// Shows the checks of GitHub on Scheduled when a computer has them.
    pub(super) fn open_github(&mut self, ctx: &Context) {
        let agents = &self.agents;
        let feed = self.services.feed(Page::Inbox);
        let found = checks::of(feed, |one| agents.is_server(one));
        let mut found = found.iter();
        let key = found
            .find(|source| source.check.service == Service::Github)
            .map(checks::Check::key);
        let Some(key) = key else {
            self.geni.explain_github();
            return ctx.request_repaint();
        };
        self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
        task_list::show_source(ctx, self.personal_tasks.as_ref(), key);
    }

    /// Asks the computer of the open source what this phone may do there, or
    /// sends what someone confirmed.
    pub(super) fn ask_about_checks(&mut self, now: Instant) -> bool {
        let front = match self.checks.status() {
            Some(_) => self.project.is_some(),
            None => self.project == Some(ProjectPage::Tasks),
        };
        let Some(query) = self.checks.next(now, front) else {
            return false;
        };
        let changes = query.request.confirm.is_some();
        let operation = Operation::ServiceSetup(query);
        if changes {
            self.run(operation);
        } else {
            self.run_quietly(operation);
        }
        if self.pending.is_none() {
            let told = self.checks.failed(now);
            self.told_about_checks(told);
        }
        true
    }

    pub(super) fn told_about_checks(&mut self, told: checks::Told) {
        if let Some((page, host)) = told.reads {
            self.services.refresh(page, Some(&host));
        }
        if told.words.is_some() {
            self.error = told.words;
        }
    }

    /// "Check status" stands over the page that opened it.
    pub(super) fn show_check_status(&mut self, ctx: &Context) {
        let Some(page) = self.checks.status() else {
            return;
        };
        let agents = &self.agents;
        let sources = checks::of(self.services.feed(page), |one| agents.is_server(one));
        let summary = |device: &str| {
            let report = agents.last_report(device);
            let rights = report.and_then(|report| report.access.as_ref());
            rights.is_some_and(|rights| rights.inbox_chat == Some(false))
        };
        let feed = self.services.feed(Page::Inbox);
        let agent = |source: &checks::Check<'_>| {
            let mut lists = feed.last().filter_map(|(host, report)| match report {
                Report::Inbox(list) if host.id == source.device => Some(list),
                _ => None,
            });
            let mut agents = lists.next()?.agents.iter();
            let reads = |agent: &&ProjectInboxAgent| match source.check.job {
                Some(job) => agent.access.target.job == job,
                None => agent.source == source.check.source,
            };
            Some(agents.find(reads)?.access.clone())
        };
        let known = checks::status::Known {
            summary: &summary,
            agent: &agent,
        };
        match self.checks.show_status(ctx, &sources, &known) {
            Some(checks::status::Next::Geni(suggestion)) => {
                self.select_tab(ctx, Tab::Geni);
                self.geni.suggest_service(suggestion);
            }
            Some(checks::status::Next::Agent(host, access)) => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Inbox));
                self.inbox.open_agent(&host, &access, false);
            }
            None => {}
        }
    }

    /// Takes a sentence with a time that someone sent to Geni.
    pub(super) fn schedule_sentence(&mut self, ctx: &Context, words: String) {
        self.task_feeds.refresh();
        let since = Instant::now();
        self.geni.scheduling = Some(Scheduling::Reading { words, since });
        ctx.request_repaint();
    }

    /// Takes that sentence to its computer, and says in the chat what became
    /// of it.
    pub(super) fn follow_schedule(&mut self, ctx: &Context) {
        task_list::give_back(ctx, self.personal_tasks.as_ref(), &self.task_feeds);
        let Some(scheduling) = self.geni.scheduling.take() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(250));
        // The list doesn't read while Geni is open.
        let free = self.pending.is_none() && self.resume_view.is_none();
        self.geni.scheduling = match scheduling {
            Scheduling::Reading { words, since } => {
                if !self.task_feeds.settled() && since.elapsed() < SETTLES {
                    if free {
                        self.read_tasks(ctx, Instant::now());
                    }
                    Some(Scheduling::Reading { words, since })
                } else {
                    self.save_sentence(words)
                }
            }
            Scheduling::Saving { words, receipt } => {
                if self.task_feeds.saving() {
                    if free {
                        self.read_tasks(ctx, Instant::now());
                    }
                    Some(Scheduling::Saving { words, receipt })
                } else {
                    let problem = self.task_feeds.error.clone();
                    self.geni.scheduled(words, problem.map_or(Ok(receipt), Err));
                    None
                }
            }
        };
    }

    fn save_sentence(&mut self, words: String) -> Option<Scheduling> {
        let agents = &self.agents;
        self.task_feeds.roles(|device| agents.is_server(device));
        let account = togle_session::TaskAccount::Work;
        match task_list::sentence::plan(&self.task_feeds, &words, "", account, None) {
            Ok(planned) => {
                let change = Edit::Create(Box::new(planned.create));
                self.task_feeds.queue(planned.device, change);
                Some(Scheduling::Saving {
                    words,
                    receipt: planned.receipt,
                })
            }
            Err(problem) => {
                self.geni.scheduled(words, Err(problem));
                None
            }
        }
    }

    /// Keeps the answer about the to-dos up to date while Geni shows it.
    pub(super) fn follow_todos(&mut self, ctx: &Context) {
        let Some(task) = self.geni.todos.task() else {
            return;
        };
        let Some(host) = self.geni.live_host().map(str::to_owned) else {
            return;
        };
        ctx.request_repaint_after(Duration::from_secs(1));
        // None until this phone read the computer, and empty once the task is
        // gone from it.
        let found = self
            .task_feeds
            .known()
            .find(|report| report.device == host)
            .map(|report| report.tasks.tasks.iter().find(|row| row.id == task));
        let agents = &self.agents;
        let found = match found {
            None => None,
            Some(None) => Some(None),
            Some(Some(row)) => todo_progress(row, |key| agents.task_agent(&host, key))
                .map(|progress| Some((row.title.as_str(), progress))),
        };
        self.geni.todo_found(found);
        let free = self.pending.is_none() && self.resume_view.is_none();
        if free && self.geni.todos.read_due() {
            self.task_feeds.refresh_host(&host);
            self.read_tasks(ctx, Instant::now());
        }
    }

    /// Closes the form of a task from a message once its computer no longer
    /// shares that message as it did when the form opened.
    pub(super) fn follow_message(&mut self, ctx: &Context) {
        let personal = self.personal_tasks.as_ref();
        if !task_list::from_message(ctx, personal) {
            return;
        }
        let feed = self.services.feed(Page::Inbox);
        task_list::check_message(ctx, personal, |device, access| {
            let mut lists = feed.last().filter(|(at, _)| at.id == device);
            lists.any(|(_, report)| match report {
                Report::Inbox(list) => {
                    let mut items = list.items.iter();
                    items.any(|item| item.access.as_ref() == Some(access))
                }
                Report::Meetings(_) => false,
            })
        });
    }

    /// Draws the form of a task from a message over the Inbox.
    pub(super) fn show_task_from_message(&mut self, ctx: &Context) {
        let vault = Vault::new(self.store.clone());
        let navigation = task_list::show_from_message(
            ctx,
            &self.task_feeds,
            self.personal_tasks.as_mut(),
            |data| vault.save(Record::PersonalTasks, data).is_ok(),
        );
        self.follow_tasks(ctx, navigation);
    }

    /// Opens the form of a new task that comes from a message.
    pub(super) fn make_task(&mut self, ctx: &Context, origin: task_list::Origin) {
        self.task_feeds.refresh_host(&origin.host);
        if !task_list::write_task_from(ctx, self.personal_tasks.as_ref(), origin) {
            // Something in Tasks is not finished yet, so it shows first.
            self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
        }
    }

    /// Opens a task that Geni started, on the page of its computer.
    pub(super) fn open_todo_task(&mut self, ctx: &Context, task: u64) {
        let Some(host) = self.geni.live_host().map(str::to_owned) else {
            return;
        };
        self.open_task(ctx, task_list::Review::Shared(host, task));
    }

    /// A computer added a task that this phone sent it.
    pub(super) fn task_added(
        &mut self,
        ctx: &Context,
        host: &str,
        add: &togle_session::ProjectTaskAdd,
        result: togle_session::ProjectTaskAddResult,
    ) {
        let computer = self.agents.host(host).name.to_owned();
        let vault = Vault::new(self.store.clone());
        // The form stood over its message, and the new task opens in Tasks.
        let made = matches!(result, togle_session::ProjectTaskAddResult::Added { .. });
        let personal = self.personal_tasks.as_ref();
        if made && add.source.is_some() && task_list::sent_from_form(ctx, personal, &add.key) {
            self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
        }
        task_list::added(
            ctx,
            self.personal_tasks.as_mut(),
            (host, &computer),
            add,
            result,
            |data| vault.save(super::Record::PersonalTasks, data).is_ok(),
        );
    }

    pub(super) fn view_schedules(&mut self, ctx: &Context) {
        self.select_tab(ctx, Tab::Project(ProjectPage::Tasks));
        task_list::show_schedules(ctx, self.personal_tasks.as_ref());
    }

    /// Does what the Tasks screen can't do by itself.
    fn follow_tasks(&mut self, ctx: &Context, navigation: Option<task_list::Navigation>) {
        match navigation {
            Some(task_list::Navigation::Change(device, change)) => {
                self.task_feeds.queue(device, change)
            }
            Some(task_list::Navigation::Checks(key, press)) => {
                if let Some(plan) = self.task_feeds.checks.plan(&key) {
                    self.checks.press(press, plan);
                }
            }
            Some(task_list::Navigation::EarlierRuns(device, job)) => {
                self.task_feeds.ask_runs(&device, job);
            }
            Some(task_list::Navigation::Refresh) => self.task_feeds.refresh(),
            Some(task_list::Navigation::Retry) => {
                let vault = Vault::new(self.store.clone());
                if let Some(tasks) = &mut self.personal_tasks {
                    restore_personal_tasks(&vault, tasks);
                }
            }
            Some(task_list::Navigation::OpenSession(link)) => {
                self.open_task_agent(ctx, link);
            }
            Some(task_list::Navigation::Letter(host, access)) => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Inbox));
                if let Some(access) = access {
                    self.inbox.open_letter(&host, &access);
                }
            }
            Some(task_list::Navigation::Sessions) => self.select_tab(ctx, Tab::Agents),
            Some(task_list::Navigation::Geni) => self.select_tab(ctx, Tab::Geni),
            Some(task_list::Navigation::Goal(goal)) => self.open_goal(ctx, &goal),
            Some(task_list::Navigation::Lead(lead)) => self.open_lead(ctx, lead),
            Some(task_list::Navigation::Leads(agent)) => self.team.choose(agent),
            Some(task_list::Navigation::Devices) => {
                self.select_tab(ctx, Tab::Project(ProjectPage::Devices))
            }
            Some(task_list::Navigation::Ask(words)) => {
                self.ask_geni(ctx, words);
            }
            Some(task_list::Navigation::Question(words)) => {
                let taken = self.ask_geni(ctx, words.clone());
                if taken {
                    task_list::asked(ctx, self.personal_tasks.as_ref(), &words);
                }
            }
            None => {}
        }
    }
}

/// How a task that Geni started stands. None until this phone read its agent.
fn todo_progress<'a>(
    task: &PairedProjectTask,
    agent: impl Fn(&str) -> Option<&'a DeviceTask>,
) -> Option<TodoProgress> {
    if task.done {
        return Some(TodoProgress::Ready);
    }
    let linked: Vec<_> = task.agents.iter().filter_map(|key| agent(key)).collect();
    if linked.is_empty() {
        return task.agents.is_empty().then_some(TodoProgress::Waits);
    }
    let stands: Vec<_> = linked
        .iter()
        .map(|agent| TaskStatus::linked(&agent.state, !agent.pending.is_empty()))
        .collect();
    Some(if stands.contains(&TaskStatus::NeedsInput) {
        TodoProgress::Waits
    } else if stands.contains(&TaskStatus::Working) || stands.contains(&TaskStatus::Watching) {
        TodoProgress::Works
    } else {
        TodoProgress::Ready
    })
}

/// The tasks are only on this phone until someone pairs it. Returns whether
/// they want to.
fn unpaired(ui: &mut Ui) -> bool {
    let p = view::colors(ui);
    let line = view::row()
        .gap(8.)
        .pad((5., 6., 5., 17.))
        .px(12.)
        .ink(p.muted)
        .fill(p.list)
        .border_b(1., p.line)
        .kids([
            view::icon(Symbol::Phone, 15.),
            view::text("These tasks are only on this phone.").grow(),
            view::btn(p, view::Look::Text, "Connect this phone").on(()),
        ]);
    !view::show_flow(ui, line).actions.is_empty()
}

/// What went wrong, over a page without margins of its own.
pub(super) fn page_problem(ui: &mut Ui, problem: &str) {
    let side = thread_side(ui.available_width());
    let words = warning(view::colors(ui), problem).m(0.).alert();
    let line = view::block().pad((6., side)).kid(words);
    view::show_flow::<()>(ui, line.id(("problem", problem)));
}
