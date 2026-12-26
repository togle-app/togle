//! What the paired computers list. A press opens a session only against a fresh
//! report of exactly the computer where its row stands.
use super::{Client, PairedHost, PairedSessions, SharedSession};
use crate::agent_group::{paired::Target, places::Report};
use std::time::Instant;
use togle_native_terminal::ui::{Icon, SessionNames, SessionStatus, is_agent_report};
use togle_session::SessionPage;

/// A session of a paired computer, by its key there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub device: String,
    pub key: String,
}

impl Selection {
    pub fn of(device: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            device: device.into(),
            key: key.into(),
        }
    }
}

/// A terminal without an agent on another computer.
pub(crate) struct Standalone {
    pub computer: String,
    pub title: String,
    pub folder: String,
    pub selection: Selection,
}

/// How a paired computer answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    Online,
    Connecting,
    Offline,
    /// It runs an older Togle, or this computer does.
    Update,
}

impl Reach {
    pub fn name(self) -> &'static str {
        match self {
            Self::Online => "Online",
            Self::Connecting => "Connecting…",
            Self::Offline => "Offline",
            Self::Update => "Update required",
        }
    }
}

/// A paired computer with its sessions. While it does not answer, these are
/// the ones that it listed last.
pub(crate) struct Listed<'a> {
    pub host: &'a PairedHost,
    pub reach: Reach,
    /// In the order in which the list shows them.
    pub rows: Vec<&'a SharedSession>,
    pub names: SessionNames,
    /// Its groups, as far as this computer may change them or start in them.
    pub targets: Vec<Target>,
    pub history: Option<SessionPage>,
    /// Sessions can start there from here. Whether a terminal without an agent
    /// can be one of them, the computer says when someone asks for it.
    pub starts: bool,
}

fn standing(row: &SharedSession) -> Report<String> {
    Report {
        key: row.key.clone(),
        status: SessionStatus::from_report(&row.state, row.waiting),
        answer: None,
        updated: row.updated_at,
    }
}

fn agent_item(row: &SharedSession) -> bool {
    is_agent_report(&row.agent, row.can_read)
}

impl PairedSessions {
    /// The terminals without an agent on the other computers.
    pub fn standalone_terminals(&self) -> Vec<Standalone> {
        let now = Instant::now();
        let mut found = Vec::new();
        for (id, source) in &self.catalog.entries {
            let rows = source.current(now).map_or(&[][..], |report| &report.rows);
            let rows = rows.iter().filter(|row| !agent_item(row) && row.terminal);
            found.extend(rows.map(|row| Standalone {
                computer: source.host.name.clone(),
                title: row.title.clone(),
                folder: row.folder.clone(),
                selection: Selection::of(id.as_str(), row.key.as_str()),
            }));
        }
        found
    }

    /// Only offer hosts accepting new CLI sessions. The computer checks the
    /// permission again for each request.
    pub fn session_hosts(&self) -> Vec<(&str, &str, Icon)> {
        let now = Instant::now();
        let mut hosts: Vec<_> = self
            .catalog
            .entries
            .iter()
            .filter(|(_, entry)| entry.current(now).is_some_and(|report| report.can_setup))
            .map(|(id, entry)| {
                let icon = Icon::host(entry.host.server);
                (id.as_str(), entry.host.name.as_str(), icon)
            })
            .collect();
        hosts.sort_by_cached_key(|(_, name, _)| name.to_lowercase());
        hosts
    }

    /// The paired computers by name. `held` leaves every session where it
    /// stands, because someone is about to press one.
    pub(crate) fn listed(&mut self, held: bool) -> Vec<Listed<'_>> {
        let now = Instant::now();
        for entry in self.catalog.entries.values_mut() {
            if let Some(report) = entry.current(now) {
                let agents: Vec<_> = report.rows.iter().map(standing).collect();
                entry.places.follow(agents, held);
            }
        }
        let mut list: Vec<_> = self
            .catalog
            .entries
            .iter()
            .map(|(id, entry)| {
                let report = entry.current(now);
                let all = entry.rows();
                let mut rows: Vec<_> = all.iter().collect();
                rows.sort_by_key(|row| entry.places.of(&row.key));
                let access = report.filter(|report| report.can_setup);
                let access = access.and_then(|report| report.group_access.as_ref());
                Listed {
                    host: &entry.host,
                    reach: entry.reach(now),
                    rows,
                    names: SessionNames::paired(all),
                    targets: access
                        .map(|access| Target::collect(id, &entry.host.name, all, access))
                        .unwrap_or_default(),
                    history: entry.history(now),
                    starts: report.is_some_and(|report| report.can_setup),
                }
            })
            .collect();
        list.sort_by_cached_key(|one| (one.host.name.to_lowercase(), one.host.device.clone()));
        list
    }

    /// A project of a paired computer that takes a new agent now.
    pub(crate) fn project(&self, device: &str, member: u64) -> Option<Target> {
        let entry = self.catalog.entries.get(device)?;
        let report = entry.current(Instant::now());
        let report = report.filter(|report| report.can_setup)?;
        let access = report.group_access.as_ref()?;
        let mut groups = report.rows.iter().filter_map(|row| row.group.as_ref());
        let group = groups.find(|group| group.member == member)?;
        let target = Target::from_report(device, &entry.host.name, group, access);
        Some(target).filter(|target| target.start)
    }

    /// The paired computers by name, each with its key.
    pub(crate) fn names(&self) -> Vec<(&str, &str)> {
        let entries = self.catalog.entries.iter();
        let mut names: Vec<_> = entries
            .map(|(id, entry)| (id.as_str(), entry.host.name.as_str()))
            .collect();
        names.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.to_string()));
        names
    }

    /// Another part of the long history of a computer.
    pub(crate) fn show_history(&mut self, device: &str, page: u16) {
        if let Some(entry) = self.catalog.entries.get_mut(device) {
            entry.show_page(Instant::now(), page);
        }
    }

    /// Reads its sessions again now.
    pub(crate) fn ask_again(&mut self, device: &str) {
        if let Some(entry) = self.catalog.entries.get_mut(device) {
            entry.retry();
        }
    }

    /// The session in front, by its computer and its key there. One that
    /// waits for its computer counts.
    pub(crate) fn front(&self) -> Option<(String, String)> {
        let away = self.away.as_ref().map(|away| &away.key);
        let key = self.selected.as_ref().map(|(id, _)| id).or(away)?;
        Some((self.device.clone()?, key.clone()))
    }

    pub(crate) fn matches_selection(&self, device: &str, key: &str) -> bool {
        self.front()
            .is_some_and(|(front, session)| front == device && session == key)
    }

    pub fn choose(&mut self, client: &mut Client, selection: Selection) {
        let Selection { device, key } = selection;
        let source = self.catalog.entries.get(&device);
        let Some(snapshot) = source.and_then(|source| source.current(Instant::now())) else {
            return;
        };
        let mut rows = snapshot.rows.iter();
        let Some(row) = rows.find(|row| row.key == key && (row.terminal || row.can_read)) else {
            return;
        };
        let terminal = row.terminal;
        // Returning from task review to this same agent must not tear down its
        // draft, pending request or terminal pane selection.
        if self.selected.is_some() && self.matches_selection(&device, &key) {
            self.show_terminal = terminal;
            return;
        }
        let title = row.title.clone();
        let sessions = snapshot.rows.clone();
        let at = snapshot.at;
        self.reset_view();
        self.sessions = sessions;
        self.listed = Some(at);
        self.device = Some(device);
        self.select((key, title));
        self.show_terminal = terminal;
        if !terminal {
            self.read(client);
        }
    }
}
