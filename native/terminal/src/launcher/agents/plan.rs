//! What the tree of sessions shows: the computers, their folders and groups
//! and the sessions in them. It only arranges what the computers report. A
//! press finds what it means by the key of its row.
use super::{folds::Folds, pins::Pin};
use crate::{
    agent_group::{
        self,
        paired::Target as Shared,
        places::{Places, WORKING},
    },
    devices::{Listed, PairedSessions, Reach},
    launcher::computers,
    quick_task::GroupTarget,
    tasks::TaskPanel,
};
use eframe::egui::Pos2;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
};
use togle_native_terminal::{
    pages::{
        computers::{Agent, Place, Reported},
        tree::{Branch, Computer, Filter, Folder, Line, Starters, Tree, TreeAction},
    },
    ui::{SessionFilter, SessionNames, SessionStatus, Symbol, is_agent_report},
    view::{Seen, State, phase},
};
use togle_session::{
    AgentGroups, Session, SharedGroupKind, SharedSession, project_folder, project_key,
};

/// What the row with a key stands for.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::launcher) enum Target {
    /// This computer, or a paired one.
    Computer(Option<String>),
    Group(Group),
    Session(Place),
    /// The sessions of earlier days, and the archived ones.
    Earlier,
    Archived(Option<String>),
    /// Asks a paired computer again.
    Ask(String),
    /// Another part of the long history of a paired computer.
    History(String, u16),
}

/// A folder with its sessions, a group that someone made or a part of one.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::launcher) struct Group {
    pub device: Option<String>,
    /// What its computer calls it.
    pub key: String,
    pub name: String,
    /// The folder it stands for. Of a paired computer it is the path inside
    /// the folder that this one shares.
    pub path: Option<String>,
    pub pinned: bool,
    /// Its part among the sessions of earlier days.
    pub earlier: bool,
    /// The heading that its sessions have in common.
    pub subject: Option<String>,
    /// What this computer may do with a group of a paired one.
    pub shared: Option<Shared>,
}

/// The computers whose sessions the wide list shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::launcher) enum Which {
    #[default]
    All,
    Here,
    Paired(String),
}

impl Which {
    fn takes(&self, device: Option<&str>) -> bool {
        match self {
            Self::All => true,
            Self::Here => device.is_none(),
            Self::Paired(id) => device == Some(id.as_str()),
        }
    }

    /// The paired computer that someone chose.
    pub fn device(&self) -> Option<String> {
        match self {
            Self::Paired(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// What someone can choose, with its name. `here` is this computer.
    pub fn options(here: &str, paired: &PairedSessions) -> Vec<(String, Self)> {
        let own = [
            ("All devices".to_owned(), Self::All),
            (here.to_owned(), Self::Here),
        ];
        let others = paired.names().into_iter();
        let others = others.map(|(id, name)| (name.to_owned(), Self::Paired(id.to_owned())));
        own.into_iter().chain(others).collect()
    }
}

/// What the computers report, and what this window keeps about it.
pub(super) struct Facts<'a> {
    /// The name of this computer.
    pub computer: &'a str,
    pub rows: &'a [Session],
    pub groups: &'a AgentGroups,
    pub names: &'a SessionNames,
    pub places: &'a Places<u64>,
    pub tasks: &'a TaskPanel,
    pub paired: &'a [Listed<'a>],
    pub pins: &'a [Pin],
    /// The Geni sessions with their names. A session that coordinates linked
    /// sessions has a tag in the tree.
    pub leads: &'a HashMap<Place, String>,
    /// The session in front, and whether it came there just now.
    pub front: Option<Place>,
    pub seek: bool,
    /// The row of the part around it, which is open because of it.
    pub revealed: Option<&'a str>,
    /// The session that someone drags, the row below it and the one that
    /// opened under it.
    pub held: Option<u64>,
    pub aimed: Option<&'a str>,
    pub entered: Option<&'a str>,
    pub now: u64,
}

/// Which part of it someone wants to see.
pub(super) struct Shown<'a> {
    pub which: &'a Which,
    /// In small letters.
    pub search: &'a str,
    pub filter: Filter,
    pub folds: &'a Folds,
    /// While a search or a filter is on, everything that fits is open except
    /// these rows.
    pub closed: &'a BTreeSet<String>,
}

impl Shown<'_> {
    pub fn part(&self) -> bool {
        self.filter != Filter::All || !self.search.is_empty()
    }
}

#[derive(Default, PartialEq)]
pub(in crate::launcher) struct Plan {
    /// The page of the sidebar has it too, as long as it shows it.
    pub tree: Rc<Tree>,
    pub targets: HashMap<String, Target>,
    /// The rows that show what is in them.
    pub open: HashSet<String>,
    /// A search or a filter leaves some rows out.
    pub part: bool,
    /// The groups of this computer that a new task can go to.
    pub groups: Vec<GroupTarget>,
    /// The groups of each paired computer that take its sessions.
    pub moves: HashMap<String, Vec<Shared>>,
    /// The group that a row belongs to, for what someone drops on it.
    inside: HashMap<String, String>,
}

/// The parts of the tree around a session.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Home {
    pub device: Option<String>,
    pub group: String,
    pub earlier: bool,
    pub archived: bool,
    pub subject: Option<String>,
}

/// The key of a session in the tree.
pub(in crate::launcher) fn row_key(place: &Place) -> String {
    match place {
        Place::Local(id) => format!("here/session/{id}"),
        Place::Paired { device, key } => format!("there/{device}/session/{key}"),
    }
}

/// Check the current groups for both the displayed row and a delayed click.
pub(in crate::launcher) fn queued_start(row: &Session, groups: &AgentGroups) -> bool {
    row.queued_start && row.ended && row.can_resume && !groups.archived.contains(&row.id)
}

fn computer_key(device: Option<&str>) -> String {
    match device {
        None => "here".into(),
        Some(id) => format!("there/{id}"),
    }
}

/// The key of a group of this computer, and of a part of it.
fn group_key(group: &str, earlier: bool) -> String {
    let part = if earlier { "here/earlier" } else { "here" };
    format!("{part}/{group}")
}

pub(super) fn subject_key(group: &str, earlier: bool, subject: &str) -> String {
    let group = group_key(group, earlier);
    format!("{group}/#{}", subject.to_lowercase())
}

/// The last name of a path.
pub(in crate::launcher) fn label_of(path: &str) -> &str {
    let names = path.split(['/', '\\']).rfind(|name| !name.is_empty());
    names.unwrap_or(path)
}

struct Card<'a> {
    key: String,
    name: String,
    path: Option<String>,
    pin: Option<&'a Pin>,
    recent: Vec<&'a Session>,
    earlier: Vec<&'a Session>,
}

struct Maker<'a> {
    facts: &'a Facts<'a>,
    shown: &'a Shown<'a>,
    tree: Tree,
    plan: Plan,
}

impl Plan {
    pub(super) fn build(facts: &Facts<'_>, shown: &Shown<'_>) -> Self {
        let mut maker = Maker {
            facts,
            shown,
            tree: Tree::default(),
            plan: Self {
                part: shown.part(),
                ..Self::default()
            },
        };
        if shown.which.takes(None) {
            maker.here();
        }
        for one in facts.paired {
            if shown.which.takes(Some(&one.host.device)) {
                maker.there(one);
            }
        }
        maker.plan.tree = Rc::new(maker.tree);
        maker.plan
    }

    /// The group whose row or session lies at this place of the window.
    pub fn below(&self, seen: &Seen<TreeAction>, at: Pos2) -> Option<(&str, &Group)> {
        let there = |key: &str| {
            let answer = seen.answer(key);
            answer.is_some_and(|answer| answer.interact_rect.contains(at))
        };
        let (key, _) = self.targets.iter().find(|(key, _)| there(key))?;
        self.around(key)
    }

    /// The group that the row with this key belongs to.
    pub fn group_of(&self, key: &str) -> Option<&Group> {
        self.around(key).map(|(_, group)| group)
    }

    fn around(&self, key: &str) -> Option<(&str, &Group)> {
        let mut at = self.targets.get_key_value(key)?;
        loop {
            if let (key, Target::Group(group)) = at {
                return Some((key, group));
            }
            at = self.targets.get_key_value(self.inside.get(at.0)?)?;
        }
    }
}

impl Facts<'_> {
    /// Where the session in front stands. None while no computer lists it.
    pub fn home(&self) -> Option<Home> {
        match self.front.as_ref()? {
            Place::Local(id) => {
                let row = self.rows.iter().find(|row| row.id == *id)?;
                Some(Home {
                    device: None,
                    group: self.groups.group(row),
                    earlier: self.earlier(row),
                    archived: self.groups.archived.contains(id),
                    subject: self.groups.subject(row).map(str::to_owned),
                })
            }
            Place::Paired { device, key } => {
                let one = self.paired.iter().find(|one| one.host.device == *device)?;
                let row = one.rows.iter().find(|row| row.key == *key)?;
                Some(Home {
                    device: Some(device.clone()),
                    group: agent_group::shared(row).0,
                    earlier: false,
                    archived: row.archived,
                    subject: None,
                })
            }
        }
    }

    /// A session that did nothing today and needs no answer.
    fn earlier(&self, row: &Session) -> bool {
        let status = SessionStatus::from_local(row);
        row.agent_item()
            && !row.queued_start
            && row.new_turn.is_none()
            && (row.updated_at != 0 || row.ended)
            && !matches!(
                status,
                SessionStatus::Waiting
                    | SessionStatus::Working
                    | SessionStatus::Watching
                    | SessionStatus::Ready
                    | SessionStatus::Failed
            )
            && !SessionFilter::Recent.matches(status, row.updated_at, self.now)
    }

    /// Until then no session gets too old only because time goes on.
    pub fn until(&self) -> u64 {
        let turns = |row: &Session| SessionFilter::Recent.turns(row.updated_at, self.now);
        self.rows.iter().filter_map(turns).min().unwrap_or(u64::MAX)
    }
}

/// Agents that work follow each other by name. In the other parts the last
/// one that came is first.
fn order(rows: &mut [&Session], groups: &AgentGroups, places: &Places<u64>) {
    rows.sort_by_cached_key(|row| {
        let (part, at) = places.of(&row.id);
        let name = (part == WORKING).then(|| groups.title(row).to_lowercase());
        (part, name, at, row.id)
    })
}

impl<'a> Maker<'a> {
    /// Whether a row that can close is open. `closed` is what someone did in
    /// the full tree.
    fn open(&mut self, key: &str, closed: bool) -> bool {
        let brought = [self.facts.entered, self.facts.revealed].contains(&Some(key));
        let open = match self.shown.part() {
            true => !self.shown.closed.contains(key),
            false => !closed || brought,
        };
        if open {
            self.plan.open.insert(key.to_owned());
        }
        open
    }

    fn fits(&self, state: State) -> bool {
        match self.shown.filter {
            Filter::All => true,
            Filter::Working => state == State::Working,
            Filter::Waiting => {
                matches!(state, State::Waiting | State::Watching | State::Paused)
            }
            Filter::Review => state == State::Ready,
        }
    }

    fn found(&self, words: &[&str]) -> bool {
        let search = self.shown.search;
        search.is_empty() || words.join(" ").to_lowercase().contains(search)
    }

    fn here(&mut self) {
        let facts = self.facts;
        let part = self.shown.part();
        let mut archived = Vec::new();
        let mut cards = self.cards();
        let index = cards.iter().enumerate();
        let index: HashMap<_, _> = index.map(|(at, card)| (card.key.clone(), at)).collect();
        for row in facts.rows {
            if !listed(row) {
                continue;
            }
            if facts.groups.archived.contains(&row.id) {
                archived.push(row);
                continue;
            }
            let key = facts.groups.group(row);
            let home = || index.get(&AgentGroups::home(row));
            let Some(&at) = index.get(&key).or_else(home) else {
                continue;
            };
            let card = &mut cards[at];
            if part {
                let status = SessionStatus::from_local(row);
                let agent = computers::local(row, facts.names, facts.tasks);
                let folder = row.folder.to_string_lossy();
                let lead = facts.leads.get(&Place::Local(row.id));
                let words = [
                    lead.map_or("", String::as_str),
                    lead.map_or("", |_| "Geni"),
                    agent.title.as_str(),
                    &card.name,
                    &folder,
                    &agent.maker,
                    agent.account.as_deref().unwrap_or_default(),
                    facts.groups.subject(row).unwrap_or_default(),
                    facts.computer,
                    status.heading(),
                    if row.queued_start { "Continue" } else { "" },
                ];
                if self.fits(agent.state) && self.found(&words) {
                    card.recent.push(row);
                }
            } else if facts.earlier(row) {
                card.earlier.push(row);
            } else {
                card.recent.push(row);
            }
        }
        for card in &mut cards {
            order(&mut card.recent, facts.groups, facts.places);
            order(&mut card.earlier, facts.groups, facts.places);
        }
        let targets = cards.iter().filter(|card| card.key != "scheduled");
        self.plan.groups = targets
            .map(|card| GroupTarget {
                key: card.key.clone(),
                name: card.name.clone(),
                folder: card.path.as_ref().map(PathBuf::from),
            })
            .collect();
        let mut branches = Vec::new();
        let key = computer_key(None);
        let open = self.open(&key, self.shown.folds.local);
        if part {
            cards.retain(|card| !card.recent.is_empty());
            if cards.is_empty() {
                return;
            }
            archived.clear();
        }
        if open {
            let own = |card: &&Card| card.pin.is_some() || card.key.starts_with("made:");
            for card in cards
                .iter()
                .filter(|card| own(card) || !card.recent.is_empty())
            {
                branches.push(self.card(card, false));
            }
            let earlier: usize = cards.iter().map(|card| card.earlier.len()).sum();
            if earlier > 0 {
                branches.push(self.earlier(&cards, earlier));
            }
            if !archived.is_empty() {
                archived.sort_by_key(|row| std::cmp::Reverse((row.updated_at, row.id)));
                branches.push(self.archived(&archived));
            }
            if branches.is_empty() {
                branches.push(line("here/none", None, "No sessions yet"));
            }
        }
        self.computer(None, Symbol::Monitor, facts.computer, Reach::Online, open);
        let added = self.tree.computers.last_mut().expect("it was added");
        added.branches = branches;
    }

    fn computer(
        &mut self,
        device: Option<&str>,
        symbol: Symbol,
        name: &str,
        reach: Reach,
        open: bool,
    ) {
        let key = computer_key(device);
        let target = Target::Computer(device.map(str::to_owned));
        self.plan.targets.insert(key.clone(), target);
        self.tree.computers.push(Computer {
            key,
            symbol,
            name: name.to_owned(),
            live: reach == Reach::Online,
            tip: format!("{name} · {}", reach.name()),
            open,
            branches: Vec::new(),
        });
    }

    /// The groups of this computer in their order: pinned folders, those that
    /// someone made and then the folders by name.
    fn cards(&self) -> Vec<Card<'a>> {
        let facts = self.facts;
        let mut cards: Vec<Card> = Vec::new();
        let card = |key: String, name: String, path: Option<String>, pin| Card {
            key,
            name,
            path,
            pin,
            recent: Vec::new(),
            earlier: Vec::new(),
        };
        let mut folders = BTreeMap::new();
        for row in facts.rows.iter().filter(|row| listed(row)) {
            let home = AgentGroups::home(row);
            let folder = row.folder.to_string_lossy();
            let path = home
                .starts_with("project:")
                .then(|| project_folder(&folder));
            folders.insert(home, path.map(str::to_owned));
            let placed = facts.groups.group(row);
            if !placed.starts_with("made:") {
                let path = placed.strip_prefix("project:").map(str::to_owned);
                folders.entry(placed).or_insert(path);
            }
        }
        for pin in facts.pins.iter().filter(|pin| pin.device.is_none()) {
            let key = project_key(&pin.path);
            let path = folders.remove(&key).flatten();
            let path = path.unwrap_or_else(|| pin.path.clone());
            let name = facts.groups.name(&key).unwrap_or(label_of(&path));
            cards.push(card(key.clone(), name.to_owned(), Some(path), Some(pin)));
        }
        for made in &facts.groups.made {
            cards.push(card(made.key.clone(), made.name.clone(), None, None));
        }
        let start = cards.len();
        for (key, path) in folders {
            let folder = path.as_deref().map(Path::new);
            let name = agent_group::name(facts.groups, &key, folder);
            cards.push(card(key, name, path, None));
        }
        cards[start..]
            .sort_by_cached_key(|card| (card.key != "everyday", card.name.to_lowercase()));
        cards
    }

    fn card(&mut self, card: &Card<'_>, earlier: bool) -> Branch {
        let facts = self.facts;
        let computer = facts.computer;
        let rows = if earlier { &card.earlier } else { &card.recent };
        let key = group_key(&card.key, earlier);
        let folds = &self.shown.folds.groups;
        let open = self.open(&key, folds.contains(&(card.key.clone(), earlier)));
        let group = Group {
            device: None,
            key: card.key.clone(),
            name: card.name.clone(),
            path: card.path.clone(),
            pinned: card.pin.is_some(),
            earlier,
            subject: None,
            shared: None,
        };
        let mut branches = Vec::new();
        if open {
            let sections = Sections::build(rows, facts.groups);
            for row in sections.loose {
                branches.push(self.local(row, &key));
            }
            for (name, rows) in sections.headings.into_values() {
                branches.push(self.subject(&group, &key, name, &rows));
            }
        }
        let about = match card.key.as_str() {
            "everyday" => "Not in a project".to_owned(),
            "scheduled" => "Jobs that run by themselves".to_owned(),
            _ => card.path.clone().unwrap_or_else(|| "Your group".into()),
        };
        let account = card.pin.and_then(|pin| pin.account.as_deref());
        let pinned = card.pin.map(|_| "Pinned");
        let tip = [Some(about.as_str()), account, pinned];
        let folder = Folder {
            label: format!("{} on {computer}", card.name),
            tip: tip.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            symbol: match card.key.as_str() {
                "everyday" => Symbol::Home,
                "scheduled" => Symbol::Clock,
                _ => Symbol::Folder,
            },
            pinned: card.pin.is_some(),
            open: open && !rows.is_empty(),
            bare: rows.is_empty(),
            aimed: facts.aimed == Some(key.as_str()),
            starters: card.pin.filter(|_| !earlier).map(|_| Starters {
                folder: card.name.clone(),
                computer: computer.to_owned(),
                terminal: Ok(()),
                agent: Ok(()),
            }),
            name: card.name.clone(),
            key: key.clone(),
            branches,
        };
        self.plan.targets.insert(key, Target::Group(group));
        Branch::Folder(folder)
    }

    /// The sessions of a group that belong together.
    fn subject(&mut self, group: &Group, around: &str, name: &str, rows: &[&Session]) -> Branch {
        let key = subject_key(&group.key, group.earlier, name);
        let subjects = &self.facts.groups.subjects;
        let open = self.open(&key, subjects.folded(&group.key, name, group.earlier));
        let mut branches = Vec::new();
        if open {
            for row in rows {
                branches.push(self.local(row, &key));
            }
        }
        let target = Target::Group(Group {
            subject: Some(name.to_owned()),
            ..group.clone()
        });
        self.plan.targets.insert(key.clone(), target);
        self.plan.inside.insert(key.clone(), around.to_owned());
        Branch::Folder(Folder {
            name: name.to_owned(),
            label: format!("{name} in {}", group.name),
            tip: format!("{name} · {} sessions in {}", rows.len(), group.name),
            symbol: Symbol::Hash,
            pinned: false,
            open,
            bare: false,
            aimed: self.facts.aimed == Some(key.as_str()),
            starters: None,
            key,
            branches,
        })
    }

    fn earlier(&mut self, cards: &[Card<'_>], many: usize) -> Branch {
        let open = self.open("here/earlier", !self.shown.folds.earlier);
        let mut branches = Vec::new();
        if open {
            for card in cards.iter().filter(|card| !card.earlier.is_empty()) {
                branches.push(self.card(card, true));
            }
        }
        self.kept("here/earlier", None, many, open, branches)
    }

    fn archived(&mut self, rows: &[&Session]) -> Branch {
        let key = "here/archived";
        let open = self.open(key, !self.shown.folds.archived);
        let mut branches = Vec::new();
        if open {
            for row in rows {
                branches.push(self.local(row, key));
            }
        }
        self.kept(key, None, rows.len(), open, branches)
    }

    fn kept(
        &mut self,
        key: &str,
        paired: Option<&Listed<'_>>,
        many: usize,
        open: bool,
        branches: Vec<Branch>,
    ) -> Branch {
        let computer = paired.map_or(self.facts.computer, |one| &one.host.name);
        let (target, symbol, words, tip) = match key {
            "here/earlier" => (
                Target::Earlier,
                Symbol::History,
                format!("Earlier · {many}"),
                "Sessions that did nothing today and need no answer",
            ),
            _ => (
                Target::Archived(paired.map(|one| one.host.device.clone())),
                Symbol::Archive,
                format!("Archived · {many}"),
                "Sessions that someone put away",
            ),
        };
        self.plan.targets.insert(key.to_owned(), target);
        Branch::Folder(Folder {
            key: key.to_owned(),
            label: format!("{words} on {computer}"),
            name: words,
            tip: tip.to_owned(),
            symbol,
            pinned: false,
            open,
            bare: false,
            aimed: false,
            starters: None,
            branches,
        })
    }

    fn local(&mut self, row: &Session, around: &str) -> Branch {
        let facts = self.facts;
        let place = Place::Local(row.id);
        let status = SessionStatus::from_local(row);
        let mut agent = computers::local(row, facts.names, facts.tasks);
        let runs = row.agent_item();
        if !runs {
            agent.title = facts.groups.title(row);
            agent.maker = if row.sign_in { "Sign in" } else { "" }.into();
        }
        let shells = facts.rows.iter().filter(|other| other.shell_of(row));
        let more = match shells.filter(|other| !other.ended).count() {
            0 => None,
            1 => Some("1 more terminal".to_owned()),
            many => Some(format!("{many} more terminals")),
        };
        let fresh = row.new_turn.is_some() && agent.state == State::Idle;
        let queued_start = queued_start(row, facts.groups);
        let notes = [
            if queued_start {
                Some("Continue this session".to_owned())
            } else {
                fresh.then(|| "New answer".to_owned())
            },
            row.elsewhere()
                .then(|| "Open in another program".to_owned()),
            more,
        ];
        let kind = match () {
            () if facts.tasks.has_open_task(None, row.id) => Kind::Task,
            () if runs => Kind::Agent,
            () => Kind::Terminal,
        };
        self.session(
            place,
            agent,
            kind,
            status,
            fresh,
            queued_start,
            notes,
            around,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn session(
        &mut self,
        place: Place,
        agent: Agent,
        kind: Kind,
        status: SessionStatus,
        fresh: bool,
        queued_start: bool,
        notes: [Option<String>; 3],
        around: &str,
    ) -> Branch {
        let facts = self.facts;
        let key = row_key(&place);
        let chosen = facts.front.as_ref() == Some(&place);
        let heading = match agent.state {
            State::Offline => "Offline",
            _ => status.heading(),
        };
        let account = agent.account.clone().unwrap_or_default();
        // A Geni session goes by its own name.
        let lead = facts.leads.get(&place);
        let title = lead.cloned().unwrap_or(agent.title);
        let what = match lead {
            Some(_) => "Geni · Can coordinate linked sessions",
            None => kind.name(),
        };
        let known = [what, &agent.maker, &account, heading];
        let known = known.into_iter().filter(|words| !words.is_empty());
        let notes = notes.iter().flatten().map(String::as_str);
        let tip = known.chain(notes).collect::<Vec<_>>().join(" · ");
        self.plan.inside.insert(key.clone(), around.to_owned());
        self.plan
            .targets
            .insert(key.clone(), Target::Session(place.clone()));
        Branch::Session(togle_native_terminal::pages::tree::Session {
            // A sign-in runs in a terminal and is no agent yet.
            mark: agent.mark.filter(|_| !matches!(kind, Kind::Terminal)),
            symbol: kind.symbol(),
            title,
            account,
            geni: lead.is_some(),
            state: (agent.state != State::Idle).then_some(agent.state),
            fresh,
            queued_start,
            phase: phase(&key),
            tip,
            chosen,
            seek: chosen && facts.seek,
            held: matches!(place, Place::Local(id) if facts.held == Some(id)),
            key,
        })
    }

    fn there(&mut self, one: &Listed<'_>) {
        let device = one.host.device.as_str();
        let name = one.host.name.as_str();
        let part = self.shown.part();
        let gone = one.reach != Reach::Online;
        let at = computer_key(Some(device));
        let mut rows = Vec::new();
        let mut archived = Vec::new();
        for &row in &one.rows {
            let runs = is_agent_report(&row.agent, row.can_read);
            if !runs && !row.terminal {
                continue;
            }
            // Both live and cached reports carry the owning computer's flag.
            // Group membership, age and session numbers here say nothing about it.
            if row.archived {
                if !part {
                    archived.push(row);
                }
                continue;
            }
            if part {
                let place = Place::Paired {
                    device: device.to_owned(),
                    key: row.key.clone(),
                };
                let agent = reported(one, row, gone);
                let (_, group) = agent_group::shared(row);
                let status = SessionStatus::from_report(&row.state, row.waiting);
                let lead = self.facts.leads.get(&place);
                let words = [
                    name,
                    lead.map_or("", String::as_str),
                    lead.map_or("", |_| "Geni"),
                    &agent.title,
                    &row.agent,
                    &agent.maker,
                    row.profile_label.as_deref().unwrap_or_default(),
                    &row.folder,
                    group,
                    status.heading(),
                ];
                if !self.fits(agent.state) || !self.found(&words) {
                    continue;
                }
            }
            rows.push(row);
        }
        if part && rows.is_empty() {
            return;
        }
        let moves = one.targets.clone();
        self.plan.moves.insert(device.to_owned(), moves);
        let none = (false, BTreeSet::new());
        let (closed, folded) = self.shown.folds.devices.get(device).unwrap_or(&none);
        let open = self.open(&at, *closed);
        let mut branches = Vec::new();
        if open {
            let empty = rows.is_empty() && archived.is_empty();
            for section in sections(&rows, one, self.facts.pins, part) {
                branches.push(self.section(section, one, folded));
            }
            if !archived.is_empty() {
                archived.sort_by_key(|row| std::cmp::Reverse(row.updated_at));
                let key = format!("{at}/archived");
                let open = self.open(&key, !self.shown.folds.paired_archives.contains(device));
                let mut children = Vec::new();
                if open {
                    for row in &archived {
                        children.push(self.paired(one, row, &key));
                    }
                }
                branches.push(self.kept(&key, Some(one), archived.len(), open, children));
            }
            if !part {
                branches.extend(self.lines(one, empty));
            }
        }
        let symbol = match one.host.server {
            true => Symbol::Server,
            false => Symbol::Monitor,
        };
        self.computer(Some(device), symbol, name, one.reach, open);
        if let Some(computer) = self.tree.computers.last_mut() {
            computer.branches = branches;
        }
    }

    fn section(
        &mut self,
        section: Section<'_>,
        one: &Listed<'_>,
        folded: &BTreeSet<String>,
    ) -> Branch {
        let computer = one.host.name.as_str();
        let device = one.host.device.as_str();
        let key = format!("{}/{}", computer_key(Some(device)), section.key);
        let open = self.open(&key, folded.contains(&section.key));
        let shared = section.rows.first().and_then(|row| row.group.as_ref());
        let shared = shared.and_then(|group| one.targets.iter().find(|own| own.group == *group));
        let name = match shared {
            Some(own) => own.label(&one.targets),
            None => section.name.clone(),
        };
        let mut branches = Vec::new();
        if open {
            for row in &section.rows {
                branches.push(self.paired(one, row, &key));
            }
        }
        let about = match section.kind {
            SharedGroupKind::Custom => "Your group",
            SharedGroupKind::Everyday => "Not in a project",
            SharedGroupKind::Project => "Shared folder",
        };
        let path = section.pin.map(|pin| pin.path.as_str());
        let account = section.pin.and_then(|pin| pin.account.as_deref());
        let pinned = section.pin.map(|_| "Pinned");
        let tip = [Some(path.unwrap_or(about)), account, pinned];
        let starts = match one.starts {
            true => Ok(()),
            false => Err("Offline or terminal input is off".to_owned()),
        };
        let group = Group {
            device: Some(device.to_owned()),
            key: section.key,
            name: name.clone(),
            path: path.map(str::to_owned),
            pinned: section.pin.is_some(),
            earlier: false,
            subject: None,
            shared: shared.cloned(),
        };
        let folder = Folder {
            label: format!("{name} on {computer}"),
            tip: tip
                .into_iter()
                .flatten()
                .filter(|words| !words.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
            symbol: match section.kind {
                SharedGroupKind::Everyday => Symbol::Home,
                SharedGroupKind::Custom | SharedGroupKind::Project => Symbol::Folder,
            },
            pinned: section.pin.is_some(),
            open: open && !section.rows.is_empty(),
            bare: section.rows.is_empty(),
            aimed: false,
            starters: section.pin.map(|_| Starters {
                folder: name.clone(),
                computer: computer.to_owned(),
                terminal: starts.clone(),
                agent: starts,
            }),
            name,
            key: key.clone(),
            branches,
        };
        self.plan.targets.insert(key, Target::Group(group));
        Branch::Folder(folder)
    }

    fn paired(&mut self, one: &Listed<'_>, row: &SharedSession, around: &str) -> Branch {
        let device = one.host.device.as_str();
        let gone = one.reach != Reach::Online;
        let mut agent = reported(one, row, gone);
        let runs = is_agent_report(&row.agent, row.can_read);
        if !runs {
            agent.title.clone_from(&row.title);
            agent.maker.clear();
        }
        let linked = row.key.parse().is_ok_and(|session| {
            let tasks = self.facts.tasks;
            tasks.has_open_task(Some(device), session)
        });
        let kind = match () {
            () if linked => Kind::Task,
            () if runs => Kind::Agent,
            () => Kind::Terminal,
        };
        let status = SessionStatus::from_report(&row.state, row.waiting);
        let elsewhere = row.elsewhere.then(|| "Open in another program".to_owned());
        let place = agent.place.clone();
        self.session(
            place,
            agent,
            kind,
            status,
            false,
            false,
            [elsewhere, None, None],
            around,
        )
    }

    /// What a paired computer says below its sessions.
    fn lines(&mut self, one: &Listed<'_>, empty: bool) -> Vec<Branch> {
        let device = &one.host.device;
        let at = computer_key(Some(device));
        let mut lines = Vec::new();
        let mut press = |lines: &mut Vec<Branch>, key: &str, symbol, words: &str, target| {
            let key = format!("{at}/{key}");
            self.plan.targets.insert(key.clone(), target);
            lines.push(Branch::Line(Line {
                key,
                symbol: Some(symbol),
                words: words.to_owned(),
                press: true,
            }));
        };
        let ask = || Target::Ask(device.clone());
        match one.reach {
            Reach::Online if empty => {
                let key = format!("there/{device}/none");
                lines.push(line(&key, None, "No sessions shared"));
            }
            Reach::Online => {}
            Reach::Connecting => {
                let key = format!("there/{device}/state");
                lines.push(line(&key, None, one.reach.name()));
            }
            Reach::Offline => press(&mut lines, "again", Symbol::Refresh, "Try again", ask()),
            Reach::Update => {
                let words = "Update Togle there";
                press(&mut lines, "again", Symbol::Refresh, words, ask());
            }
        }
        if let Some(history) = one.history {
            let page = history.page;
            if page > 0 {
                let newer = Target::History(device.clone(), page - 1);
                let words = "Newer sessions";
                press(&mut lines, "newer", Symbol::ArrowUp, words, newer);
            }
            if history.more && page < u16::MAX {
                let older = Target::History(device.clone(), page + 1);
                let words = "Older sessions";
                press(&mut lines, "older", Symbol::History, words, older);
            }
        }
        lines
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Task,
    Agent,
    Terminal,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Task => "Linked task",
            Self::Agent => "Agent",
            Self::Terminal => "Terminal",
        }
    }

    fn symbol(self) -> Symbol {
        match self {
            Self::Task => Symbol::Tasks,
            Self::Agent => Symbol::Bot,
            Self::Terminal => Symbol::Terminal,
        }
    }
}

fn line(key: &str, symbol: Option<Symbol>, words: &str) -> Branch {
    Branch::Line(Line {
        key: key.to_owned(),
        symbol,
        words: words.to_owned(),
        press: false,
    })
}

/// Splits, scheduled runs and terminals that ended have no row of their own.
fn listed(row: &Session) -> bool {
    row.agent_item() || row.parent.is_none() && row.background_job.is_none() && !row.ended
}

/// A session of a paired computer. Nobody knows what it does after its
/// computer went away.
fn reported(one: &Listed<'_>, row: &SharedSession, gone: bool) -> Agent {
    let mut agent = Agent::reported(Reported {
        device: &one.host.device,
        key: &row.key,
        agent: &row.agent,
        title: one.names.display(&row.key, &row.title),
        account: row.profile_label.as_deref(),
        status: SessionStatus::from_report(&row.state, row.waiting),
        archived: row.archived,
        reads: row.can_read,
    });
    if gone {
        agent.state = State::Offline;
    }
    agent
}

/// A group of a paired computer. Old hosts only report the names of folders.
/// A new one tells folders with the same name apart.
struct Section<'a> {
    key: String,
    name: String,
    kind: SharedGroupKind,
    pin: Option<&'a Pin>,
    rows: Vec<&'a SharedSession>,
}

fn sections<'a>(
    rows: &[&'a SharedSession],
    one: &Listed<'_>,
    pins: &'a [Pin],
    part: bool,
) -> Vec<Section<'a>> {
    let mut groups: BTreeMap<String, Section<'a>> = BTreeMap::new();
    for &row in rows {
        let (key, name) = agent_group::shared(row);
        let plain = match row.folder.is_empty() {
            true => SharedGroupKind::Everyday,
            false => SharedGroupKind::Project,
        };
        let section = groups.entry(key.clone()).or_insert_with(|| Section {
            key,
            name: name.to_owned(),
            kind: row.group.as_ref().map_or(plain, |group| group.kind),
            pin: None,
            rows: Vec::new(),
        });
        section.rows.push(row);
    }
    let mut rest: Vec<_> = groups.into_values().collect();
    rest.sort_by_cached_key(|section| {
        let kind = match section.kind {
            SharedGroupKind::Custom => 0,
            SharedGroupKind::Everyday => 1,
            SharedGroupKind::Project => 2,
        };
        (kind, section.name.to_lowercase())
    });
    let mut result = Vec::new();
    let device = one.host.device.as_str();
    let mine = pins
        .iter()
        .filter(|pin| pin.device.as_deref() == Some(device));
    for pin in mine {
        // A paired computer names its folders without the whole path. Two
        // with the same name can't be told apart, so none of them is pinned.
        let name = label_of(&pin.path);
        let same = |section: &Section<'_>| {
            section.kind == SharedGroupKind::Project && section.name == name
        };
        let mut found = rest.iter().enumerate().filter(|(_, one)| same(one));
        let at = found.next().map(|(at, _)| at);
        let only = at.filter(|_| found.next().is_none());
        let section = match only {
            Some(at) => Section {
                pin: Some(pin),
                ..rest.remove(at)
            },
            None if part => continue,
            None => Section {
                key: format!("pin:{}", pin.path),
                name: name.to_owned(),
                kind: SharedGroupKind::Project,
                pin: Some(pin),
                rows: Vec::new(),
            },
        };
        result.push(section);
    }
    result.extend(rest);
    result
}

/// The sessions of a group, and those that the same heading keeps together.
#[derive(Default)]
struct Sections<'g, 's> {
    loose: Vec<&'s Session>,
    headings: BTreeMap<String, (&'g str, Vec<&'s Session>)>,
}

impl<'g, 's> Sections<'g, 's> {
    fn build(rows: &[&'s Session], groups: &'g AgentGroups) -> Self {
        let mut sections = Self::default();
        for &row in rows {
            if let Some(name) = groups.subject(row) {
                let heading = sections.headings.entry(name.to_lowercase());
                heading.or_insert((name, Vec::new())).1.push(row);
            }
        }
        sections.headings.retain(|_, (_, rows)| rows.len() > 1);
        for &row in rows {
            let subject = groups.subject(row).map(str::to_lowercase);
            if subject.is_none_or(|name| !sections.headings.contains_key(&name)) {
                sections.loose.push(row);
            }
        }
        sections
    }
}

#[cfg(test)]
pub(super) mod tests;
