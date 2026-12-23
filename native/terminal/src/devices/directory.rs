//! Desktop counterparts of the phone's per-device cards. Every activation is
//! resolved against a fresh report for exactly the device where the row was drawn.
mod groups;
use super::{Client, DeviceAgentRequest, PairedSessions, Scope, SharedSession};
use crate::agent_group::{
    list::{Counts, Heading, Mark},
    paired::{Intent, Target},
    places::{Report, aims},
};
use eframe::egui::Ui;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use togle_native_terminal::ui::{
    Icon, SessionFilter, SessionNames, SessionRow, SessionStatus, is_agent_report,
};

pub(crate) enum Selection {
    Start(String),
    Open(String, String),
}

fn status(row: &SharedSession) -> SessionStatus {
    SessionStatus::from_report(&row.state, row.waiting)
}

fn standing(row: &SharedSession) -> Report<String> {
    Report {
        key: row.key.clone(),
        status: status(row),
        answer: None,
        updated: row.updated_at,
    }
}

fn matches(host: &str, row: &SharedSession, names: &SessionNames, query: &str) -> bool {
    query.is_empty()
        || [
            host,
            names.display(&row.key, &row.title),
            &row.agent,
            row.profile_label.as_deref().unwrap_or_default(),
            &row.folder,
            row.group.as_ref().map_or("", |group| group.name.as_str()),
            status(row).heading(),
        ]
        .iter()
        .any(|s| s.to_lowercase().contains(query))
}

fn agent_item(row: &SharedSession) -> bool {
    is_agent_report(&row.agent, row.can_read)
}

impl PairedSessions {
    pub fn standalone_terminals(&self, ui: &mut Ui) -> Option<Selection> {
        let now = Instant::now();
        let mut selected = None;
        let mut heading = false;
        for (id, source) in &self.catalog.entries {
            let Some(snapshot) = source.current(now) else {
                continue;
            };
            for row in snapshot
                .rows
                .iter()
                .filter(|row| !agent_item(row) && row.terminal)
            {
                if !heading {
                    ui.separator();
                    ui.strong("Standalone terminals on other devices");
                    heading = true;
                }
                ui.push_id((id, &row.key), |ui| {
                    if ui
                        .button(format!(
                            "{} · {} · {}",
                            source.host.name, row.title, row.folder
                        ))
                        .clicked()
                    {
                        selected = Some(Selection::Open(id.clone(), row.key.clone()));
                    }
                });
            }
        }
        selected
    }

    /// Only offer hosts accepting new CLI sessions. The permission and report
    /// freshness are checked again in choose() when the button is pressed.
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

    pub fn counts(&self, counts: &mut [usize; 4], search: &str, wall: u64) {
        let now = Instant::now();
        let query = search.trim().to_lowercase();
        for entry in self.catalog.entries.values() {
            if let Some(snapshot) = entry.current(now) {
                let names = SessionNames::paired(&snapshot.rows);
                for row in &snapshot.rows {
                    if agent_item(row) && matches(&entry.host.name, row, &names, &query) {
                        SessionFilter::count(counts, status(row), row.updated_at, wall);
                    }
                }
            }
        }
    }

    pub fn directory(
        &mut self,
        ui: &mut Ui,
        mut scope: Scope<'_>,
        wall: u64,
        intent: &mut Option<Intent>,
        preferences: &mut BTreeMap<String, (bool, BTreeSet<String>)>,
        mut show_usage: impl FnMut(&mut Ui, &str),
    ) -> Option<Selection> {
        let now = Instant::now();
        let query = scope.search.trim().to_lowercase();
        let filtering = scope.filtering();
        let held = aims(ui);
        let mut result = None;
        let mut entries: Vec<_> = self.catalog.entries.iter_mut().collect();
        entries.sort_by_cached_key(|(_, source)| source.host.name.to_lowercase());
        for (id, source) in entries {
            let active = self.device.as_ref() == Some(id);
            if !source.folds_restored {
                if let Some((folded, groups)) = preferences.get(id) {
                    source.folded = *folded;
                    source.folded_groups.clone_from(groups);
                } else {
                    source.folded = !active;
                }
                source.folds_restored = true;
            }
            let selected = self
                .selected
                .as_ref()
                .filter(|_| active)
                .map(|(key, _)| key.as_str());
            if source.revealed.as_deref() != selected {
                source.revealed = selected.map(str::to_owned);
                if let Some(key) = selected {
                    source.folded = false;
                    if let Some(group) = source
                        .current(now)
                        .and_then(|list| list.rows.iter().find(|row| row.key == key))
                        .map(|row| crate::agent_group::shared(row).0)
                    {
                        source.folded_groups.remove(&group);
                    }
                }
            }
            let agents = source
                .current(now)
                .map(|list| list.rows.iter().map(standing));
            if let Some(agents) = agents.map(Vec::from_iter) {
                source.places.follow(agents, held);
            }
            let snapshot = source.current(now);
            let names = snapshot
                .map(|list| SessionNames::paired(&list.rows))
                .unwrap_or_default();
            let mut rows: Vec<_> = snapshot
                .into_iter()
                .flat_map(|list| &list.rows)
                .filter(|row| {
                    agent_item(row)
                        && scope.filter.matches(status(row), row.updated_at, wall)
                        && matches(&source.host.name, row, &names, &query)
                })
                .collect();
            rows.sort_by_key(|row| source.places.of(&row.key));
            let history = source
                .history(now)
                .filter(|_| scope.filter == SessionFilter::All);
            if filtering && rows.is_empty() && history.is_none() {
                continue;
            }
            let can_setup = snapshot.is_some_and(|s| s.can_setup);
            let folded = scope.closed(id, source.folded);
            let mut retry = false;
            let mut request = None;
            let mut toggle = false;
            let mut section_toggle = None;
            ui.push_id(id, |ui| {
                ui.add_space(10.);
                ui.separator();
                let state = if snapshot.is_some() {
                    "Online"
                } else if source.update {
                    "Update required"
                } else if source.failed {
                    "Offline"
                } else {
                    "Connecting…"
                };
                let add = can_setup.then(|| format!("New session on {}", source.host.name));
                let (heading, start) = Heading {
                    mark: Mark::Device(Icon::host(source.host.server)),
                    title: &source.host.name,
                    subtitle: state,
                    label: &format!("Sessions on {}", source.host.name),
                    folded,
                    counts: if folded {
                        rows.iter().map(|row| status(row)).collect()
                    } else {
                        Counts::default()
                    },
                    add: add.as_deref(),
                }
                .show(ui);
                toggle = heading.clicked();
                if start {
                    result = Some(Selection::Start(id.clone()));
                }
                if folded {
                    return;
                }
                if snapshot.is_none() {
                    if source.failed && ui.button("Refresh sessions").clicked() {
                        retry = true;
                    }
                    return;
                }
                if !filtering && snapshot.is_some_and(|s| s.can_usage == Some(true)) {
                    show_usage(ui, id);
                }
                if rows.is_empty() && !filtering {
                    ui.weak("No recent sessions shared.");
                }
                let targets = snapshot
                    .filter(|s| s.can_setup)
                    .and_then(|s| {
                        s.group_access
                            .as_ref()
                            .map(|access| Target::collect(id, &source.host.name, &s.rows, access))
                    })
                    .unwrap_or_default();
                let list = groups::List {
                    targets: &targets,
                    host: &source.host.name,
                    names: &names,
                    active: selected,
                    wall,
                    folded: &source.folded_groups,
                };
                let (opened, group) = list.show(ui, &rows, filtering, intent);
                section_toggle = group;
                if let Some(key) = opened {
                    result = Some(Selection::Open(id.clone(), key));
                }
                if let Some(history) = history {
                    request = togle_native_terminal::ui::roster::history_controls(
                        ui,
                        togle_native_terminal::ui::Density::Desktop,
                        history,
                    );
                }
                if ui.link("Refresh sessions").clicked() {
                    retry = true;
                }
            });
            if toggle {
                scope.toggle(id, &mut source.folded);
            }
            if let Some(page) = request {
                source.show_page(now, page);
                ui.ctx().request_repaint();
            }
            let remember = !filtering && (toggle || section_toggle.is_some());
            if let Some(key) = section_toggle
                && !source.folded_groups.remove(&key)
            {
                source.folded_groups.insert(key);
            }
            if remember {
                preferences.insert(id.clone(), (source.folded, source.folded_groups.clone()));
            }
            if retry {
                source.retry();
                ui.ctx().request_repaint();
            }
        }
        result
    }

    pub(super) fn matches_selection(&self, device: &str, key: &str) -> bool {
        self.device.as_deref() == Some(device)
            && self.selected.as_ref().is_some_and(|(id, _)| id == key)
    }

    pub fn choose(&mut self, client: &mut Client, selection: Selection) {
        let id = match &selection {
            Selection::Start(id) | Selection::Open(id, _) => id,
        };
        let Some(snapshot) = self
            .catalog
            .entries
            .get(id)
            .and_then(|source| source.current(Instant::now()))
        else {
            return;
        };
        let task = match selection {
            Selection::Start(_) if snapshot.can_setup => None,
            Selection::Open(_, ref key) => {
                let Some(row) = snapshot
                    .rows
                    .iter()
                    .find(|row| &row.key == key && (row.terminal || row.can_read))
                else {
                    return;
                };
                // Returning from task review to this same agent must not tear
                // down its draft, pending request or terminal pane selection.
                if self.matches_selection(id, key) {
                    self.show_terminal = row.terminal;
                    return;
                }
                Some((row.key.clone(), row.title.clone(), row.terminal))
            }
            _ => return,
        };
        let sessions = snapshot.rows.clone();
        let can_setup = snapshot.can_setup;
        let at = snapshot.at;
        self.reset_view();
        self.sessions = sessions;
        self.can_setup = can_setup;
        self.listed = Some(at);
        self.device = Some(id.clone());
        if let Some((key, title, terminal)) = task {
            self.select((key, title));
            self.show_terminal = terminal;
            if !terminal {
                self.read(client);
            }
        } else {
            self.new_session = true;
            self.setup_request(client, DeviceAgentRequest::Inventory);
        }
    }
}
