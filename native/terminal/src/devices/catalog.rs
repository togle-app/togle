//! Expiring paired session lists for the Agents sidebar. A device owns only
//! its own pending read, permissions and last successful response.
use super::{Action, Client, PairedHost, PairedSessions, Reply, SharedSession};
use eframe::egui;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use togle_session::AgentStatus;

const REFRESH: Duration = Duration::from_secs(8);
const EXPIRY: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(180);

/// This is what the peer lets us read. PairedHost.agent_usage describes
/// the opposite direction and cannot authorize a display here.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum UsageAccess {
    #[default]
    Offline,
    Unknown,
    Private,
    Shared,
}

#[derive(Default)]
pub(super) struct Catalog {
    pub entries: BTreeMap<String, Entry>,
    pub generation: u64,
}

pub(super) struct Entry {
    pub host: PairedHost,
    page: u16,
    pub folded: bool,
    pub folds_restored: bool,
    pub revealed: Option<String>,
    pub folded_groups: BTreeSet<String>,
    pub places: crate::agent_group::places::Places<String>,
    pub failed: bool,
    pub update: bool,
    requested: Option<Instant>,
    ticket: Option<(u64, Instant)>,
    // A live update received while this particular directory read is in flight.
    // The next read starts with no override, even if the status never changes.
    live_status: Option<(String, AgentStatus)>,
    snapshot: Option<Snapshot>,
}

pub(super) struct Snapshot {
    pub at: Instant,
    pub history: Option<togle_session::SessionPage>,
    pub rows: Vec<SharedSession>,
    pub can_setup: bool,
    pub can_usage: Option<bool>,
    pub services: Option<togle_session::group_reports::Status>,
    pub group_access: Option<togle_session::GroupAccess>,
}

impl Entry {
    fn new(host: PairedHost) -> Self {
        Self {
            host,
            page: 0,
            folded: false,
            folds_restored: false,
            revealed: None,
            folded_groups: BTreeSet::new(),
            places: Default::default(),
            failed: false,
            update: false,
            requested: None,
            ticket: None,
            live_status: None,
            snapshot: None,
        }
    }

    pub fn retry(&mut self) {
        if self.ticket.is_none() {
            self.requested = None;
            self.failed = false;
        }
    }

    pub fn history(&self, now: Instant) -> Option<togle_session::SessionPage> {
        self.current(now)?
            .history
            .filter(|page| page.page == self.page && page.browsable())
    }

    pub fn show_page(&mut self, now: Instant, page: u16) {
        if self
            .history(now)
            .is_some_and(|current| current.can_show(page))
        {
            self.page = page;
            // Finish a pending poll, but don't let it put the old page back.
            self.requested = None;
        }
    }

    pub fn request(&self, focus: Option<u64>) -> Action {
        let device = self.host.device.clone();
        // A running older local host must stay usable until its sessions
        // finish. Keep using the original IPC action for its reports.
        let legacy = self.snapshot.as_ref().is_some_and(|s| s.history.is_none());
        if !legacy && (self.page != 0 || focus.is_some()) {
            Action::StartDeviceHistory {
                device,
                window: togle_session::SessionWindow {
                    page: self.page,
                    focus,
                },
            }
        } else {
            Action::StartDeviceRead {
                device,
                task: None,
                include_setup: true,
                rich_chat: true,
            }
        }
    }

    pub fn current(&self, now: Instant) -> Option<&Snapshot> {
        self.snapshot
            .as_ref()
            .filter(|report| now.saturating_duration_since(report.at) < EXPIRY)
    }

    fn retain_groups(&mut self) {
        if !self.folded_groups.is_empty() {
            let keys = self
                .snapshot
                .iter()
                .flat_map(|report| &report.rows)
                .map(|row| crate::agent_group::shared(row).0)
                .collect::<BTreeSet<_>>();
            self.folded_groups.retain(|key| keys.contains(key));
        }
    }

    fn last_failed_since(&self, at: Instant) -> bool {
        self.failed && self.requested.is_some_and(|requested| requested >= at)
    }

    fn receive(&mut self, reply: Option<Reply>, now: Instant) {
        if matches!(reply, Some(Reply::DeviceReadPending)) {
            return;
        }
        self.ticket = None;
        let live_status = self.live_status.take();
        // A group change superseded this ticket. Leave the user's active
        // session intact while refresh() requests the updated directory.
        if self.requested.is_none() {
            return;
        }
        if let (Some(existing), Some(at)) = (&self.snapshot, self.requested)
            && existing.at > at
        {
            self.requested = Some(existing.at);
            return;
        }
        let value = match reply {
            Some(Reply::PairedSessions {
                sessions,
                history,
                can_setup,
                can_usage,
                services,
                group_access,
            }) => Some((
                sessions,
                history,
                can_setup,
                can_usage,
                group_access,
                services,
            )),
            Some(Reply::DeviceSessions(sessions)) => {
                Some((sessions, None, false, None, None, None))
            }
            error => {
                self.update = matches!(error, Some(Reply::Error(message)) if message == togle_session::UPDATE_REQUIRED);
                None
            }
        };
        self.snapshot = value.and_then(
            |(mut rows, history, can_setup, can_usage, group_access, services)| {
                let at = self.requested?;
                self.page = history.map_or(0, |window| window.page);
                // The directory remains authoritative for membership, titles
                // and permissions. Never revive a removed or revoked terminal.
                if let Some((key, status)) = live_status
                    && let Some(row) = rows.iter_mut().find(|row| row.key == key && row.terminal)
                {
                    set_status(row, status);
                }
                (now.saturating_duration_since(at) < EXPIRY).then_some(Snapshot {
                    at,
                    history,
                    rows,
                    can_setup,
                    can_usage,
                    services,
                    group_access,
                })
            },
        );
        self.retain_groups();
        self.failed = self.snapshot.is_none();
        if !self.failed {
            self.update = false;
        }
    }
}

impl Catalog {
    pub(super) fn name(&self, device: &str) -> Option<&str> {
        self.entries
            .get(device)
            .map(|entry| entry.host.name.as_str())
    }

    pub(super) fn is_server(&self, device: &str) -> bool {
        let entry = self.entries.get(device);
        entry.is_some_and(|entry| entry.host.server)
    }

    /// Retire every cache and pending ticket when membership changes, even if
    /// a replacement device uses the same name and public device ID.
    fn replace(&mut self, hosts: Vec<PairedHost>) -> BTreeSet<String> {
        let mut previous = std::mem::take(&mut self.entries);
        let mut retired = BTreeSet::new();
        for host in hosts {
            let id = host.device.clone();
            let entry = match previous.remove(&id) {
                Some(mut entry) if entry.host.project_task_scope == host.project_task_scope => {
                    entry.host = host;
                    entry
                }
                old => {
                    if old.is_some() {
                        retired.insert(id.clone());
                    }
                    Entry::new(host)
                }
            };
            self.entries.insert(id, entry);
        }
        retired.extend(previous.into_keys());
        retired
    }

    fn refresh(
        &mut self,
        ctx: &egui::Context,
        client: &mut Client,
        now: Instant,
        focused: Option<(String, u64)>,
    ) {
        for source in self.entries.values_mut() {
            if let Some((ticket, at)) = source.ticket
                && now.saturating_duration_since(at) >= POLL
            {
                source.ticket = Some((ticket, now));
                source.receive(client.call(Action::DeviceRead { ticket }).ok(), now);
            }
            if source.snapshot.is_some() && source.current(now).is_none() {
                source.snapshot = None;
                source.live_status = None;
                source.failed = true;
            }
        }
        let active = self
            .entries
            .values()
            .filter(|source| source.ticket.is_some())
            .count();
        for _ in active..2 {
            let Some((id, source)) = self
                .entries
                .iter_mut()
                .filter(|(_, source)| {
                    source.ticket.is_none()
                        && source
                            .requested
                            .is_none_or(|at| now.saturating_duration_since(at) >= REFRESH)
                })
                .min_by_key(|(_, source)| source.requested)
            else {
                break;
            };
            source.requested = Some(now);
            let focus = focused
                .as_ref()
                .filter(|(device, _)| device == id)
                .map(|(_, key)| *key);
            match client.call(source.request(focus)) {
                Ok(Reply::DeviceReadTicket(ticket)) => source.ticket = Some((ticket, now)),
                error => source.receive(error.ok(), now),
            }
        }
        if self.entries.values().any(|s| s.ticket.is_some()) {
            ctx.request_repaint_after(POLL);
        }
    }
}

fn set_status(row: &mut SharedSession, status: AgentStatus) -> bool {
    let waiting = status == AgentStatus::Waiting;
    if row.state == status.as_str() && row.waiting == waiting {
        return false;
    }
    row.state.clear();
    row.state.push_str(status.as_str());
    row.waiting = waiting;
    true
}

impl PairedSessions {
    pub(crate) fn refresh_groups(&mut self, device: &str) {
        if let Some(entry) = self.catalog.entries.get_mut(device) {
            entry.requested = None;
            if let Some(snapshot) = &mut entry.snapshot {
                snapshot.group_access = None;
            }
        }
    }

    /// Only the current device and session can be updated by its live view.
    /// Neither the list's age nor any of its permissions are renewed here.
    pub(super) fn report_status(&mut self, status: AgentStatus) -> bool {
        let (Some(device), Some((key, _))) = (&self.device, &self.selected) else {
            return false;
        };
        let Some(header) = self
            .sessions
            .iter_mut()
            .find(|row| row.key == *key && row.terminal)
        else {
            return false;
        };
        let mut changed = set_status(header, status);
        if let Some(entry) = self.catalog.entries.get_mut(device)
            && let Some(snapshot) = &mut entry.snapshot
            && let Some(row) = snapshot
                .rows
                .iter_mut()
                .find(|row| row.key == *key && row.terminal)
        {
            changed |= set_status(row, status);
            if entry.ticket.is_some() && entry.requested.is_some() {
                entry.live_status = Some((key.clone(), status));
            }
        }
        changed
    }

    pub(super) fn forget_live_status(&mut self) {
        if let Some(id) = &self.device
            && let Some(entry) = self.catalog.entries.get_mut(id)
        {
            entry.live_status = None;
        }
    }

    pub(super) fn received_list(
        &mut self,
        sessions: Vec<SharedSession>,
        history: Option<togle_session::SessionPage>,
        can_setup: bool,
        can_usage: Option<bool>,
        group_access: Option<togle_session::GroupAccess>,
        services: Option<togle_session::group_reports::Status>,
    ) {
        let now = Instant::now();
        self.sessions = sessions;
        self.can_setup = can_setup;
        self.listed = Some(now);
        if let Some(source) = self
            .device
            .as_ref()
            .and_then(|id| self.catalog.entries.get_mut(id))
            && history.is_none_or(|window| window.page == source.page)
        {
            source.page = history.map_or(0, |window| window.page);
            source.snapshot = Some(Snapshot {
                at: now,
                history,
                rows: self.sessions.clone(),
                can_setup,
                can_usage,
                services,
                group_access,
            });
            source.retain_groups();
            if source.ticket.is_none() {
                source.requested = Some(now);
            }
            source.failed = false;
            source.update = false;
        }
    }

    pub(crate) fn worker_hosts(&self) -> impl Iterator<Item = (&PairedHost, &str)> {
        self.catalog.entries.values().filter_map(|entry| {
            let host = &entry.host;
            Some((host, host.project_task_scope.as_deref()?))
        })
    }

    pub(crate) fn shared_services(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (&PairedHost, togle_session::group_reports::Status, Instant)> {
        self.catalog.entries.values().filter_map(move |entry| {
            let snapshot = entry.current(now)?;
            let status = snapshot.services?;
            entry.host.project_task_scope.as_ref()?;
            Some((&entry.host, status, snapshot.at))
        })
    }

    pub(crate) fn usage_hosts(
        &self,
        now: Instant,
    ) -> impl Iterator<Item = (&PairedHost, UsageAccess, bool)> {
        self.catalog.entries.values().map(move |entry| {
            let access = match entry.current(now).map(|view| view.can_usage) {
                None => UsageAccess::Offline,
                Some(None) => UsageAccess::Unknown,
                Some(Some(false)) => UsageAccess::Private,
                Some(Some(true)) => UsageAccess::Shared,
            };
            (&entry.host, access, entry.folded)
        })
    }

    pub fn in_use(&self) -> bool {
        self.device.is_some()
    }

    fn replace_hosts(&mut self, hosts: Vec<PairedHost>) {
        let retired = self.catalog.replace(hosts);
        self.kept.forget(&retired);
        if self
            .device
            .as_ref()
            .is_some_and(|id| retired.contains(id) || !self.catalog.entries.contains_key(id))
        {
            self.show_local();
        }
        self.drafts
            .retain(|(id, _), _| !retired.contains(id) && self.catalog.entries.contains_key(id));
    }

    fn sync_selection(&mut self, now: Instant) {
        // A hidden answer may return only to the same writable conversation.
        // Keep ordinary message drafts under their own recovery rules.
        for ((device, key), local) in &mut self.drafts {
            if local.answering()
                && !self
                    .catalog
                    .entries
                    .get(device)
                    .and_then(|entry| entry.current(now))
                    .is_some_and(|report| {
                        report
                            .rows
                            .iter()
                            .any(|row| row.key == *key && row.can_read && row.can_send)
                    })
            {
                local.discard_answers();
            }
        }
        let Some(id) = &self.device else { return };
        let Some(source) = self.catalog.entries.get(id) else {
            return;
        };
        let Some(snapshot) = source.current(now) else {
            if self.listed.is_some_and(|at| {
                source.last_failed_since(at) || now.saturating_duration_since(at) >= EXPIRY
            }) {
                self.chat.local.discard_answers();
                self.reset_view();
                self.notice = Some("Waiting for the device to confirm shared sessions.".into());
            }
            return;
        };
        if self.listed.is_some_and(|at| at >= snapshot.at) {
            return;
        }
        self.listed = Some(snapshot.at);
        self.sessions.clone_from(&snapshot.rows);
        self.can_setup = snapshot.can_setup;
        if self.new_session && !self.can_setup {
            self.setup = None;
            self.setup_form = Default::default();
            self.new_session = false;
            self.ticket = None;
            self.notice = Some("New sessions are no longer available on this device.".into());
        }
        let Some((key, title)) = &mut self.selected else {
            return;
        };
        let Some(row) = self
            .sessions
            .iter()
            .find(|row| row.key == *key && (row.can_read || row.terminal))
        else {
            self.ticket = None;
            self.chat.local.discard_answers();
            self.reset_chat();
            self.selected = None;
            self.notice = Some("This session is no longer shared.".into());
            return;
        };
        title.clone_from(&row.title);
        if !row.can_send {
            self.chat.local.discard_answers();
        }
        if !row.terminal {
            self.reset_terminal = true;
            self.show_terminal = false;
        } else if !row.can_read {
            self.ticket = None;
            self.chat_requested = None;
            self.chat.sending = false;
            self.clear_chat();
            self.show_terminal = true;
        }
    }

    /// This computer's own name, as its paired devices show it.
    pub fn computer(&self) -> &str {
        self.computer.as_deref().unwrap_or("this computer")
    }

    pub fn refresh_directory(&mut self, ctx: &egui::Context, client: &mut Client) {
        let now = Instant::now();
        if self.catalog.generation != client.generation() {
            self.catalog = Catalog {
                generation: client.generation(),
                ..Default::default()
            };
            // Tickets and terminal handles belong to the old IPC connection.
            self.terminals = Default::default();
            self.departing.clear();
            self.checked = None;
            self.show_local();
            self.drafts.clear();
            self.kept.clear();
        }
        let setup = match self.checked {
            None => {
                self.device_read.cancel();
                Some(client.call(Action::DeviceSetup))
            }
            Some(at) if now.saturating_duration_since(at) >= Duration::from_secs(5) => self
                .device_read
                .poll(ctx, client, at, crate::launcher::refresh::Query::Devices),
            _ => None,
        };
        if let Some(reply) = setup {
            self.checked = Some(now);
            let hosts = match reply {
                Ok(Reply::DeviceSetup(setup)) => {
                    self.computer = setup.name;
                    if setup.available && setup.paired {
                        setup.hosts
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            };
            self.replace_hosts(hosts);
        }
        let focused = self
            .device
            .as_ref()
            .zip(self.selected.as_ref())
            .and_then(|(device, (key, _))| Some((device.clone(), key.parse().ok()?)))
            .or_else(|| self.restore_focus());
        self.catalog.refresh(ctx, client, now, focused);
        self.prune_terminals(now);
        self.sync_selection(now);
        self.resume_selection(client);
        self.switch_terminal_view(client);
    }
}

#[cfg(test)]
mod tests;
