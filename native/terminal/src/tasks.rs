use crate::devices::{News, PairedSessions};
use crate::launcher::refresh;
use eframe::egui;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_native_host::Client;
use togle_native_terminal::ui::{
    self as components, Density, ReviewAction, TaskOwner, TaskStatus,
    page::Words,
    review_actions,
    task_list::{ListPane, ListSearch},
    toast,
};
use togle_session::{Action, AgentProfile, Attention, AttentionId, Reply, Session, Task};

mod conversation;
mod dev_reload;
pub(crate) use conversation::ReviewPane;
pub(crate) use dev_reload::PendingEdit;
mod feed;
mod list;
pub(crate) use list::{Tag, device_menu};
mod page;
mod review;
mod suggested;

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

/// Whether a task shows its conversation in place of the terminal.
struct Face {
    reads: bool,
    /// Someone decided it. That holds for as long as the window is open.
    picked: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum TaskTab {
    #[default]
    All,
    Suggested,
    Scheduled,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum TaskTarget {
    Local(u64),
    Shared(String, u64),
}

#[derive(Clone, PartialEq, Eq, Hash)]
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
    activity: components::TaskActivity,
    /// The session that works on it, and the account that it uses.
    agent: Option<(u64, String)>,
}

impl SharedTask {
    fn key(&self) -> TaskTarget {
        TaskTarget::Shared(self.host.clone(), self.id)
    }

    fn owner(&self) -> TaskOwner<'_> {
        TaskOwner::Paired {
            id: &self.host,
            name: &self.name,
            server: self.server,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct TaskView {
    tab: TaskTab,
    selected: Option<u64>,
    #[serde(default)]
    session: Option<u64>,
    #[serde(default)]
    shared: Option<crate::devices::TaskReference>,
    review: bool,
    important_open: bool,
    resolved_open: bool,
}

pub struct TaskPanel {
    tasks: Vec<Task>,
    /// The host has sent the tasks at least once.
    listed: bool,
    /// Why the last read failed.
    unread: Option<String>,
    status_stamps: BTreeMap<u64, TaskStamp>,
    latest_change: u64,
    refreshed: Option<Instant>,
    task_read: refresh::Pending,
    selected: Option<u64>,
    selected_shared: Option<(String, u64)>,
    restore_shared: Option<crate::devices::TaskReference>,
    paired: crate::devices::PairedTasks,
    shared: Vec<SharedTask>,
    shared_history: components::TaskHistory<(String, u64)>,
    selected_session: Option<u64>,
    /// Someone just chose the task that shows, or another agent of it.
    chosen: bool,
    faces: HashMap<TaskTarget, Face>,
    /// The session whose conversation this frame shows.
    in_sight: Option<u64>,
    review_on_narrow: bool,
    title: String,
    focus_title: bool,
    /// The title someone chose to start with an agent.
    start_agent: Option<String>,
    /// Whether the host can remove tasks.
    removable: bool,
    /// The tasks that "Clear list" asked about.
    clearing: Option<Vec<Task>>,
    search: ListSearch,
    filter: Option<TaskStatus>,
    device: Option<TaskDevice>,
    project: Option<String>,
    folds: components::TaskFolds,
    draft: Option<Task>,
    edits: BTreeMap<u64, Task>,
    confirm_remove: bool,
    message: Option<Message>,
    chat: Option<(u64, crate::chat::ChatPanel)>,
    chat_input: BTreeMap<u64, crate::chat::UnfinishedChatInput>,
    assignments: BTreeMap<u64, crate::quick_task::TaskAssignment>,
    open_assignment: Option<u64>,
    tab: TaskTab,
    jobs: crate::jobs::JobPanel,
    suggestions: suggested::SuggestedPanel,
    error: Option<String>,
}

impl Default for TaskPanel {
    fn default() -> Self {
        Self {
            tasks: Vec::new(),
            listed: false,
            unread: None,
            status_stamps: BTreeMap::new(),
            latest_change: 0,
            refreshed: None,
            task_read: refresh::Pending::default(),
            selected: None,
            selected_shared: None,
            restore_shared: None,
            paired: crate::devices::PairedTasks::default(),
            shared: Vec::new(),
            shared_history: Default::default(),
            selected_session: None,
            chosen: false,
            faces: HashMap::new(),
            in_sight: None,
            review_on_narrow: false,
            title: String::new(),
            focus_title: false,
            start_agent: None,
            removable: false,
            clearing: None,
            search: ListSearch::default(),
            filter: None,
            device: None,
            project: None,
            folds: Default::default(),
            draft: None,
            edits: BTreeMap::new(),
            confirm_remove: false,
            message: None,
            chat: None,
            chat_input: BTreeMap::new(),
            assignments: BTreeMap::new(),
            open_assignment: None,
            tab: TaskTab::All,
            jobs: crate::jobs::JobPanel::default(),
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

fn active_agent(session: &Session) -> bool {
    use togle_session::Outside;
    session.agent_item()
        && (session.elsewhere()
            || session.outside == Some(Outside::Background)
            || session.outside.is_none() && !session.ended)
}

fn task_status(task: &Task, sessions: &[Session]) -> TaskStatus {
    if task.done {
        return TaskStatus::Resolved;
    }
    // A question still needs an answer when a sibling agent has finished.
    sessions
        .iter()
        .filter(|row| task.sessions.contains(&row.id) && active_agent(row))
        .map(TaskStatus::local)
        .min_by_key(|status| match status {
            TaskStatus::NeedsInput => 0,
            TaskStatus::Failed => 1,
            TaskStatus::Working => 2,
            TaskStatus::Ready => 3,
            TaskStatus::Offline | TaskStatus::Stopped => 4,
            TaskStatus::Open | TaskStatus::Resolved => 5,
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
            if last.is_some_and(|row| row.agent_status() == togle_session::AgentStatus::Failed) {
                TaskStatus::Failed
            } else {
                TaskStatus::Open
            }
        })
}

enum SaveKind {
    Add,
    Edit,
    Toggle,
    Undo,
}

pub(crate) enum AgentTarget {
    Scheduled(crate::jobs::RunSession),
    NewTask(String),
    Local(u64),
    Shared(crate::devices::PairedSelection),
}

pub(crate) struct SessionSources<'a> {
    pub local: &'a [Session],
    pub names: &'a components::SessionNames,
    pub paired: &'a mut PairedSessions,
}

enum Command {
    Save(Task, SaveKind),
    Link(Task, u64, bool),
    Remove(Task),
    Clear(Vec<Task>),
}

impl TaskPanel {
    pub fn open_task(&mut self, id: u64) {
        self.tab = TaskTab::All;
        self.task_read.cancel();
        self.refreshed = None;
        self.filter = None;
        self.device = None;
        self.project = None;
        self.search.close();
        self.folds.important_open = true;
        self.folds.resolved_open = true;
        self.select(Some(id));
    }

    pub(crate) fn open_agent_task(&mut self, tasks: Vec<Task>, id: u64, session: u64) {
        self.tasks = tasks;
        self.open_task(id);
        self.turn_face(TaskTarget::Local(id), true);
        self.selected_session = Some(session);
        self.refreshed = Some(Instant::now());
    }

    pub(crate) fn open_shared_task(&mut self, device: String, id: u64) {
        self.tab = TaskTab::All;
        self.device = Some(TaskDevice::Shared(device.clone()));
        self.filter = None;
        self.project = None;
        self.search.close();
        self.folds.important_open = true;
        self.folds.resolved_open = true;
        self.select_target(TaskTarget::Shared(device, id));
    }

    pub(crate) fn open_created_shared(
        &mut self,
        device: String,
        scope: String,
        id: u64,
        agent: String,
    ) {
        self.open_shared_task(device.clone(), id);
        self.turn_face(TaskTarget::Shared(device.clone(), id), true);
        self.selected_shared = None;
        self.restore_shared = Some(self.paired.created(device, scope, id, agent));
    }

    pub(crate) fn paired_tasks(&mut self) -> &mut crate::devices::PairedTasks {
        &mut self.paired
    }

    pub(crate) fn sync_schedules(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        directory: &crate::devices::PairedSessions,
        visible: bool,
    ) {
        // Every tab does this, so Scheduled is complete when someone opens it.
        self.jobs.sync(ctx, client, directory, visible);
    }

    pub(crate) fn schedule_task(&mut self, instructions: String, from_geni: bool) {
        self.open_scheduled();
        self.jobs.propose(instructions, from_geni);
    }

    pub fn open_scheduled(&mut self) {
        self.tab = TaskTab::Scheduled;
    }

    pub fn reveal_schedule(&mut self, job: u64) {
        self.open_scheduled();
        self.jobs.reveal(job);
    }

    pub(crate) fn view(&self) -> TaskView {
        TaskView {
            tab: self.tab,
            selected: self.selected,
            session: self.selected_session,
            shared: self
                .selected_shared
                .as_ref()
                .and_then(|id| self.paired.reference(id))
                .or_else(|| self.restore_shared.clone()),
            review: self.review_on_narrow,
            important_open: self.folds.important_open,
            resolved_open: self.folds.resolved_open,
        }
    }

    pub(crate) fn restore_view(&mut self, view: TaskView) {
        self.tab = view.tab;
        self.select(view.selected);
        self.selected_session = view.session;
        self.restore_shared = view.shared;
        self.review_on_narrow = view.review;
        // The window came back by itself. Nobody chose anything.
        self.chosen = false;
        self.folds.important_open = view.important_open;
        self.folds.resolved_open = view.resolved_open;
    }

    pub fn take_suggested_meeting(&mut self) -> Option<u64> {
        self.suggestions.take_meeting()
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
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        profiles: &[&AgentProfile],
        folder: &str,
        mut sources: SessionSources<'_>,
        attention: &[Attention],
        screen: &mut dyn AgentScreen,
    ) -> Option<AgentTarget> {
        // One tab has the whole frame. Another one that someone chooses draws
        // in full in the next frame.
        let tab = self.tab;
        self.in_sight = None;
        let sessions = sources.local;
        let workers = crate::jobs::Workers { profiles, folder };
        self.removable = client.supports_task_removal();
        self.load(ctx, client, &sources, attention);
        let page = ctx.available_rect();
        let mut pane = ListPane::tasks(ctx, self.reads());
        let alone = pane.alone();
        let (mut next, mut asked) = (None, page::Asked::default());
        pane.list(ctx, |ui| match tab {
            TaskTab::All => (next, asked.command) = self.feed(ui, sessions),
            TaskTab::Suggested => (next, asked.command) = self.suggested(ui),
            TaskTab::Scheduled => next = self.jobs.list(ui, workers),
        });
        pane.details(ctx, |ui| match tab {
            TaskTab::All => {
                let page = self.page(ui, client, profiles, &mut sources, alone, screen);
                asked.command = asked.command.take().or(page.command);
                asked.open = page.open;
            }
            TaskTab::Suggested => self.suggestions.page(ui, alone),
            TaskTab::Scheduled => {
                let run = self.jobs.page(ui, client, workers, sessions, alone);
                asked.open = run.map(AgentTarget::Scheduled);
            }
        });
        let page::Asked { command, mut open } = asked;
        match tab {
            TaskTab::All => {}
            TaskTab::Suggested => match self.suggestions.settle(ctx, client) {
                Some(Ok(text)) => {
                    self.message = Some(Message::new(text, None));
                    // An added task belongs on the list at once.
                    self.refreshed = None;
                }
                Some(Err(error)) => self.error = Some(error),
                None => {}
            },
            TaskTab::Scheduled => {
                if let Some(error) = self.jobs.settle(ctx, client, workers) {
                    self.error = Some(error);
                }
            }
        }
        let cleared = self.confirm_clear(ctx).map(Command::Clear);
        let command = self.notice(ctx, page).or(cleared).or(command);
        if let Some(title) = self.start_agent.take() {
            open = Some(AgentTarget::NewTask(title));
        }
        if let Some(command) = command {
            self.apply(ctx, client, command);
        }
        if let Some((_, chat)) = &mut self.chat
            && (chat.take_open_terminal() || chat.take_resumed_cli().is_some())
            && let Some(task) = self.selected
        {
            self.turn_face(TaskTarget::Local(task), false);
            ctx.request_repaint();
        }
        if let Some(id) = self.open_assignment
            && let Some(assignment) = self.assignments.get_mut(&id)
        {
            let (show, updated) = assignment.show(ctx, client, profiles, folder);
            if !show {
                self.open_assignment = None;
            }
            if assignment.finished() {
                self.assignments.remove(&id);
            }
            if let Some(task) = updated {
                self.selected_session = task.sessions.first().copied();
                self.chosen = true;
                self.update(task);
                self.refreshed = None;
                ctx.request_repaint();
            }
        }
        if let Some(next) = next {
            self.tab = next;
        }
        if self.tab != tab {
            ctx.request_repaint();
        }
        open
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
        if let Some(selection) = self.paired.resolve_review(&mut self.restore_shared) {
            self.selected_shared = Some(selection);
        }
        self.refresh(ctx, client);
        self.observe_status(sources.local, attention);
        self.load_shared(sources.paired);
        if self.draft.is_none()
            && self
                .selected
                .is_some_and(|id| !self.tasks.iter().any(|task| task.id == id))
        {
            self.select(None);
        }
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
    }

    /// The tasks of paired devices. A device that has to answer again keeps
    /// its last ones on the screen until it does.
    fn load_shared(&mut self, agents: &PairedSessions) {
        let paired = &self.paired;
        let mut rows: Vec<_> = paired
            .reports()
            .flat_map(|(host, name, server, tasks)| {
                tasks.iter().map(move |task| SharedTask {
                    host: host.to_owned(),
                    name: name.to_owned(),
                    server,
                    id: task.id,
                    title: task.title.clone(),
                    activity: paired.activity(host, task, agents),
                    agent: paired.agent(host, task, agents),
                })
            })
            .collect();
        let before = std::mem::take(&mut self.shared);
        rows.extend(before.into_iter().filter(|row| paired.lapsed(&row.host)));
        self.shared = rows;
        self.shared_history.observe(
            self.shared
                .iter_mut()
                .map(|row| ((row.host.clone(), row.id), &mut row.activity)),
            wall_millis(),
        );
        if let Some((host, id)) = &self.selected_shared
            && !self
                .shared
                .iter()
                .any(|task| &task.host == host && task.id == *id)
        {
            self.select(None);
        }
    }

    /// Whether a narrow window shows the page instead of the list.
    fn reads(&self) -> bool {
        match self.tab {
            TaskTab::All => {
                self.review_on_narrow && (self.selected.is_some() || self.selected_shared.is_some())
            }
            TaskTab::Suggested => self.suggestions.reads(),
            TaskTab::Scheduled => self.jobs.reads(),
        }
    }

    /// Suggested has the same box for a new task as All.
    fn suggested(&mut self, ui: &mut egui::Ui) -> (Option<TaskTab>, Option<Command>) {
        let mut suggestions = std::mem::take(&mut self.suggestions);
        let head = suggestions.list(ui, |ui| self.composer(ui, false));
        self.suggestions = suggestions;
        head
    }

    fn linked_session(&self, task: &Task, sessions: &[Session]) -> Option<u64> {
        let available = |id| linked_agent(id, sessions).is_some();
        self.selected_session
            .filter(|&id| task.sessions.contains(&id) && available(id))
            .or_else(|| task.sessions.iter().copied().find(|&id| available(id)))
    }

    fn review_pager(&self, task: &TaskTarget, sessions: &[Session]) -> Option<review::Pager> {
        let (important, resolved) = task_groups(&self.tasks, sessions, self.scope());
        let (shared_important, shared_resolved) = shared_groups(&self.shared, self.scope());
        let [important_open, resolved_open] = self.folds.visible(self.scope().filter_id());
        let visible: Vec<_> = [
            (important, shared_important, important_open),
            (resolved, shared_resolved, resolved_open),
        ]
        .into_iter()
        .filter(|(_, _, open)| *open)
        .flat_map(|(rows, shared, _)| {
            feed::combined(rows, shared, &self.status_stamps, sessions)
                .into_iter()
                .map(|row| row.key)
        })
        .collect();
        review::Pager::locate(&visible, task)
    }

    fn observe_status(&mut self, sessions: &[Session], attention: &[Attention]) {
        self.status_stamps
            .retain(|id, _| self.tasks.iter().any(|task| task.id == *id));
        let now = wall_millis();
        let mut changed = Vec::new();
        for task in &self.tasks {
            if !task.done && !task.sessions.is_empty() && task_session(task, sessions).is_none() {
                continue;
            }
            let status = task_status(task, sessions);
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
            query: self.search.text(),
            stamps: Some(&self.status_stamps),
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
        let Some(message) = &self.message else {
            // This one goes away by itself once a read works again.
            let unread = match self.tab {
                TaskTab::All => self.unread.as_deref(),
                TaskTab::Suggested => self.suggestions.unread(),
                TaskTab::Scheduled => self.jobs.unread(),
            };
            toast(ctx, id, page, unread?, None);
            return None;
        };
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
        }
        ctx.request_repaint();
        None
    }

    fn select(&mut self, id: Option<u64>) {
        self.restore_shared = None;
        self.selected_shared = None;
        self.review_on_narrow = id.is_some();
        self.chosen = id.is_some();
        if self.selected != id {
            if let Some(draft) = self.draft.take()
                && self.edit_changed(&draft)
            {
                self.edits.insert(draft.id, draft);
            }
            self.selected = id;
            self.selected_session = None;
            self.draft = id.and_then(|id| self.edits.remove(&id));
            self.confirm_remove = false;
            self.error = None;
        }
    }

    fn select_target(&mut self, target: TaskTarget) {
        match target {
            TaskTarget::Local(id) => self.select(Some(id)),
            TaskTarget::Shared(host, id) => {
                self.select(None);
                self.selected_shared = Some((host, id));
                self.review_on_narrow = true;
                self.chosen = true;
            }
        }
    }

    /// Whether the page has the conversation. `rests` says that it starts
    /// with that, because the task is done and nothing runs its agent.
    fn reads_conversation(&mut self, task: &TaskTarget, rests: bool) -> bool {
        let chosen = self.chosen;
        let face = self.faces.entry(task.clone()).or_insert(Face {
            reads: rests,
            picked: false,
        });
        if chosen && !face.picked {
            face.reads = rests;
        }
        face.reads
    }

    /// Someone wants to read what was said, or to type in the terminal.
    fn turn_face(&mut self, task: TaskTarget, reads: bool) {
        let face = Face {
            reads,
            picked: true,
        };
        self.faces.insert(task, face);
        self.chosen = true;
    }

    /// Whether the agent of a task opens for the one who chose it. The one of
    /// a task that is done waits until someone asks for its terminal.
    fn opens_agent(&self, task: &TaskTarget, done: bool) -> bool {
        !done || self.faces.get(task).is_some_and(|face| face.picked)
    }

    fn edit_changed(&self, draft: &Task) -> bool {
        self.tasks
            .iter()
            .find(|task| task.id == draft.id)
            .is_none_or(|saved| draft.title != saved.title || draft.notes != saved.notes)
    }

    fn close_chat(&mut self) {
        if let Some((id, chat)) = self.chat.take()
            && let Some(input) = chat.take_unfinished_input()
        {
            self.chat_input.insert(id, input);
        }
    }

    /// The terminal only needs task links for its sidebar. Keep the current
    /// links visible while the host loads the next list.
    pub(crate) fn refresh_terminal(&mut self, ctx: &egui::Context, client: &mut Client) {
        let Some(last) = self.refreshed else {
            return self.refresh(ctx, client);
        };
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if last.elapsed() >= interval
            && let Some(reply) = self
                .task_read
                .poll(ctx, client, last, refresh::Query::Tasks)
        {
            self.apply_tasks(reply);
        }
    }

    pub(crate) fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        self.task_read.cancel();
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.apply_tasks(client.call(Action::Tasks));
        }
    }

    fn apply_tasks(&mut self, reply: std::io::Result<Reply>) {
        self.refreshed = Some(Instant::now());
        self.unread = match reply {
            Ok(Reply::Tasks(tasks)) => {
                self.tasks = tasks;
                self.listed = true;
                None
            }
            Ok(Reply::Error(error)) => Some(error),
            _ => Some("Could not read Tasks.".into()),
        };
    }

    fn apply(&mut self, ctx: &egui::Context, client: &mut Client, command: Command) {
        self.error = None;
        let result = match command {
            Command::Save(task, kind) => {
                match client.call(Action::SaveTask {
                    id: (task.id != 0).then_some(task.id),
                    version: (task.id != 0).then_some(task.version),
                    title: task.title,
                    notes: task.notes,
                    done: task.done,
                }) {
                    Ok(Reply::Task(updated)) => {
                        match kind {
                            SaveKind::Add => {
                                self.title.clear();
                                // Suggested can add one too.
                                self.tab = TaskTab::All;
                                self.select(Some(updated.id));
                            }
                            SaveKind::Toggle => {
                                let mut undo = updated.clone();
                                undo.done = !undo.done;
                                self.message =
                                    Some(Message::marked(updated.done, Undo::Local(undo)));
                            }
                            SaveKind::Edit => {
                                self.draft = None;
                                self.confirm_remove = false;
                                self.message = None;
                            }
                            SaveKind::Undo => self.message = None,
                        }
                        self.update(updated);
                        Ok(())
                    }
                    Ok(Reply::Error(error)) => Err(error),
                    _ => Err("Could not save the task.".into()),
                }
            }
            Command::Link(task, session, linked) => {
                match client.call(Action::LinkTaskSession {
                    task: task.id,
                    version: task.version,
                    links_version: task.links_version,
                    session,
                    linked,
                }) {
                    Ok(Reply::Task(updated)) => {
                        if linked {
                            self.selected_session = Some(session);
                        }
                        self.update(updated);
                        Ok(())
                    }
                    Ok(Reply::Error(error)) => Err(error),
                    _ => Err("Could not update the linked session.".into()),
                }
            }
            Command::Remove(task) => {
                self.confirm_remove = false;
                let removed = self.remove(client, &task);
                if removed.is_ok() {
                    self.message = Some(Message::new("Task removed", None));
                }
                removed
            }
            Command::Clear(tasks) => tasks.iter().try_for_each(|task| self.remove(client, task)),
        };
        self.error = result.err();
        self.refreshed = None;
        ctx.request_repaint();
    }

    fn remove(&mut self, client: &mut Client, task: &Task) -> Result<(), String> {
        match client.call(Action::RemoveTask {
            id: task.id,
            version: task.version,
            links_version: task.links_version,
        }) {
            Ok(Reply::Ok) => {
                self.tasks.retain(|existing| existing.id != task.id);
                self.assignments.remove(&task.id);
                self.edits.remove(&task.id);
                self.draft = None;
                self.select(None);
                Ok(())
            }
            Ok(Reply::Error(error)) => Err(error),
            _ => Err("Could not confirm the task removal.".into()),
        }
    }

    fn update(&mut self, updated: Task) {
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == updated.id) {
            *task = updated;
        } else {
            self.tasks.push(updated);
        }
    }
}

fn account_label(session: &Session, profiles: &[&AgentProfile]) -> String {
    let (provider, id) = if let Some(cli) = &session.cli {
        (cli.provider, cli.id.as_str())
    } else if let Some(id) = session.codex_profile.as_deref() {
        (togle_session::Provider::Codex, id)
    } else {
        return "Saved conversation".into();
    };
    let profile = profiles
        .iter()
        .copied()
        .find(|profile| profile.provider == provider && profile.id == id)
        .or(session.cli.as_ref());
    components::agent_caption(provider, profile.map(|profile| profile.name.as_str()))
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
}

impl Message {
    fn new(text: &'static str, undo: Option<Undo>) -> Self {
        Self {
            text,
            undo,
            until: Instant::now() + Duration::from_secs(5),
        }
    }

    fn marked(done: bool, undo: Undo) -> Self {
        let text = if done {
            "Task marked as done"
        } else {
            "Task reopened"
        };
        Self::new(text, Some(undo))
    }
}

/// What the page of a task needs from around it.
#[derive(Clone, Copy)]
pub(crate) struct PageView<'a> {
    sources: &'a SessionSources<'a>,
    can_start_agent: bool,
    /// The page took the place of the list.
    alone: bool,
    account: Option<&'a str>,
}

fn confirm_removal(ui: &mut egui::Ui, task: &Task, confirming: &mut bool) -> Option<Command> {
    review_actions(ui, |ui| {
        Words::Body.show(ui, Density::Desktop, "Remove this task?");
        let press = |ui: &mut egui::Ui, action: ReviewAction| {
            action.button(ui, Density::Desktop, true).clicked()
        };
        if press(ui, ReviewAction::Cancel) {
            *confirming = false;
        }
        press(ui, ReviewAction::ConfirmRemove).then(|| Command::Remove(task.clone()))
    })
}

type TaskRows<'a> = Vec<(&'a Task, TaskStatus)>;

#[derive(Default)]
struct TaskScope<'a> {
    status: Option<TaskStatus>,
    device: Option<&'a TaskDevice>,
    project: Option<&'a str>,
    query: &'a str,
    stamps: Option<&'a BTreeMap<u64, TaskStamp>>,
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

fn task_groups<'a>(
    tasks: &'a [Task],
    sessions: &[Session],
    scope: TaskScope<'_>,
) -> (TaskRows<'a>, TaskRows<'a>) {
    let query = scope.query.trim().to_lowercase();
    let mut ordered: Vec<_> = tasks
        .iter()
        .rev()
        .filter_map(|task| {
            let status = task_status(task, sessions);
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

pub(crate) fn task_age(at: Option<i64>) -> Option<String> {
    components::task_age((at?.max(0) as u64).saturating_mul(1000), wall_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_task_refresh_keeps_the_last_list_on_error_and_recovers() {
        let mut panel = TaskPanel::default();
        panel.apply_tasks(Ok(Reply::Tasks(vec![task(1, "First", false)])));
        panel.apply_tasks(Ok(Reply::Error("Try again".into())));
        assert_eq!(panel.tasks[0].id, 1);
        assert_eq!(panel.unread.as_deref(), Some("Try again"));
        panel.apply_tasks(Ok(Reply::Tasks(vec![task(2, "Second", false)])));
        assert_eq!(panel.tasks[0].id, 2);
        assert!(panel.unread.is_none());
        assert!(panel.listed);
        assert!(panel.refreshed.is_some());
    }

    fn task(id: u64, title: &str, done: bool) -> Task {
        Task {
            id,
            version: 1,
            title: title.into(),
            notes: String::new(),
            done,
            updated_at: None,
            sessions: Vec::new(),
            links_version: None,
        }
    }

    #[test]
    fn renamed_tasks_show_the_provider_and_its_profile_not_the_task_title() {
        let mut row: Session = serde_json::from_value(serde_json::json!({
            "id":3,"pid":55,"folder":"repo","label":"Compare the notes",
            "cli":{"id":"one","name":"Work","provider":"claude"}
        }))
        .unwrap();
        let other = AgentProfile {
            id: "one".into(),
            name: "Personal".into(),
            provider: togle_session::Provider::Codex,
        };
        let linked = AgentProfile {
            id: "one".into(),
            name: "Design".into(),
            provider: togle_session::Provider::Claude,
        };
        assert_eq!(account_label(&row, &[&other]), "Claude Code · Work");
        assert_eq!(
            account_label(&row, &[&other, &linked]),
            "Claude Code · Design"
        );
        row.cli = None;
        row.codex_profile = Some("one".into());
        assert_eq!(account_label(&row, &[&linked, &other]), "Codex · Personal");
        assert_eq!(account_label(&row, &[&linked]), "Codex");
    }

    #[test]
    fn a_task_ignores_stale_links_to_shells_and_scheduled_runs() {
        let master: Session = serde_json::from_value(serde_json::json!({
            "id":3,"pid":55,"folder":"repo","ended":true,
            "cli":{"id":"profile-1","name":"Work","provider":"claude"}
        }))
        .unwrap();
        let shell = Session {
            id: 1,
            parent: Some(3),
            cli: None,
            ended: false,
            ..master.clone()
        };
        let job = Session {
            id: 2,
            background_job: Some(1),
            ended: false,
            working: true,
            ..master.clone()
        };
        let rows = [shell, job, master];
        let panel = TaskPanel {
            selected_session: Some(1),
            ..Default::default()
        };
        let task = Task {
            sessions: vec![1, 2, 3],
            ..task(10, "Project", false)
        };
        assert_eq!(panel.linked_session(&task, &rows), Some(3));
        assert_eq!(task_session(&task, &rows).unwrap().id, 3);
        assert_eq!(panel.linked_session(&task, &rows[..2]), None);
        assert_eq!(task_status(&task, &rows), TaskStatus::Open);
    }

    #[test]
    fn review_pager_uses_the_visible_order_and_keeps_edits_between_tasks() {
        let mut panel = TaskPanel {
            tasks: vec![
                task(1, "Release archive", true),
                task(2, "Write instructions", false),
                task(3, "Release notes", false),
            ],
            ..TaskPanel::default()
        };
        assert_eq!(
            panel.review_pager(&TaskTarget::Local(3), &[]),
            Some(review::Pager {
                position: 1,
                count: 2,
                previous: None,
                next: Some(TaskTarget::Local(2)),
            })
        );
        assert_eq!(panel.review_pager(&TaskTarget::Local(1), &[]), None);
        panel.search = ListSearch::of("release");
        assert_eq!(
            panel.review_pager(&TaskTarget::Local(3), &[]),
            Some(review::Pager {
                position: 1,
                count: 2,
                previous: None,
                next: Some(TaskTarget::Local(1)),
            })
        );
        assert_eq!(
            panel.review_pager(&TaskTarget::Local(1), &[]),
            Some(review::Pager {
                position: 2,
                count: 2,
                previous: Some(TaskTarget::Local(3)),
                next: None,
            })
        );

        panel.select(Some(3));
        let mut draft = panel.tasks[2].clone();
        draft.notes = "Keep these unsaved notes".into();
        panel.draft = Some(draft);
        panel.select(Some(1));
        assert!(panel.draft.is_none());
        panel.open_scheduled();
        let edit = panel
            .pending_edit()
            .expect("A hidden task still owns its edit");
        assert_eq!(edit, PendingEdit::Task(3));
        panel.reveal_edit(edit);
        assert_eq!(panel.selected, Some(3));
        assert_eq!(panel.tab, TaskTab::All);
        assert!(panel.review_on_narrow);
        assert_eq!(
            panel.draft.as_ref().unwrap().notes,
            "Keep these unsaved notes"
        );
        assert!(panel.tasks[2].notes.is_empty());
        panel.title = "Another task".into();
        let first = panel.pending_edit().unwrap();
        assert_eq!(first, PendingEdit::New);
        panel.reveal_edit(first);
        assert!(!panel.review_on_narrow && panel.focus_title);
        assert_eq!(panel.title, "Another task");
        panel.title.clear();
        assert_eq!(panel.pending_edit(), Some(PendingEdit::Task(3)));
    }

    #[test]
    fn shared_tasks_with_matching_numbers_keep_their_device_identity() {
        let panel = TaskPanel {
            tasks: vec![task(1, "Local task", false)],
            shared: ["Laptop", "Server"]
                .into_iter()
                .map(|name| SharedTask {
                    host: name.to_lowercase(),
                    name: name.into(),
                    server: name == "Server",
                    title: "Shared task".into(),
                    id: 1,
                    activity: components::TaskActivity::agent(
                        TaskStatus::Ready,
                        0,
                        "/private/shared-project",
                        "Review",
                        Some("Test account"),
                    ),
                    agent: None,
                })
                .collect(),
            ..TaskPanel::default()
        };
        let laptop = TaskTarget::Shared("laptop".into(), 1);
        let server = TaskTarget::Shared("server".into(), 1);
        let page = panel.review_pager(&laptop, &[]).unwrap();
        assert_eq!(page.previous, Some(TaskTarget::Local(1)));
        assert_eq!(page.next, Some(server));

        let device = TaskDevice::Shared("server".into());
        let scope = TaskScope {
            device: Some(&device),
            ..TaskScope::default()
        };
        let (locals, _) = task_groups(&panel.tasks, &[], scope);
        let (shared, _) = shared_groups(
            &panel.shared,
            TaskScope {
                device: Some(&device),
                ..TaskScope::default()
            },
        );
        assert!(locals.is_empty());
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].host, "server");
    }

    #[test]
    fn a_new_request_moves_a_saved_task_and_a_poll_keeps_its_position() {
        let mut panel = TaskPanel {
            tasks: vec![
                Task {
                    sessions: vec![8],
                    ..task(1, "Check the build", false)
                },
                task(2, "Publish notes", false),
            ],
            ..TaskPanel::default()
        };
        let mut session: Session = serde_json::from_value(serde_json::json!({
            "id":8, "pid":42, "folder":"workspace", "working":true,
            "cli":{"id":"build","name":"Build","provider":"claude"}
        }))
        .unwrap();
        panel.observe_status(std::slice::from_ref(&session), &[]);
        assert_eq!(
            panel
                .review_pager(&TaskTarget::Local(1), std::slice::from_ref(&session))
                .unwrap()
                .position,
            2
        );

        session.waiting = 1;
        let notice = |request| Attention {
            id: AttentionId {
                session: 8,
                request,
            },
            label: "Fixture agent".into(),
            provider: None,
            question: true,
            unread: true,
        };
        panel.observe_status(std::slice::from_ref(&session), &[notice(4)]);
        assert_eq!(
            panel
                .review_pager(&TaskTarget::Local(1), std::slice::from_ref(&session))
                .unwrap()
                .position,
            1
        );
        let marked = panel.latest_change;
        panel.observe_status(std::slice::from_ref(&session), &[]);
        assert_eq!(panel.latest_change, marked);
        panel.observe_status(std::slice::from_ref(&session), &[notice(5)]);
        assert_eq!(panel.latest_change, marked + 1);
    }

    #[test]
    fn task_groups_keep_resolved_folded_until_a_matching_search_or_filter() {
        let mut panel = TaskPanel::default();
        let task = Task {
            id: 1,
            version: 1,
            title: "Prepare release".into(),
            notes: "Check the migration".into(),
            done: false,
            updated_at: None,
            sessions: vec![10],
            links_version: None,
        };
        panel.tasks = vec![
            task.clone(),
            Task {
                id: 2,
                title: "Verify release artifacts".into(),
                notes: "Migration evidence attached".into(),
                done: true,
                sessions: Vec::new(),
                ..task
            },
        ];
        let session = Session {
            id: 10,
            pid: 11,
            folder: "workspace/Release".into(),
            parent: None,
            ended: false,
            codex_profile: Some("personal".into()),
            label: None,
            sign_in: false,
            waiting: 1,
            commands_running: false,
            new_turn: None,
            agent_status: None,
            working: true,
            background_job: None,
            can_resume: false,
            legacy_chat: false,
            cli: None,
            updated_at: 0,
            imported: None,
            outside: None,
            program: None,
        };
        let sessions = &[session];
        let (important, resolved) = task_groups(&panel.tasks, sessions, TaskScope::default());
        assert!(panel.folds.important_open && !panel.folds.resolved_open);
        assert_eq!(
            (important[0].0.id, important[0].1),
            (1, TaskStatus::NeedsInput)
        );
        assert_eq!((resolved[0].0.id, resolved[0].1), (2, TaskStatus::Resolved));

        let (important, resolved) = task_groups(
            &panel.tasks,
            sessions,
            TaskScope {
                status: Some(TaskStatus::Resolved),
                query: " MIGRATION ",
                ..TaskScope::default()
            },
        );
        assert!(important.is_empty());
        assert_eq!(resolved.len(), 1);
        assert!(!panel.folds.resolved_open);
        let (important, resolved) = task_groups(
            &panel.tasks,
            sessions,
            TaskScope {
                status: Some(TaskStatus::Open),
                query: "release",
                ..TaskScope::default()
            },
        );
        assert!(important.is_empty() && resolved.is_empty());

        let (important, resolved) = task_groups(
            &panel.tasks,
            sessions,
            TaskScope {
                device: Some(&TaskDevice::Local),
                project: Some("release"),
                ..TaskScope::default()
            },
        );
        assert_eq!(important.len(), 1);
        assert!(resolved.is_empty());
    }

    #[test]
    fn a_task_has_its_terminal_until_someone_wants_to_read() {
        let mut panel = TaskPanel::default();
        let (open, done) = (TaskTarget::Local(4), TaskTarget::Local(5));
        panel.select(Some(4));
        assert!(panel.chosen && !panel.reads_conversation(&open, false));
        assert!(panel.opens_agent(&open, false));
        // Nothing starts for a task that is done.
        panel.select(Some(5));
        assert!(panel.reads_conversation(&done, true));
        assert!(!panel.opens_agent(&done, true));
        // The page stays when someone reopens the task there.
        panel.chosen = false;
        assert!(panel.reads_conversation(&done, false));
        panel.turn_face(done.clone(), false);
        assert!(panel.chosen && !panel.reads_conversation(&done, true));
        assert!(panel.opens_agent(&done, true));
        // What someone decided is still there when they come back.
        panel.turn_face(open.clone(), true);
        panel.select(Some(5));
        panel.select(Some(4));
        assert!(panel.reads_conversation(&open, false));
    }

    #[test]
    fn task_row_opens_review_when_its_title_is_clicked() {
        let mut panel = TaskPanel {
            tasks: vec![Task {
                id: 42,
                version: 1,
                title: "Prepare release".into(),
                notes: String::new(),
                done: false,
                updated_at: None,
                sessions: Vec::new(),
                links_version: None,
            }],
            ..TaskPanel::default()
        };
        let ctx = egui::Context::default();
        togle_native_terminal::theme::apply_desktop(&ctx);
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(310.0, 480.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| panel.feed(ui, &[]));
                },
            )
        };
        let position = draw(Vec::new())
            .shapes
            .iter()
            .find_map(|shape| {
                let egui::Shape::Text(text) = &shape.shape else {
                    return None;
                };
                (text.galley.text() == "Prepare release")
                    .then(|| text.visual_bounding_rect().center())
            })
            .expect("visible task title");
        let mouse = |pressed| egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(position), mouse(true)]);
        draw(vec![mouse(false)]);
        assert_eq!(panel.selected, Some(42));
        assert!(panel.review_on_narrow);
    }
}
