//! Per-device session reports. A tap refers to both the host and the session
//! and is checked against a fresh report before opening Chat or Terminal.
use super::{DeviceTask, DeviceTasks, Operation, Phone, Project, chat::Kept, device_channel};
use eframe::egui;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
#[cfg(target_os = "android")]
use togle_native_terminal::ui::SessionFilter;
use togle_native_terminal::{
    agent_setup::{AgentSetup, DeviceAgentRequest},
    canvas::KeptScreens,
    ui::{
        is_agent_report,
        roster::{DeviceLink, Roster, UpdateHelp},
    },
};

#[path = "agents/device.rs"]
mod device;
#[path = "agents/list.rs"]
mod list;
pub(super) use device::SessionHost;
use device::{Device, owns_pane};
pub(super) use list::program;
use list::{Page, PageAction};
#[cfg(test)]
#[path = "agents/tests.rs"]
mod tests;

const POLL: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(2);
const RECONNECT: Duration = Duration::from_secs(6);
/// A device that runs another version is asked less often.
const OUTDATED: Duration = Duration::from_secs(30);
const BETWEEN: Duration = Duration::from_millis(350);
pub(super) const CHANGED: &str =
    "This session or permission changed. Refresh agents and try again.";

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

impl Selection {
    fn session(&self) -> Option<&str> {
        match &self.open {
            Open::Chat(key) | Open::Terminal(key) | Open::Master { key, .. } => Some(key),
            Open::Review(_) | Open::New | Open::Select => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Agents {
    hosts: BTreeMap<String, Device>,
    reading: Option<String>,
    /// A terminal can push a transition while a list request is in flight.
    /// Applies only to that one request, never to its grants or membership.
    during_read: BTreeMap<String, togle_session::AgentStatus>,
    last: Option<Instant>,
    queued: Option<Selection>,
    pub(super) roster: Roster,
    /// The conversations that this phone showed last.
    pub(super) kept: Kept,
    /// The last screens of the terminals that it showed.
    pub(super) screens: KeptScreens,
    /// The sheet with the commands for all devices is open.
    choosing: bool,
    error: Option<String>,
}

impl Agents {
    /// `same` says that this phone still belongs to the same account and
    /// group. Otherwise nothing that it knew stays.
    pub(super) fn configure(
        &mut self,
        devices: &[(String, String)],
        computers: &[(String, String)],
        same: bool,
    ) {
        let mut before = std::mem::take(self);
        let listed = |host: &str| devices.iter().any(|(id, _)| id == host);
        before.screens.forget(|key| !same || !listed(&key.host));
        if same {
            self.roster = before.roster;
            self.kept = before.kept;
            self.kept.only(devices);
            self.screens = before.screens;
        } else {
            before.hosts.clear();
        }
        for (id, name) in devices {
            let mut device = before.hosts.remove(id).unwrap_or_default();
            device.name.clone_from(name);
            device.server = !computers.iter().any(|(computer, _)| computer == id);
            device.ask_again();
            self.hosts.insert(id.clone(), device);
        }
    }

    /// It did not answer the last time.
    pub(super) fn is_silent(&self, device: &str) -> bool {
        self.hosts.get(device).is_some_and(Device::is_silent)
    }

    /// Reconnecting needs several round trips before the first list. Spend
    /// less of the first poll interval idle and give that time to the read.
    /// A tap on another host can still interrupt it. Never retry an action.
    pub(super) fn list_retry_seconds(&mut self, device: &str) -> Option<u64> {
        let host = self.hosts.get_mut(device).filter(|host| host.is_silent())?;
        let extra = if std::mem::take(&mut host.retry_early) {
            POLL - RETRY
        } else {
            Duration::ZERO
        };
        Some((RECONNECT + extra).as_secs())
    }

    pub(super) fn is_server(&self, device: &str) -> bool {
        self.hosts.get(device).is_some_and(|host| host.server)
    }

    pub(super) fn host(&self, device: &str) -> SessionHost<'_> {
        let host = self.hosts.get(device);
        SessionHost {
            name: host.map_or("Paired device", |host| &host.name),
            server: host.is_some_and(|host| host.server),
            names: host.map(|host| &host.names),
        }
    }

    /// Nothing opens before its device answered once more. What the devices
    /// said last stays on the page until then.
    pub(super) fn ask_again(&mut self) {
        self.reading = None;
        self.during_read.clear();
        self.queued = None;
        self.last = None;
        self.error = None;
        for host in self.hosts.values_mut() {
            host.ask_again();
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn dev_view(&self) -> (SessionFilter, bool) {
        (self.roster.filter, self.roster.priority)
    }

    #[cfg(target_os = "android")]
    pub(super) fn restore_view(&mut self, view: (SessionFilter, bool)) {
        (self.roster.filter, self.roster.priority) = view;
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
        self.queued.is_some() || self.choosing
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
            self.error = Some("Refresh agents and open the session again.".into());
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

    /// What this device said last. Whoever opens something from it asks the
    /// device again.
    pub(super) fn last_report(&self, device: &str) -> Option<&DeviceTasks> {
        self.hosts.get(device)?.report.as_ref()
    }

    /// Forward only the page and the currently open session of this device.
    pub(super) fn window(&self, device: &str, focus: Option<&str>) -> togle_session::SessionWindow {
        let pending = self
            .queued
            .as_ref()
            .filter(|selection| selection.device == device);
        let key = focus.or_else(|| pending.and_then(Selection::session));
        togle_session::SessionWindow {
            page: self.hosts.get(device).map_or(0, |host| host.page),
            focus: key.and_then(|key| key.parse().ok()),
        }
    }

    /// How this phone stands with a device.
    pub(super) fn link(&self, device: &str, now: Instant) -> DeviceLink {
        let host = self.hosts.get(device);
        host.map_or(DeviceLink::Connecting, |host| host.link(now))
    }

    /// A session as its device listed it last.
    pub(super) fn session(&self, device: &str, key: &str) -> Option<&DeviceTask> {
        self.hosts.get(device)?.session(key)
    }

    /// A status names one session on one computer. It can retire a stale
    /// question but cannot renew a lease or restore a withdrawn grant.
    pub(super) fn terminal_status(
        &mut self,
        device: &str,
        key: &str,
        status: togle_session::AgentStatus,
    ) {
        let Some(host) = self.hosts.get_mut(device).filter(|host| !host.is_silent()) else {
            return;
        };
        if let Some(task) = host.report.as_mut().and_then(|report| {
            report
                .tasks
                .iter_mut()
                .find(|task| task.key == key && task.remote_terminal)
        }) {
            task.observe_status(status);
            if self.reading.as_deref() == Some(device) {
                self.during_read.insert(key.to_owned(), status);
            }
        }
    }

    /// The last list of the device let this phone write to the session.
    pub(super) fn takes_replies(&self, device: &str, key: &str) -> bool {
        let host = self.hosts.get(device).filter(|host| !host.is_outdated());
        let row = host.and_then(|host| host.session(key));
        row.is_some_and(DeviceTask::accepts_replies)
    }

    /// The agent of a task. It stays on the page of its task while its device
    /// is offline.
    pub(super) fn task_agent(&self, device: &str, key: &str) -> Option<&DeviceTask> {
        self.hosts.get(device)?.session(key).filter(|task| {
            (task.can_read || task.remote_terminal) && is_agent_report(&task.agent, task.can_read)
        })
    }

    pub(super) fn open_task_agent(&mut self, device: String, key: String) -> bool {
        let silent = self.hosts.get(&device).is_some_and(Device::is_silent);
        let Some(task) = self.task_agent(&device, &key) else {
            return false;
        };
        let open = if task.remote_terminal && !silent {
            Open::Terminal(key)
        } else if task.can_read {
            Open::Chat(key)
        } else {
            return false;
        };
        self.queued = Some(Selection { device, open });
        true
    }

    pub(super) fn leave(&mut self) {
        self.queued = None;
        self.choosing = false;
    }

    /// Someone chose something that did not open yet.
    pub(super) fn chose(&self) -> bool {
        self.queued.is_some()
    }

    fn chosen_device(&self) -> Option<&str> {
        let chosen = self.queued.as_ref()?;
        Some(&chosen.device)
    }

    /// Why nothing opened.
    pub(super) fn take_problem(&mut self) -> Option<String> {
        self.error.take()
    }

    /// The terminal that someone chose, with its device, its row in the last
    /// list and the tab that was open there. Its device still has to say
    /// whether it may open.
    pub(super) fn chosen_terminal(&self) -> Option<(String, DeviceTask, Option<String>)> {
        let Selection { device, open } = self.queued.as_ref()?;
        let host = self.hosts.get(device).filter(|host| !host.is_silent())?;
        let row = |key: &str| host.session(key).filter(|row| row.remote_terminal);
        let (row, pane) = match open {
            Open::Terminal(key) => {
                let row = row(key)?;
                (row, self.selected_pane(device, row))
            }
            Open::Master {
                key,
                terminal: true,
            } => (row(key)?, None),
            Open::Review(id) => (row(&id.session.to_string())?, None),
            _ => return None,
        };
        Some((device.clone(), row.clone(), pane))
    }

    /// Recheck the returned ID against the launching host's next report.
    /// A setup grant alone never lets this phone control the terminal.
    pub(super) fn started(&mut self, host: &str, key: String) {
        if let Some(device) = self.hosts.get_mut(host) {
            device.ask_again();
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
        let finishes = self.reading.as_deref() == Some(id);
        if let Some(host) = self.hosts.get_mut(id) {
            let now = Instant::now();
            host.received(report, now);
            if finishes && let Some(latest) = &mut host.report {
                for row in &mut latest.tasks {
                    if row.remote_terminal
                        && let Some(&status) = self.during_read.get(&row.key)
                    {
                        row.observe_status(status);
                    }
                }
            }
            self.kept.follow(id, report);
            // The same goes for terminals, and for each of their tabs.
            self.screens.forget(|key| {
                let mut rows = report.tasks.iter();
                let shown = |row: &DeviceTask| {
                    let pane = key.pane.as_deref();
                    row.key == key.task
                        && row.remote_terminal
                        && pane.is_none_or(|pane| owns_pane(row, pane))
                };
                key.host == id && !rows.any(shown)
            });
            self.last = Some(now);
        }
        if finishes {
            self.reading = None;
            self.during_read.clear();
        }
    }

    pub(super) fn fail_read(&mut self) -> Option<String> {
        let id = self.reading.take()?;
        self.during_read.clear();
        self.unavailable(&id);
        Some(id)
    }

    /// The device was slow, and someone needed the connection for another
    /// one. It has its turn again later.
    pub(super) fn gave_way(&mut self) {
        self.reading = None;
        self.during_read.clear();
    }

    pub(super) fn unavailable(&mut self, id: &str) {
        if let Some(host) = self.hosts.get_mut(id) {
            let now = Instant::now();
            host.lost(now);
            self.last = Some(now);
        }
    }

    /// The device answered something else, so its list can come again.
    pub(super) fn answered(&mut self, id: &str) {
        if let Some(host) = self.hosts.get_mut(id).filter(|host| host.is_silent()) {
            host.back();
        }
    }

    /// The two versions of Togle can't talk with each other.
    pub(super) fn needs_update(&mut self, id: &str) {
        if let Some(host) = self.hosts.get_mut(id) {
            host.needs_update(Instant::now());
        }
    }

    /// While Geni is open keep only its selected desktop fresh. Replacing
    /// the connection with a different host can invalidate a pending answer.
    pub(super) fn poll_host(&mut self, id: &str, now: Instant) -> Option<String> {
        self.ask(id, POLL, now)
    }

    /// Reads the list of one device, at most this often.
    pub(super) fn ask(&mut self, id: &str, every: Duration, now: Instant) -> Option<String> {
        let host = self.hosts.get(id)?;
        if self.reading.is_some()
            || host
                .checked
                .is_some_and(|at| now.saturating_duration_since(at) < every)
        {
            return None;
        }
        self.reading = Some(id.to_owned());
        self.reading.clone()
    }

    fn next(&mut self, active: Option<&str>, now: Instant) -> Option<String> {
        if self.reading.is_some() {
            return None;
        }
        // The device of what someone chose comes first.
        let chosen = self.queued.as_ref().map(|chosen| &chosen.device);
        let chosen = chosen.filter(|id| {
            let host = self.hosts.get(*id);
            host.is_some_and(|host| host.fresh(now).is_none() && !host.is_silent())
        });
        if let Some(id) = chosen {
            self.reading = Some(id.clone());
            return self.reading.clone();
        }
        if self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < BETWEEN)
        {
            return None;
        }
        let (device, _) = self
            .hosts
            .iter()
            .filter(|(_, host)| {
                let pause = if host.is_outdated() {
                    OUTDATED
                } else if host.retry_early {
                    RETRY
                } else {
                    POLL
                };
                host.checked
                    .is_none_or(|at| now.saturating_duration_since(at) >= pause)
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
        let Some(host) = self.hosts.get(&selection.device) else {
            self.queued = None;
            return None;
        };
        if host.is_silent() {
            return self.resolve_offline();
        }
        // Without a current list, its next answer says what still opens.
        let report = host.fresh(now)?;
        let waits = busy || self.reading.is_some();
        if waits && !matches!(selection.open, Open::Chat(_)) {
            return None;
        }
        let allowed = match &selection.open {
            Open::Select => true,
            Open::New => report.agent_setup,
            Open::Master { key, terminal } => report.tasks.iter().any(|task| {
                task.key == *key
                    && task.can_read
                    && is_agent_report(&task.agent, task.can_read)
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
        };
        let report = report.clone();
        let selection = self.queued.take()?;
        self.error = (!allowed).then(|| CHANGED.into());
        allowed.then_some((selection.device, report, selection.open))
    }

    /// Its device does not answer. Someone can read what this phone kept of
    /// the session, and nothing else opens.
    fn resolve_offline(&mut self) -> Option<(String, DeviceTasks, Open)> {
        let selection = self.queued.take()?;
        let host = self.hosts.get(&selection.device)?;
        let key = selection.session();
        let readable = key.and_then(|key| host.session(key));
        if let Some(row) = readable.filter(|row| row.can_read) {
            let open = Open::Chat(row.key.clone());
            let report = host.report.clone()?;
            self.error = None;
            return Some((selection.device, report, open));
        }
        let name = &host.name;
        self.error = Some(if host.is_outdated() {
            let help = UpdateHelp::of(device_channel());
            help.text(host.server).to_owned()
        } else if key.is_some() {
            format!("Reconnect to {name} to see this terminal.")
        } else {
            format!("{name} is offline.")
        });
        None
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
        match self.agents_page(ui) {
            Some(PageAction::Replace) => {
                self.replacing_group = true;
                return;
            }
            Some(PageAction::AddDevice) => {
                self.add_device();
                return;
            }
            Some(PageAction::Unqueue(id)) => self.remove_queued(&id),
            None => {}
        }
        if ui.is_enabled() {
            self.open_chosen(ui.ctx());
        }
    }

    /// Opens what someone chose, once its device says that it may open. The
    /// page of a terminal is there until then, with its last screen.
    pub(super) fn open_chosen(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let busy = self.pending.is_some();
        // A terminal that someone opened from Tasks leads back there.
        let tasks = matches!(self.project, Some(Project::Tasks));
        let Some((device, report, open)) = self.agents.resolve(now, busy) else {
            if !self.awaits_terminal()
                && let Some((device, task, pane)) = self.agents.chosen_terminal()
                && let Some(report) = self.agents.last_report(&device).cloned()
            {
                self.select_device(device.clone(), report);
                self.project = tasks.then_some(Project::Tasks);
                self.await_terminal(ctx, &device, &task, pane);
            }
            if busy {
                if let Some(device) = self.agents.chosen_device() {
                    self.needs_connection(device);
                }
            } else if let Some(device) = self.agents.next(self.active.as_deref(), now) {
                self.refresh_agent_report(device);
            }
            return;
        };
        self.select_device(device.clone(), report);
        self.project = None;
        let row = |found: &dyn Fn(&DeviceTask) -> bool| {
            let mut rows = self.tasks.iter();
            rows.find(|row| found(row)).cloned()
        };
        let (task, pane) = match open {
            Open::New => {
                self.new_session = true;
                self.run(Operation::Agent(device, DeviceAgentRequest::Inventory));
                return;
            }
            Open::Chat(key)
            | Open::Master {
                key,
                terminal: false,
            } => {
                self.open_conversation(&device, &key);
                ctx.request_repaint();
                return;
            }
            Open::Select => return,
            Open::Review(id) => {
                let noticed = |row: &DeviceTask| row.notice.is_some_and(|notice| notice.id == id);
                (row(&noticed), None)
            }
            Open::Master { key, .. } => (row(&|row| row.key == key), None),
            Open::Terminal(key) => {
                let task = row(&|row| row.key == key);
                let pane = task
                    .as_ref()
                    .and_then(|task| self.agents.selected_pane(&device, task));
                (task, pane)
            }
        };
        if let Some(task) = task {
            self.project = tasks.then_some(Project::Tasks);
            self.open_terminal(ctx, device, task, pane);
        }
    }

    fn agents_page(&mut self, ui: &mut egui::Ui) -> Option<PageAction> {
        let queued = self.outgoing.iter().filter(|reply| reply.queued);
        let queued = queued.map(|reply| (reply, self.outbox.sends(&reply.id)));
        let queued: Vec<_> = queued.collect();
        let page = Page {
            active: self.active.as_deref(),
            adds: self.invite.is_none() && !self.agents.hosts.is_empty(),
            problem: self.error.as_deref(),
            queued: &queued,
            queue_problem: self.queue.problem(),
        };
        self.agents.show(ui, page)
    }

    pub(super) fn refresh_agent_report(&mut self, device: String) {
        self.run(Operation::Sessions(device));
        self.refresh_in_background = self.pending.is_some();
        if self.pending.is_none() {
            self.agents.fail_read();
        }
    }
}
