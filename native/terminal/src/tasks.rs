use crate::devices::News;
use eframe::egui;
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use togle_native_host::Client;
use togle_native_terminal::{
    theme,
    ui::{
        self as components, Density, Listed, MenuItem, ReviewAction, StartPane, TaskOwner,
        TaskStatus, TaskToolbar, ToolbarEvent, ToolbarIcon,
        page::{ButtonStyle, Field, SmallStyle, Words, actions, button, small_button},
        review_actions, task_details, toast,
    },
};
use togle_session::{Action, AgentProfile, Attention, AttentionId, Reply, Session, Task};

mod conversation;
mod dev_reload;
pub(crate) use conversation::ReviewPane;
pub(crate) use dev_reload::PendingEdit;
mod feed;
mod review;
mod suggested;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum TaskTab {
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

pub(crate) fn device_menu<'a>(
    ui: &mut egui::Ui,
    device: &mut Option<TaskDevice>,
    hosts: impl IntoIterator<Item = (&'a str, &'a str)>,
) {
    components::menu_divider(ui);
    components::menu_heading(ui, "Device");
    let every = MenuItem::new("All devices").checked(device.is_none());
    if every.show(ui, true) {
        *device = None;
    }
    let local = *device == Some(TaskDevice::Local);
    if MenuItem::new("This computer").checked(local).show(ui, true) {
        *device = Some(TaskDevice::Local);
    }
    let mut names = hosts.into_iter().collect::<Vec<_>>();
    names.sort_by_key(|(id, name)| (name.to_lowercase(), *id));
    for (id, name) in names {
        let chosen = matches!(device.as_ref(), Some(TaskDevice::Shared(want)) if want == id);
        if MenuItem::new(name).checked(chosen).show(ui, true) {
            *device = Some(TaskDevice::Shared(id.to_owned()));
        }
    }
}

struct SharedTask {
    host: String,
    name: String,
    server: bool,
    id: u64,
    title: String,
    activity: components::TaskActivity,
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

impl TaskTab {
    fn show(&mut self, ui: &mut egui::Ui) {
        ui.scope_builder(egui::UiBuilder::new().id("workspace-task-views"), |ui| {
            self.draw(ui)
        });
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.x = 1.;
        ui.spacing_mut().button_padding = egui::vec2(4., 7.);
        ui.style_mut()
            .text_styles
            .insert(egui::TextStyle::Button, theme::semibold(11.));
        let tabs = [
            (Self::All, "All"),
            (Self::Suggested, "Suggested"),
            (Self::Scheduled, "Scheduled"),
        ];
        if let Some(tab) = components::tabs(ui, Density::Desktop, &tabs, *self) {
            *self = tab;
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
    status_stamps: BTreeMap<u64, TaskStamp>,
    latest_change: u64,
    refreshed: Option<Instant>,
    selected: Option<u64>,
    selected_shared: Option<(String, u64)>,
    restore_shared: Option<crate::devices::TaskReference>,
    paired: crate::devices::PairedTasks,
    shared: Vec<SharedTask>,
    shared_history: components::TaskHistory<(String, u64)>,
    selected_session: Option<u64>,
    review_on_narrow: bool,
    title: String,
    focus_title: bool,
    /// The title someone chose to start with an agent.
    start_agent: Option<String>,
    /// Whether the host can remove tasks.
    removable: bool,
    /// The tasks that "Clear list" asked about.
    clearing: Option<Vec<Task>>,
    query: String,
    searching: bool,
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
            status_stamps: BTreeMap::new(),
            latest_change: 0,
            refreshed: None,
            selected: None,
            selected_shared: None,
            restore_shared: None,
            paired: crate::devices::PairedTasks::default(),
            shared: Vec::new(),
            shared_history: Default::default(),
            selected_session: None,
            review_on_narrow: false,
            title: String::new(),
            focus_title: false,
            start_agent: None,
            removable: false,
            clearing: None,
            query: String::new(),
            searching: false,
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
    at: u64,
    sequence: u64,
}

fn task_time(task: &Task, stamp: Option<&TaskStamp>) -> u64 {
    // Saved tasks use seconds. Session reports and the shared feed use milliseconds.
    let saved = (task.updated_at.unwrap_or_default().max(0) as u64).saturating_mul(1000);
    saved.max(stamp.map_or(0, |stamp| stamp.at))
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
    let mut status = TaskStatus::Open;
    for session in sessions {
        if !task.sessions.contains(&session.id) || !active_agent(session) {
            continue;
        }
        if session.waiting > 0 {
            return TaskStatus::NeedsInput;
        }
        if session.working {
            status = TaskStatus::Working;
        } else if status == TaskStatus::Open {
            status = TaskStatus::Ready;
        }
    }
    status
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
    Resumed(Box<Session>),
    Shared(crate::devices::PairedSelection),
}

pub(crate) struct SessionSources<'a> {
    pub local: &'a [Session],
    pub names: &'a components::SessionNames,
    pub paired: &'a mut crate::devices::PairedSessions,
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
        self.refreshed = None;
        self.filter = None;
        self.device = None;
        self.project = None;
        self.query.clear();
        self.folds.important_open = true;
        self.folds.resolved_open = true;
        self.select(Some(id));
    }

    pub(crate) fn open_agent_task(&mut self, tasks: Vec<Task>, id: u64, session: u64) {
        self.tasks = tasks;
        self.open_task(id);
        self.selected_session = Some(session);
        self.refreshed = Some(Instant::now());
    }

    pub(crate) fn open_shared_task(&mut self, device: String, id: u64) {
        self.tab = TaskTab::All;
        self.device = Some(TaskDevice::Shared(device.clone()));
        self.filter = None;
        self.project = None;
        self.query.clear();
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
        self.jobs.sync(
            ctx,
            client,
            directory,
            visible && self.tab == TaskTab::Scheduled,
        );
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

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        profiles: &[&AgentProfile],
        folder: &str,
        sources: SessionSources<'_>,
        attention: &[Attention],
    ) -> Option<AgentTarget> {
        let sessions = sources.local;
        self.removable = client.supports_task_removal();
        if self.tab == TaskTab::All || self.paired.has_unfinished_input() {
            self.paired.refresh(ctx, client);
            if let Some(selection) = self.paired.resolve_review(&mut self.restore_shared) {
                self.selected_shared = Some(selection);
            }
        }
        if self.tab == TaskTab::Scheduled {
            return egui::CentralPanel::default()
                .show(ctx, |ui| {
                    self.jobs
                        .show(ui, client, profiles, sessions, folder, |ui| {
                            self.tab.show(ui)
                        })
                })
                .inner
                .map(AgentTarget::Scheduled);
        }
        if self.tab == TaskTab::Suggested {
            self.show_suggested(ctx, client);
            return None;
        }

        self.refresh(ctx, client);
        self.observe_status(sessions, attention);
        let paired = &self.paired;
        let agents = &*sources.paired;
        self.shared = paired
            .reports()
            .flat_map(|(host, name, server, tasks)| {
                tasks.iter().map(move |task| SharedTask {
                    host: host.to_owned(),
                    name: name.to_owned(),
                    server,
                    id: task.id,
                    title: task.title.clone(),
                    activity: paired.activity(host, task, agents),
                })
            })
            .collect();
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
        let split = ctx.content_rect().width() > 760.0 && ctx.available_rect().width() >= 590.0;
        let page = ctx.available_rect();
        let mut command = None;
        let mut open = None;
        if split {
            let colors = theme::palette(&ctx.style().visuals);
            let feed = egui::SidePanel::left("tasks-feed")
                .default_width(256.0)
                .width_range(256.0..=370.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::side_top_panel(&ctx.style())
                        .inner_margin(egui::Margin::symmetric(9, 16))
                        .fill(colors.surface)
                        .stroke(egui::Stroke::NONE),
                )
                .show(ctx, |ui| {
                    command = self.feed(ui, sessions);
                });
            let edge = feed.response.rect;
            let divider = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("tasks-feed-divider"),
            ));
            divider.line_segment(
                [
                    edge.right_top() - egui::vec2(0.5, 0.0),
                    edge.right_bottom() - egui::vec2(0.5, 0.0),
                ],
                egui::Stroke::new(1.0_f32, colors.line),
            );
            divider.rect_filled(
                egui::Rect::from_center_size(edge.right_center(), egui::vec2(4., 36.)),
                2.,
                colors.muted.gamma_multiply(0.55),
            );
        }
        let reads = split
            || self.review_on_narrow && (self.selected.is_some() || self.selected_shared.is_some());
        // The page of a task reaches every edge. The list keeps its room.
        let frame =
            egui::Frame::central_panel(&ctx.style()).inner_margin(if reads { 0 } else { 16 });
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if self.tab != TaskTab::All {
                ctx.request_repaint();
                return;
            }
            if !reads {
                ui.reset_style();
                command = self.feed(ui, sessions);
                return;
            }
            if self.selected_shared.is_some() {
                self.close_chat();
            }
            if let Some((host, id)) = &self.selected_shared
                && let Some(task) = self
                    .shared
                    .iter()
                    .find(|task| &task.host == host && task.id == *id)
            {
                let pager = split
                    .then(|| self.review_pager(&task.key(), sessions))
                    .flatten();
                let alone = !split;
                let mut linked = self.paired.conversation(host, *id, sources.paired, alone);
                let agent = linked.as_ref().map(|review| review.identity());
                let bar = TaskToolbar {
                    title: &task.title,
                    alone,
                    account: agent.map(|(_, device, account)| (device, account)),
                    opens_agent: linked
                        .as_ref()
                        .is_some_and(|review| review.can_open(sources.paired)),
                    done: task.activity.status == TaskStatus::Resolved,
                    can_mark: linked.as_ref().is_some_and(|review| review.can_mark()),
                    pager: pager.as_ref().map(review::Pager::shown),
                };
                let event = bar.show(ui);
                let page = agent.map(|(session, ..)| {
                    crate::devices::PairedSelection::Open(host.clone(), session.to_string())
                });
                let mut opens = event == Some(ToolbarEvent::OpenAgent);
                match event {
                    Some(ToolbarEvent::Back) => self.review_on_narrow = false,
                    Some(ToolbarEvent::Toggle) => {
                        if let Some(view) = linked.as_mut() {
                            view.toggle(ui, client);
                        }
                    }
                    Some(ToolbarEvent::OpenAgent) => (),
                    Some(turn) => {
                        if let Some(next) = pager.and_then(|pager| pager.target(turn)) {
                            self.select_target(next);
                        }
                    }
                    None => {
                        if let Some(view) = linked {
                            opens = view.show(ui, client, sources.paired);
                        } else {
                            let id = egui::Id::new(("shared-task", host, id));
                            open = task_details(ui, id, |ui| {
                                ui.reset_style();
                                self.paired
                                    .review(ui, client, host, task.id, sources.paired)
                                    .map(AgentTarget::Shared)
                            });
                        }
                    }
                }
                if opens {
                    open = page.map(AgentTarget::Shared);
                }
            } else if let Some(task) = self
                .tasks
                .iter()
                .find(|task| Some(task.id) == self.selected)
                .cloned()
                .or_else(|| self.draft.clone())
            {
                let agent = self
                    .linked_session(&task, sessions)
                    .and_then(|id| sessions.iter().find(|session| session.id == id))
                    .map(|session| (session.id, account_label(session, profiles)));
                let can_mark = self.draft.is_none() && self.open_assignment.is_none();
                let pager = split
                    .then(|| self.review_pager(&TaskTarget::Local(task.id), sessions))
                    .flatten();
                let bar = TaskToolbar {
                    title: &task.title,
                    alone: !split,
                    account: agent
                        .as_ref()
                        .map(|(_, account)| ("This computer", account.as_str())),
                    opens_agent: agent.is_some(),
                    done: task.done,
                    can_mark,
                    pager: pager.as_ref().map(review::Pager::shown),
                };
                match bar.show(ui) {
                    Some(ToolbarEvent::Back) => {
                        self.review_on_narrow = false;
                        ctx.request_repaint();
                        return;
                    }
                    Some(ToolbarEvent::OpenAgent) => {
                        open = agent.as_ref().map(|(id, _)| AgentTarget::Local(*id));
                    }
                    Some(ToolbarEvent::Toggle) => {
                        command = Some(toggle_completion(task));
                        return;
                    }
                    Some(turn) => {
                        if let Some(target) = pager.and_then(|pager| pager.target(turn)) {
                            self.close_chat();
                            self.select_target(target);
                        }
                        ctx.request_repaint();
                        return;
                    }
                    None => {}
                }
                let account = agent.as_ref().map(|(_, account)| account.as_str());
                let view = PageView {
                    sources: &sources,
                    can_start_agent: !profiles.is_empty(),
                    alone: !split,
                    account,
                };
                command = self.review(ui, task, client, view).or(command.take());
            } else {
                self.close_chat();
                self.empty_review(ui);
            }
        });
        command = self.notice(ctx, page).or(command);
        if let Some(title) = self.start_agent.take() {
            open = Some(AgentTarget::NewTask(title));
        }
        if let Some(command) = command {
            self.apply(ctx, client, command);
        }
        if let Some((id, chat)) = &mut self.chat {
            if chat.take_open_terminal() {
                open = Some(AgentTarget::Local(*id));
            }
            if let Some(started) = chat.take_resumed_cli() {
                open = Some(AgentTarget::Resumed(started));
            }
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
                self.update(task);
                self.refreshed = None;
                ctx.request_repaint();
            }
        }
        open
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
            feed::combined(rows, shared, &self.status_stamps)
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
                sequence: 0,
            });
            if signature != stamp.signature {
                stamp.signature = signature;
                stamp.at = now;
                changed.push((source, task.id));
            } else if stamp.at == 0 {
                // The first report may arrive after the task. Routine progress
                // on the same turn must not keep bumping it back to the top.
                stamp.at = source;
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

    fn show_suggested(&mut self, ctx: &egui::Context, client: &mut Client) {
        let split = ctx.content_rect().width() > 760.0 && ctx.available_rect().width() >= 590.0;
        let colors = theme::palette(&ctx.style().visuals);
        let draw = |ui: &mut egui::Ui| {
            ui.label(egui::RichText::new("Tasks").font(theme::display(22.0)));
            ui.add_space(6.0);
            ui.horizontal(|ui| self.tab.show(ui));
            ui.add_space(12.0);
            self.suggestions.show(ui, client);
        };
        if split {
            let side = egui::SidePanel::left("suggested-task-feed")
                .default_width(312.0)
                .width_range(238.0..=370.0)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(16).fill(colors.surface))
                .show(ctx, draw);
            let edge = side.response.rect;
            ctx.layer_painter(side.response.layer_id).line_segment(
                [edge.right_top(), edge.right_bottom()],
                egui::Stroke::new(1.0_f32, colors.line),
            );
            egui::CentralPanel::default().show(ctx, |ui| {
                StartPane {
                    listed: Listed::Tasks,
                    title: "Suggested tasks",
                    text: "Choose a suggestion to review it or add it to Tasks.",
                    action: None,
                }
                .show(ui);
            });
        } else {
            egui::CentralPanel::default().show(ctx, draw);
        }
    }

    fn feed_header(&mut self, ui: &mut egui::Ui, sessions: &[Session]) -> Option<Command> {
        ui.label(egui::RichText::new("Tasks").font(theme::display(22.0)));
        ui.add_space(13.0);
        let mut focus_search = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            self.tab.show(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ToolbarIcon::search(ui, Density::Desktop, self.searching, "Search tasks")
                    .clicked()
                {
                    self.searching = !self.searching;
                    self.query.clear();
                    focus_search = self.searching;
                }
                let narrowed =
                    self.filter.is_some() || self.device.is_some() || self.project.is_some();
                let filter =
                    ToolbarIcon::Filter.show(ui, Density::Desktop, narrowed, "Filter tasks");
                components::menu(&filter, |ui| {
                    let every = MenuItem::new("All statuses").checked(self.filter.is_none());
                    if every.show(ui, true) {
                        self.filter = None;
                    }
                    for status in TaskStatus::ALL {
                        let item = MenuItem::new(status.label());
                        if item.checked(self.filter == Some(status)).show(ui, true) {
                            self.filter = Some(status);
                        }
                    }
                    let linked: Vec<_> = self
                        .tasks
                        .iter()
                        .filter_map(|task| task_session(task, sessions))
                        .collect();
                    let hosts: BTreeMap<_, _> = self
                        .shared
                        .iter()
                        .map(|task| (task.host.as_str(), task.name.as_str()))
                        .collect();
                    if self.device.is_some() || !linked.is_empty() || !hosts.is_empty() {
                        device_menu(ui, &mut self.device, hosts);
                    }
                    let projects: BTreeMap<_, _> = linked
                        .into_iter()
                        .filter_map(project_tag)
                        .chain(
                            self.shared
                                .iter()
                                .filter_map(|task| task.activity.project.clone()),
                        )
                        .map(|name| (name.to_lowercase(), name))
                        .collect();
                    if self.project.is_some() || !projects.is_empty() {
                        components::menu_divider(ui);
                        components::menu_heading(ui, "Project");
                        let every = MenuItem::new("All projects");
                        if every.checked(self.project.is_none()).show(ui, true) {
                            self.project = None;
                        }
                        for (key, name) in projects {
                            let chosen = self.project.as_ref() == Some(&key);
                            if MenuItem::new(&name).checked(chosen).show(ui, true) {
                                self.project = Some(key);
                            }
                        }
                    }
                });
            });
        });
        if self.device.is_some() || self.project.is_some() || self.filter.is_some() {
            ui.horizontal_wrapped(|ui| {
                if let Some(device) = &self.device {
                    let label = match device {
                        TaskDevice::Local => "This computer",
                        TaskDevice::Shared(host) => self
                            .shared
                            .iter()
                            .find(|task| &task.host == host)
                            .map_or("Unavailable device", |task| task.name.as_str()),
                    };
                    if clear_facet(ui, label, "device") {
                        self.device = None;
                    }
                }
                if let Some(project) = &self.project {
                    let name = self
                        .tasks
                        .iter()
                        .filter_map(|task| task_session(task, sessions))
                        .filter_map(project_tag)
                        .chain(
                            self.shared
                                .iter()
                                .filter_map(|task| task.activity.project.clone()),
                        )
                        .find(|name| name.to_lowercase() == *project)
                        .unwrap_or_else(|| "Unavailable project".into());
                    if clear_facet(ui, &name, "project") {
                        self.project = None;
                    }
                }
                if let Some(status) = self.filter
                    && clear_facet(ui, status.label(), "status")
                {
                    self.filter = None;
                }
            });
        }
        if self.searching {
            let search = components::search_field(
                ui,
                Density::Desktop,
                egui::TextEdit::singleline(&mut self.query),
                "Search tasks",
            );
            if focus_search {
                search.request_focus();
            }
            if (search.has_focus() || search.lost_focus())
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                self.searching = false;
                self.query.clear();
                ui.ctx().request_repaint();
            }
        }
        ui.add_space(10.0);
        (!self.searching).then(|| self.composer(ui)).flatten()
    }

    fn feed(&mut self, ui: &mut egui::Ui, sessions: &[Session]) -> Option<Command> {
        let command = egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(7, 0))
            .show(ui, |ui| self.feed_header(ui, sessions))
            .inner;
        ui.add_space(9.0);

        let filter = self.scope().filter_id();
        let (important, resolved) = task_groups(&self.tasks, sessions, self.scope());
        let (shared_important, shared_resolved) = shared_groups(&self.shared, self.scope());
        let [important_open, resolved_open] = self.folds.headings(filter);
        let devices =
            self.device.is_none() && (!shared_important.is_empty() || !shared_resolved.is_empty());
        let progress = self.chat.as_ref().and_then(|(id, panel)| {
            let text = panel.task_progress()?;
            sessions
                .iter()
                .any(|row| row.id == *id && row.working && active_agent(row))
                .then_some((*id, text))
        });

        let mut selected = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if important.is_empty()
                    && resolved.is_empty()
                    && shared_important.is_empty()
                    && shared_resolved.is_empty()
                {
                    ui.label(
                        egui::RichText::new(if filter.is_some() {
                            "No matching tasks."
                        } else {
                            "Nothing on your list. Add a task to get started."
                        })
                        .weak(),
                    );
                }
                ui.spacing_mut().item_spacing.y = 2.;
                let layout = feed::Layout {
                    id: ui.id().with((
                        "tasks-list",
                        filter,
                        *important_open,
                        *resolved_open,
                        ui.available_width().round() as u32,
                    )),
                    top: ui.cursor().top(),
                    devices,
                    now: wall_millis(),
                };
                for (label, rows, shared, open) in [
                    ("Important", important, shared_important, important_open),
                    ("Resolved", resolved, shared_resolved, resolved_open),
                ] {
                    let count = rows.len() + shared.len();
                    if count == 0 {
                        continue;
                    }
                    if components::task_group_heading(ui, Density::Desktop, label, count, *open)
                        .clicked()
                    {
                        *open = !*open;
                    }
                    if *open {
                        for row in feed::combined(rows, shared, &self.status_stamps) {
                            let is_selected = match &row.key {
                                TaskTarget::Local(id) => self.selected == Some(*id),
                                TaskTarget::Shared(host, id) => self
                                    .selected_shared
                                    .as_ref()
                                    .is_some_and(|(h, k)| h == host && k == id),
                            };
                            if row.show(ui, &layout, is_selected, progress) {
                                selected = Some(row.key);
                            }
                        }
                    }
                    ui.add_space(8.0);
                }
            });
        if let Some(target) = selected {
            self.select_target(target);
        }
        command
    }

    fn scope(&self) -> TaskScope<'_> {
        TaskScope {
            status: self.filter,
            device: self.device.as_ref(),
            project: self.project.as_deref(),
            query: &self.query,
            stamps: Some(&self.status_stamps),
        }
    }

    fn composer(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let (options, submit) = components::task_composer(
            ui,
            Density::Desktop,
            ui.id().with("task-composer-input"),
            &mut self.title,
            std::mem::take(&mut self.focus_title),
            2000,
        );
        components::menu(&options, |ui| {
            if MenuItem::new("Start with an agent").show(ui, true) {
                self.start_agent = Some(self.title.trim().to_owned());
            }
            if MenuItem::new("Schedule a task").show(ui, true) {
                self.schedule_task(self.title.trim().to_owned(), false);
            }
            let filled = self.removable && !self.tasks.is_empty();
            if filled && MenuItem::new("Clear list").show(ui, true) {
                self.clearing = Some(self.tasks.clone());
            }
        });
        if let Some(tasks) = self.confirm_clear(ui) {
            return Some(Command::Clear(tasks));
        }
        let title = self.title.trim();
        (submit && !title.is_empty()).then(|| {
            Command::Save(
                Task {
                    id: 0,
                    version: 0,
                    title: title.to_owned(),
                    notes: String::new(),
                    done: false,
                    updated_at: None,
                    sessions: Vec::new(),
                    links_version: None,
                },
                SaveKind::Add,
            )
        })
    }

    /// Returns the tasks to remove once someone confirms.
    fn confirm_clear(&mut self, ui: &mut egui::Ui) -> Option<Vec<Task>> {
        let count = self.clearing.as_ref()?.len();
        let density = Density::Desktop;
        let items = if count == 1 { "item" } else { "items" };
        ui.add_space(8.);
        Words::Body.show(
            ui,
            density,
            format!("Remove {count} {items} from your list?"),
        );
        ui.add_space(6.);
        let [cancel, remove] = actions(ui, density, |ui| {
            ["Cancel", "Remove all"]
                .map(|label| small_button(ui, density, label, SmallStyle::Plain, true).clicked())
        });
        if cancel {
            self.clearing = None;
        }
        remove.then(|| self.clearing.take()).flatten()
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
        }
        ctx.request_repaint();
        None
    }

    fn empty_review(&mut self, ui: &mut egui::Ui) {
        let empty = self.tasks.is_empty() && self.shared.is_empty();
        let pane = StartPane {
            listed: Listed::Tasks,
            title: if empty {
                "What would you like to do?"
            } else {
                "Choose a task"
            },
            text: if empty {
                "Keep a task here or start one with an agent."
            } else {
                "Select a task to open its conversation."
            },
            action: Some("Start with an agent"),
        };
        if pane.show(ui) {
            self.start_agent = Some(self.title.trim().to_owned());
        }
    }

    fn review(
        &mut self,
        ui: &mut egui::Ui,
        task: Task,
        client: &mut Client,
        view: PageView<'_>,
    ) -> Option<Command> {
        if self.draft.is_some() {
            return self.edit(ui, client);
        }
        let sessions = view.sources.local;
        self.selected_session = self.linked_session(&task, sessions);
        let session = self
            .selected_session
            .and_then(|id| linked_agent(id, sessions));
        if self.chat.as_ref().map(|(id, _)| *id) != session.map(|session| session.id) {
            self.close_chat();
            self.chat = session.map(|session| {
                let mut chat = crate::chat::ChatPanel::new(session.terminal_history());
                if let Some(input) = self.chat_input.remove(&session.id) {
                    chat.restore_unfinished_input(input);
                }
                (session.id, chat)
            });
        }

        let mut active = self.chat.take();
        let mut pane = ReviewPane {
            task: &task,
            status: task_status(&task, sessions),
            panel: self,
            view,
            can_remove: client.supports_task_removal(),
            command: None,
            renames: false,
        };
        if let Some((id, chat)) = &mut active
            && let Some(original) = session
        {
            chat.refresh(ui.ctx(), client, original);
            ui.push_id(("task-chat", task.id, *id), |ui| {
                chat.show(ui, client, original, Some(&mut pane))
            });
        } else {
            let page = components::TaskPage::of(ui.available_width());
            let id = egui::Id::new(("task-details", task.id));
            task_details(ui, id, |ui| {
                pane.heading(ui, page, None);
                if !task.sessions.is_empty() {
                    let text = "This session is unavailable. Your task is still here.";
                    Words::Note.show(ui, Density::Desktop, text);
                }
                pane.actions(ui);
            });
        }
        let (command, renames) = (pane.command, pane.renames);
        self.chat = active;
        if renames {
            self.draft = Some(task);
            self.error = None;
        }
        command
    }

    /// The name and the notes of a task while someone changes them.
    fn edit(&mut self, ui: &mut egui::Ui, client: &mut Client) -> Option<Command> {
        let draft = self.draft.as_mut()?;
        let can_remove = client.supports_task_removal();
        let (mut command, mut cancel) = (None, false);
        let id = egui::Id::new(("task-edit", draft.id));
        task_details(ui, id, |ui| {
            ui.spacing_mut().item_spacing.y = 10.;
            let name = Field::line("Task name", "", 2_000);
            let name = name.show(ui, Density::Desktop, &mut draft.title);
            if ui.data_mut(|data| !data.get_temp_mut_or_default::<bool>(id).to_owned()) {
                name.request_focus();
            }
            ui.data_mut(|data| data.insert_temp(id, true));
            let enter = name.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let notes = Field::text("Notes", "Optional", 8_000, 3);
            notes.show(ui, Density::Desktop, &mut draft.notes);
            cancel =
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if self.confirm_remove && can_remove {
                command = confirm_removal(ui, draft, &mut self.confirm_remove);
                return;
            }
            actions(ui, Density::Desktop, |ui| {
                let valid = !draft.title.trim().is_empty();
                let save = button(ui, Density::Desktop, "Save", ButtonStyle::Primary, valid);
                if valid && (save.clicked() || enter) {
                    command = Some(Command::Save(draft.clone(), SaveKind::Edit));
                }
                let plain = ButtonStyle::Secondary;
                cancel |= button(ui, Density::Desktop, "Cancel", plain, true).clicked();
                if can_remove && button(ui, Density::Desktop, "Remove", plain, true).clicked() {
                    self.confirm_remove = true;
                }
            });
        });
        if cancel || command.is_some() {
            ui.data_mut(|data| data.remove::<bool>(id));
        }
        if cancel {
            self.draft = None;
            self.confirm_remove = false;
            self.error = None;
        }
        command
    }

    fn select(&mut self, id: Option<u64>) {
        self.restore_shared = None;
        self.selected_shared = None;
        self.review_on_narrow = id.is_some();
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
            }
        }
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

    pub(crate) fn refresh(&mut self, ctx: &egui::Context, client: &mut Client) {
        let interval = Duration::from_secs(1);
        ctx.request_repaint_after(interval);
        if self.refreshed.is_none_or(|last| last.elapsed() >= interval) {
            self.refreshed = Some(Instant::now());
            match client.call(Action::Tasks) {
                Ok(Reply::Tasks(tasks)) => self.tasks = tasks,
                Ok(Reply::Error(error)) => self.error = Some(error),
                _ => self.error = Some("Could not read Tasks.".into()),
            }
        }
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

pub(crate) fn clear_facet(ui: &mut egui::Ui, name: &str, facet: &str) -> bool {
    let response = ui.small_button(format!("{name} ×"));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("Clear {facet} · {name}"),
        )
    });
    response.clicked()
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
            task_time(task, stamp),
            stamp.map_or(0, |stamp| stamp.sequence),
            // Links imported in one batch can share the same save time.
            // Fall back to the last real agent event, not the file order.
            stamp.map_or(0, |stamp| stamp.at),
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
        panel.query = "release".into();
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
        theme::apply_desktop(&ctx);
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
