//! The Sessions page: the tree of every computer, its folders and the
//! sessions that this phone may see.
use super::{
    super::{DeviceTask, OutgoingReply, chat::queued_card, task_page::page_problem},
    Agents, Device, Instant, Selection,
};
use eframe::egui::Ui;
use std::collections::{BTreeMap, BTreeSet};
use togle_native_terminal::{
    pages::tree::{
        Branch, Computer, Filter, Folder, Line, List, Room, Session, Tree, TreeAction, list,
        search_id,
    },
    ui::{
        self, AgentMark, SessionStatus, Symbol, UsageReading, queued_replies, roster::DeviceLink,
    },
    view::{self, State, phase},
};
use togle_session::geni_workspace::progress::{fits, wanted};

/// What someone looks at on the page. It stays while the page is away.
#[derive(Default)]
pub(in crate::phone) struct Look {
    /// The computers and folders that someone closed.
    pub(super) folds: BTreeSet<String>,
    pub(super) search: String,
    pub(super) show: Filter,
    /// The one computer whose sessions show.
    pub(super) which: Option<String>,
    /// The keys of the sessions that are Geni sessions.
    pub(super) tagged: BTreeSet<String>,
}

/// What stands on the page besides the devices.
#[derive(Default)]
pub(in crate::phone) struct Page<'a> {
    pub active: Option<&'a str>,
    /// Ask Geni opens from the top of the page.
    pub geni: bool,
    pub problem: Option<&'a str>,
    /// The replies that wait on this phone for any device, and which of them
    /// is on its way.
    pub queued: &'a [(&'a OutgoingReply, bool)],
    pub queue_problem: Option<&'a str>,
}

/// What someone pressed that is not about one of the devices.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::phone) enum PageAction {
    /// The page about what the agents used.
    Usage,
    /// The page of all computers and phones.
    Devices,
    /// What this phone may do on one computer.
    Access(String),
    Profiles,
    Geni,
    /// Take back the reply with this ID.
    Unqueue(String),
    /// Opens the page of a Geni session.
    Team(u64),
    /// Opens the sheet for a new session on this computer.
    New(String),
}

pub(in crate::phone) fn agent_item(row: &DeviceTask) -> bool {
    ui::is_agent_report(&row.agent, row.can_read)
}

pub(in crate::phone) fn program(row: &DeviceTask) -> &str {
    if let Some(provider) = ui::provider_for(&row.agent) {
        return provider.label();
    }
    match row.agent.to_ascii_lowercase().as_str() {
        "archive" | "acp" => "Saved conversation",
        "terminal" => "Terminal",
        _ if row.agent.is_empty() => "Agent",
        _ => &row.agent,
    }
}

fn link_words(link: DeviceLink) -> Option<&'static str> {
    match link {
        DeviceLink::Online => None,
        DeviceLink::Offline => Some("Offline"),
        DeviceLink::Connecting => Some("Connecting"),
        DeviceLink::Update => Some("Update Togle there"),
    }
}

/// How a session stands. Old news can't say that an agent works or waits.
fn state_of(row: &DeviceTask, link: DeviceLink) -> State {
    if link != DeviceLink::Online {
        return State::Offline;
    }
    match SessionStatus::from_report(row.standing().state, false) {
        SessionStatus::Waiting | SessionStatus::Failed => State::Waiting,
        SessionStatus::Working => State::Working,
        SessionStatus::Watching => State::Watching,
        SessionStatus::Ready => State::Ready,
        SessionStatus::Offline => State::Offline,
        SessionStatus::Idle | SessionStatus::Stopped => State::Idle,
    }
}

fn takes(show: Filter, state: State) -> bool {
    match show {
        Filter::All => true,
        Filter::Working => state == State::Working,
        Filter::Waiting => matches!(state, State::Waiting | State::Watching | State::Paused),
        Filter::Review => state == State::Ready,
    }
}

/// A session that fits what someone asked Geni for.
#[derive(Clone)]
pub(in crate::phone) struct Found {
    pub device: String,
    pub key: String,
    pub title: String,
    /// "Studio PC · Codex"
    pub detail: String,
    /// It is a Geni session.
    pub geni: bool,
}

/// What a row calls a session, and the account of its agent.
fn named<'a>(host: &'a Device, row: &'a DeviceTask) -> (&'a str, &'a str) {
    let provider = ui::provider_for(&row.agent);
    let title = host.title(row);
    let account = ui::account_badge(row.profile_label.as_deref(), title, provider);
    let title = ui::title_without_provider(title, provider);
    (title, account.unwrap_or_default())
}

/// The last part of a folder, which is its name in the tree.
fn name_of(folder: &str) -> &str {
    let mut parts = folder.split(['/', '\\']);
    parts.rfind(|part| !part.is_empty()).unwrap_or(folder)
}

/// The key of a session in the tree.
pub(super) fn key_of(device: &str, session: &str) -> String {
    format!("{device}\u{1f}{session}")
}

/// What stands below the sessions of a computer.
fn lines(id: &str, host: &Device, now: Instant, shown: bool) -> Vec<Branch> {
    let line = |name: &str, symbol, words: &str, press| {
        Branch::Line(Line {
            key: key_of(id, name),
            symbol,
            words: words.to_owned(),
            press,
        })
    };
    let mut lines = Vec::new();
    match host.link(now) {
        DeviceLink::Online if !shown => {
            lines.push(line("none", None, "No sessions shared", false));
        }
        DeviceLink::Online => {}
        DeviceLink::Connecting => lines.push(line("state", None, "Connecting", false)),
        DeviceLink::Offline => {
            if host.list_timeout {
                lines.push(line("timeout", None, "No session list received", false));
            }
            lines.push(line("again", Some(Symbol::Refresh), "Try again", true));
        }
        DeviceLink::Update => {
            let words = "Update Togle there";
            lines.push(line("again", Some(Symbol::Refresh), words, true));
        }
    }
    if let Some(history) = host.history(now) {
        if history.page > 0 {
            let words = "Newer sessions";
            lines.push(line("newer", Some(Symbol::ArrowUp), words, true));
        }
        if history.more && history.page < u16::MAX {
            let words = "Older sessions";
            lines.push(line("older", Some(Symbol::History), words, true));
        }
    }
    lines
}

/// The computers with their folders and sessions.
pub(super) fn tree(
    hosts: &BTreeMap<String, Device>,
    look: &Look,
    now: Instant,
    opening: Option<(&str, &str)>,
) -> (Tree, bool) {
    let query = look.search.trim().to_lowercase();
    let filtered = look.show != Filter::All || !query.is_empty();
    let mut computers = Vec::new();
    let mut found = false;
    for (id, host) in hosts {
        if look.which.as_ref().is_some_and(|one| one != id) {
            continue;
        }
        let link = host.link(now);
        let mut folders: Vec<(String, Vec<Branch>)> = Vec::new();
        let rows = host.report.iter().flat_map(|report| &report.tasks);
        for task in rows.filter(|row| agent_item(row) || row.remote_terminal) {
            let state = state_of(task, link);
            let (title, account) = named(host, task);
            let words = format!(
                "{title} {} {account} {} {}",
                task.folder,
                host.name,
                program(task)
            );
            if !takes(look.show, state) || !words.to_lowercase().contains(&query) {
                continue;
            }
            found = true;
            let key = key_of(id, &task.key);
            let symbol = match () {
                () if task.linked_task => Symbol::Tasks,
                () if agent_item(task) => Symbol::Bot,
                () => Symbol::Terminal,
            };
            let row = Branch::Session(Session {
                mark: AgentMark::reported(&task.agent).filter(|_| agent_item(task)),
                symbol,
                title: title.to_owned(),
                account: account.to_owned(),
                geni: look.tagged.contains(&key),
                state: (state != State::Idle).then_some(state),
                queued_start: false,
                fresh: task.notice.is_some_and(|notice| notice.unread) && state == State::Idle,
                phase: phase(&key),
                tip: program(task).to_owned(),
                chosen: false,
                seek: false,
                held: opening == Some((id.as_str(), task.key.as_str())),
                key,
            });
            let folder = match task.folder.trim() {
                "" => "Other sessions",
                folder => folder,
            };
            match folders.iter_mut().find(|(name, _)| name == folder) {
                Some((_, rows)) => rows.push(row),
                None => folders.push((folder.to_owned(), vec![row])),
            }
        }
        let shown = !folders.is_empty();
        // A search shows only the computers with something that it found.
        if filtered && !shown {
            continue;
        }
        let mut branches: Vec<Branch> = folders
            .into_iter()
            .map(|(name, rows)| {
                let key = key_of(id, &format!("folder/{name}"));
                let full = name;
                let name = name_of(&full).to_owned();
                Branch::Folder(Folder {
                    label: format!("{name} on {}", host.name),
                    tip: full,
                    symbol: Symbol::Folder,
                    pinned: false,
                    open: filtered || !look.folds.contains(&key),
                    bare: false,
                    aimed: false,
                    starters: None,
                    branches: rows,
                    name,
                    key,
                })
            })
            .collect();
        branches.extend(lines(id, host, now, shown));
        computers.push(Computer {
            key: id.clone(),
            symbol: if host.server {
                Symbol::Server
            } else {
                Symbol::Monitor
            },
            name: host.name.clone(),
            live: link == DeviceLink::Online,
            tip: if host.list_timeout {
                "No reply".into()
            } else {
                link_words(link).unwrap_or_default().to_owned()
            },
            open: filtered || !look.folds.contains(id),
            branches,
        });
    }
    (Tree { computers }, filtered && !found)
}

pub(super) fn reading(host: &Device, now: Instant) -> UsageReading<'_> {
    match (host.link(now), &host.report) {
        (DeviceLink::Offline, _) => UsageReading::Offline,
        (DeviceLink::Update, _) => UsageReading::Unavailable,
        (_, None) => UsageReading::Loading,
        (_, Some(report)) => {
            let usage = report.agent_usage.as_ref();
            usage.map_or(UsageReading::Private, UsageReading::Report)
        }
    }
}

impl Agents {
    /// The sessions of every computer that fit a request for updates. Those
    /// that wait come first.
    pub(in crate::phone) fn matching(&self, asked: &str) -> Vec<Found> {
        let asked = wanted(asked);
        let now = Instant::now();
        let mut found = Vec::new();
        for (id, host) in &self.hosts {
            let link = host.link(now);
            let rows = host.report.iter().flat_map(|report| &report.tasks);
            for task in rows.filter(|row| agent_item(row) || row.remote_terminal) {
                let state = state_of(task, link);
                let (title, account) = named(host, task);
                let (program, folder) = (program(task), name_of(&task.folder));
                let words = [title, folder, program, account, &host.name, state.words()];
                if !fits(&asked, &words.join(" ")) {
                    continue;
                }
                let mut detail = format!("{} · {program}", host.name);
                if state == State::Offline {
                    detail.push_str(" · Offline");
                }
                let session = Found {
                    device: id.clone(),
                    key: task.key.clone(),
                    title: title.to_owned(),
                    detail,
                    geni: self.look.tagged.contains(&key_of(id, &task.key)),
                };
                found.push((state.rank(), session));
            }
        }
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, session)| session).collect()
    }

    pub(in crate::phone) fn show(&mut self, ui: &mut Ui, page: Page<'_>) -> Option<PageAction> {
        let now = Instant::now();
        let mut action = None;
        let mut chosen = None;
        for problem in [page.problem, self.error.as_deref()].into_iter().flatten() {
            page_problem(ui, problem);
        }
        let cards = page.queued.iter().map(|(reply, sends)| {
            let host = self.hosts.get(&reply.host);
            queued_card(reply, host.map_or("the device", |host| &host.name), *sends)
        });
        let cards: Vec<_> = cards.collect();
        let removed = queued_replies(ui, &cards, page.queue_problem);
        if let Some((reply, _)) = removed.and_then(|index| page.queued.get(index)) {
            action = Some(PageAction::Unqueue(reply.id.clone()));
        }
        let opening = self.queued.as_ref();
        let opening = opening.and_then(|open| Some((open.device.as_str(), open.session()?)));
        let (tree, none) = tree(&self.hosts, &self.look, now, opening);
        let names: Vec<_> = self
            .hosts
            .iter()
            .map(|(id, host)| (id.clone(), host.name.clone()))
            .collect();
        let which = self.look.which.as_ref();
        let devices = match names.len() {
            0 | 1 => String::new(),
            _ => {
                let one = which.and_then(|id| names.iter().find(|(own, _)| own == id));
                one.map_or_else(|| "All devices".to_owned(), |(_, name)| name.clone())
            }
        };
        let room = ui.available_rect_before_wrap();
        let typing = ui.memory(|memory| memory.has_focus(search_id()));
        let p = view::colors(ui);
        let mut search = self.look.search.clone();
        let shown = List {
            empty: none || self.hosts.is_empty(),
            tree: &tree,
            devices,
            search: &mut search,
            show: self.look.show,
            profiles: true,
        };
        let space = Room {
            window: room.width(),
            page: room.width(),
            narrow: true,
            typing,
        };
        let seen = view::show(ui, room, list(p, shown, space));
        self.look.search = search;
        let mut options = vec!["All devices".to_owned()];
        options.extend(names.iter().map(|(_, name)| name.clone()));
        let at = which.and_then(|id| names.iter().position(|(own, _)| own == id));
        if let Some(taken) = view::pick(
            seen.answer("devices"),
            &options,
            Some(at.map_or(0, |at| at + 1)),
        ) {
            let device = taken.checked_sub(1).and_then(|at| names.get(at));
            self.look.which = device.map(|(id, _)| id.clone());
        }
        for pressed in seen.actions {
            ui.ctx().request_repaint();
            match pressed {
                TreeAction::Fold(key) => {
                    if !self.look.folds.remove(&key) {
                        self.look.folds.insert(key);
                    }
                }
                TreeAction::Session(key) => {
                    let Some((device, session)) = key.split_once('\u{1f}') else {
                        continue;
                    };
                    if self.look.tagged.contains(&key)
                        && let Ok(session) = session.parse()
                    {
                        action = Some(PageAction::Team(session));
                        continue;
                    }
                    match self.way_into(device, session) {
                        Some(open) => {
                            chosen = Some(Selection {
                                device: device.to_owned(),
                                open,
                            });
                        }
                        None => self.error = Some("This session is not shared now.".into()),
                    }
                }
                TreeAction::Line(key) => {
                    let Some((device, what)) = key.split_once('\u{1f}') else {
                        continue;
                    };
                    let Some(host) = self.hosts.get_mut(device) else {
                        continue;
                    };
                    match what {
                        "newer" => {
                            let page = host.page.saturating_sub(1);
                            host.show_page(now, page);
                        }
                        "older" => {
                            let page = host.page.saturating_add(1);
                            host.show_page(now, page);
                        }
                        _ => host.ask_again(),
                    }
                    self.queued = None;
                    self.last = None;
                }
                TreeAction::Show(filter) => self.look.show = filter,
                TreeAction::ClearSearch => self.look.search.clear(),
                TreeAction::ShowAll => {
                    self.look.search.clear();
                    self.look.show = Filter::All;
                    self.look.which = None;
                }
                TreeAction::NewSession => {
                    let mut ready = self.starting(now);
                    if let Some(one) = &self.look.which {
                        ready.retain(|(id, _)| id == one);
                    }
                    // The sheet leads to the other computers.
                    let first = ready.iter().find(|(id, _)| page.active == Some(id));
                    match first.or(ready.first()) {
                        Some((device, _)) => action = Some(PageAction::New(device.clone())),
                        None => {
                            self.error =
                                Some("No computer lets this phone start an agent now.".into());
                        }
                    }
                }
                TreeAction::Usage => action = Some(PageAction::Usage),
                TreeAction::Devices => action = Some(PageAction::Devices),
                TreeAction::Device(id) => action = Some(PageAction::Access(id)),
                TreeAction::Profiles => action = Some(PageAction::Profiles),
                TreeAction::Geni if page.geni => action = Some(PageAction::Geni),
                _ => {}
            }
        }
        if chosen.is_some() {
            self.error = None;
            self.queued = chosen;
        }
        action
    }
}
