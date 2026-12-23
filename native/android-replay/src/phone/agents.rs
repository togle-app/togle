//! Per-device session reports. A tap refers to both the host and the session
//! and is checked against a fresh report before opening Chat or Terminal.
use super::{DeviceTask, DeviceTasks, Operation, Phone};
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use togle_native_terminal::{
    agent_setup::{AgentSetup, DeviceAgentRequest},
    ui::{SessionFilter, SessionNames, is_agent_report},
};

#[path = "agents/list.rs"]
mod list;
pub(super) use list::program;
#[cfg(test)]
#[path = "agents/tests.rs"]
mod tests;

const POLL: Duration = Duration::from_secs(8);
const EXPIRE: Duration = Duration::from_secs(24);
const BETWEEN: Duration = Duration::from_millis(350);

#[derive(Default)]
struct Device {
    name: String,
    names: SessionNames,
    server: bool,
    checked: Option<Instant>,
    report: Option<DeviceTasks>,
    selected_panes: BTreeMap<String, String>,
    failed: bool,
}

/// A title is meaningful only within one host's report. Keep it separate
/// from DeviceTask, whose unmodified title can be used to make a task.
#[derive(Clone, Copy)]
pub(super) struct SessionHost<'a> {
    pub name: &'a str,
    pub names: Option<&'a SessionNames>,
}

impl SessionHost<'_> {
    pub(super) fn title<'a>(&'a self, row: &'a DeviceTask) -> &'a str {
        let title = if row.title.trim().is_empty() {
            program(row)
        } else {
            &row.title
        };
        self.names
            .map_or(title, |names| names.display(&row.key, title))
    }
}

fn owns_pane(task: &DeviceTask, id: &str) -> bool {
    task.remote_terminal
        && task
            .native_panes
            .as_ref()
            .is_some_and(|panes| panes.iter().any(|pane| pane.id == id))
}

impl Device {
    fn fresh(&self, now: Instant) -> Option<&DeviceTasks> {
        self.report.as_ref().filter(|_| {
            self.checked
                .is_some_and(|at| now.saturating_duration_since(at) < EXPIRE)
        })
    }
}

/// What the title row of the Agents page asked for.
pub(super) enum Header {
    None,
    Replace,
    AddDevice,
}

enum Open {
    Chat(String),
    Terminal(String),
    Master { key: String, terminal: bool },
    Review(togle_session::AttentionId),
    New,
    Select,
}

struct Selection {
    device: String,
    open: Open,
}

#[derive(Default)]
pub(super) struct Agents {
    hosts: BTreeMap<String, Device>,
    reading: Option<String>,
    last: Option<Instant>,
    queued: Option<Selection>,
    folded: BTreeSet<(String, String)>,
    query: String,
    filter: SessionFilter,
    priority: bool,
    pub(super) usage: togle_native_terminal::ui::UsagePanel,
    error: Option<&'static str>,
}

impl Agents {
    pub(super) fn configure(
        &mut self,
        devices: &[(String, String)],
        computers: &[(String, String)],
    ) {
        *self = Self::default();
        for (id, name) in devices {
            self.hosts.insert(
                id.clone(),
                Device {
                    name: name.clone(),
                    server: !computers.iter().any(|(computer, _)| computer == id),
                    ..Device::default()
                },
            );
        }
    }

    pub(super) fn is_server(&self, device: &str) -> bool {
        self.hosts.get(device).is_some_and(|host| host.server)
    }

    pub(super) fn host(&self, device: &str) -> SessionHost<'_> {
        let host = self.hosts.get(device);
        SessionHost {
            name: host.map_or("Paired device", |host| &host.name),
            names: host.map(|host| &host.names),
        }
    }

    pub(super) fn clear_reports(&mut self) {
        self.reading = None;
        self.queued = None;
        self.last = None;
        self.error = None;
        for host in self.hosts.values_mut() {
            host.checked = None;
            host.report = None;
            host.names = SessionNames::default();
            host.failed = false;
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn dev_view(&self) -> (SessionFilter, bool) {
        (self.filter, self.priority)
    }

    #[cfg(target_os = "android")]
    pub(super) fn restore_view(&mut self, view: (SessionFilter, bool)) {
        (self.filter, self.priority) = view;
    }

    #[cfg(target_os = "android")]
    pub(super) fn pane_choices(&self, device: &str) -> BTreeMap<String, String> {
        self.hosts
            .get(device)
            .map(|host| host.selected_panes.clone())
            .unwrap_or_default()
    }

    #[cfg(target_os = "android")]
    pub(super) fn restore_panes(&mut self, device: &str, choices: BTreeMap<String, String>) {
        if let Some(host) = self.hosts.get_mut(device) {
            // receive() checks every choice against the newly granted list.
            host.selected_panes = choices;
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn busy(&self) -> bool {
        self.queued.is_some()
    }

    pub(super) fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(super) fn fresh_reports(&self, now: Instant) -> impl Iterator<Item = (&str, &DeviceTasks)> {
        self.hosts
            .iter()
            .filter_map(move |(id, host)| Some((id.as_str(), host.fresh(now)?)))
    }

    pub(super) fn report(&self, device: &str, now: Instant) -> Option<&DeviceTasks> {
        self.hosts.get(device)?.fresh(now)
    }

    /// Ask Geni keeps the managing computer current. Its linked agent may
    /// live on another host with an expired report or a different grant.
    /// Read that host directly before routing either Terminal or Chat.
    pub(super) fn open_master(
        &mut self,
        device: String,
        session: u64,
        terminal: bool,
    ) -> Option<String> {
        if self.reading.is_some() || !self.hosts.contains_key(&device) {
            self.error = Some("Refresh agents and open the session again.");
            return None;
        }
        self.reading = Some(device.clone());
        self.queued = Some(Selection {
            device,
            open: Open::Master {
                key: session.to_string(),
                terminal,
            },
        });
        self.reading.clone()
    }

    pub(super) fn review(&mut self, device: String, id: togle_session::AttentionId) {
        self.queued = Some(Selection {
            device,
            open: Open::Review(id),
        });
    }

    pub(super) fn acknowledge(
        &mut self,
        device: &str,
        requested: &[togle_session::AttentionId],
        read: &[togle_session::AttentionId],
    ) {
        if let Some(host) = self.hosts.get_mut(device)
            && let Some(report) = host.report.as_mut()
        {
            for task in &mut report.tasks {
                if let Some(notice) = task.notice.as_mut()
                    && requested.contains(&notice.id)
                {
                    if read.contains(&notice.id) {
                        notice.unread = false;
                    } else {
                        // The request ended or its grant changed during the round trip.
                        task.notice = None;
                        host.checked = None;
                    }
                }
            }
        }
    }

    pub(super) fn task_report(&self, device: &str) -> Option<DeviceTasks> {
        self.hosts.get(device)?.fresh(Instant::now()).cloned()
    }

    pub(super) fn task_agent(&self, device: &str, key: &str) -> Option<&DeviceTask> {
        self.hosts
            .get(device)?
            .fresh(Instant::now())?
            .tasks
            .iter()
            .find(|task| {
                task.key == key
                    && (task.can_read || task.remote_terminal)
                    && togle_native_terminal::ui::is_agent_report(&task.agent, task.can_read)
            })
    }

    pub(super) fn open_task_agent(&mut self, device: String, key: String) -> bool {
        let Some(task) = self.task_agent(&device, &key) else {
            return false;
        };
        let open = if task.remote_terminal {
            Open::Terminal(key)
        } else {
            Open::Chat(key)
        };
        self.queued = Some(Selection { device, open });
        true
    }

    pub(super) fn leave(&mut self) {
        self.queued = None;
    }

    /// Recheck the returned ID against the launching host's next report.
    /// A setup grant alone never lets this phone control the terminal.
    pub(super) fn started(&mut self, host: &str, key: String) {
        if let Some(device) = self.hosts.get_mut(host) {
            device.report = None;
            device.names = SessionNames::default();
            device.checked = None;
            self.queued = Some(Selection {
                device: host.to_owned(),
                open: Open::Terminal(key),
            });
        }
    }

    /// Tab choices live under the paired device and then the agent key.
    /// Only the host can report an existing shell. A choice never opens one.
    pub(super) fn remember_pane(&mut self, id: &str, task: &DeviceTask, pane: Option<String>) {
        let Some(host) = self.hosts.get_mut(id) else {
            return;
        };
        host.selected_panes.remove(&task.key);
        if let Some(pane) = pane.filter(|id| owns_pane(task, id)) {
            host.selected_panes.insert(task.key.clone(), pane);
        }
        // The terminal stream can have a fresher list than the Agents screen.
        // Never extend the report's lifetime or grant access from this copy.
        if let Some(row) = host.report.as_mut().and_then(|report| {
            report
                .tasks
                .iter_mut()
                .find(|row| row.key == task.key && row.remote_terminal)
        }) {
            row.native_panes.clone_from(&task.native_panes);
        }
    }

    pub(super) fn selected_pane(&self, device: &str, task: &DeviceTask) -> Option<String> {
        self.hosts
            .get(device)?
            .selected_panes
            .get(&task.key)
            .filter(|id| owns_pane(task, id))
            .cloned()
    }

    pub(super) fn receive(&mut self, id: &str, report: &DeviceTasks) {
        if let Some(host) = self.hosts.get_mut(id) {
            let now = Instant::now();
            host.checked = Some(now);
            host.failed = false;
            host.selected_panes.retain(|key, id| {
                report
                    .tasks
                    .iter()
                    .any(|task| task.key == *key && owns_pane(task, id))
            });
            host.names = SessionNames::new(
                report
                    .tasks
                    .iter()
                    .filter(|task| is_agent_report(&task.agent, task.can_read))
                    .map(|task| (&task.key, &task.title)),
            );
            host.report = Some(report.clone());
            self.last = Some(now);
        }
        if self.reading.as_deref() == Some(id) {
            self.reading = None;
        }
    }

    pub(super) fn fail_read(&mut self) -> Option<String> {
        let id = self.reading.take()?;
        self.unavailable(&id);
        Some(id)
    }

    pub(super) fn unavailable(&mut self, id: &str) {
        if let Some(host) = self.hosts.get_mut(id) {
            host.checked = Some(Instant::now());
            host.failed = true;
            host.report = None;
            host.names = SessionNames::default();
            self.last = host.checked;
        }
    }

    /// While Geni is open keep only its selected desktop fresh. Replacing
    /// the connection with a different host can invalidate a pending answer.
    pub(super) fn poll_host(&mut self, id: &str, now: Instant) -> Option<String> {
        let host = self.hosts.get(id)?;
        if self.reading.is_some()
            || host
                .checked
                .is_some_and(|at| now.saturating_duration_since(at) < POLL)
        {
            return None;
        }
        self.reading = Some(id.to_owned());
        self.reading.clone()
    }

    fn next(&mut self, active: Option<&str>, now: Instant) -> Option<String> {
        if self.reading.is_some()
            || self
                .last
                .is_some_and(|at| now.saturating_duration_since(at) < BETWEEN)
        {
            return None;
        }
        let (device, _) = self
            .hosts
            .iter()
            .filter(|(_, host)| {
                host.checked
                    .is_none_or(|at| now.saturating_duration_since(at) >= POLL)
            })
            .min_by_key(|(id, host)| (host.checked, active != Some(id.as_str())))?;
        self.reading = Some(device.clone());
        self.reading.clone()
    }

    /// What someone chose, once this phone knows that it still may open it.
    /// A conversation opens its page while another request runs. Everything
    /// else needs the connection first.
    fn resolve(&mut self, now: Instant, busy: bool) -> Option<(String, DeviceTasks, Open)> {
        let selection = self.queued.as_ref()?;
        let host = self.hosts.get(&selection.device);
        let report = host.and_then(|host| host.fresh(now));
        let waits = busy || self.reading.is_some();
        if waits && (report.is_none() || !matches!(selection.open, Open::Chat(_))) {
            return None;
        }
        let selection = self.queued.take()?;
        let Some(report) = report.filter(|report| match &selection.open {
            Open::Select => true,
            Open::New => report.agent_setup,
            Open::Master { key, terminal } => report.tasks.iter().any(|task| {
                task.key == *key
                    && task.can_read
                    && togle_native_terminal::ui::is_agent_report(&task.agent, task.can_read)
                    && (!terminal || (task.remote_terminal && task.mine))
            }),
            Open::Review(id) => report.tasks.iter().any(|task| {
                task.mine
                    && task.remote_terminal
                    && task.key == id.session.to_string()
                    && task.notice.is_some_and(|notice| notice.id == *id)
            }),
            Open::Chat(key) => report
                .tasks
                .iter()
                .any(|task| task.key == *key && task.can_read),
            Open::Terminal(key) => report
                .tasks
                .iter()
                .any(|task| task.key == *key && task.remote_terminal),
        }) else {
            self.error = Some("This session or permission changed. Refresh agents and try again.");
            return None;
        };
        self.error = None;
        Some((selection.device, report.clone(), selection.open))
    }
}

impl Phone {
    pub(super) fn select_device(&mut self, device: String, report: DeviceTasks) {
        if self.active.as_ref() != Some(&device) {
            self.agent_setup = None;
            self.setup_form = AgentSetup::default();
            self.project = None;
            self.inbox.close();
            self.meetings = Default::default();
        }
        self.active = Some(device);
        self.apply_sessions(report);
    }

    pub(super) fn show_agents(&mut self, ui: &mut egui::Ui) {
        if self.new_session && self.agent_setup_allowed {
            use togle_native_terminal::ui::{Density, ToolbarIcon};
            if ToolbarIcon::Back
                .show(ui, Density::Touch, false, "Back to agents")
                .clicked()
            {
                self.new_session = false;
                self.agent_setup = None;
                self.setup_form = AgentSetup::default();
                return;
            }
            if let Some(setup) = &self.agent_setup
                && let Some(request) = egui::ScrollArea::vertical()
                    .id_salt("paired-profile-form")
                    .show(ui, |ui| self.setup_form.show_at(ui, setup, Density::Touch))
                    .inner
                && let Some(host) = self.active.clone()
            {
                self.run(Operation::Agent(host, request));
            }
            return;
        }
        ui.ctx().request_repaint_after(BETWEEN);
        match self.agents.show(ui, self.active.as_deref()) {
            Header::Replace => {
                self.replacing_group = true;
                return;
            }
            Header::AddDevice => {
                self.add_device();
                return;
            }
            Header::None => {}
        }
        if !ui.is_enabled() {
            return;
        }
        let now = Instant::now();
        let busy = self.pending.is_some();
        if let Some((device, report, open)) = self.agents.resolve(now, busy) {
            self.select_device(device.clone(), report);
            match open {
                Open::New => {
                    self.new_session = true;
                    self.run(Operation::Agent(device, DeviceAgentRequest::Inventory));
                }
                Open::Review(id) => {
                    if let Some(task) = self
                        .tasks
                        .iter()
                        .find(|task| task.notice.is_some_and(|notice| notice.id == id))
                        .cloned()
                    {
                        self.open_terminal(device, task, None);
                    }
                }
                Open::Chat(key)
                | Open::Master {
                    key,
                    terminal: false,
                } => {
                    self.contact.with(&device, &key);
                    ui.ctx().request_repaint();
                }
                Open::Master {
                    key,
                    terminal: true,
                } => {
                    if let Some(task) = self.tasks.iter().find(|task| task.key == key).cloned() {
                        self.open_terminal(device, task, None);
                    }
                }
                Open::Terminal(key) => {
                    if let Some(task) = self.tasks.iter().find(|task| task.key == key).cloned() {
                        let pane = self.agents.selected_pane(&device, &task);
                        self.open_terminal(device, task, pane);
                    }
                }
                Open::Select => {}
            }
        } else if !busy && let Some(device) = self.agents.next(self.active.as_deref(), now) {
            self.refresh_agent_report(device);
        }
    }

    pub(super) fn refresh_agent_report(&mut self, device: String) {
        self.run(Operation::Sessions(device));
        self.refresh_in_background = self.pending.is_some();
        if self.pending.is_none() {
            self.agents.fail_read();
        }
    }
}
