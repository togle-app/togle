//! The list of tasks: what stands over it, the box for a new one and the rows.
use super::{
    Command, SaveKind, Task, TaskDevice, TaskPanel, TaskStatus, TaskTab, TaskTarget, active_agent,
    feed, project_tag, shared_groups, task_groups, task_session, wall_millis,
};
use eframe::egui;
use std::collections::BTreeMap;
use togle_native_terminal::ui::{
    self as components, Answer, Answers, Density, MenuItem,
    page::{ButtonStyle, Words},
    task_list::{ListHeader, list_group, list_note, list_rows},
};
use togle_session::Session;

/// A filter in use, and its kind.
pub(crate) type Tag = (String, &'static str);

impl TaskTab {
    const NAMES: [(Self, &'static str); 3] = [
        (Self::All, "All"),
        (Self::Suggested, "Suggested"),
        (Self::Scheduled, "Scheduled"),
    ];

    /// What stands over the list of this tab. Its rows are these `things`.
    pub(crate) fn header<'a>(self, things: &'a str, tags: &'a [Tag]) -> ListHeader<'a, Self> {
        ListHeader {
            title: "Tasks",
            tabs: &Self::NAMES,
            selected: self,
            things,
            tags,
        }
    }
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

impl TaskPanel {
    /// Returns the tab that someone wants, and what to do with a task.
    pub(super) fn feed(
        &mut self,
        ui: &mut egui::Ui,
        sessions: &[Session],
    ) -> (Option<TaskTab>, Option<Command>) {
        let tags = self.tags(sessions);
        let mut search = std::mem::take(&mut self.search);
        let header = TaskTab::All.header("tasks", &tags);
        let head = header.show(ui, &mut search, |ui| self.composer(ui, true));
        self.search = search;
        components::menu(&head.filter, |ui| self.filters(ui, sessions));
        match head.cleared.map(|index| tags[index].1) {
            Some("device") => self.device = None,
            Some("project") => self.project = None,
            Some(_) => self.filter = None,
            None => {}
        }
        self.rows(ui, sessions);
        (head.tab, head.entry.flatten())
    }

    fn filters(&mut self, ui: &mut egui::Ui, sessions: &[Session]) {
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
        let projects: BTreeMap<_, _> = self
            .projects(sessions)
            .map(|name| (name.to_lowercase(), name))
            .collect();
        if self.project.is_none() && projects.is_empty() {
            return;
        }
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

    /// The projects of all tasks, once for each task.
    fn projects<'a>(&'a self, sessions: &'a [Session]) -> impl Iterator<Item = String> + 'a {
        let local = self.tasks.iter();
        let local = local.filter_map(|task| project_tag(task_session(task, sessions)?));
        let shared = self.shared.iter();
        local.chain(shared.filter_map(|task| task.activity.project.clone()))
    }

    fn tags(&self, sessions: &[Session]) -> Vec<Tag> {
        let device = self.device.as_ref().map(|device| match device {
            TaskDevice::Local => "This computer".to_owned(),
            TaskDevice::Shared(host) => {
                let mut shared = self.shared.iter();
                let task = shared.find(|task| &task.host == host);
                task.map_or_else(|| "Unavailable device".into(), |task| task.name.clone())
            }
        });
        let project = self.project.as_ref().map(|project| {
            let mut names = self.projects(sessions);
            let name = names.find(|name| name.to_lowercase() == *project);
            name.unwrap_or_else(|| "Unavailable project".into())
        });
        let status = self.filter.map(|status| status.label().to_owned());
        let tags = [(device, "device"), (project, "project"), (status, "status")];
        let used = tags.into_iter();
        used.filter_map(|(name, kind)| Some((name?, kind)))
            .collect()
    }

    fn rows(&mut self, ui: &mut egui::Ui, sessions: &[Session]) {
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
                .any(|row| {
                    row.id == *id
                        && TaskStatus::local(row) == TaskStatus::Working
                        && active_agent(row)
                })
                .then_some((*id, text))
        });
        let empty = important.is_empty()
            && resolved.is_empty()
            && shared_important.is_empty()
            && shared_resolved.is_empty();

        let mut selected = None;
        list_rows(ui, "all", |ui| {
            if empty && filter.is_some() {
                list_note(ui, "No matching tasks.");
            } else if empty && self.listed {
                list_note(ui, "Nothing on your list. Add a task to get started.");
            }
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
                if list_group(ui, label, (count, "tasks"), open) {
                    for row in feed::combined(rows, shared, &self.status_stamps, sessions) {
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
                ui.add_space(8.);
            }
        });
        if let Some(target) = selected {
            self.select_target(target);
        }
    }

    /// The box for a new task. All and Suggested have the same one. `clears`
    /// adds the choice to empty the list that stands below it.
    pub(super) fn composer(&mut self, ui: &mut egui::Ui, clears: bool) -> Option<Command> {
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
            let filled = clears && self.removable && !self.tasks.is_empty();
            if filled && MenuItem::new("Clear list").show(ui, true) {
                self.clearing = Some(self.tasks.clone());
            }
        });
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

    /// Asks before the list is emptied. Returns the tasks to remove.
    pub(super) fn confirm_clear(&mut self, ctx: &egui::Context) -> Option<Vec<Task>> {
        let count = self.clearing.as_ref()?.len();
        let density = Density::Desktop;
        let id = egui::Id::new("clear-tasks");
        let shown = components::dialog(ctx, id, density, |ui| {
            Words::Title.show(ui, density, "Clear the list?");
            let text = if count == 1 {
                "This removes 1 task from this computer.".to_owned()
            } else {
                format!("This removes {count} tasks from this computer.")
            };
            Words::Body.show(ui, density, text);
            Answers::new("Clear list", ButtonStyle::Danger).show(ui, density)
        });
        let away = shown.should_close();
        if !away && shown.inner == Some(Answer::Confirm) {
            return self.clearing.take();
        }
        if away || shown.inner.is_some() {
            self.clearing = None;
        }
        None
    }
}
