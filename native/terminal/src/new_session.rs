//! New session on a paired computer: a terminal or an agent in a folder that
//! the computer shares. What someone chose stays until the computer says that
//! the session runs. The phone and the other computers show the same dialog
//! and send its requests in their own way.
use crate::{
    agent_setup::{megabytes, sign_in_words},
    pages::tree::{
        browse::{self, Browse, BrowseAction},
        form::{Choices, Place, Took},
        profiles::{self, Agent, Profile, Profiles, ProfilesAction, SignIn},
        start::{self, Kind, Start, StartAction, free_name},
    },
    ui::{AgentMark, Symbol},
};
use egui::{Context, OpenUrl};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use togle_session::{
    AgentProfile, CODEX_DEVICE_PAGE, DeviceAgentRequest as Ask, DeviceAgentResult as Answer,
    DeviceAgentSetup, DeviceSignIn, Provider, SharedGroupChange, TaskAccount, session_title,
};

/// How often the computer says again what it has.
const AGAIN: Duration = Duration::from_secs(12);
/// The same while it installs an agent or waits for a sign-in.
const SOON: Duration = Duration::from_secs(2);

const CHOOSE: &str = "Choose a folder…";
const AGENTS: &str = "Agents and profiles…";
const READING: &str = "Reading the profiles…";
const UNCLEAR: &str = "Could not confirm the start. Look in Sessions before you start it again.";
const NO_ANSWER: &str = "The computer did not answer. Try again.";
const NO_FOLDER: &str = "Choose a project folder.";
const SHARED_ONLY: &str =
    "Update Togle there to start in that folder. This version starts in the shared one.";

/// A folder of the computer whose content is listed.
#[derive(Default)]
struct Listing {
    path: String,
    names: Vec<String>,
    next: Option<usize>,
    /// The name of a folder to make in it.
    name: Option<String>,
    problem: Option<String>,
}

/// The agents and profiles of the computer.
#[derive(Default)]
struct Manage {
    /// Which agent the new profile is for.
    provider: Option<Provider>,
    name: String,
    sign_in: Option<DeviceSignIn>,
    problem: Option<String>,
}

/// What asks the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    Phone,
    Computer,
}

impl Asker {
    fn name(self) -> &'static str {
        match self {
            Self::Phone => "this phone",
            Self::Computer => "this computer",
        }
    }

    /// The switch on the other computer that lets it type into terminals.
    fn switch(self) -> &'static str {
        match self {
            Self::Phone => "Allow phone terminal input",
            Self::Computer => "Allow terminal input",
        }
    }
}

/// Where someone started, so the dialog doesn't ask for a folder.
#[derive(Clone, Debug, PartialEq)]
pub enum Fixed {
    /// A folder inside the shared one, and the account of its sessions.
    Folder { path: String, account: String },
    /// A project of the computer, which knows its folder. It takes agents.
    Project {
        name: String,
        member: u64,
        revision: String,
    },
}

/// What another computer can take over from the form.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carried {
    pub terminal: bool,
    /// The title that someone wrote.
    pub title: Option<String>,
    /// The chosen profile by its name.
    pub profile: Option<(Provider, String)>,
}

pub struct NewSession {
    host: String,
    fixed: Option<Fixed>,
    setup: Option<DeviceAgentSetup>,
    /// When it was asked last what it has.
    asked: Option<Instant>,
    /// It becomes a plain terminal.
    terminal: bool,
    /// The title that someone wrote. Without it the folder names the session.
    title: Option<String>,
    /// The folders directly in the shared one, then the others that someone
    /// chose. Paths begin in the shared folder, which is "".
    folders: Vec<String>,
    /// None while someone still has to choose one.
    folder: Option<String>,
    profile: Option<(Provider, String)>,
    /// The profile that someone chose on another computer, by its name.
    like: Option<(Provider, String)>,
    wanted: VecDeque<Ask>,
    flight: Option<Ask>,
    /// What the computer said against it.
    refused: Option<String>,
    /// It does not let this device start an agent any more.
    denied: bool,
    listing: Option<Listing>,
    manage: Option<Manage>,
}

/// What the dialog needs to know from the app around it.
pub struct Around<'a> {
    pub computer: &'a str,
    pub server: bool,
    pub asker: Asker,
    /// The names of the other computers that can start one.
    pub others: &'a [String],
    /// It keeps Geni sessions, so one can start there.
    pub geni: bool,
    /// Why nothing can start on the computer now.
    pub closed: Option<String>,
    /// What its sessions are called.
    pub taken: &'a [String],
}

/// What someone wants from the app around it.
#[derive(Debug, PartialEq)]
pub enum Done {
    Closed,
    /// The form of a new Geni session.
    Geni,
    /// The same on another computer, by its place in the list.
    Computer(usize),
    /// The agent profiles of the computer in Settings.
    Profiles,
}

fn key(profile: &AgentProfile) -> (Provider, String) {
    (profile.provider, profile.id.clone())
}

fn words(profile: &AgentProfile) -> String {
    format!("{} · {}", profile.provider.label(), profile.name)
}

fn inside(parent: &str, name: &str) -> String {
    match parent {
        "" => name.to_owned(),
        parent => format!("{parent}/{name}"),
    }
}

fn starts(ask: &Ask) -> bool {
    match ask {
        Ask::Start { .. } | Ask::StartShell { .. } => true,
        Ask::Organize { change, .. } => matches!(change, SharedGroupChange::Start { .. }),
        _ => false,
    }
}

fn lists(ask: &Ask) -> bool {
    matches!(ask, Ask::Folders { .. } | Ask::CreateFolder { .. })
}

fn changes(ask: &Ask) -> bool {
    matches!(
        ask,
        Ask::Install { .. }
            | Ask::AddProfile { .. }
            | Ask::SignIn { .. }
            | Ask::CancelSignIn { .. }
    )
}

impl NewSession {
    pub fn on(host: String) -> Self {
        Self {
            host,
            fixed: None,
            setup: None,
            asked: None,
            terminal: false,
            title: None,
            folders: Vec::new(),
            folder: Some(String::new()),
            profile: None,
            like: None,
            wanted: VecDeque::new(),
            flight: None,
            refused: None,
            denied: false,
            listing: None,
            manage: None,
        }
    }

    /// The dialog with what someone chose for another computer.
    pub fn with(host: String, carried: Carried) -> Self {
        Self {
            like: carried.profile,
            terminal: carried.terminal,
            title: carried.title,
            ..Self::on(host)
        }
    }

    /// The dialog with a folder chosen that can lie further down.
    pub fn inside(mut self, folder: String) -> Self {
        self.choose(folder);
        self
    }

    /// The dialog for a folder or a project that someone started from.
    pub fn at(mut self, fixed: Fixed) -> Self {
        match &fixed {
            Fixed::Folder { path, .. } => self.choose(path.clone()),
            Fixed::Project { .. } => self.terminal = false,
        }
        self.fixed = Some(fixed);
        self
    }

    /// The same on another computer. It has other folders and profiles, but
    /// one of them can have the same name.
    pub fn moved(&self, host: String) -> Self {
        Self::with(host, self.carries())
    }

    pub fn carries(&self) -> Carried {
        let chosen = self.chosen();
        let chosen = chosen.map(|one| (one.provider, one.name.clone()));
        Carried {
            terminal: self.terminal,
            title: self.title.clone(),
            profile: chosen.or_else(|| self.like.clone()),
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// The chosen folder inside the shared one, which is "".
    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    /// The project that it starts in, for a computer that knows its folder.
    pub fn project(&self) -> Option<u64> {
        match self.fixed {
            Some(Fixed::Project { member, .. }) => Some(member),
            _ => None,
        }
    }

    /// The computer reported its projects again.
    pub fn renew(&mut self, new: String) {
        if let Some(Fixed::Project { revision, .. }) = &mut self.fixed {
            *revision = new;
        }
    }

    /// Something that someone pressed has not gone to the computer yet.
    pub fn asks(&self) -> bool {
        !self.wanted.is_empty()
    }

    /// A start or a new folder is on its way. A second try could do it twice.
    pub fn changes(&self) -> bool {
        self.waits(|ask| starts(ask) || matches!(ask, Ask::CreateFolder { .. }))
    }

    /// A session starts there, and nobody can change it any more.
    pub fn starting(&self) -> bool {
        self.waits(starts)
    }

    /// The computer opens plain terminals for other devices and takes titles.
    /// An earlier version does neither, and a project takes no title.
    fn takes_titles(&self) -> bool {
        let setup = self.setup.as_ref();
        self.project().is_none() && setup.is_none_or(|setup| setup.terminals.is_some())
    }

    /// A computer that can't open a terminal starts an agent.
    fn opens_terminal(&self) -> bool {
        self.terminal && self.takes_titles()
    }

    fn name(&self, taken: &[String]) -> String {
        self.title.clone().unwrap_or_else(|| {
            let shared = self.setup.as_ref().map_or("", |setup| &setup.folder);
            let folder = self.folder.as_deref().unwrap_or_default();
            let folder = folder.rsplit('/').next().unwrap_or_default();
            free_name(if folder.is_empty() { shared } else { folder }, taken)
        })
    }

    fn offered(&self) -> Vec<&AgentProfile> {
        let setup = self.setup.as_ref();
        setup.map_or_else(Vec::new, |setup| setup.defaults().ordered())
    }

    fn chosen(&self) -> Option<&AgentProfile> {
        let chosen = self.profile.as_ref()?;
        let mut offered = self.offered().into_iter();
        offered.find(|one| key(one) == *chosen)
    }

    fn waits(&self, of: fn(&Ask) -> bool) -> bool {
        self.flight.iter().chain(&self.wanted).any(of)
    }

    /// The next request, unless one is under way.
    pub fn next(&mut self, now: Instant) -> Option<Ask> {
        if self.flight.is_some() {
            return None;
        }
        let ask = self.wanted.pop_front().or_else(|| self.due(now))?;
        if matches!(ask, Ask::Inventory | Ask::SignInStatus { .. }) {
            self.asked = Some(now);
        }
        self.flight = Some(ask.clone());
        Some(ask)
    }

    /// What it should ask again by now.
    fn due(&self, now: Instant) -> Option<Ask> {
        let sign_in = self.manage.as_ref().and_then(|one| one.sign_in.as_ref());
        let sign_in = sign_in.filter(|one| one.state.is_pending());
        let mut agents = self.setup.iter().flat_map(|setup| &setup.agents);
        let every = if sign_in.is_some() || agents.any(|agent| agent.installing) {
            SOON
        } else {
            AGAIN
        };
        let early = |at| now.saturating_duration_since(at) < every;
        if self.asked.is_some_and(early) {
            return None;
        }
        Some(match sign_in {
            Some(one) => Ask::SignInStatus {
                profile: one.profile.clone(),
            },
            None => Ask::Inventory,
        })
    }

    /// Takes the answer to the request under way. A key says which session
    /// runs now.
    pub fn answered(&mut self, answer: Answer) -> Option<String> {
        let asked = self.flight.take()?;
        match answer {
            Answer::Setup(setup) => self.take(&asked, setup),
            Answer::Started(key) => return Some(key),
            Answer::SignIn(sign_in) => {
                self.asked = Some(Instant::now());
                if let Some(manage) = &mut self.manage {
                    manage.sign_in = Some(sign_in);
                }
            }
            Answer::Folders(found) => match &mut self.listing {
                Some(list) if list.path == found.path => {
                    list.names.extend(found.names);
                    list.next = found.next;
                }
                None if found.path.is_empty() => {
                    let chosen = std::mem::replace(&mut self.folders, found.names);
                    let new = |one: &String| !self.folders.contains(one);
                    let chosen: Vec<_> = chosen.into_iter().filter(new).collect();
                    self.folders.extend(chosen);
                }
                // Someone looks at another folder by now.
                _ => {}
            },
            Answer::FolderCreated(folder) => {
                if self.listing.take().is_some() {
                    self.choose(folder);
                }
            }
            Answer::Unavailable | Answer::Arranged => self.denied = true,
            Answer::Error(problem) => {
                let gone = match &asked {
                    Ask::Folders { folder, .. } if self.listing.is_none() => {
                        let chosen = self.folder.as_ref() == Some(folder);
                        (chosen && !folder.is_empty()).then_some(folder)
                    }
                    _ => None,
                };
                match gone {
                    Some(folder) => self.lose(folder, problem),
                    None => self.refuse(&asked, problem),
                }
            }
        }
        None
    }

    fn take(&mut self, asked: &Ask, setup: DeviceAgentSetup) {
        let first = self.setup.is_none();
        let browses = setup.browse_folders;
        self.setup = Some(setup);
        self.denied = false;
        if first && self.project().is_none() {
            self.read_folders(browses);
        }
        if self.profile.is_none() {
            self.profile = self.usual().map(key);
        }
        if let Some(manage) = &mut self.manage {
            manage.problem = None;
            if matches!(asked, Ask::AddProfile { .. }) {
                manage.name.clear();
            }
        }
    }

    /// Asks for the folders, and whether the one that someone started from is
    /// still there.
    fn read_folders(&mut self, browses: bool) {
        let from = match &self.fixed {
            Some(Fixed::Folder { path, .. }) => path.clone(),
            _ => String::new(),
        };
        let ask = |folder| Ask::Folders { folder, offset: 0 };
        if browses {
            self.wanted.push_back(ask(String::new()));
        }
        if from.is_empty() {
            return;
        }
        if browses {
            self.wanted.push_back(ask(from));
        } else {
            // It would start in the shared folder without a word.
            self.lose(&from, SHARED_ONLY.to_owned());
            self.folder = Some(String::new());
        }
    }

    /// The folder that someone started from is not there. Nobody picks another
    /// one in its place unseen. The lists of a computer call the shared folder
    /// itself by its name.
    fn lose(&mut self, folder: &str, problem: String) {
        self.folders.retain(|one| one != folder);
        let shared = self.setup.as_ref().map(|setup| setup.folder.as_str()) == Some(folder);
        if let (true, Some(Fixed::Folder { path, .. })) = (shared, &mut self.fixed) {
            path.clear();
            self.folder = Some(String::new());
            return;
        }
        self.fixed = None;
        self.folder = None;
        self.refused = Some(problem);
    }

    /// The profile that it starts with: the one that someone chose before,
    /// the one for the account of the folder, or the first.
    fn usual(&self) -> Option<&AgentProfile> {
        let offered = self.offered();
        let like = self.like.as_ref().and_then(|(provider, name)| {
            let mut all = offered.iter().copied();
            all.find(|one| one.provider == *provider && one.name == *name)
        });
        let account = match &self.fixed {
            Some(Fixed::Folder { account, .. }) if !account.is_empty() => Some(account),
            _ => None,
        };
        let account = account.and_then(|name| {
            let defaults = self.setup.as_ref()?.defaults();
            let own = TaskAccount::of(name).and_then(|account| defaults.of(account));
            own.or_else(|| {
                let mut all = offered.iter().copied();
                all.find(|one| one.name == *name)
            })
        });
        like.or(account).or(offered.first().copied())
    }

    /// The request did not go through. `problem` says why, when anyone knows.
    pub fn failed(&mut self, problem: Option<String>) {
        let Some(asked) = self.flight.take() else {
            return;
        };
        let problem = match problem {
            // The agent can run there although the answer got lost.
            Some(problem) if starts(&asked) => format!("{problem} {UNCLEAR}"),
            Some(problem) => problem,
            None if starts(&asked) => UNCLEAR.to_owned(),
            None => NO_ANSWER.to_owned(),
        };
        self.refuse(&asked, problem);
    }

    fn refuse(&mut self, asked: &Ask, problem: String) {
        let place = if starts(asked) {
            &mut self.refused
        } else if let (true, Some(list)) = (lists(asked), &mut self.listing) {
            &mut list.problem
        } else if let (true, Some(manage)) = (changes(asked), &mut self.manage) {
            manage.sign_in = None;
            &mut manage.problem
        } else if self.setup.is_none() {
            &mut self.refused
        } else {
            // It asks again soon, and nobody waits for this answer.
            return;
        };
        *place = Some(problem);
    }

    fn choose(&mut self, folder: String) {
        if !folder.is_empty() && !self.folders.contains(&folder) {
            self.folders.push(folder.clone());
        }
        self.folder = Some(folder);
        self.refused = None;
    }

    fn look(&mut self, path: String, offset: usize) {
        let list = self.listing.get_or_insert_default();
        if offset == 0 {
            *list = Listing {
                path: path.clone(),
                ..Listing::default()
            };
        }
        list.problem = None;
        self.wanted.retain(|ask| !lists(ask));
        self.wanted.push_back(Ask::Folders {
            folder: path,
            offset,
        });
    }

    fn place(&self, around: &Around<'_>) -> Option<Place> {
        let shared = self.setup.as_ref().map_or("", |setup| &setup.folder);
        let (folder, account, path) = match self.fixed.as_ref()? {
            Fixed::Folder { path, account } => {
                let name = path.rsplit('/').next().unwrap_or_default();
                let name = if name.is_empty() { shared } else { name };
                let path = inside(shared, path);
                (name, account.as_str(), path.trim_matches('/').to_owned())
            }
            Fixed::Project { name, .. } => (name.as_str(), "", name.clone()),
        };
        Some(Place {
            symbol: match around.server {
                true => Symbol::Server,
                false => Symbol::Monitor,
            },
            computer: around.computer.to_owned(),
            account: account.to_owned(),
            folder: folder.to_owned(),
            path,
        })
    }

    fn page(&self, around: &Around<'_>) -> Start {
        let computer = around.computer;
        let phone = around.asker == Asker::Phone;
        let others = around.others.iter().map(|name| format!("On {name}…"));
        let offered = self.offered();
        let at = self.profile.as_ref();
        let at = at.and_then(|chosen| offered.iter().position(|one| key(one) == *chosen));
        let mark = at.map(|at| AgentMark::from(offered[at].provider));
        let (mut folders, agents) = match &self.setup {
            None => (
                Choices::new([computer], Some(0)),
                Choices::new([READING], Some(0)),
            ),
            Some(setup) => {
                let names = std::iter::once(&setup.folder).chain(&self.folders);
                let names = names.map(|name| format!("{computer} · {name}"));
                let paths = std::iter::once("").chain(self.folders.iter().map(String::as_str));
                let mut folders = Choices::new(names, None);
                let mut paths = paths.map(Some);
                folders.at = paths.position(|path| path == self.folder());
                if setup.browse_folders {
                    folders.more.push(CHOOSE.to_owned());
                }
                let mut agents = Choices::new(offered.iter().map(|one| words(one)), at);
                // A computer has them in its settings.
                agents.more = Vec::from_iter(phone.then(|| AGENTS.to_owned()));
                (folders, agents)
            }
        };
        folders.more.extend(others);
        let none = self.setup.is_some() && offered.is_empty();
        let asker = around.asker.name();
        let denied = self
            .denied
            .then(|| format!("{computer} does not let {asker} start an agent now."));
        let titles = self.takes_titles();
        let terminal = self.opens_terminal();
        let allowed = self.setup.as_ref().and_then(|setup| setup.terminals);
        let off = (terminal && allowed == Some(false)).then(|| {
            let switch = around.asker.switch();
            format!("Terminal input is off for {asker}. On {computer}, turn on {switch} under Settings → Devices & access.")
        });
        let closed = around.closed.clone().or(denied).or(off);
        let mut kinds = vec![Kind::Agent];
        if titles {
            kinds.insert(0, Kind::Terminal);
        }
        if around.geni && self.project().is_none() {
            kinds.push(Kind::Geni);
        }
        let name = titles.then(|| self.name(around.taken));
        let named = name.as_deref().map_or(Ok(true), |name| {
            session_title(name).map(|title| title.is_some())
        });
        let note = if none && !terminal {
            // On a computer the button below says as much.
            phone.then(|| format!("Add an agent profile on {computer} to continue."))
        } else if titles || self.project().is_some() {
            None
        } else {
            Some(format!(
                "Update Togle on {computer} to open a terminal or to choose the title here."
            ))
        };
        let waits = self.waits(starts);
        let chosen = if terminal {
            self.setup.is_some()
        } else {
            at.is_some()
        };
        let unknown = self.folder.is_none().then(|| NO_FOLDER.to_owned());
        Start {
            place: self.place(around),
            kind: match terminal {
                true => Kind::Terminal,
                false => Kind::Agent,
            },
            kinds,
            folders,
            name,
            agents,
            mark,
            program: String::new(),
            arguments: String::new(),
            note,
            ready: chosen && unknown.is_none() && closed.is_none() && named == Ok(true),
            warning: closed
                .or(named.err())
                .or_else(|| self.refused.clone())
                .or(unknown),
            waits,
        }
    }

    /// Someone pressed something in the dialog.
    fn pressed(&mut self, action: StartAction, around: &Around<'_>) -> Option<Done> {
        // A start under way can't be changed any more.
        if self.waits(starts) && action != StartAction::Close {
            return None;
        }
        match action {
            StartAction::Kind(Kind::Geni) => return Some(Done::Geni),
            StartAction::Kind(kind) => {
                self.terminal = kind == Kind::Terminal;
                self.refused = None;
            }
            StartAction::ChooseProgram => {}
            StartAction::Folder(Took::One(0)) => self.choose(String::new()),
            StartAction::Folder(Took::One(index)) => {
                let folder = self.folders.get(index - 1).cloned()?;
                self.choose(folder);
            }
            StartAction::Folder(Took::More(index)) => {
                let browses = self.setup.as_ref().is_some_and(|one| one.browse_folders);
                match index.checked_sub(usize::from(browses)) {
                    None => self.look(self.folder.clone().unwrap_or_default(), 0),
                    Some(index) => {
                        around.others.get(index)?;
                        return Some(Done::Computer(index));
                    }
                }
            }
            StartAction::Agent(Took::One(index)) => {
                self.profile = self.offered().get(index).map(|one| key(one));
                self.refused = None;
            }
            StartAction::Agent(Took::More(_)) | StartAction::AddAgent => match around.asker {
                Asker::Phone => self.manage = Some(Manage::default()),
                Asker::Computer => return Some(Done::Profiles),
            },
            StartAction::Start => {
                let folder = self.folder.clone()?;
                let title = match self.takes_titles() {
                    true => self.name(around.taken).trim().to_owned(),
                    false => String::new(),
                };
                let ask = if self.opens_terminal() {
                    Ask::StartShell { folder, title }
                } else {
                    let (provider, profile) = self.chosen().map(key)?;
                    match &self.fixed {
                        Some(Fixed::Project {
                            member, revision, ..
                        }) => Ask::Organize {
                            revision: revision.clone(),
                            change: SharedGroupChange::Start {
                                member: *member,
                                provider,
                                profile,
                            },
                        },
                        _ => Ask::Start {
                            provider,
                            profile,
                            folder,
                            title,
                        },
                    }
                };
                self.refused = None;
                self.wanted.push_front(ask);
            }
            StartAction::Close => return Some(Done::Closed),
        }
        None
    }

    /// Shows the dialog and returns what someone wants outside of it.
    pub fn show(&mut self, ctx: &Context, around: &Around<'_>) -> Option<Done> {
        if self.listing.is_some() {
            self.show_folders(ctx, around.computer);
            return None;
        }
        if self.manage.is_some() {
            self.show_profiles(ctx, around.computer);
            return None;
        }
        let mut page = self.page(around);
        let before = page.name.clone();
        let actions = start::show(ctx, &mut page);
        if page.name != before {
            self.write(page.name);
        }
        let mut done = None;
        for action in actions {
            ctx.request_repaint();
            done = self.pressed(action, around).or(done);
        }
        done
    }

    /// Someone changed the title. One that is on its way stays as it is.
    fn write(&mut self, title: Option<String>) {
        if !self.waits(starts) {
            self.title = title;
            self.refused = None;
        }
    }

    fn show_folders(&mut self, ctx: &Context, computer: &str) {
        let waits = self.waits(lists);
        let shared = self.setup.as_ref().map_or("", |setup| &setup.folder);
        let Some(list) = &mut self.listing else {
            return;
        };
        let mut page = Browse {
            computer: computer.to_owned(),
            path: inside(shared, &list.path).trim_end_matches('/').to_owned(),
            names: list.names.clone(),
            up: !list.path.is_empty(),
            more: list.next.is_some(),
            name: list.name.clone(),
            waits,
            problem: list.problem.clone(),
        };
        let actions = browse::show(ctx, &mut page);
        list.name = page.name;
        for action in actions {
            ctx.request_repaint();
            if action == BrowseAction::New {
                ctx.memory_mut(|memory| memory.request_focus(browse::name()));
            }
            self.browsed(action);
        }
    }

    fn browsed(&mut self, action: BrowseAction) {
        let Some(list) = &mut self.listing else {
            return;
        };
        match action {
            BrowseAction::Up => {
                let parent = list.path.rsplit_once('/').map_or("", |(parent, _)| parent);
                let parent = parent.to_owned();
                self.look(parent, 0);
            }
            BrowseAction::Open(index) => {
                if let Some(name) = list.names.get(index) {
                    let path = inside(&list.path, name);
                    self.look(path, 0);
                }
            }
            BrowseAction::More => {
                if let Some(next) = list.next {
                    let path = list.path.clone();
                    self.look(path, next);
                }
            }
            BrowseAction::New => list.name = Some(String::new()),
            BrowseAction::Make => {
                list.problem = None;
                let name = list.name.as_deref().unwrap_or_default().trim();
                self.wanted.push_back(Ask::CreateFolder {
                    parent: list.path.clone(),
                    name: name.to_owned(),
                });
            }
            BrowseAction::Take => {
                let path = std::mem::take(&mut list.path);
                self.leave_folders();
                self.choose(path);
            }
            BrowseAction::Close => self.leave_folders(),
        }
    }

    fn leave_folders(&mut self) {
        self.listing = None;
        self.wanted.retain(|ask| !lists(ask));
    }

    fn profiles_page(&mut self, computer: &str) -> Option<Profiles> {
        let waits = self.setup.is_none() || self.waits(changes);
        let known: &[AgentProfile] = self.setup.as_ref().map_or(&[], |setup| &setup.profiles);
        let agents = self.setup.iter().flat_map(|setup| &setup.agents);
        let agents: Vec<_> = agents.collect();
        let manage = self.manage.as_mut()?;
        let pending = manage.sign_in.as_ref();
        let pending = pending.is_some_and(|one| one.state.is_pending());
        let profiles = |provider: Provider| {
            let own = known.iter().filter(move |one| one.provider == provider);
            own.map(move |one| Profile {
                name: one.name.clone(),
                signs_in: provider == Provider::Codex && !pending,
            })
        };
        let installed = agents.iter().filter(|agent| agent.installed);
        let installed: Vec<_> = installed.map(|agent| agent.provider).collect();
        let chosen = manage.provider.or(installed.first().copied());
        manage.provider = chosen;
        let at = installed.iter().position(|one| Some(*one) == chosen);
        let sign_in = manage.sign_in.as_ref().map(|one| {
            let mut own = known.iter();
            let own = own.find(|own| own.provider == Provider::Codex && own.id == one.profile);
            SignIn {
                profile: own.map_or_else(|| Provider::Codex.label().to_owned(), words),
                words: sign_in_words(one.state).to_owned(),
                code: one.code.as_ref().map(|code| code.0.clone()),
                waits: pending,
            }
        });
        let rows = agents.iter().map(|agent| Agent {
            mark: AgentMark::from(agent.provider),
            name: agent.provider.label().to_owned(),
            state: match () {
                () if agent.installed => "Installed".to_owned(),
                () if agent.installing => {
                    let size = megabytes(agent.install_progress);
                    format!("Installing… {size}").trim_end().to_owned()
                }
                () if agent.can_install => "Not installed".to_owned(),
                () => format!("Install it on {computer} first."),
            },
            installs: !agent.installed && !agent.installing && agent.can_install,
            problem: agent.install_error.clone(),
            profiles: match agent.installed {
                true => profiles(agent.provider).collect(),
                false => Vec::new(),
            },
        });
        Some(Profiles {
            computer: computer.to_owned(),
            agents: rows.collect(),
            sign_in,
            kinds: Choices::new(installed.iter().map(|one| one.label()), at),
            name: manage.name.clone(),
            problem: manage.problem.clone(),
            waits,
        })
    }

    fn show_profiles(&mut self, ctx: &Context, computer: &str) {
        let Some(mut page) = self.profiles_page(computer) else {
            return;
        };
        let actions = profiles::show(ctx, &mut page);
        if let Some(manage) = &mut self.manage {
            manage.name = page.name;
        }
        for action in actions {
            ctx.request_repaint();
            match action {
                ProfilesAction::Copy => {
                    let manage = self.manage.as_ref();
                    let code = manage.and_then(|one| one.sign_in.as_ref()?.code.as_ref());
                    if let Some(code) = code {
                        ctx.copy_text(code.0.clone());
                    }
                }
                ProfilesAction::Visit => ctx.open_url(OpenUrl::new_tab(CODEX_DEVICE_PAGE)),
                action => self.managed(action),
            }
        }
    }

    fn managed(&mut self, action: ProfilesAction) {
        let (Some(manage), Some(setup)) = (&mut self.manage, &self.setup) else {
            self.manage = None;
            return;
        };
        let ask = match action {
            ProfilesAction::Install(index) => {
                let agent = setup.agents.get(index);
                agent.map(|agent| Ask::Install {
                    provider: agent.provider,
                })
            }
            ProfilesAction::SignIn(index, at) => {
                let provider = setup.agents.get(index).map(|agent| agent.provider);
                let own = setup.profiles.iter();
                let mut own = own.filter(|one| Some(one.provider) == provider);
                own.nth(at).map(|one| Ask::SignIn {
                    profile: one.id.clone(),
                })
            }
            ProfilesAction::CallOff => manage.sign_in.as_ref().map(|one| Ask::CancelSignIn {
                profile: one.profile.clone(),
            }),
            ProfilesAction::Kind(index) => {
                let installed = setup.agents.iter().filter(|agent| agent.installed);
                let chosen = installed.map(|agent| agent.provider).nth(index);
                manage.provider = chosen.or(manage.provider);
                None
            }
            ProfilesAction::Add => manage.provider.map(|provider| Ask::AddProfile {
                provider,
                name: manage.name.trim().to_owned(),
            }),
            ProfilesAction::Copy | ProfilesAction::Visit => None,
            ProfilesAction::Close => {
                self.manage = None;
                return;
            }
        };
        if let Some(ask) = ask {
            manage.problem = None;
            self.wanted.push_back(ask);
        }
    }
}

#[cfg(test)]
mod tests;
