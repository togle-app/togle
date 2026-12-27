//! The tasks of this computer and of its paired ones, with the agents that
//! work on them, the suggestions and the schedules.
use crate::{
    devices::{News, PairedSelection, PairedSessions, PairedTasks, TaskReference},
    jobs::{JobPanel, RunSession, Workers},
    launcher::refresh,
    quick_task::{self, TaskAssignment},
    services::LetterKey,
};
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use togle_native_host::Client;
use togle_native_terminal::{
    pages::{
        computers::Place,
        jobs::PlanKey,
        tasks::{Further, Tab, TasksAction},
        team::Lead,
    },
    ui::{self as components, AgentMark, TaskStatus, toast},
    view,
};
use togle_session::{
    AgentGroups, AgentProfile, Attention, AttentionId, LocalSetup, Provider, Service, Session,
    Task, TaskAccount, TaskMark,
};

mod changes;
use changes::{Command, SaveKind};
mod chats;
mod choice;
mod detail;
mod dev_reload;
pub(crate) use dev_reload::{PendingEdit, TaskView};
mod dialogs;
mod feed;
pub(crate) use feed::Folds;
mod geni_view;
pub(crate) use geni_view::Listed;
mod list;
pub(crate) use list::device_menu;
mod manage;
pub(crate) use manage::PanelHead;
mod names;
mod opened;
mod page;
#[cfg(test)]
pub(crate) use page::Find;
use page::take_copied;
pub(crate) use page::{Canvas, Front};
mod pending;
pub(crate) use pending::{Finished, Pending};
mod review;
mod scheduled;
mod suggested;
mod talk;
mod width;
pub(crate) use talk::{About, Answered, REPLY_HINT, heading_brief};
pub(crate) use togle_native_terminal::pages::tasks::Tab as TaskTab;
use width::{chosen_width, managing};

/// A task that comes to its agent.
pub(crate) struct Visit<'a> {
    pub agent: &'a AgentTarget,
    /// Someone just chose the task and types next.
    pub chosen: bool,
    /// The agent opens when nothing runs it.
    pub opens: bool,
}

/// What the page of a task has of its agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    /// Its terminal, or what stands there while it opens.
    Terminal,
    /// The same, and someone asks there for the conversation.
    Read,
    /// It has no terminal.
    Nothing,
}

/// Draws the terminal of an agent on the page of its task.
pub(crate) trait AgentScreen {
    /// Fills `ui`, which is the page below its bar.
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        paired: &mut PairedSessions,
        visit: &Visit<'_>,
    ) -> Shows;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TaskTarget {
    Local(u64),
    Shared(String, u64),
}

impl TaskTarget {
    /// What the page calls it.
    pub(crate) fn name(&self) -> String {
        match self {
            Self::Local(id) => format!("here-{id}"),
            Self::Shared(host, id) => format!("paired-{host}-{id}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TaskDevice {
    Local,
    Shared(String),
}

#[derive(Clone)]
struct SharedTask {
    host: String,
    name: String,
    server: bool,
    id: u64,
    title: String,
    /// How it stands on this page, which can be ahead of its computer.
    activity: components::TaskActivity,
    /// How it stands in the last report of its computer.
    reported: TaskStatus,
    /// The session that works on it, and the account that it uses.
    agent: Option<(u64, String)>,
}

impl SharedTask {
    fn key(&self) -> TaskTarget {
        TaskTarget::Shared(self.host.clone(), self.id)
    }
}

/// A paired computer.
struct Host {
    device: String,
    name: String,
    online: bool,
}

pub struct TaskPanel {
    /// The tasks with every change that is still on its way.
    tasks: Vec<Task>,
    changes: changes::Changes,
    /// How far they are known. Only what changed is read again.
    mark: Option<TaskMark>,
    /// The host has sent the tasks at least once.
    listed: bool,
    /// Why the last read failed.
    unread: Option<String>,
    status_stamps: BTreeMap<u64, TaskStamp>,
    /// The archived sessions of this computer. Their tasks need nobody.
    archived: BTreeSet<u64>,
    latest_change: u64,
    refreshed: Option<Instant>,
    reads: refresh::Pending,
    paired: PairedTasks,
    shared: Vec<SharedTask>,
    shared_history: components::TaskHistory<(String, u64)>,
    hosts: Vec<Host>,
    /// The headings that agents have in the list of sessions.
    subjects: HashMap<u64, String>,
    /// The task that someone chose.
    selected: Option<TaskTarget>,
    stand_in: choice::StandIn,
    restore_shared: Option<TaskReference>,
    selected_session: Option<u64>,
    /// Someone just chose the task that shows, or another agent of it.
    chosen: bool,
    /// Someone just sent something to the agent of this task.
    expects: Option<(TaskTarget, Instant)>,
    /// Whether a task shows the terminal of its agent in place of the
    /// conversation. Someone decided it for each of these.
    faces: HashMap<TaskTarget, bool>,
    /// What someone decided last, for every other task.
    terminals: bool,
    /// This task had no terminal to show a moment ago.
    no_screen: Option<(TaskTarget, Instant)>,
    /// The session whose conversation this frame shows.
    in_sight: Option<u64>,
    review_on_narrow: bool,
    chats: chats::Chats,
    /// What someone writes to an agent that a task doesn't have yet.
    instructions: BTreeMap<u64, String>,
    reading: page::Reading,
    /// Whether the host can remove tasks.
    removable: bool,
    /// Whether the host keeps the account of a task.
    accounts: bool,
    front: Front,
    width: width::ListWidth,
    plan_view: scheduled::ScheduledView,
    /// Manage Tasks is open beside the page.
    pub(crate) managing: bool,
    /// The agents that a Geni session leads, each with that session.
    led: Vec<(Place, Place)>,
    /// The tool of the agent in each session of this computer.
    tools: HashMap<u64, String>,
    /// Where the links of the task on the page lead.
    links: Vec<TaskLink>,
    /// The plans that made tasks.
    pub(crate) goals: HashMap<TaskTarget, GoalOf>,
    /// The letters that tasks were made of, by the number of the task.
    pub(crate) letters: HashMap<u64, LetterKey>,
    /// What the pages call this computer.
    here: String,
    asked: manage::ManageState,
    filter: Option<TaskStatus>,
    device: Option<TaskDevice>,
    project: Option<String>,
    folds: Folds,
    further: Further,
    /// The selected task moves into view in the list.
    reveal: bool,
    adding: dialogs::Adding,
    draft: Option<Task>,
    edits: BTreeMap<u64, Task>,
    asks: Option<dialogs::Question>,
    message: Option<Message>,
    assignments: BTreeMap<u64, TaskAssignment>,
    open_assignment: Option<u64>,
    tab: TaskTab,
    jobs: JobPanel,
    suggestions: suggested::SuggestedPanel,
    error: Option<String>,
}

impl Default for TaskPanel {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            changes: Default::default(),
            mark: None,
            listed: false,
            unread: None,
            status_stamps: BTreeMap::new(),
            archived: BTreeSet::new(),
            latest_change: 0,
            refreshed: None,
            reads: refresh::Pending::default(),
            paired: PairedTasks::default(),
            shared: Vec::new(),
            shared_history: Default::default(),
            hosts: Vec::new(),
            subjects: HashMap::new(),
            selected: None,
            stand_in: Default::default(),
            restore_shared: None,
            selected_session: None,
            chosen: false,
            expects: None,
            faces: HashMap::new(),
            terminals: false,
            no_screen: None,
            in_sight: None,
            review_on_narrow: false,
            chats: Default::default(),
            instructions: BTreeMap::new(),
            reading: Default::default(),
            removable: false,
            accounts: false,
            front: Front::default(),
            width: Default::default(),
            plan_view: Default::default(),
            managing: false,
            led: Vec::new(),
            tools: HashMap::new(),
            links: Vec::new(),
            goals: HashMap::new(),
            letters: HashMap::new(),
            here: HERE.to_owned(),
            asked: Default::default(),
            filter: None,
            device: None,
            project: None,
            folds: Folds::default(),
            further: Further::default(),
            reveal: false,
            adding: Default::default(),
            draft: None,
            edits: BTreeMap::new(),
            asks: None,
            message: None,
            assignments: BTreeMap::new(),
            open_assignment: None,
            tab: TaskTab::All,
            jobs: JobPanel::default(),
            suggestions: suggested::SuggestedPanel::default(),
            error: None,
        }
    }
}

struct TaskStamp {
    signature: (TaskStatus, Option<AttentionId>, Option<u64>),
    /// When the task came to stand as it does.
    at: u64,
    /// When it last moved up in the list. An agent that only starts or
    /// finishes its work leaves it in its place.
    moved: u64,
    sequence: u64,
}

/// Saved tasks use seconds. Session reports and the shared feed use milliseconds.
fn saved_time(task: &Task) -> u64 {
    (task.updated_at.unwrap_or_default().max(0) as u64).saturating_mul(1000)
}

/// What the row and the page say about its age.
fn task_time(task: &Task, stamp: Option<&TaskStamp>) -> u64 {
    saved_time(task).max(stamp.map_or(0, |stamp| stamp.at))
}

/// What decides its place in the list.
fn task_order(task: &Task, stamp: Option<&TaskStamp>) -> u64 {
    saved_time(task).max(stamp.map_or(0, |stamp| stamp.moved))
}

/// Older imports kept a machine-readable link in the notes until a task
/// could be paired with its session. Do not use that as conversation text.
fn visible_notes(task: &Task) -> &str {
    if !task.sessions.is_empty()
        && let Some(reference) = task.notes.strip_prefix("Original agent session · ")
        && let Some((profile, thread)) = reference.split_once(':')
        && !profile.is_empty()
        && !thread.is_empty()
        && !reference.contains(char::is_whitespace)
    {
        return "";
    }
    &task.notes
}

/// Its agent runs now, in Togle or in a program of its own.
pub(crate) fn active_agent(session: &Session) -> bool {
    use togle_session::Outside;
    session.agent_item()
        && (session.elsewhere()
            || session.outside == Some(Outside::Background)
            || session.outside.is_none() && !session.ended)
}

fn task_status(task: &Task, sessions: &[Session], archived: &BTreeSet<u64>) -> TaskStatus {
    if task.done {
        return TaskStatus::Resolved;
    }
    // A question still needs an answer when a sibling agent has finished.
    sessions
        .iter()
        .filter(|row| task.sessions.contains(&row.id) && active_agent(row))
        .map(|row| TaskStatus::local(row).kept(archived.contains(&row.id)))
        .min_by_key(|status| match status {
            TaskStatus::NeedsInput => 0,
            TaskStatus::Failed => 1,
            TaskStatus::Working => 2,
            TaskStatus::Watching => 3,
            TaskStatus::Ready => 4,
            TaskStatus::Offline | TaskStatus::Stopped => 5,
            TaskStatus::Open | TaskStatus::Resolved => 6,
        })
        .unwrap_or_else(|| {
            // A failed process no longer owns an active terminal. Preserve
            // the failure until a newer attempt or a live sibling replaces
            // it, without promoting saved conversations to running agents.
            let last = sessions
                .iter()
                .filter(|row| {
                    task.sessions.contains(&row.id) && row.agent_item() && row.outside.is_none()
                })
                .max_by_key(|row| (row.updated_at, row.id));
            let failed = last.is_some_and(|row| {
                row.agent_status() == togle_session::AgentStatus::Failed
                    && !archived.contains(&row.id)
            });
            if failed {
                TaskStatus::Failed
            } else {
                TaskStatus::Open
            }
        })
}

/// What a page calls the computer that this window is on while nobody knows
/// its name.
pub(crate) const HERE: &str = "This computer";

/// How long a task counts as working after someone sent something, until its
/// computer says so.
const EXPECTED: Duration = Duration::from_secs(4);

/// What a task does. A reply that just left puts its agent to work before the
/// next report of its computer.
fn expected(
    task: &TaskTarget,
    reported: TaskStatus,
    sent: Option<&(TaskTarget, Instant)>,
) -> TaskStatus {
    let works = sent.is_some_and(|(to, at)| to == task && at.elapsed() < EXPECTED);
    if works && reported != TaskStatus::Resolved {
        TaskStatus::Working
    } else {
        reported
    }
}

/// The agent of a task.
#[derive(Clone)]
pub(crate) enum AgentTarget {
    Local(u64),
    Shared(PairedSelection),
}

/// Where someone goes from the page.
pub(crate) enum Leads {
    Agent(AgentTarget),
    /// The session of a run.
    Run(RunSession),
    /// A new task for an agent, with these words and this account.
    Start(String, Option<TaskAccount>),
    /// Asks Geni for this.
    Ask(String),
    Meeting(u64),
    Letter(LetterKey),
    /// Both steps of a plan, by the key of its card.
    Goal(String),
    Sessions,
    /// The page of the computers.
    Devices,
    /// The form that adds an agent.
    AddAgent,
    /// Opens Manage Tasks beside the page, or closes it.
    Manage,
    /// The panel of Ask Geni.
    Panel,
    /// What a button in the panel of Manage Tasks opens.
    Go(crate::geni::Destination),
    /// A Geni session.
    Lead(Place),
    /// The Geni sessions that lead the agent of a task, so someone picks one.
    Choose(Vec<Place>),
    /// The meeting with this title.
    MeetingCalled(String),
    /// Check status on the source of a background agent, by its schedule here
    /// or by the computer that runs it.
    Checks {
        service: Service,
        account: String,
        job: Option<u64>,
        device: Option<String>,
    },
}

/// The plan that made a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GoalOf {
    /// What its card and its dialog know it by.
    pub key: String,
    pub stopped: bool,
    /// It still says when the task is done.
    pub keeps: bool,
}

/// Where one of the links under a task leads.
pub(crate) enum TaskLink {
    Terminal(AgentTarget),
    Schedule(PlanKey),
    Meeting(String),
    Letter(LetterKey),
    Goal(String),
}

/// What the page needs from the window around it.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub profiles: &'a [&'a AgentProfile],
    /// Where new work starts.
    pub folder: &'a str,
    pub setup: &'a LocalSetup,
    pub groups: &'a AgentGroups,
    /// Geni is open beside the page.
    pub geni: bool,
    /// The Geni sessions, with the agents that each of them leads.
    pub leads: &'a [Lead],
}

impl<'a> Around<'a> {
    fn workers(self) -> Workers<'a> {
        Workers {
            profiles: self.profiles,
            folder: self.folder,
        }
    }
}

pub(crate) struct SessionSources<'a> {
    pub local: &'a [Session],
    pub archived: &'a BTreeSet<u64>,
    pub names: &'a components::SessionNames,
    pub paired: &'a mut PairedSessions,
}

/// What someone asked for on the page.
#[derive(Default)]
struct Asked {
    command: Option<Command>,
    leads: Option<Leads>,
}

impl TaskPanel {
    /// Goes to a task, and nothing hides its row.
    fn open(&mut self, task: TaskTarget, device: Option<TaskDevice>) {
        self.tab = TaskTab::All;
        self.filter = None;
        self.device = device;
        self.project = None;
        self.front.find.close();
        self.folds = Folds::default();
        self.reveal = true;
        self.select(Some(task));
    }

    /// Reads the width of the list that someone chose earlier.
    pub(crate) fn restore_width(&mut self) {
        self.width.restore();
    }

    pub fn open_task(&mut self, id: u64) {
        self.refreshed = None;
        self.open(TaskTarget::Local(id), None);
    }

    pub(crate) fn open_agent_task(&mut self, tasks: Vec<Task>, id: u64, session: u64) {
        self.reads.cancel();
        self.have(tasks);
        self.mark = None;
        self.open_task(id);
        self.selected_session = Some(session);
        self.refreshed = Some(Instant::now());
    }

    pub(crate) fn open_shared_task(&mut self, device: String, id: u64) {
        let only = TaskDevice::Shared(device.clone());
        self.open(TaskTarget::Shared(device, id), Some(only));
    }

    pub(crate) fn open_created_shared(
        &mut self,
        device: String,
        scope: String,
        id: u64,
        agent: String,
    ) {
        self.open_shared_task(device.clone(), id);
        self.selected = None;
        self.restore_shared = Some(self.paired.created(device, scope, id, agent));
    }

    pub(crate) fn paired_tasks(&mut self) -> &mut PairedTasks {
        &mut self.paired
    }

    pub(crate) fn sync_schedules(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        directory: &PairedSessions,
        visible: bool,
    ) {
        // Every tab does this, so Scheduled is complete when someone opens it.
        self.jobs.sync(ctx, client, directory, visible);
    }

    pub(crate) fn schedule_task(&mut self, instructions: String, from_geni: bool) {
        self.open_scheduled();
        self.jobs.propose(instructions, from_geni);
    }

    /// The schedules that Scheduled lists.
    pub(crate) fn job_panel(&self) -> &JobPanel {
        &self.jobs
    }

    pub(crate) fn job_panel_mut(&mut self) -> &mut JobPanel {
        &mut self.jobs
    }

    /// The Geni session that leads an agent.
    fn lead_of(&self, place: &Place) -> Option<Place> {
        leads_of(&self.led, place).into_iter().next()
    }

    /// Where "Open Geni" goes from a task: to the sessions that lead its agent,
    /// or else to the plan that made it.
    fn geni_of(&self, task: &TaskTarget, leads: Vec<Place>) -> Option<Leads> {
        to_geni(leads).or_else(|| {
            let goal = self.goals.get(task).filter(|goal| !goal.stopped)?;
            Some(Leads::Goal(goal.key.clone()))
        })
    }

    /// The plan of a task still says when it is done.
    fn planned(&self, task: &TaskTarget) -> bool {
        self.goals.get(task).is_some_and(|goal| goal.keeps)
    }

    /// The link to the plan of a task when "Open Geni" goes somewhere else.
    fn plan_link(&self, task: &TaskTarget, geni: Option<&Leads>) -> Option<TaskLink> {
        let goal = self.goals.get(task)?;
        let there = matches!(geni, Some(Leads::Goal(_)));
        (!there).then(|| TaskLink::Goal(goal.key.clone()))
    }

    /// Goes where a link under the task leads.
    fn follow_link(&mut self, index: usize, asked: &mut Asked) {
        match self.links.get(index) {
            Some(TaskLink::Terminal(agent)) => asked.leads = Some(Leads::Agent(agent.clone())),
            Some(TaskLink::Meeting(title)) => {
                asked.leads = Some(Leads::MeetingCalled(title.clone()));
            }
            Some(TaskLink::Letter(letter)) => asked.leads = Some(Leads::Letter(letter.clone())),
            Some(TaskLink::Goal(key)) => asked.leads = Some(Leads::Goal(key.clone())),
            Some(TaskLink::Schedule(key)) => {
                let key = key.clone();
                self.tab = TaskTab::Scheduled;
                self.choose_plan(key);
            }
            None => {}
        }
    }

    /// The tab of the pages that someone looks at.
    fn shown_tab(&self) -> Tab {
        match self.tab {
            TaskTab::All => Tab::All,
            TaskTab::Suggested => Tab::Suggested,
            TaskTab::Scheduled => Tab::Scheduled,
        }
    }

    fn show_tab(&mut self, tab: Tab) {
        self.tab = match tab {
            Tab::All => TaskTab::All,
            Tab::Suggested => TaskTab::Suggested,
            Tab::Scheduled => TaskTab::Scheduled,
        };
    }

    pub fn open_scheduled(&mut self) {
        self.tab = TaskTab::Scheduled;
    }

    pub fn reveal_schedule(&mut self, job: u64) {
        self.open_scheduled();
        self.jobs.reveal(job);
        self.choose_plan(togle_native_terminal::pages::jobs::PlanKey::Here(job));
    }

    pub(crate) fn linked_to(&self, session: u64) -> Vec<(u64, String)> {
        let mut tasks: Vec<_> = self
            .tasks
            .iter()
            .filter(|task| task.sessions.contains(&session))
            .collect();
        tasks.sort_by_key(|task| task.done);
        tasks
            .into_iter()
            .map(|task| (task.id, task.title.clone()))
            .collect()
    }

    pub fn has_open_linked_task(&self, session: u64) -> bool {
        self.tasks
            .iter()
            .any(|task| !task.done && task.sessions.contains(&session))
    }

    pub fn in_sight(&self) -> Option<u64> {
        self.in_sight
    }

    /// `screen` draws the terminal of an agent on the page of its task.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
        mut sources: SessionSources<'_>,
        attention: &[Attention],
        screen: &mut dyn AgentScreen,
    ) -> Option<Leads> {
        // One tab has the whole frame. Another one that someone chooses draws
        // in full in the next frame.
        let tab = self.tab;
        self.in_sight = None;
        self.removable = client.supports_task_removal();
        self.accounts = client.supports_task_accounts();
        self.subjects = subjects(around.groups, sources.local);
        self.led = led(around.leads);
        self.tools = tools(sources.local, around.profiles);
        self.load(ctx, client, &sources, attention);
        let page = ctx.available_rect();
        self.width.tell(ctx, self.managing);
        let Asked { command, mut leads } = view::page(ctx, |ui| {
            let area = ui.max_rect();
            let asked = match tab {
                TaskTab::All => self.all(ui, client, around, &mut sources, screen),
                TaskTab::Suggested => self.suggested(ui, around),
                TaskTab::Scheduled => self.scheduled(ui, client, around, sources.local),
            };
            self.width.divider(ui, area);
            asked
        });
        if take_copied(ctx) {
            self.message = Some(Message::new("Reply copied", None));
            ctx.request_repaint();
        }
        self.settle_tab(ctx, client, around, tab);
        self.settle_suggestions(ctx, client, true);
        let asked = self.dialogs(ctx, client, around);
        leads = leads.or(asked.leads);
        let command = self.notice(ctx, page).or(asked.command).or(command);
        if let Some(command) = command {
            self.apply(ctx, client, command);
            // The new task is on this page already.
            self.take_added();
        }
        let adds = self.assign(ctx, client, around, &sources);
        leads = leads.or(adds.then_some(Leads::AddAgent));
        if self.tab != tab {
            ctx.request_repaint();
        }
        leads
    }

    /// The schedules and background agents of all computers.
    fn scheduled(
        &mut self,
        ui: &mut egui::Ui,
        client: &mut Client,
        around: Around<'_>,
        sessions: &[Session],
    ) -> Asked {
        self.settle_plans();
        let plans = self.jobs.plans();
        self.follow_report(&plans);
        // The panel of the jobs has the whole page while it knows no schedule.
        if self.jobs.known() {
            return self.plans(ui, client, around, &plans);
        }
        let mut asked = Asked::default();
        let workers = around.workers();
        let (actions, run) = self.jobs.show(ui, client, workers, sessions, around.geni);
        asked.leads = run.map(Leads::Run);
        for action in actions {
            if self.turn(action, &mut asked) == Some(TasksAction::Brief) {
                asked.leads = Some(Leads::Ask("Set up a morning briefing".into()));
            }
        }
        asked
    }

    /// Sends what someone decided about a schedule.
    fn settle_tab(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
        tab: TaskTab,
    ) {
        if tab == TaskTab::Scheduled {
            if let Some(error) = self.jobs.settle(ctx, client, around.workers()) {
                self.error = Some(error);
            }
            if let Some(saved) = self.jobs.take_saved() {
                self.choose_plan(saved);
            }
        }
    }

    /// What every tab does with the controls that they all have. Returns the
    /// rest.
    fn turn(&mut self, action: TasksAction, asked: &mut Asked) -> Option<TasksAction> {
        match action {
            TasksAction::Tab(tab) => self.tab = tab,
            TasksAction::New => self.adding.open(),
            TasksAction::Browse => asked.leads = Some(Leads::Sessions),
            TasksAction::Manage => asked.leads = Some(Leads::Manage),
            TasksAction::Request(words) => self.schedule_task(words, false),
            other => return Some(other),
        }
        None
    }

    /// What someone sent goes on after its dialog closed.
    fn settle_assignments(&mut self, client: &Client) {
        let mut linked = Vec::new();
        let mut done = Vec::new();
        for (id, assignment) in &mut self.assignments {
            if self.open_assignment != Some(*id) {
                linked.extend(assignment.settle(client));
                done.extend(assignment.finished().then_some(*id));
            }
        }
        for id in done {
            self.assignments.remove(&id);
            self.instructions.remove(&id);
        }
        for task in linked {
            self.update(task);
        }
    }

    /// Gives a task to an agent when it has none. Returns whether someone
    /// wants to add an agent first.
    fn assign(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        around: Around<'_>,
        sources: &SessionSources<'_>,
    ) -> bool {
        self.settle_assignments(client);
        let Some(id) = self.open_assignment else {
            return false;
        };
        let Some(assignment) = self.assignments.get_mut(&id) else {
            self.open_assignment = None;
            return false;
        };
        let open = self.tasks.iter().filter(|task| !task.done);
        let shown = assignment.show(
            ctx,
            client,
            quick_task::StartsOn {
                computer: HERE,
                setup: around.setup,
                folder: around.folder,
                sessions: sources.local,
                names: sources.names,
                leads: around.leads,
                busy: &open
                    .flat_map(|task| task.sessions.iter().copied())
                    .collect(),
                accounts: self.accounts,
            },
        );
        if shown.closes {
            self.open_assignment = None;
        }
        if assignment.finished() {
            self.assignments.remove(&id);
            self.instructions.remove(&id);
        }
        if let Some(task) = shown.task {
            self.selected_session = task.sessions.first().copied();
            self.chosen = true;
            self.update(task);
            self.refreshed = None;
            ctx.request_repaint();
        }
        shown.add_agent
    }

    /// Reads what the tab shows. The last rows stay until there are new ones.
    fn load(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        sources: &SessionSources<'_>,
        attention: &[Attention],
    ) {
        // Every tab does this, so the first one is complete on the way back.
        self.paired.refresh(ctx, client);
        if let Some((host, id)) = self.paired.resolve_review(&mut self.restore_shared) {
            self.selected = Some(TaskTarget::Shared(host, id));
        }
        self.refresh(ctx, client);
        if self.archived != *sources.archived {
            self.archived.clone_from(sources.archived);
        }
        self.observe_status(sources.local, attention);
        self.here = sources.paired.computer_name().unwrap_or(HERE).to_owned();
        self.load_shared(sources.paired);
        self.forget_expected(sources.local);
        while let Some((device, news)) = self.paired.news() {
            match news {
                News::Marked { task, done } => {
                    let undo = Undo::Shared(device, task, done);
                    self.message = Some(Message::marked(done, undo));
                }
                News::Failed(error) => self.error = Some(error),
            }
        }
        match self.tab {
            TaskTab::All => {}
            TaskTab::Suggested => self.suggestions.refresh(ctx, client),
            TaskTab::Scheduled => self.jobs.refresh(ctx, client),
        }
        // A schedule that someone asked for goes on behind every page.
        if self.tab != TaskTab::Scheduled && self.jobs.waiting() {
            self.jobs.refresh(ctx, client);
        }
        if !self.adding.shows {
            self.settle_added();
        }
    }

    /// The tasks of paired devices. A device that has to answer again keeps
    /// its last ones on the screen until it does.
    fn load_shared(&mut self, agents: &PairedSessions) {
        let paired = &self.paired;
        let mut rows: Vec<_> = paired
            .reports()
            .flat_map(|(host, name, server, tasks)| {
                tasks.iter().map(move |task| {
                    let activity = paired.activity(host, task, agents);
                    SharedTask {
                        host: host.to_owned(),
                        name: name.to_owned(),
                        server,
                        id: task.id,
                        title: task.title.clone(),
                        reported: activity.status,
                        activity,
                        agent: paired.agent(host, task, agents),
                    }
                })
            })
            .collect();
        let before = std::mem::take(&mut self.shared);
        rows.extend(before.into_iter().filter_map(|mut row| {
            row.activity.status = row.reported;
            paired.lapsed(&row.host).then_some(row)
        }));
        self.shared_history.observe(
            rows.iter_mut()
                .map(|row| ((row.host.clone(), row.id), &mut row.activity)),
            wall_millis(),
        );
        for row in &mut rows {
            let status = expected(&row.key(), row.reported, self.expects.as_ref());
            // Nobody knows what an agent does on a computer that doesn't answer.
            let runs = matches!(
                status,
                TaskStatus::Working | TaskStatus::Watching | TaskStatus::NeedsInput
            );
            row.activity.status = if runs && paired.lapsed(&row.host) {
                TaskStatus::Offline
            } else {
                status
            };
        }
        self.shared = rows;
        let hosts = agents.computers().into_iter().map(|computer| Host {
            device: computer.host.device.clone(),
            name: computer.host.name.clone(),
            online: computer.report.is_some(),
        });
        self.hosts = hosts.collect();
    }

    /// Nobody has to expect what its computer reports.
    fn forget_expected(&mut self, sessions: &[Session]) {
        let Some((task, _)) = &self.expects else {
            return;
        };
        if self.reported(task, sessions) != Some(TaskStatus::Working) {
            return;
        }
        self.expects = None;
    }

    /// What the computer of a task says about it.
    fn reported(&self, task: &TaskTarget, sessions: &[Session]) -> Option<TaskStatus> {
        match task {
            TaskTarget::Local(id) => {
                let task = self.tasks.iter().find(|task| task.id == *id)?;
                Some(task_status(task, sessions, &self.archived))
            }
            TaskTarget::Shared(..) => {
                let task = self.shared.iter().find(|row| row.key() == *task)?;
                Some(task.reported)
            }
        }
    }

    /// How a task stands on every page that shows it.
    fn status(&self, task: &TaskTarget, sessions: &[Session]) -> Option<TaskStatus> {
        match task {
            TaskTarget::Local(_) => {
                let reported = self.reported(task, sessions)?;
                Some(expected(task, reported, self.expects.as_ref()))
            }
            TaskTarget::Shared(..) => {
                let task = self.shared.iter().find(|row| row.key() == *task)?;
                Some(task.activity.status)
            }
        }
    }

    fn exists(&self, task: &TaskTarget) -> bool {
        match task {
            TaskTarget::Local(id) => self.tasks.iter().any(|task| task.id == *id),
            TaskTarget::Shared(..) => self.shared.iter().any(|row| row.key() == *task),
        }
    }

    fn linked_session(&self, task: &Task, sessions: &[Session]) -> Option<u64> {
        let available = |id| linked_agent(id, sessions).is_some();
        self.selected_session
            .filter(|&id| task.sessions.contains(&id) && available(id))
            .or_else(|| task.sessions.iter().copied().find(|&id| available(id)))
    }

    fn observe_status(&mut self, sessions: &[Session], attention: &[Attention]) {
        let known: HashSet<_> = self.tasks.iter().map(|task| task.id).collect();
        self.status_stamps.retain(|id, _| known.contains(id));
        let now = wall_millis();
        let mut changed = Vec::new();
        for task in &self.tasks {
            if !task.done && !task.sessions.is_empty() && task_session(task, sessions).is_none() {
                continue;
            }
            let status = task_status(task, sessions, &self.archived);
            let request = if status == TaskStatus::NeedsInput {
                attention
                    .iter()
                    .find(|notice| task.sessions.contains(&notice.id.session))
                    .map(|notice| notice.id)
                    .or_else(|| {
                        self.status_stamps.get(&task.id).and_then(|stamp| {
                            (stamp.signature.0 == TaskStatus::NeedsInput)
                                .then_some(stamp.signature.1)
                                .flatten()
                        })
                    })
            } else {
                None
            };
            let source = sessions
                .iter()
                .filter(|row| !task.done && task.sessions.contains(&row.id) && active_agent(row))
                .map(|row| row.updated_at)
                .max()
                .unwrap_or_default()
                .min(now);
            let signature = (status, request, task.sessions.first().copied());
            let stamp = self.status_stamps.entry(task.id).or_insert(TaskStamp {
                signature,
                at: source,
                moved: source,
                sequence: 0,
            });
            if signature != stamp.signature {
                let (before, _, session) = stamp.signature;
                stamp.signature = signature;
                stamp.at = now;
                if before.rises_to(status) || session != signature.2 {
                    stamp.moved = now;
                    changed.push((source, task.id));
                }
            }
            // The first report may arrive after the task. Routine progress
            // on the same turn must not keep bumping it back to the top.
            for at in [&mut stamp.at, &mut stamp.moved] {
                if *at == 0 {
                    *at = source;
                }
            }
        }
        // One refresh can include multiple changes. Keep their order even when
        // the client observed them in the same millisecond.
        changed.sort_by_key(|&(source, _)| source);
        for (_, id) in changed {
            self.latest_change += 1;
            if let Some(stamp) = self.status_stamps.get_mut(&id) {
                stamp.sequence = self.latest_change;
            }
        }
    }

    fn scope(&self) -> TaskScope<'_> {
        TaskScope {
            status: self.filter,
            device: self.device.as_ref(),
            project: self.project.as_deref(),
            query: self.front.find.text(),
            stamps: Some(&self.status_stamps),
            archived: Some(&self.archived),
            sent: self.expects.as_ref(),
        }
    }

    /// The last error, or what someone just did with a way back.
    fn notice(&mut self, ctx: &egui::Context, page: egui::Rect) -> Option<Command> {
        let id = egui::Id::new("tasks-message");
        if let Some(error) = &self.error {
            if toast(ctx, id, page, error, Some("Dismiss")) {
                self.error = None;
            }
            return None;
        }
        let message = self.message.as_ref()?;
        let Some(left) = message.until.checked_duration_since(Instant::now()) else {
            self.message = None;
            return None;
        };
        ctx.request_repaint_after(left);
        let action = message.undo.is_some().then_some("Undo");
        if !toast(ctx, id, page, message.text, action) {
            return None;
        }
        match self.message.take()?.undo? {
            Undo::Local(task) => return Some(Command::Save(task, SaveKind::Undo)),
            Undo::Shared(device, task, done) => self.paired.undo(&device, task, done),
            Undo::Suggestion(key) => self.suggestions.undo(key),
        }
        ctx.request_repaint();
        None
    }

    fn select(&mut self, task: Option<TaskTarget>) {
        self.restore_shared = None;
        self.review_on_narrow = task.is_some();
        self.chosen = task.is_some();
        self.no_screen = None;
        if self.selected != task {
            if let Some(draft) = self.draft.take()
                && self.edit_changed(&draft)
            {
                self.edits.insert(draft.id, draft);
            }
            self.selected = task;
            self.selected_session = None;
            self.error = None;
        }
    }

    /// Whether the page has the terminal of its agent. `rests` says that the
    /// task is done and nothing runs its agent.
    fn shows_terminal(&self, task: &TaskTarget, rests: bool) -> bool {
        let decided = self.faces.get(task).copied();
        decided.unwrap_or(self.terminals && !rests)
    }

    /// Someone wants to type in the terminal, or to read what was said.
    fn turn_face(&mut self, task: TaskTarget, terminal: bool) {
        self.faces.insert(task, terminal);
        self.terminals = terminal;
        self.no_screen = None;
        self.chosen = true;
    }

    /// Whether the agent of a task opens for the one who chose it. The one of
    /// a task that is done waits until someone asks for its terminal.
    fn opens_agent(&self, task: &TaskTarget, done: bool) -> bool {
        !done || self.faces.contains_key(task)
    }

    /// Words that are on their way are not saved yet.
    fn edit_changed(&self, draft: &Task) -> bool {
        self.known_tasks()
            .iter()
            .find(|task| task.id == draft.id)
            .is_none_or(|saved| draft.title != saved.title || draft.notes != saved.notes)
    }

    pub(crate) fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        let waits = self.changes.waits();
        let tasks = match waits {
            true => &mut self.changes.kept,
            false => &mut self.tasks,
        };
        let (mark, last) = (&mut self.mark, &mut self.refreshed);
        if let Some(read) = self
            .reads
            .renew_tasks(ctx, client, last, interval, mark, tasks)
        {
            if waits {
                self.show_kept();
            }
            self.heard(read);
        }
    }

    /// The last list stays on the page when a later look fails.
    fn heard(&mut self, read: std::io::Result<Result<bool, String>>) {
        self.unread = match read {
            Ok(Ok(_)) => {
                self.listed = true;
                None
            }
            Ok(Err(error)) => Some(error),
            Err(_) => Some("Could not read Tasks.".into()),
        };
    }
}

/// The program of an agent and its account.
fn account(session: &Session, profiles: &[&AgentProfile]) -> Option<(Provider, String)> {
    let (provider, id) = if let Some(cli) = &session.cli {
        (cli.provider, cli.id.as_str())
    } else {
        (Provider::Codex, session.codex_profile.as_deref()?)
    };
    let mut known = profiles.iter().copied();
    let profile = known
        .find(|profile| profile.provider == provider && profile.id == id)
        .or(session.cli.as_ref());
    let name = profile.map(|profile| profile.name.trim());
    let name = name.filter(|name| !name.is_empty());
    Some((provider, name.unwrap_or(provider.label()).to_owned()))
}

/// The mark and the name that stand in the bar over a task.
fn agent_of(session: &Session, profiles: &[&AgentProfile]) -> (Option<AgentMark>, String) {
    match account(session, profiles) {
        Some((provider, name)) => (Some(provider.into()), name),
        None => match &session.program {
            Some(program) => (
                Some(AgentMark::of(&program.id, &program.name)),
                program.name.clone(),
            ),
            None => (None, "Saved conversation".into()),
        },
    }
}

/// Each agent of a Geni session, and the session itself, with the place of
/// that session.
fn led(leads: &[Lead]) -> Vec<(Place, Place)> {
    let of = |lead: &Lead| {
        let own = std::iter::once((lead.place.clone(), lead.place.clone()));
        let members = lead.members.iter().cloned();
        let members = members.map(|member| (member, lead.place.clone()));
        own.chain(members).collect::<Vec<_>>()
    };
    leads.iter().flat_map(of).collect()
}

/// The Geni sessions that the agent of a task opens: itself when it is one,
/// otherwise each one that leads it.
fn leads_of(led: &[(Place, Place)], place: &Place) -> Vec<Place> {
    let of = led.iter().filter(|(member, _)| member == place);
    let leads: Vec<Place> = of.map(|(_, lead)| lead.clone()).collect();
    if leads.contains(place) {
        vec![place.clone()]
    } else {
        leads
    }
}

/// Where "Open Geni" goes: to the only Geni session, or to the list of them.
fn to_geni(mut leads: Vec<Place>) -> Option<Leads> {
    match leads.len() {
        0 | 1 => leads.pop().map(Leads::Lead),
        _ => Some(Leads::Choose(leads)),
    }
}

/// What the agent in each session is, by the words for its rows.
fn tools(sessions: &[Session], profiles: &[&AgentProfile]) -> HashMap<u64, String> {
    let of = |session: &Session| {
        let tool = match account(session, profiles) {
            Some((provider, _)) => provider.label().to_owned(),
            None => session.program.as_ref()?.name.clone(),
        };
        Some((session.id, tool))
    };
    sessions.iter().filter_map(of).collect()
}

/// The headings that agents have in the list of sessions, when someone sorts
/// them by subject.
fn subjects(groups: &AgentGroups, sessions: &[Session]) -> HashMap<u64, String> {
    if !groups.subjects.enabled {
        return HashMap::new();
    }
    let named = sessions.iter().filter_map(|row| {
        let subject = groups.subject(row)?.trim();
        (!subject.is_empty()).then(|| (row.id, subject.to_owned()))
    });
    named.collect()
}

fn toggle_completion(mut task: Task) -> Command {
    task.done = !task.done;
    Command::Save(task, SaveKind::Toggle)
}

/// Says for a few seconds what someone just did.
struct Message {
    text: &'static str,
    undo: Option<Undo>,
    until: Instant,
}

enum Undo {
    Local(Task),
    /// The device, the task there, and whether it is done now.
    Shared(String, u64, bool),
    /// A dismissed suggestion.
    Suggestion(suggested::IdeaKey),
}

impl Message {
    fn new(text: &'static str, undo: Option<Undo>) -> Self {
        Self {
            text,
            until: Instant::now() + view::note_stays(undo.is_some()),
            undo,
        }
    }

    fn marked(done: bool, undo: Undo) -> Self {
        let text = if done {
            "Marked as done"
        } else {
            "Task reopened"
        };
        Self::new(text, Some(undo))
    }
}

type TaskRows<'a> = Vec<(&'a Task, TaskStatus)>;

#[derive(Default)]
struct TaskScope<'a> {
    status: Option<TaskStatus>,
    device: Option<&'a TaskDevice>,
    project: Option<&'a str>,
    query: &'a str,
    stamps: Option<&'a BTreeMap<u64, TaskStamp>>,
    archived: Option<&'a BTreeSet<u64>>,
    /// The task whose agent just got something to do.
    sent: Option<&'a (TaskTarget, Instant)>,
}

impl TaskScope<'_> {
    fn filter_id(&self) -> Option<egui::Id> {
        self.active()
            .then(|| egui::Id::new((self.status, self.device, self.project, self.query.trim())))
    }

    fn active(&self) -> bool {
        self.status.is_some()
            || self.device.is_some()
            || self.project.is_some()
            || !self.query.trim().is_empty()
    }
}

fn linked_agent(id: u64, sessions: &[Session]) -> Option<&Session> {
    sessions.iter().find(|row| row.id == id && row.agent_item())
}

fn task_session<'a>(task: &Task, sessions: &'a [Session]) -> Option<&'a Session> {
    task.sessions
        .iter()
        .find_map(|id| linked_agent(*id, sessions))
}

fn project_tag(session: &Session) -> Option<String> {
    components::task_project(&session.folder.to_string_lossy())
}

/// Those that are open, then those that are done.
fn task_groups<'a>(
    tasks: &'a [Task],
    sessions: &[Session],
    scope: TaskScope<'_>,
) -> (TaskRows<'a>, TaskRows<'a>) {
    let query = scope.query.trim().to_lowercase();
    let none = BTreeSet::new();
    let archived = scope.archived.unwrap_or(&none);
    let mut ordered: Vec<_> = tasks
        .iter()
        .rev()
        .filter_map(|task| {
            let target = TaskTarget::Local(task.id);
            let status = task_status(task, sessions, archived);
            let status = expected(&target, status, scope.sent);
            if scope.status.is_some_and(|filter| !filter.includes(status)) {
                return None;
            }
            if matches!(scope.device, Some(TaskDevice::Shared(_))) {
                return None;
            }
            if let Some(project) = scope.project
                && !task_session(task, sessions)
                    .and_then(project_tag)
                    .is_some_and(|name| name.to_lowercase() == project)
            {
                return None;
            }
            (query.is_empty()
                || task.title.to_lowercase().contains(&query)
                || task.notes.to_lowercase().contains(&query)
                || status.summary().to_lowercase().contains(&query)
                || task_session(task, sessions).is_some_and(|session| {
                    project_tag(session).is_some_and(|name| name.to_lowercase().contains(&query))
                        || session
                            .label
                            .as_ref()
                            .is_some_and(|title| title.to_lowercase().contains(&query))
                        || session.cli.as_ref().is_some_and(|profile| {
                            profile.name.to_lowercase().contains(&query)
                                || profile.provider.label().to_lowercase().contains(&query)
                        })
                }))
            .then_some((task, status))
        })
        .collect();
    ordered.sort_by_key(|(task, _)| {
        let stamp = scope.stamps.and_then(|stamps| stamps.get(&task.id));
        std::cmp::Reverse((
            task_order(task, stamp),
            stamp.map_or(0, |stamp| stamp.sequence),
            // Links imported in one batch can share the same save time.
            // Fall back to the last real agent event, not the file order.
            stamp.map_or(0, |stamp| stamp.moved),
        ))
    });
    ordered.into_iter().partition(|(task, _)| !task.done)
}

fn shared_groups<'a>(
    tasks: &'a [SharedTask],
    scope: TaskScope<'_>,
) -> (Vec<&'a SharedTask>, Vec<&'a SharedTask>) {
    let query = scope.query.trim().to_lowercase();
    let mut rows: Vec<_> = tasks
        .iter()
        .filter(|task| {
            let device_matches = match scope.device {
                Some(TaskDevice::Local) => false,
                Some(TaskDevice::Shared(host)) => host == &task.host,
                None => true,
            };
            device_matches
                && task.activity.matches(
                    &task.title,
                    &task.name,
                    &query,
                    scope.status,
                    scope.project,
                )
        })
        .collect();
    rows.sort_by_key(|task| {
        (
            task.name.as_str(),
            task.host.as_str(),
            std::cmp::Reverse(task.id),
        )
    });
    rows.into_iter()
        .partition(|task| task.activity.status != TaskStatus::Resolved)
}

fn wall_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests;
