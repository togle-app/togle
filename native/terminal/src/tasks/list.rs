//! The list of tasks: its groups and rows, what it is limited to, and what a
//! press on it does.
#[cfg(test)]
use super::Canvas;
use super::{
    HERE, Host, TaskDevice, TaskPanel, TaskStatus, TaskTarget, dialogs::Question, feed,
    project_tag, shared_groups, task_groups, task_session, wall_millis,
};
use eframe::egui::{Id, Ui};
use std::collections::{BTreeMap, HashMap};
use togle_native_terminal::{
    pages::{
        computers::Place,
        tasks::{Group, List, Nothing, Notice, Row, Tab, TasksAction},
    },
    ui::{self as components, MenuItem},
};
use togle_session::{Session, TaskAccount};

/// One part of the list, with its rows in their order.
struct Shelf<'a> {
    key: String,
    name: String,
    rows: Vec<feed::FeedRow<'a>>,
}

impl<'a> Shelf<'a> {
    fn new(key: &str, name: &str, rows: Vec<feed::FeedRow<'a>>) -> Self {
        Self {
            key: key.to_owned(),
            name: name.to_owned(),
            rows,
        }
    }
}

/// The open tasks, or one part for every subject that several of them have.
/// The parts stand in the order of their first task.
fn by_subject<'a>(rows: Vec<feed::FeedRow<'a>>, subjects: &HashMap<u64, String>) -> Vec<Shelf<'a>> {
    let named: Vec<_> = rows
        .iter()
        .map(|row| row.subject(|id| subjects.get(&id).cloned()))
        .collect();
    let key = |name: &Option<String>| name.as_ref().map(|name| name.to_lowercase());
    let mut counts = HashMap::new();
    for key in named.iter().filter_map(key) {
        *counts.entry(key).or_insert(0) += 1;
    }
    counts.retain(|_, count| *count > 1);
    if counts.is_empty() {
        return vec![Shelf::new("open", "Open", rows)];
    }
    let mut shelves: Vec<Shelf<'a>> = Vec::new();
    for (row, name) in rows.into_iter().zip(named) {
        let subject = key(&name).filter(|key| counts.contains_key(key));
        let (key, name) = match (subject, name) {
            (Some(subject), Some(name)) => (format!("subject {subject}"), name),
            _ => ("open".to_owned(), "Other tasks".to_owned()),
        };
        match shelves.iter_mut().find(|shelf| shelf.key == key) {
            Some(shelf) => shelf.rows.push(row),
            None => shelves.push(Shelf::new(&key, &name, vec![row])),
        }
    }
    shelves
}

/// Chooses between all computers and one of them.
pub(crate) fn device_menu<'a>(
    ui: &mut Ui,
    device: &mut Option<TaskDevice>,
    here: &str,
    hosts: impl IntoIterator<Item = (&'a str, &'a str)>,
) {
    components::menu_heading(ui, "Device");
    let every = MenuItem::new("All devices").checked(device.is_none());
    if every.show(ui, true) {
        *device = None;
    }
    let local = *device == Some(TaskDevice::Local);
    if MenuItem::new(here).checked(local).show(ui, true) {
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

/// The choice of a computer. All tabs share it.
pub(super) struct Devices<'a> {
    pub chosen: &'a mut Option<TaskDevice>,
    /// The name of this computer.
    pub here: &'a str,
    pub hosts: &'a [Host],
}

impl Devices<'_> {
    /// What the button says. One computer alone needs no choice.
    pub fn label(&self) -> Option<String> {
        let offered = !self.hosts.is_empty() || self.chosen.is_some();
        offered.then(|| device_name(self.chosen.as_ref(), self.here, self.hosts))
    }

    pub fn menu(&mut self, ui: &mut Ui) {
        let hosts: Vec<_> = self
            .hosts
            .iter()
            .map(|host| {
                let offline = if host.online { "" } else { " · Offline" };
                (host.device.as_str(), format!("{}{offline}", host.name))
            })
            .collect();
        let named = hosts.iter().map(|(id, name)| (*id, name.as_str()));
        device_menu(ui, self.chosen, self.here, named);
    }
}

fn device_name(device: Option<&TaskDevice>, here: &str, hosts: &[Host]) -> String {
    match device {
        None => "All devices".to_owned(),
        Some(TaskDevice::Local) => here.to_owned(),
        Some(TaskDevice::Shared(device)) => {
            match hosts.iter().find(|host| host.device == *device) {
                Some(host) if host.online => host.name.clone(),
                Some(host) => format!("{} · Offline", host.name),
                None => "Unavailable device".into(),
            }
        }
    }
}

impl TaskPanel {
    pub(super) fn devices(&mut self) -> Devices<'_> {
        Devices {
            chosen: &mut self.device,
            here: &self.here,
            hosts: &self.hosts,
        }
    }

    /// The groups of the list, the closed ones too.
    fn shelves(&self, sessions: &[Session]) -> Vec<Shelf<'_>> {
        let (open, done) = task_groups(&self.tasks, sessions, self.scope());
        let (shared_open, shared_done) = shared_groups(&self.shared, self.scope());
        let stamps = &self.status_stamps;
        let open = feed::combined(open, shared_open, stamps, sessions);
        let done = feed::combined(done, shared_done, stamps, sessions);
        let mut shelves = by_subject(open, &self.subjects);
        shelves.push(Shelf::new("done", "Done", done));
        shelves.retain(|shelf| !shelf.rows.is_empty());
        shelves
    }

    /// Every task of the list in its order, also those of a closed group.
    pub(super) fn order(&self, sessions: &[Session]) -> Vec<TaskTarget> {
        let rows = self.shelves(sessions).into_iter();
        rows.flat_map(|shelf| shelf.rows)
            .map(|row| row.key)
            .collect()
    }

    /// The list with everything but its search.
    pub(super) fn list(
        &mut self,
        sessions: &[Session],
        current: Option<&TaskTarget>,
    ) -> List<'static> {
        let filter = self.scope().filter_id();
        let now = wall_millis();
        let shelves = self.shelves(sessions).into_iter();
        let groups: Vec<_> = shelves
            .map(|shelf| {
                let chosen = shelf.rows.iter().position(|row| Some(&row.key) == current);
                let open = self.folds.is_open(&shelf.key, filter);
                let shown = self.further.rows(&shelf.key, chosen);
                let rows = shelf.rows.iter().take(if open { shown } else { 0 });
                Group {
                    count: shelf.rows.len(),
                    open: Some(open),
                    rows: rows.map(|row| self.said(row, now)).collect(),
                    key: shelf.key,
                    name: shelf.name,
                }
            })
            .collect();
        let none = match filter {
            Some(_) => Some(Nothing {
                words: "No matching tasks".into(),
                clear: true,
            }),
            None if self.listed => Some(Nothing {
                words: Tab::All.empty().into(),
                clear: false,
            }),
            None => None,
        };
        // One computer alone needs no choice, unless something else limits
        // the list.
        let narrowed = self.device.is_some() || self.filter.is_some() || self.project.is_some();
        let devices = (!self.hosts.is_empty() || narrowed).then(|| self.limit(sessions));
        List {
            tab: Tab::All,
            managing: false,
            devices,
            search: None,
            limits: true,
            request: None,
            note: self.unread.clone().map(|words| Notice {
                words,
                button: Some("Try again".into()),
            }),
            groups,
            selected: current.map(TaskTarget::name),
            reveal: std::mem::take(&mut self.reveal),
            none,
            links: Vec::new(),
        }
    }

    /// The row of a task. Where one computer is all there is, it says who has
    /// the task in place of where it is.
    fn said(&self, row: &feed::FeedRow<'_>, now: u64) -> Row {
        let mut said = row.row(now);
        if said.detail != HERE {
            return said;
        }
        said.detail.clone_from(&self.here);
        if self.hosts.is_empty() {
            let mut agents = row.sessions().iter();
            let led = agents
                .clone()
                .any(|id| self.lead_of(&Place::Local(*id)).is_some());
            let tool = agents.find_map(|id| self.tools.get(id));
            if led {
                said.detail = "Geni".into();
            } else if let Some(tool) = tool {
                said.detail = tool.clone();
            } else if let Some(account) = self.account_of(&row.key) {
                said.detail = account.label().to_owned();
            }
        }
        said
    }

    /// The account of a task of this computer, when the host keeps accounts.
    pub(super) fn account_of(&self, target: &TaskTarget) -> Option<TaskAccount> {
        let TaskTarget::Local(id) = target else {
            return None;
        };
        let mut tasks = self.tasks.iter();
        let task = tasks.find(|task| task.id == *id)?;
        self.accounts.then_some(task.account)
    }

    /// Rows move to a new place as long as this stays the same.
    pub(super) fn sorted(&self) -> Id {
        let filter = self.scope().filter_id();
        let subjects = !self.subjects.is_empty();
        Id::new((filter, self.folds.state(filter), subjects))
    }

    /// Everything that the list is limited to.
    pub(super) fn limit(&self, sessions: &[Session]) -> String {
        let device = device_name(self.device.as_ref(), &self.here, &self.hosts);
        let status = self.filter.map(|status| status.summary().to_owned());
        let project = self.project.as_ref().map(|project| {
            let mut names = self.projects(sessions);
            let name = names.find(|name| name.to_lowercase() == *project);
            name.unwrap_or_else(|| "Unavailable project".into())
        });
        let parts = [Some(device), status, project].into_iter().flatten();
        parts.collect::<Vec<_>>().join(" · ")
    }

    /// The projects of all tasks, once for each task.
    fn projects<'a>(&'a self, sessions: &'a [Session]) -> impl Iterator<Item = String> + 'a {
        let local = self.tasks.iter();
        let local = local.filter_map(|task| project_tag(task_session(task, sessions)?));
        let shared = self.shared.iter();
        local.chain(shared.filter_map(|task| task.activity.project.clone()))
    }

    /// What the list can be limited to, and how to empty it.
    pub(super) fn filters(&mut self, ui: &mut Ui, sessions: &[Session]) {
        self.devices().menu(ui);
        components::menu_divider(ui);
        components::menu_heading(ui, "State");
        let every = MenuItem::new("All states").checked(self.filter.is_none());
        if every.show(ui, true) {
            self.filter = None;
        }
        for status in TaskStatus::ALL {
            let item = MenuItem::new(status.summary());
            if item.checked(self.filter == Some(status)).show(ui, true) {
                self.filter = Some(status);
            }
        }
        let projects: BTreeMap<_, _> = self
            .projects(sessions)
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
        if self.removable && !self.tasks.is_empty() {
            components::menu_divider(ui);
            if MenuItem::new("Clear list").danger().show(ui, true) {
                self.asks = Some(Question::clear(self.tasks.clone()));
            }
        }
    }

    /// The task that a page calls by this name.
    pub(super) fn called(&self, name: &str) -> Option<TaskTarget> {
        let local = self.tasks.iter().map(|task| TaskTarget::Local(task.id));
        let shared = self.shared.iter().map(super::SharedTask::key);
        local.chain(shared).find(|task| task.name() == name)
    }

    /// What a press on the list does. Returns every other action.
    pub(super) fn on_list(&mut self, action: TasksAction) -> Option<TasksAction> {
        match action {
            TasksAction::Search => self.front.find.toggle(),
            TasksAction::Note => self.refreshed = None,
            TasksAction::Clear => {
                self.front.find.close();
                self.device = None;
                self.filter = None;
                self.project = None;
            }
            TasksAction::Fold(key) => {
                let filter = self.scope().filter_id();
                self.folds.turn(&key, filter);
            }
            TasksAction::Further(key) => self.further.ask(key),
            TasksAction::Row(key) => {
                let task = self.called(&key);
                if task.is_some() {
                    self.select(task);
                }
            }
            // The page keeps what opens the menus.
            TasksAction::Filter | TasksAction::RowMenu(_) | TasksAction::More => {}
            other => return Some(other),
        }
        None
    }

    /// Draws the list alone, for tests of its rows.
    #[cfg(test)]
    pub(super) fn show_list(&mut self, ui: &mut Ui, sessions: &[Session]) -> Vec<TasksAction> {
        let order = self.order(sessions);
        let current = self.current(&order);
        let list = self.list(sessions, current.as_ref());
        let sorted = self.sorted();
        let mut front = std::mem::take(&mut self.front);
        let canvas = Canvas::new(ui, &mut front, list, sorted, false, false);
        let actions = canvas.draw(ui, togle_native_terminal::pages::tasks::Detail::Empty);
        self.front = front;
        let rest = actions.into_iter();
        rest.filter_map(|action| self.on_list(action)).collect()
    }
}
