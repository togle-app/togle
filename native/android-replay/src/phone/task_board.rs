//! The phone's Tasks screen on the shared pages: what its list and the page
//! beside it say, and what a press on them does.
use super::super::goals;
use super::super::task_feeds::{Edit, Feeds, Report, UNCONFIRMED};
use super::{
    AccountTasks, LinkedTask, Navigation, PersonalTasks, Review, Sent, SessionLink, Tab, TaskCopy,
    TaskList, new, plans, rows, send, sentence, shared, valid_title, view_id,
};
use eframe::egui::{self, Id};
use togle_native_reach::DeviceTask;
use togle_native_terminal::{
    pages::{
        accounts,
        choices::{About, Choice, choose},
        jobs::Plan,
        tasks::{self as page, TasksAction},
        tree::ask::{self, Answer, Ask},
    },
    ui::{self, AgentMark, Symbol, TaskStatus, is_agent_report, task_age, updated_age},
    view::{self, State},
};
use togle_session::TaskAccount;

const LOCAL: &str = "This checklist stays on your phone. Only a reviewed copy goes to a computer.";
const GONE: &str = "This session is unavailable. Your task is still here.";
const BRIEF: &str = "Set up a morning briefing";
pub(super) const ADDED: &str = "Added to All as a to-do";
const UNSEEN: &str = "The computer task is unavailable on this phone.";
const GENI: &str = "Open Geni";
const DISMISSED: &str = "Suggestion dismissed";

/// The links under the rows and under a task.
const IMPORT: usize = 0;
const CLEAR: usize = 1;

fn search_field() -> Id {
    Id::new("phone-task-search")
}

/// Where a task stands, and the words for it.
pub(super) fn stands(status: TaskStatus) -> (State, &'static str) {
    let state = match status {
        TaskStatus::NeedsInput | TaskStatus::Failed => State::Waiting,
        TaskStatus::Working => State::Working,
        TaskStatus::Watching => State::Watching,
        TaskStatus::Ready => State::Ready,
        TaskStatus::Open => State::Todo,
        TaskStatus::Resolved => State::Done,
        TaskStatus::Stopped => State::Idle,
        TaskStatus::Offline => State::Offline,
    };
    (state, status.summary())
}

/// Where "Open Geni" goes: to the Geni session that has this agent, to a list
/// of them when there are several, or else to the goal that runs this shared
/// task.
pub(in crate::phone) fn to_geni(
    feeds: &Feeds,
    agent: Option<(&str, &str)>,
    shared: Option<(&str, u64)>,
) -> Option<Navigation> {
    if let Some((host, key)) = agent {
        match feeds.leads_of(host, key).as_slice() {
            [] => {}
            [lead] => return Some(Navigation::Lead(*lead)),
            _ => {
                return Some(Navigation::Leads(SessionLink {
                    host: host.to_owned(),
                    session: key.to_owned(),
                }));
            }
        }
    }
    let (host, id) = shared?;
    let report = feeds.known().find(|report| report.device == host)?;
    goals::of_task(report.tasks.plans.as_ref(), host, id).map(Navigation::Goal)
}

/// Whether the task is in what that computer shares with this phone now.
fn on_computer(reports: &[Report<'_>], host: &str, id: u64) -> bool {
    let mut reports = reports.iter().filter(|report| report.device == host);
    reports.any(|report| report.tasks.tasks.iter().any(|task| task.id == id))
}

fn name(review: &Review) -> String {
    match review {
        Review::Personal(id) => format!("phone {id}"),
        Review::Shared(host, id) => format!("shared {id} {host}"),
    }
}

fn named(key: &str) -> Option<Review> {
    if let Some(id) = key.strip_prefix("phone ") {
        return id.parse().ok().map(Review::Personal);
    }
    let (id, host) = key.strip_prefix("shared ")?.split_once(' ')?;
    Some(Review::Shared(host.to_owned(), id.parse().ok()?))
}

fn symbol(server: bool) -> Symbol {
    if server {
        Symbol::Server
    } else {
        Symbol::Monitor
    }
}

/// A page without a conversation. The caller adds what it has beyond this.
pub(super) fn bare<'a>(key: String, device: (Symbol, String), title: String) -> page::Task<'a> {
    page::Task {
        key,
        bar: page::Bar {
            device,
            agent: (None, String::new()),
            place: None,
            open: None,
            more: true,
            dot: false,
        },
        title,
        text: String::new(),
        state: State::Todo,
        words: State::Todo.name().into(),
        phase: 0.,
        age: String::new(),
        links: Vec::new(),
        turns: Vec::new(),
        choices: Default::default(),
        progress: None,
        warning: None,
        decision: None,
        foot: None,
        screen: None,
        stick: false,
        away: false,
        jump: None,
    }
}

/// The program and the account of an agent, for the bar over its task.
pub(super) fn agent_name(agent: &DeviceTask) -> (Option<AgentMark>, String) {
    let account = agent.profile_label.clone();
    let program = AgentMark::reported(&agent.agent);
    (program, account.unwrap_or_else(|| agent.agent.clone()))
}

impl TaskList {
    pub(in crate::phone) fn load(ctx: &egui::Context, personal: Option<&PersonalTasks>) -> Self {
        ctx.data(|data| data.get_temp(view_id(personal)))
            .unwrap_or_default()
    }

    pub(in crate::phone) fn store(self, ctx: &egui::Context, personal: Option<&PersonalTasks>) {
        ctx.data_mut(|data| data.insert_temp(view_id(personal), self));
    }

    /// Whether one entry has its page open in place of the list.
    pub(in crate::phone) fn opened(&self) -> bool {
        self.review_key().is_some()
            || self.suggestion.is_some()
            || self.plan.is_some()
            || self.source.is_some()
    }

    /// Back to the list, which keeps its tab, search and filter.
    pub(super) fn close(&mut self) {
        self.selected = None;
        self.shared = Default::default();
        self.suggestion = None;
        self.plan = None;
        self.source = None;
        self.plan_review = None;
        self.plan_details = false;
        self.more = false;
        self.edit = None;
        self.confirm_remove = false;
        self.send = None;
    }

    /// Closes a page whose entry is no longer there.
    pub(in crate::phone) fn settle(&mut self, feeds: &Feeds, personal: Option<&PersonalTasks>) {
        if let Some(id) = self.selected
            && personal.is_some_and(|list| list.available() && list.task(id).is_none())
        {
            self.close();
        }
        self.give_back(feeds);
        // A saved page names its device and task only. Wait for the first
        // fresh report before deciding that the task is gone.
        if let Some((host, id)) = &self.shared.selected
            && feeds.checked(host)
            && !self.shared.editor.editing()
            && !feeds.reports().iter().any(|report| {
                report.device == host && report.tasks.tasks.iter().any(|t| t.id == *id)
            })
        {
            self.close();
        }
        if let Some((host, job)) = &self.plan
            && feeds.checked(host)
            && !feeds.saving()
            && plans::find(&feeds.reports(), host, *job).is_none()
        {
            self.close();
        }
        // Its computer keeps the source while it is away, and names it no
        // more after the checks ended.
        if let Some(key) = &self.source
            && feeds.checks.plan(key).is_none()
        {
            self.close();
        }
    }

    /// A new schedule is on its way to its computer.
    pub(super) fn saves_schedule(&self, feeds: &Feeds) -> bool {
        let new = matches!(self.sent, Some(Sent::Box { .. } | Sent::Form { .. }));
        new && feeds.saving()
    }

    /// The computer has the change. Only now anything says that it is done.
    pub(super) fn confirmed(&mut self, ctx: &egui::Context, sent: Sent) {
        match sent {
            Sent::Box { receipt, .. } | Sent::Form { receipt, .. } => self.say(ctx, &receipt),
            Sent::Removal(host, job) => {
                if self.plan == Some((host, job)) {
                    self.close();
                }
                self.say(ctx, "Schedule removed");
            }
        }
    }

    /// Nothing is on its way anymore and no computer confirmed the change, so
    /// its words come back.
    pub(super) fn give_back(&mut self, feeds: &Feeds) {
        if feeds.saving() {
            return;
        }
        match self.sent.take() {
            Some(Sent::Box { words, .. }) => {
                // What someone wrote since then stays below them.
                self.asked = match self.asked.trim() {
                    "" => words,
                    newer => format!("{words}\n{newer}"),
                };
                let unknown = feeds.error.is_none();
                self.refused = unknown.then(|| UNCONFIRMED.to_owned());
            }
            Some(Sent::Form { form, .. }) => {
                let problem = feeds.error.as_deref().unwrap_or(UNCONFIRMED);
                self.returned = Some(form.again(problem));
            }
            // Its page is still open and says what went wrong.
            Some(Sent::Removal(..)) => self.said = None,
            None => {}
        }
        if self.returned.is_some() && !self.editing() {
            self.new_task = self.returned.take();
        }
    }

    pub(in crate::phone) fn list<'a, 'b>(
        &mut self,
        query: &'a mut String,
        feeds: &Feeds,
        personal: Option<&PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
    ) -> page::List<'a> {
        let reports = feeds.reports();
        let words = query.trim().to_lowercase();
        let filtered = self.filter.filter_id(&words).is_some();
        let visible = self.filter.visible(&reports);
        let mut links = Vec::new();
        let mut note = None;
        let mut selected = self.review_key().map(|review| name(&review));
        let groups = match self.tab {
            Tab::All => {
                let groups = self.tasks(&words, &reports, personal, agent);
                if let Some(list) = personal.filter(|_| self.filter.local()) {
                    if list.available() {
                        links.push(("Import phone tasks", TasksAction::Link(IMPORT)));
                    }
                    if !list.items().is_empty() {
                        links.push(("Clear list", TasksAction::Link(CLEAR)));
                    }
                }
                groups
            }
            Tab::Suggested => {
                selected = self.suggestion.clone();
                note = shared::unasked(&visible);
                let ideas = shared::ideas(&visible, &words, personal);
                let rows: Vec<_> = ideas
                    .into_iter()
                    .map(|idea| page::Row {
                        key: idea.key,
                        mark: page::Mark::Icon(
                            idea.service.map_or(Symbol::Inbox, accounts::symbol),
                        ),
                        title: idea.title,
                        state: None,
                        detail: idea.source,
                        time: String::new(),
                        away: 0.,
                    })
                    .collect();
                if personal.is_none() {
                    note = Some("Sign in to review suggestions.".into());
                }
                self.fold(&words, group("Inbox", rows))
            }
            Tab::Scheduled => {
                selected = self.scheduled();
                links.push(("Schedule a daily brief", TasksAction::Brief));
                let groups = self.schedules(feeds, &visible, &words, self.filter.enabled);
                self.fold(&words, groups)
            }
        };
        let problem = personal
            .and_then(PersonalTasks::save_error)
            .map(str::to_owned);
        let retry = personal.is_some_and(|list| !list.available());
        let offline: Vec<_> = feeds.offline().collect();
        let note = match () {
            () if retry => problem.map(|words| page::Notice {
                words,
                button: Some("Try again".into()),
            }),
            () if feeds.error.is_some() || problem.is_some() => {
                feeds.error.clone().or(problem).map(|words| page::Notice {
                    words,
                    button: None,
                })
            }
            () if !offline.is_empty() => Some(page::Notice {
                words: format!("Reconnecting to {}", offline.join(", ")),
                button: Some("Retry".into()),
            }),
            () => note.map(|words| page::Notice {
                words,
                button: None,
            }),
        };
        let none = if filtered {
            match self.tab {
                Tab::All => "No matching tasks",
                Tab::Suggested => "No matching suggestions",
                Tab::Scheduled => "No matching schedules",
            }
        } else {
            self.page_tab().empty()
        };
        let found = !reports.is_empty() || !feeds.checks.plans.is_empty();
        let choice = (found || self.filter.active()).then(|| self.limits(feeds));
        let search = self.searching.then(|| page::Search {
            id: search_field(),
            words: query,
            focused: false,
        });
        page::List {
            tab: self.page_tab(),
            managing: false,
            devices: choice,
            search,
            limits: self.tab != Tab::Suggested,
            request: None,
            note,
            groups,
            selected,
            reveal: false,
            none: Some(page::Nothing {
                words: none.into(),
                clear: filtered,
            }),
            links,
        }
    }

    /// The row of the open schedule.
    pub(super) fn scheduled(&self) -> Option<String> {
        let plan = self.plan.as_ref();
        let plan = plan.map(|(host, id)| plans::name(host, *id));
        plan.or_else(|| self.source.as_ref().map(plans::key))
    }

    /// What the list is limited to. A computer can share its background agents
    /// and no tasks.
    pub(super) fn limits(&self, feeds: &Feeds) -> String {
        let reports = feeds.reports();
        let checks = &feeds.checks.plans;
        self.filter.label(|device| {
            let read = |plan: &Plan| plans::device(plan) == Some(device) && plan.access.is_none();
            reports.iter().any(|report| report.device == device) || checks.iter().any(read)
        })
    }

    /// The schedules of the chosen computers that the search leaves, with the
    /// checks of their background agents.
    pub(super) fn schedules(
        &self,
        feeds: &Feeds,
        visible: &[&Report<'_>],
        words: &str,
        enabled: Option<bool>,
    ) -> Vec<page::Group> {
        let checks = feeds.checks.plans.iter();
        let checks = checks.filter(|plan| self.filter.includes(plans::device(plan)));
        plans::groups(visible, checks, words, enabled)
    }

    /// Closes the groups that someone closed. A search or a filter shows what
    /// matches in them too.
    fn fold(&self, words: &str, groups: impl IntoIterator<Item = page::Group>) -> Vec<page::Group> {
        let folds = self.filter.filter_id(words).is_none();
        let groups = groups.into_iter().map(|mut group| {
            let open = !folds || !self.folded.contains(&group.key);
            group.open = folds.then_some(open);
            if !open {
                group.rows.clear();
            }
            group
        });
        groups.collect()
    }

    pub(super) fn page_tab(&self) -> page::Tab {
        match self.tab {
            Tab::All => page::Tab::All,
            Tab::Suggested => page::Tab::Suggested,
            Tab::Scheduled => page::Tab::Scheduled,
        }
    }

    /// The open tasks and the finished ones, newest change first.
    fn tasks<'b>(
        &mut self,
        words: &str,
        reports: &[Report<'_>],
        personal: Option<&PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
    ) -> Vec<page::Group> {
        let items = personal.map_or(&[][..], PersonalTasks::items);
        let mut found = rows::collect(reports, items, agent);
        rows::observe(&mut self.history, &mut found);
        let (open, done) = rows::groups(found, &self.filter, words);
        let now = wall_millis();
        let said = |rows: Vec<rows::Row>| {
            rows.into_iter()
                .map(|row| {
                    let key = name(&row.review());
                    let (state, status) = stands(row.activity.status);
                    page::Row {
                        mark: page::Mark::State(state, view::phase(&key)),
                        title: row.title().to_owned(),
                        state: Some((state, status.to_owned())),
                        detail: row.device().to_owned(),
                        time: task_age(row.activity.updated_at, now).unwrap_or_default(),
                        away: 0.,
                        key,
                    }
                })
                .collect::<Vec<_>>()
        };
        let groups = [("Open", said(open)), ("Done", said(done))];
        let groups = groups
            .into_iter()
            .filter_map(|(name, rows)| group(name, rows));
        self.fold(words, groups)
    }

    /// The page of the open entry, without a conversation.
    pub(in crate::phone) fn detail<'b>(
        &self,
        feeds: &Feeds,
        personal: Option<&PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
    ) -> page::Detail<'static> {
        let reports = feeds.reports();
        let found = match () {
            () if self.plan.is_some() => self.plan.as_ref().and_then(|(host, id)| {
                plans::page(
                    &reports,
                    host,
                    *id,
                    feeds.older(host, *id),
                    feeds.reading_runs(host, *id),
                    self.plan_review.as_ref(),
                    self.plan_details,
                )
                .map(|mut page| {
                    page.warning = feeds.error.clone().or(page.warning);
                    page::Detail::Plan(Box::new(page))
                })
            }),
            () if self.source.is_some() => self
                .source
                .as_ref()
                .and_then(|key| plans::source(&feeds.checks, key))
                .map(|page| page::Detail::Source(Box::new(page))),
            () if self.suggestion.is_some() => {
                let visible = self.filter.visible(&reports);
                let ideas = shared::ideas(&visible, "", personal);
                let idea = ideas
                    .into_iter()
                    .find(|idea| Some(&idea.key) == self.suggestion.as_ref());
                idea.map(|idea| {
                    let reason = idea.reason();
                    page::Detail::Suggestion(Box::new(page::Suggestion {
                        key: idea.key,
                        device: (symbol(idea.server), idea.device),
                        place: None,
                        title: idea.title,
                        reason,
                        meeting: Some(page::Origin {
                            symbol: Symbol::Mail,
                            title: idea.source,
                            account: idea.account,
                        }),
                        allowed: personal.is_some_and(PersonalTasks::available),
                        note: match &idea.there {
                            Ok(_) => {
                                "This adds a to-do to All. You decide when to start it.".into()
                            }
                            Err(why) => format!("This adds a to-do on this phone. {why}"),
                        },
                    }))
                })
            }
            () => self
                .task_page(feeds, &reports, personal, agent)
                .map(|task| page::Detail::Task(Box::new(task))),
        };
        found.unwrap_or(page::Detail::Empty)
    }

    /// The page of a task whose agent this phone can't show.
    fn task_page<'b>(
        &self,
        feeds: &Feeds,
        reports: &[Report<'_>],
        personal: Option<&PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
    ) -> Option<page::Task<'static>> {
        let review = self.review_key()?;
        let key = name(&review);
        let mut task = match &review {
            Review::Personal(id) => {
                let item = personal?.task(*id)?;
                let device = (Symbol::Lock, "This phone".to_owned());
                let mut task = bare(key, device, item.title.clone());
                task.text = LOCAL.into();
                if let Some(source) = &item.source {
                    task.links
                        .push((Symbol::Mail, format!("Source · {source}")));
                }
                match &item.link {
                    Some(link) if agent(&link.host, &link.session).is_none() => {
                        task.warning = Some(GONE.into());
                    }
                    Some(_) => task.bar.open = Some("Open agent".into()),
                    None => {}
                }
                match &item.copy {
                    Some(TaskCopy {
                        host, id: Some(id), ..
                    }) if on_computer(reports, host, *id) => {
                        task.links
                            .push((Symbol::Tasks, "Open computer task".into()));
                    }
                    Some(TaskCopy { id: Some(_), .. }) => {
                        task.text = format!("{LOCAL}\n\n{UNSEEN}");
                    }
                    _ if item.link.is_none() && !item.done => {
                        task.links
                            .push((Symbol::Monitor, "Send to computer".into()));
                    }
                    _ => {}
                }
                finish(&mut task, item.done, true);
                task
            }
            Review::Shared(host, id) => {
                let report = reports.iter().find(|report| report.device == host)?;
                let shared = report.tasks.tasks.iter().find(|task| task.id == *id)?;
                let device = (symbol(report.server), report.name.to_owned());
                let mut task = bare(key, device, shared.title.clone());
                let linked = match shared.agents.as_slice() {
                    [session] => agent(host, session),
                    _ => None,
                };
                if let Some(linked) = linked.filter(|row| row.remote_terminal) {
                    task.bar.agent = agent_name(linked);
                    task.bar.open = Some("Open agent".into());
                }
                let writable = shared.revision.is_some();
                if !writable {
                    task.warning = Some("This task is read only on this device.".into());
                }
                finish(&mut task, shared.done, writable);
                plan_first(&mut task, feeds, host, *id);
                task
            }
        };
        if self.page_to_geni(feeds, personal).is_some() {
            task.bar.open = Some(GENI.into());
            // The menu of a shared task still leads to its agent.
            task.bar.more |= matches!(review, Review::Shared(..));
        }
        if let Some(status) = linked_status(&review, reports, personal, agent) {
            let (state, words) = stands(status);
            (task.state, task.words) = (state, words.to_owned());
            // An agent that works has to finish first.
            if status == TaskStatus::Working {
                task.decision = None;
            }
        }
        Some(task)
    }

    /// Where "Open Geni" goes from the task on the page.
    fn page_to_geni(&self, feeds: &Feeds, personal: Option<&PersonalTasks>) -> Option<Navigation> {
        match self.review_key()? {
            Review::Personal(id) => {
                let link = personal?.task(id)?.link.as_ref()?;
                to_geni(feeds, Some((&link.host, &link.session)), None)
            }
            Review::Shared(host, id) => {
                let report = feeds.known().find(|report| report.device == host)?;
                let task = report.tasks.tasks.iter().find(|task| task.id == id)?;
                let agent = match task.agents.as_slice() {
                    [key] => Some((host.as_str(), key.as_str())),
                    _ => None,
                };
                to_geni(feeds, agent, Some((&host, id)))
            }
        }
    }

    /// What a press on the list or on a page without a conversation does.
    pub(in crate::phone) fn apply<'b>(
        &mut self,
        ctx: &egui::Context,
        action: TasksAction,
        feeds: &Feeds,
        personal: Option<&mut PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<Navigation> {
        match action {
            TasksAction::Tab(tab) => {
                self.close();
                self.filter = Default::default();
                self.folded.clear();
                self.searching = false;
                self.query.clear();
                self.tab = match tab {
                    page::Tab::All => Tab::All,
                    page::Tab::Suggested => Tab::Suggested,
                    page::Tab::Scheduled => Tab::Scheduled,
                };
            }
            TasksAction::Search => {
                self.searching = !self.searching;
                self.query.clear();
                if self.searching {
                    ctx.memory_mut(|memory| memory.request_focus(search_field()));
                }
            }
            TasksAction::Manage => self.managing = !self.managing,
            TasksAction::Filter => self.filter.open = true,
            TasksAction::Clear => {
                self.filter = Default::default();
                self.query.clear();
            }
            TasksAction::New => self.new_task = Some(Default::default()),
            TasksAction::Brief => return Some(Navigation::Ask(BRIEF.into())),
            TasksAction::Browse => return Some(Navigation::Sessions),
            TasksAction::Geni => return Some(Navigation::Geni),
            TasksAction::Fold(group) => {
                if !self.folded.remove(&group) {
                    self.folded.insert(group);
                }
            }
            TasksAction::Row(key) => self.choose(&key),
            TasksAction::RowMenu(key) => {
                self.choose(&key);
                self.more = self.review_key().is_some();
            }
            TasksAction::Note => {
                return Some(
                    if personal.as_deref().is_some_and(|list| !list.available()) {
                        Navigation::Retry
                    } else {
                        Navigation::Refresh
                    },
                );
            }
            TasksAction::Back => self.close(),
            TasksAction::More => self.more = true,
            TasksAction::Agent => {
                if let Some(geni) = self.page_to_geni(feeds, personal.as_deref()) {
                    return Some(geni);
                }
                let reports = feeds.reports();
                let link = self.agent_link(&reports, personal.as_deref(), agent);
                return link.map(Navigation::OpenSession);
            }
            TasksAction::Link(IMPORT) if !self.opened() => {
                if let Some(list) = personal {
                    list.start_import();
                }
            }
            TasksAction::Link(CLEAR) if !self.opened() => self.confirm_clear = true,
            TasksAction::Link(at) => self.task_link(at, feeds, personal.as_deref()),
            TasksAction::Decide => return self.decide(feeds, personal, save),
            TasksAction::Press(press) => {
                let reports = feeds.reports();
                let visible = self.filter.visible(&reports);
                let ideas = shared::ideas(&visible, "", personal.as_deref());
                let idea = ideas
                    .into_iter()
                    .find(|idea| Some(&idea.key) == self.suggestion.as_ref());
                if press == 1 {
                    return idea.map(|idea| Navigation::Letter(idea.host, idea.letter));
                }
                // The first button adds it, the last one dismisses it.
                if press == 0
                    && let Some(idea) = &idea
                    && let Ok(add) = &idea.there
                {
                    // Its computer answers before the suggestion goes.
                    let free = !feeds.saving();
                    let change = Edit::Add(add.clone());
                    return free.then(|| Navigation::Change(idea.host.clone(), change));
                }
                if let (Some(idea), Some(list)) = (idea, personal)
                    && shared::decide(list, &idea, press == 0, save)
                {
                    self.suggestion = None;
                    self.say(ctx, if press == 0 { ADDED } else { DISMISSED });
                }
            }
            TasksAction::Plan(press) => return plans::press(self, ctx, press, feeds),
            TasksAction::Request(_) => return self.schedule_asked(feeds),
            _ => {}
        }
        None
    }

    /// Saves what the box over the schedules asks for, in one step.
    fn schedule_asked(&mut self, feeds: &Feeds) -> Option<Navigation> {
        let words = self.asked.trim();
        if words.is_empty() || feeds.saving() {
            return None;
        }
        match sentence::plan(feeds, words, "", TaskAccount::Work, None) {
            Ok(planned) => {
                self.sent = Some(Sent::Box {
                    words: std::mem::take(&mut self.asked),
                    receipt: planned.receipt.line,
                });
                self.refused = None;
                let change = Edit::Create(Box::new(planned.create));
                Some(Navigation::Change(planned.device, change))
            }
            Err(problem) => {
                self.refused = Some(problem);
                None
            }
        }
    }

    pub(super) fn choose(&mut self, key: &str) {
        let tab = self.tab;
        self.close();
        match tab {
            Tab::All => match named(key) {
                Some(Review::Personal(id)) => self.selected = Some(id),
                Some(Review::Shared(host, id)) => self.shared.selected = Some((host, id)),
                None => {}
            },
            Tab::Suggested => self.suggestion = Some(key.to_owned()),
            Tab::Scheduled => {
                self.plan = plans::named(key);
                self.source = plans::checks_named(key);
            }
        }
    }

    /// The agent of the open task, while its page or terminal can open.
    fn agent_link<'b>(
        &self,
        reports: &[Report<'_>],
        personal: Option<&PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
    ) -> Option<SessionLink> {
        let link = match self.review_key()? {
            Review::Personal(id) => personal?.task(id)?.link.clone()?,
            Review::Shared(host, id) => {
                let report = reports.iter().find(|report| report.device == host)?;
                let task = report.tasks.tasks.iter().find(|task| task.id == id)?;
                let [session] = task.agents.as_slice() else {
                    return None;
                };
                SessionLink {
                    session: session.clone(),
                    host,
                }
            }
        };
        agent(&link.host, &link.session).map(|_| link)
    }

    /// A link below a private task: its copy on a computer, or the box that
    /// makes one. The message that it came from is only named.
    fn task_link(&mut self, at: usize, feeds: &Feeds, personal: Option<&PersonalTasks>) {
        let Some(task) = self.selected.and_then(|id| personal?.task(id)) else {
            return;
        };
        if at < usize::from(task.source.is_some()) {
            return;
        }
        match &task.copy {
            Some(TaskCopy {
                host, id: Some(id), ..
            }) if on_computer(&feeds.reports(), host, *id) => {
                let chosen = (host.clone(), *id);
                self.close();
                self.shared.selected = Some(chosen);
            }
            _ if task.link.is_none() && !task.done => {
                self.send = Some(send::Form::new(task.id, &task.title));
            }
            _ => {}
        }
    }

    /// Marks the open task as done, or opens it again.
    fn decide(
        &mut self,
        feeds: &Feeds,
        personal: Option<&mut PersonalTasks>,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<Navigation> {
        match self.review_key() {
            Some(Review::Personal(id)) => {
                if let Some(list) = personal {
                    let done = list.task(id).is_some_and(|task| task.done);
                    list.set_done(id, !done, save);
                }
            }
            Some(Review::Shared(host, id)) if !feeds.saving() => {
                let reports = feeds.reports();
                let report = reports.iter().find(|report| report.device == host);
                let change = report
                    .and_then(|report| report.tasks.tasks.iter().find(|task| task.id == id))
                    .and_then(|task| {
                        task.change(togle_session::ProjectTaskEdit::SetDone { done: !task.done })
                    });
                return change.map(|change| Navigation::Change(host, Edit::from(change)));
            }
            _ => {}
        }
        None
    }

    /// Words at the bottom of the screen about what just happened.
    pub(super) fn say(&mut self, ctx: &egui::Context, words: &str) {
        let now = ctx.input(|input| input.time);
        self.said = Some((words.to_owned(), now));
    }

    pub(in crate::phone) fn show_words(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if let Some((words, at)) = &self.said {
            if now - at < view::note_stays(false).as_secs_f64() {
                view::toast(ctx, true, words, None, ());
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            } else {
                self.said = None;
            }
        }
    }
}

/// The state of a task as its own list has it, and its button.
fn finish(task: &mut page::Task<'_>, done: bool, writable: bool) {
    if done {
        (task.state, task.words) = (State::Done, State::Done.name().into());
        task.decision = Some((page::Decision::Reopen, writable));
    } else {
        task.decision = Some((page::Decision::Done, writable));
    }
}

/// While a plan of the computer leads the task, its button waits and the page
/// says why.
pub(in crate::phone) fn plan_first(task: &mut page::Task<'_>, feeds: &Feeds, host: &str, id: u64) {
    let mut reports = feeds.known().filter(|report| report.device == host);
    let planned = reports.any(|report| {
        let plans = report.tasks.plans.as_ref();
        plans.is_some_and(|plans| plans.keep(id))
    });
    if planned && let Some((_, can)) = &mut task.decision {
        *can = false;
        task.warning = Some(togle_session::plans::KEEPS.into());
    }
}

fn linked_status<'b>(
    review: &Review,
    reports: &[Report<'_>],
    personal: Option<&PersonalTasks>,
    agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
) -> Option<TaskStatus> {
    let (done, row) = match review {
        Review::Personal(id) => {
            let item = personal?.task(*id)?;
            let link = item.link.as_ref()?;
            (item.done, agent(&link.host, &link.session)?)
        }
        Review::Shared(host, id) => {
            let report = reports.iter().find(|report| report.device == host)?;
            let task = report.tasks.tasks.iter().find(|task| task.id == *id)?;
            let [session] = task.agents.as_slice() else {
                return None;
            };
            (task.done, agent(host, session)?)
        }
    };
    let shown = (row.can_read || row.remote_terminal) && is_agent_report(&row.agent, row.can_read);
    (shown && !done).then(|| TaskStatus::linked(&row.state, !row.pending.is_empty()))
}

fn group(name: &str, rows: Vec<page::Row>) -> Option<page::Group> {
    (!rows.is_empty()).then(|| page::Group {
        key: name.to_owned(),
        name: name.to_owned(),
        count: rows.len(),
        open: None,
        rows,
    })
}

fn wall_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl TaskList {
    pub(in crate::phone) fn managing(&self) -> bool {
        self.managing
    }

    pub(in crate::phone) fn query(&self) -> &str {
        &self.query
    }

    pub(in crate::phone) fn keep_query(&mut self, query: String) {
        self.query = query;
    }

    /// The page of a task with an agent, without its conversation.
    pub(in crate::phone) fn linked_page(
        &self,
        linked: &LinkedTask,
        agent: &DeviceTask,
        (host, server): (&str, bool),
        status: TaskStatus,
        (enabled, geni): (bool, bool),
    ) -> page::Task<'static> {
        let key = self.review_key().map(|review| name(&review));
        let device = (symbol(server), host.to_owned());
        let mut task = bare(key.unwrap_or_default(), device, linked.title.clone());
        task.bar.agent = agent_name(agent);
        let open = if geni { GENI } else { "Open agent" };
        task.bar.open = Some(open.into());
        task.bar.more = linked.options || geni;
        let (state, words) = stands(status);
        (task.state, task.words) = (state, words.to_owned());
        task.phase = view::phase(&linked.link.session);
        task.age = updated_age(agent.updated_at, wall_millis());
        let decision = match status {
            _ if linked.done => Some(page::Decision::Reopen),
            // An agent that works has to finish first.
            TaskStatus::Working => None,
            _ => Some(page::Decision::Done),
        };
        task.decision = decision.map(|one| (one, linked.writable && enabled));
        if !agent.can_read {
            task.warning = Some("Open the agent to use its terminal.".into());
        }
        task.stick = true;
        task.away = self.away;
        task.jump = self.to_end.then_some(page::Jump::End);
        task
    }

    /// Where the conversation stood in this frame.
    pub(in crate::phone) fn watched(&mut self, away: bool) {
        self.away = away;
        self.to_end = false;
    }

    /// Takes the conversation to its newest message.
    pub(in crate::phone) fn latest(&mut self) {
        self.to_end = true;
    }

    /// Goes back to the list from the open page.
    pub(in crate::phone) fn back(&mut self) {
        self.close();
    }
}

/// Draws the list, or the page of one entry in its place.
pub(in crate::phone) fn draw(
    ui: &mut egui::Ui,
    list: page::List<'_>,
    detail: page::Detail<'_>,
    open: bool,
) -> view::Seen<TasksAction> {
    let palette = view::colors(ui);
    let area = ui.available_rect_before_wrap();
    let room = page::Room {
        window: ui.ctx().content_rect().size(),
        width: area.width(),
        narrow: true,
        phone: true,
        geni: false,
        chosen: None,
    };
    let page = page::Page { list, detail, open };
    view::show(ui, area, page::tasks(palette, page, room))
}

impl TaskList {
    /// The sheets and dialogs that stand over the list or a page.
    pub(in crate::phone) fn dialogs<'b>(
        &mut self,
        ctx: &egui::Context,
        feeds: &Feeds,
        mut personal: Option<&mut PersonalTasks>,
        agent: &impl Fn(&str, &str) -> Option<&'b DeviceTask>,
        save: &mut impl FnMut(&str) -> bool,
    ) -> Option<Navigation> {
        let id = view_id(personal.as_deref());
        let reports = feeds.reports();
        let mut navigation = None;
        if self.linked.is_some() {
            self.review_linked(ctx, id, feeds, personal.as_deref());
        }
        if self.launcher.active() {
            let computers = self.filter.computers(&reports);
            navigation = self.launcher.show(ctx, id, &computers, feeds);
        } else {
            if self.filter.open {
                let items = personal.as_deref().map_or(&[][..], PersonalTasks::items);
                let found = rows::collect(&reports, items, agent);
                let checks = feeds.checks.plans.iter();
                let checks =
                    checks.filter_map(|plan| Some((plans::device(plan)?, &*plan.computer)));
                self.filter
                    .sheet(ctx, &reports, &checks.collect::<Vec<_>>(), self.tab, &found);
            }
            if let Some(list) = personal.as_deref_mut() {
                self.clear_list(ctx, list, save);
                self.personal_menu(ctx, id, list, save);
            }
            if self.shared.selected.is_some() {
                let title = |host: &str, key: &str| agent(host, key).map(|row| row.title.as_str());
                let chosen = self.shared.review(ctx, id, feeds, title, &mut self.more);
                navigation = chosen.or(navigation);
            }
            let made = new::show(self, ctx, feeds, personal.as_deref_mut(), save);
            navigation = made.or(navigation);
            let sent = send::show(self, ctx, feeds, personal, save);
            navigation = sent.or(navigation);
            if self.tab == Tab::Scheduled {
                let chosen = plans::steps(self, ctx, feeds);
                navigation = chosen.or(navigation);
            }
        }
        self.show_words(ctx);
        // The phone's back button leaves a page for the list.
        if (self.opened() || self.managing) && !self.editing() && !self.more && ui::take_back(ctx) {
            self.close();
            self.managing = false;
            ctx.request_repaint();
        }
        navigation
    }

    fn clear_list(
        &mut self,
        ctx: &egui::Context,
        personal: &mut PersonalTasks,
        save: &mut impl FnMut(&str) -> bool,
    ) {
        if !self.confirm_clear {
            return;
        }
        let words = match personal.items().len() {
            1 => "This removes 1 task from this phone.".to_owned(),
            count => format!("This removes {count} tasks from this phone."),
        };
        let page = asks("Clear the list?", words, "Clear list", personal);
        self.confirm_clear = match ask::show(ctx, &mut { page }) {
            None => true,
            Some(Answer::Close) => false,
            Some(Answer::Yes) => {
                let clear = |list: &mut AccountTasks| {
                    list.items.clear();
                    true
                };
                !personal.edit(clear, &mut *save)
            }
        };
    }

    /// What else someone can do with a task of this phone.
    fn personal_menu(
        &mut self,
        ctx: &egui::Context,
        id: Id,
        personal: &mut PersonalTasks,
        save: &mut impl FnMut(&str) -> bool,
    ) {
        let Some(selected) = self.selected.filter(|_| self.more) else {
            return;
        };
        let Some(task) = personal.task(selected).cloned() else {
            self.close();
            return;
        };
        if let Some(title) = self.edit.take() {
            let mut page = Ask {
                ready: valid_title(&title),
                field: Some(("Task name".into(), title)),
                danger: false,
                ..asks("Edit task", String::new(), "Save", personal)
            };
            let answer = ask::show(ctx, &mut page);
            let title = page.field.map(|(_, title)| title).unwrap_or_default();
            let stays = match answer {
                None => true,
                Some(Answer::Close) => false,
                Some(Answer::Yes) => {
                    let name = title.trim().to_owned();
                    let rename = |list: &mut AccountTasks| {
                        let item = list.items.iter_mut().find(|item| item.id == selected);
                        item.map(|item| item.title = name).is_some()
                    };
                    !personal.edit(rename, &mut *save)
                }
            };
            self.more = stays;
            self.edit = stays.then_some(title);
            return;
        }
        if self.confirm_remove {
            let words = format!("“{}” leaves the list on this phone.", task.title);
            let page = asks("Remove this task?", words, "Remove task", personal);
            let stays = match ask::show(ctx, &mut { page }) {
                None => true,
                Some(Answer::Close) => false,
                Some(Answer::Yes) => {
                    let remove = |list: &mut AccountTasks| {
                        list.items.retain(|item| item.id != selected);
                        true
                    };
                    !personal.edit(remove, &mut *save)
                }
            };
            (self.more, self.confirm_remove) = (stays, stays);
            return;
        }
        let mut choices = Vec::new();
        if task.link.is_none() && !task.done {
            let start = Choice::new(Symbol::Play, "Start with an agent", Act::Start);
            choices.push(start);
        }
        choices.push(Choice::new(Symbol::Pencil, "Edit task", Act::Edit));
        choices.push(Choice::new(Symbol::Trash, "Remove task", Act::Remove).danger());
        let about = About {
            title: "Task options",
            words: "",
            problem: personal.save_error(),
        };
        let id = id.with(("phone-task-menu", selected));
        match choose(ctx, id, about, choices, Act::Close) {
            None => return,
            Some(Act::Start) => {
                self.launcher.open_personal(task.id, &task.title);
                self.more = false;
            }
            Some(Act::Edit) => self.edit = Some(task.title),
            Some(Act::Remove) => self.confirm_remove = true,
            Some(Act::Close) => self.more = false,
        }
        ctx.request_repaint();
    }
}

/// What someone chooses from the menu of a task of this phone.
enum Act {
    Start,
    Edit,
    Remove,
    Close,
}

/// A question about the tasks of this phone, with what went wrong last.
fn asks(title: &str, words: String, yes: &str, personal: &PersonalTasks) -> Ask {
    Ask {
        title: title.into(),
        words,
        field: None,
        yes: yes.into(),
        danger: true,
        ready: true,
        problem: personal.save_error().map(str::to_owned),
    }
}
