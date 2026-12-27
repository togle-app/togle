//! The dialogs that the tree and its menus open: the folders of a computer,
//! and the task of a session. A note says what one of them just did.
use super::super::{
    Launcher,
    agents::{
        Spot,
        pins::{Pin, same},
        plan::label_of,
    },
    computers::{self, Place},
    refresh::Course,
};
use crate::{
    file_dialog::{Choosing, FileDialog},
    tasks::TaskTarget,
};
use eframe::egui::Context;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Instant,
};
use togle_native_host::Client;
use togle_native_terminal::{
    lend,
    pages::goals::choose::Agent,
    pages::tree::{
        Starters,
        folders::{self, Folders, FoldersAction, Pinned},
        form::{self, Choices, Took},
        link::{self, LinkAction, LinkTask, TaskLink, Tie, UnlinkAction},
        start::Kind,
        task::{Master, Review, Trouble},
    },
    ui::{AgentMark, SessionStatus, Symbol},
    view,
};
use togle_session::{Action, AgentProfile, AgentStart, Reply, Session, Task, TaskAccount};

/// The first line of the list of profiles of a pinned folder.
const ANY: &str = "Any profile";
const UNPINNED: &str = "Folder unpinned. Open sessions keep running.";
const OFF: &str = "Offline or terminal input is off";

/// The dialogs that are open.
#[derive(Default)]
pub(in crate::launcher) struct Dialogs {
    folders: Option<Folder>,
    link: Option<Link>,
    unlink: Option<Unlink>,
    /// The link that the host makes or takes away now. It goes on when its
    /// dialog closes.
    work: Option<Work>,
    note: Option<Note>,
    /// What the panel of Ask Geni shows in place of the conversation.
    pub(super) library: Option<super::library::Shelf>,
}

struct Folder {
    /// None is this computer.
    device: Option<String>,
    /// The folder that someone came from.
    at: Option<String>,
    path: String,
    /// The profile for the path. None is `ANY`.
    account: Option<String>,
    /// The dialog that looks for the path.
    choosing: Choosing,
}

struct Link {
    id: u64,
    /// The agent as it was when the dialog opened.
    seen: (u32, Option<String>),
    /// The open tasks that no session works on.
    tasks: Vec<Task>,
    /// They are on their way.
    reads: Option<Course<Result<Vec<Task>, String>>>,
    /// After "Create a new task".
    task: usize,
    name: String,
    details: String,
    /// None is the first one of the setup.
    agent: Option<Agent>,
    problem: Option<String>,
}

impl Link {
    /// Where the chosen agent stands in the list now.
    fn place(&self, profiles: &[AgentProfile]) -> Option<usize> {
        match &self.agent {
            Some(agent) => agent.place(profiles),
            None => (!profiles.is_empty()).then_some(0),
        }
    }
}

struct Unlink {
    place: Place,
    problem: Option<String>,
}

/// What the host does for a session, and what follows.
enum Work {
    Link {
        id: u64,
        geni: bool,
        name: String,
        course: Course<Result<Linked, String>>,
        /// The dialog that someone closed meanwhile. It shows again when the
        /// host refuses the link.
        kept: Option<Box<Link>>,
    },
    Unlink {
        id: u64,
        course: Course<Result<(), String>>,
    },
}

struct Note {
    words: String,
    task: Option<TaskTarget>,
    until: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    Open,
    Dismiss,
}

impl Dialogs {
    /// The host works on a link.
    pub(in crate::launcher) fn waits(&self) -> bool {
        self.work.is_some()
    }

    pub(super) fn has_note(&self) -> bool {
        self.note.is_some()
    }

    /// Someone closed the dialog of a link. Its words stay until the host has
    /// answered.
    fn keep_link(&mut self, link: Link) {
        if let Some(Work::Link { id, kept, .. }) = &mut self.work
            && *id == link.id
        {
            *kept = Some(Box::new(link));
        }
    }

    /// The dialog of this session whose link is still on its way.
    fn kept_link(&mut self, session: u64) -> Option<Link> {
        match &mut self.work {
            Some(Work::Link { id, kept, .. }) if *id == session => kept.take().map(|link| *link),
            _ => None,
        }
    }

    /// The host refused the link of this session.
    fn refuse_link(&mut self, id: u64, kept: Option<Box<Link>>, problem: String) {
        if self.link.is_none() {
            self.link = kept.map(|link| *link);
        }
        match self.link.as_mut().filter(|link| link.id == id) {
            Some(link) => link.problem = Some(problem),
            None => self.say(problem, None),
        }
    }

    /// Says what just happened, with the task to open.
    pub(super) fn say(&mut self, words: impl Into<String>, task: Option<TaskTarget>) {
        self.note = Some(Note {
            words: words.into(),
            until: Instant::now() + view::note_stays(task.is_some()),
            task,
        });
    }
}

impl Launcher {
    /// The folders of a computer, with the one of `spot` in front.
    pub(in crate::launcher) fn open_folders(&mut self, ctx: &Context, spot: Spot) {
        self.agents.dialogs.folders = Some(Folder {
            device: spot.device,
            at: spot.path,
            path: String::new(),
            account: None,
            choosing: Choosing::default(),
        });
        ctx.request_repaint();
    }

    /// Links a task to the session, or says why that can't be done.
    pub(in crate::launcher) fn link_task(&mut self, ctx: &Context, place: Place) {
        let Place::Local(id) = place else {
            // A paired computer keeps the links of its own tasks.
            self.manage_task_link(ctx, place);
            return;
        };
        if let Some(link) = self.agents.dialogs.kept_link(id) {
            self.agents.dialogs.link = Some(link);
            ctx.request_repaint();
            return;
        }
        let Some(row) = self.sessions.iter().find(|row| row.id == id) else {
            return;
        };
        let lead = self.leads().into_iter().find(|one| one.place == place);
        let name = match &lead {
            Some(one) => one.name.clone(),
            None => computers::local(row, &self.agents.names, &self.tasks).title,
        };
        let seen = (row.pid, row.cli.as_ref().map(|cli| cli.id.clone()));
        let reads = Course::read(&mut self.client, |host| host.all_tasks());
        // The agents show in the order of the setup.
        let account = lead.as_ref().and_then(|one| one.account.as_deref());
        let account = account.and_then(TaskAccount::of);
        let defaults = self.setup.defaults();
        let start = account.and_then(|account| defaults.of(account));
        let start = start.or_else(|| defaults.ordered().first().copied());
        let agent = start.map(Agent::from);
        self.agents.dialogs.link = Some(Link {
            id,
            seen,
            tasks: Vec::new(),
            reads: Some(reads),
            task: 0,
            name,
            details: lead.map(|one| one.purpose).unwrap_or_default(),
            agent,
            problem: None,
        });
        ctx.request_repaint();
    }

    /// The task of a session, to unlink it or to open it.
    pub(in crate::launcher) fn manage_task_link(&mut self, ctx: &Context, place: Place) {
        self.agents.dialogs.unlink = Some(Unlink {
            place,
            problem: None,
        });
        ctx.request_repaint();
    }

    pub(super) fn show_dialogs(&mut self, ctx: &Context) {
        self.show_folders(ctx);
        self.show_link(ctx);
        self.show_unlink(ctx);
        self.settle_link(ctx);
        self.show_note(ctx);
    }

    /// The profiles of this computer by their names, each one once.
    fn profile_names(&self) -> Vec<String> {
        let mut known = HashSet::new();
        let names = self.setup.profiles.iter().map(|one| one.name.clone());
        names.filter(|name| known.insert(name.clone())).collect()
    }

    /// The folders that the sessions of a computer use, the latest first.
    fn recent_folders(&mut self, device: Option<&str>) -> Vec<String> {
        let mut found: Vec<(u64, String)> = match device {
            None => self
                .sessions
                .iter()
                .filter(|row| row.agent_item() || row.parent.is_none() && !row.ended)
                .filter(|row| !row.folder.as_os_str().is_empty())
                .map(|row| (row.updated_at, row.folder.display().to_string()))
                .collect(),
            Some(device) => {
                let listed = self.paired.listed(true);
                let one = listed.iter().find(|one| one.host.device == device);
                let rows = one.into_iter().flat_map(|one| &one.rows);
                rows.filter(|row| !row.folder.is_empty())
                    .map(|row| (row.updated_at, row.folder.clone()))
                    .collect()
            }
        };
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let mut paths: Vec<String> = Vec::new();
        for (_, path) in found {
            let pinned = self.agents.pins.find(device, &path).is_some();
            if !pinned && !paths.iter().any(|one| same(device, one, &path)) {
                paths.push(path);
            }
        }
        paths
    }

    fn folders_page(&mut self, state: &Folder) -> Folders {
        let device = state.device.as_deref();
        let (computer, online, starts) = match device {
            None => (self.here(), true, true),
            Some(id) => {
                let listed = self.paired.listed(true);
                let one = listed.iter().find(|one| one.host.device == id);
                one.map_or_else(
                    || (id.to_owned(), false, false),
                    |one| {
                        let online = one.reach == crate::devices::Reach::Online;
                        (one.host.name.clone(), online, one.starts)
                    },
                )
            }
        };
        let names = match device {
            None => self.profile_names(),
            Some(_) => Vec::new(),
        };
        let options = |chosen: Option<&String>| match names.is_empty() {
            true => Choices::default(),
            false => {
                let all = std::iter::once(ANY.to_owned()).chain(names.clone());
                let at = chosen.and_then(|one| names.iter().position(|name| name == one));
                Choices::new(all, Some(at.map_or(0, |at| at + 1)))
            }
        };
        let may_start = match starts {
            true => Ok(()),
            false => Err(OFF.to_owned()),
        };
        let pinned = self.agents.pins.on(device).map(|pin| {
            let name = label_of(&pin.path).to_owned();
            Pinned {
                accounts: options(pin.account.as_ref()),
                chosen: state
                    .at
                    .as_ref()
                    .is_some_and(|path| same(device, path, &pin.path)),
                starters: Starters {
                    folder: name.clone(),
                    computer: computer.clone(),
                    terminal: may_start.clone(),
                    agent: may_start.clone(),
                },
                name,
                path: pin.path.clone(),
            }
        });
        let pinned: Vec<_> = pinned.collect();
        let recent = self.recent_folders(device);
        let written = state.path.trim();
        let kept = !written.is_empty() && self.agents.pins.find(device, written).is_some();
        let missing = device.is_none() && !written.is_empty() && !Path::new(written).is_dir();
        let help = match () {
            () if kept => "Already pinned on this computer.",
            () if missing => "There is no folder at that path.",
            () if device.is_some() => "Write the path inside the folder that it shares.",
            () => "",
        };
        let near = recent.first().or(pinned.first().map(|one| &one.path));
        let beside = near.and_then(|path| Path::new(path).parent());
        let hint = match (device, beside) {
            (None, Some(parent)) => parent.join("my-project").display().to_string(),
            _ => "my-project".to_owned(),
        };
        Folders {
            computer,
            pinned,
            recent,
            path: state.path.clone(),
            hint,
            accounts: options(state.account.as_ref()),
            help: help.to_owned(),
            warning: (!online || !starts).then(|| {
                "Reconnect this device or allow terminal control to launch a session.".to_owned()
            }),
            browse: device.is_none(),
            open: online,
            ready: !written.is_empty() && !kept && !missing && online,
        }
    }

    fn show_folders(&mut self, ctx: &Context) {
        lend::open(
            self,
            |window| &mut window.agents.dialogs.folders,
            |window, folder| window.draw_folders(ctx, folder),
        );
    }

    /// Returns whether the dialog stays.
    fn draw_folders(&mut self, ctx: &Context, state: &mut Folder) -> bool {
        let device = state.device.clone();
        let names = self.profile_names();
        // Nobody pins a folder for a profile that is gone.
        state.account.take_if(|one| !names.contains(one));
        if let Some(((), folder)) = state.choosing.take_path() {
            state.path = folder.display().to_string();
        }
        let mut page = self.folders_page(state);
        let actions = folders::show(ctx, &mut page);
        state.path = std::mem::take(&mut page.path);
        let device = device.as_deref();
        let account = |at: usize| at.checked_sub(1).and_then(|at| names.get(at).cloned());
        let pin = |path: &str, account: Option<String>| Pin {
            device: device.map(str::to_owned),
            path: path.to_owned(),
            account,
        };
        for action in actions {
            match action {
                FoldersAction::Unpin(index) => {
                    if let Some(one) = page.pinned.get(index) {
                        self.agents.pins.unpin(device, &one.path);
                        self.agents.dialogs.say(UNPINNED, None);
                    }
                }
                FoldersAction::Account(index, at) => {
                    if let Some(one) = page.pinned.get(index) {
                        self.agents.pins.pin(pin(&one.path, account(at)));
                    }
                }
                FoldersAction::Terminal(index) | FoldersAction::Agent(index) => {
                    let terminal = matches!(action, FoldersAction::Terminal(_));
                    let Some(one) = page.pinned.get(index) else {
                        continue;
                    };
                    let chosen = self.agents.pins.find(device, &one.path);
                    let spot = Spot {
                        device: device.map(str::to_owned),
                        path: Some(one.path.clone()),
                        account: chosen.and_then(|pin| pin.account.clone()),
                        group: None,
                    };
                    let kind = if terminal {
                        Kind::Terminal
                    } else {
                        Kind::Agent
                    };
                    self.new_session(ctx, spot, kind);
                    return false;
                }
                FoldersAction::Recent(index) => {
                    if let Some(path) = page.recent.get(index) {
                        self.agents.pins.pin(pin(path, state.account.clone()));
                    }
                }
                FoldersAction::With(at) => state.account = account(at),
                FoldersAction::Pin => {
                    if page.ready {
                        let path = state.path.trim().to_owned();
                        self.agents.pins.pin(pin(&path, state.account.clone()));
                        state.path.clear();
                    }
                }
                FoldersAction::Browse => state.choosing.open(ctx, FileDialog::folder(), ()),
                FoldersAction::Close => return false,
            }
            ctx.request_repaint();
        }
        true
    }

    /// The agent that runs in the session, which takes the task.
    fn master(&self, row: &Session, geni: bool) -> Option<Master> {
        if row.ended || !row.agent_item() {
            return None;
        }
        row.cli.as_ref().map(|cli| Master::of(cli, geni))
    }

    fn show_link(&mut self, ctx: &Context) {
        let mut keeps = false;
        let closed = lend::open(
            self,
            |window| &mut window.agents.dialogs.link,
            |window, link| window.draw_link(ctx, link, &mut keeps),
        );
        if let Some(link) = closed.filter(|_| keeps) {
            self.agents.dialogs.keep_link(link);
        }
    }

    /// Returns whether the dialog stays. `keeps` tells whether its words stay
    /// when it doesn't.
    fn draw_link(&mut self, ctx: &Context, state: &mut Link, keeps: &mut bool) -> bool {
        state.take_tasks(&self.client);
        let place = Place::Local(state.id);
        let geni = self.leads().iter().any(|one| one.place == place);
        let row = self.sessions.iter().find(|row| row.id == state.id);
        let now = row.map(|row| (row.pid, row.cli.as_ref().map(|cli| cli.id.clone())));
        let master = row.and_then(|row| self.master(row, geni));
        let folder = row.map(|row| row.folder.clone()).unwrap_or_default();
        let account = row
            .and_then(|row| computers::local(row, &self.agents.names, &self.tasks).account)
            .unwrap_or_default();
        let profiles = self.setup.profiles.iter();
        let labels: Vec<_> = profiles
            .map(|one| format!("{} · {}", one.provider.label(), one.name))
            .collect();
        let place = state.place(&self.setup.profiles);
        let picked = place.and_then(|at| self.setup.profiles.get(at)).cloned();
        let linked = self.tasks.has_open_task(None, state.id);
        let can_start = master.is_some() || self.client.supports_agent_start();
        let existing = state.task.checked_sub(1).and_then(|at| state.tasks.get(at));
        let existing = existing.cloned();
        let waits = self.agents.dialogs.waits();
        let trouble = match () {
            // The host changes these things right now.
            () if waits => None,
            () if now.is_none() || linked => Some(
                "This group is already linked or unavailable. Reopen the session to check it."
                    .to_owned(),
            ),
            () if now.as_ref() != Some(&state.seen) => Some(
                "The session changed while you were reviewing it. Reopen the link to confirm its current settings."
                    .to_owned(),
            ),
            () if !can_start => Some("Update Togle on this computer to start an agent from here.".to_owned()),
            () => state.problem.clone(),
        };
        let gone = state.task > 0 && existing.is_none();
        let trouble = match gone {
            true => Some("This task is no longer available.".to_owned()),
            false => trouble,
        };
        let tasks = match state.tasks.is_empty() {
            true => Choices::default(),
            false => {
                let names = state.tasks.iter().map(|one| one.title.clone());
                let all = std::iter::once("Create a new task".to_owned()).chain(names);
                Choices::new(all, Some(state.task))
            }
        };
        let has_agent = master.is_some() || picked.is_some();
        let named = existing.is_some() || !state.name.trim().is_empty();
        let mut name = state.name.clone();
        let mut details = state.details.clone();
        let mut page = LinkTask {
            place: form::Place {
                symbol: Symbol::Monitor,
                computer: self.here(),
                account,
                folder: label_of(&folder.to_string_lossy()).to_owned(),
                path: folder.display().to_string(),
            },
            tasks,
            instructions: existing.as_ref().map(Task::agent_prompt),
            name: &mut name,
            details: &mut details,
            agents: Choices::new(labels, place),
            mark: picked.as_ref().map(|one| AgentMark::from(one.provider)),
            note: master.is_none().then(|| {
                "The agent opens in this folder as a new session. Your terminals stay open."
                    .to_owned()
            }),
            master,
            ready: trouble.is_none() && has_agent && named,
            trouble: trouble.map(|words| Trouble { words, offer: None }),
            waits,
        };
        let actions = link::show(ctx, &mut page);
        let running = page.master.is_some();
        let ready = page.ready;
        // The words that are on their way stay as they went.
        if !waits {
            state.name = name;
            state.details = details;
        }
        for action in actions {
            match action {
                LinkAction::Task(Took::One(at)) => {
                    state.task = at;
                    state.problem = None;
                }
                LinkAction::Agent(Took::One(at)) => {
                    state.agent = self.setup.profiles.get(at).map(Agent::from);
                    state.problem = None;
                }
                LinkAction::Task(Took::More(_)) | LinkAction::Agent(Took::More(_)) => {}
                LinkAction::AddAgent => {
                    self.new_session(ctx, Spot::default(), Kind::Agent);
                    return false;
                }
                LinkAction::Repair => {}
                // A second press starts nothing while the first one runs.
                LinkAction::Start if ready && !waits => {
                    let course = match running {
                        true => Ok(self.send_to_agent(state, existing.as_ref())),
                        false => self.start_for_task(state, existing.as_ref(), &folder),
                    };
                    state.problem = None;
                    match course {
                        Ok(course) => {
                            self.agents.dialogs.work = Some(Work::Link {
                                id: state.id,
                                geni,
                                name: state.name.clone(),
                                course,
                                kept: None,
                            });
                        }
                        Err(problem) => state.problem = Some(problem),
                    }
                }
                LinkAction::Start => {}
                LinkAction::Close => {
                    *keeps = true;
                    return false;
                }
            }
            ctx.request_repaint();
        }
        true
    }

    /// Links the task to the agent that runs and gives it the instructions.
    fn send_to_agent(
        &mut self,
        state: &Link,
        existing: Option<&Task>,
    ) -> Course<Result<Linked, String>> {
        let (session, pid) = (state.id, state.seen.0);
        let words = instructions(state, existing);
        let task = match existing {
            Some(task) => Ok(task.clone()),
            None => Err(Action::SaveTask {
                id: None,
                version: None,
                title: state.name.trim().to_owned(),
                notes: state.details.trim().to_owned(),
                done: false,
                account: self.account_of(session),
            }),
        };
        Course::start(&mut self.client, move |host| {
            link_and_send(host, task, (session, pid), words)
        })
    }

    /// The account that the agent of a session is named for, when the host
    /// keeps accounts.
    fn account_of(&self, session: u64) -> Option<TaskAccount> {
        let row = self.sessions.iter().find(|row| row.id == session);
        let agent = row.and_then(|row| row.cli.as_ref());
        self.client.supports_task_accounts().then(|| {
            agent.map_or_else(TaskAccount::default, |agent| {
                TaskAccount::named(&agent.name)
            })
        })
    }

    /// Starts an agent of the chosen profile in the folder of the terminal.
    fn start_for_task(
        &mut self,
        state: &Link,
        existing: Option<&Task>,
        folder: &Path,
    ) -> Result<Course<Result<Linked, String>>, String> {
        let place = state.place(&self.setup.profiles);
        let profile = place.and_then(|at| self.setup.profiles.get(at)).cloned();
        let profile = profile.ok_or("Choose an agent profile.")?;
        let start = AgentStart {
            provider: profile.provider,
            profile: Some(profile.id),
            folder: PathBuf::from(folder),
            text: instructions(state, existing),
            title: existing.is_none().then(|| state.name.trim().to_owned()),
            pictures: Vec::new(),
            task: existing.map(|task| task.id),
            asks: false,
            // The host takes the account from the name of the agent.
            account: None,
        };
        let start = Box::new(start);
        Ok(Course::start(&mut self.client, move |host| {
            match host.call(Action::StartAgentTask { start }) {
                Ok(Reply::AgentStarted(started)) => Ok(Linked {
                    task: started.task.map(|task| task.id),
                    problem: started.problem,
                }),
                Ok(Reply::Error(error)) => Err(error),
                _ => Err("The start is unconfirmed. Check Sessions before trying again.".into()),
            }
        }))
    }

    /// Takes what became of a link. Without its dialog, a note says it.
    fn settle_link(&mut self, ctx: &Context) {
        let dialogs = &mut self.agents.dialogs;
        match dialogs.work.take() {
            None => {}
            Some(Work::Link {
                id,
                geni,
                name,
                course,
                kept,
            }) => {
                let Some(end) = course.take(&self.client) else {
                    let work = Work::Link {
                        id,
                        geni,
                        name,
                        course,
                        kept,
                    };
                    dialogs.work = Some(work);
                    return;
                };
                ctx.request_repaint();
                let open = dialogs.link.as_ref().is_some_and(|link| link.id == id);
                match end.unwrap_or_else(|error| Err(error.to_string())) {
                    Ok(done) => {
                        if open {
                            dialogs.link = None;
                        }
                        self.linked(ctx, id, geni || !open, &name, done);
                    }
                    Err(problem) => dialogs.refuse_link(id, kept, problem),
                }
            }
            Some(Work::Unlink { id, course }) => {
                let Some(end) = course.take(&self.client) else {
                    dialogs.work = Some(Work::Unlink { id, course });
                    return;
                };
                ctx.request_repaint();
                let mut open = dialogs.unlink.take();
                let own = open
                    .as_ref()
                    .is_some_and(|open| open.place == Place::Local(id));
                match end.unwrap_or_else(|error| Err(error.to_string())) {
                    Ok(()) => {
                        if own {
                            open = None;
                        }
                        let words = "Task unlinked. All tabs are still open.";
                        dialogs.say(words, None);
                    }
                    Err(problem) => match open.as_mut().filter(|_| own) {
                        Some(open) => open.problem = Some(problem),
                        None => dialogs.say(problem, None),
                    },
                }
                dialogs.unlink = open;
            }
        }
    }

    /// Shows what the link did: the session, unless someone stays where they
    /// are, with a note that opens the task.
    fn linked(&mut self, ctx: &Context, id: u64, stays: bool, name: &str, done: Linked) {
        let words = match () {
            () if done.problem.is_some() => done.problem.unwrap_or_default(),
            () if stays => format!("Task linked to {name}"),
            () => format!("Task started in {name}"),
        };
        if !stays {
            self.show_place(ctx, Place::Local(id));
        }
        let task = done.task.map(TaskTarget::Local);
        self.agents.dialogs.say(words, task);
    }

    fn show_unlink(&mut self, ctx: &Context) {
        lend::open(
            self,
            |window| &mut window.agents.dialogs.unlink,
            |window, unlink| window.draw_unlink(ctx, unlink),
        );
    }

    /// Returns whether the dialog stays.
    fn draw_unlink(&mut self, ctx: &Context, state: &mut Unlink) -> bool {
        let (device, session, computer) = match &state.place {
            Place::Local(id) => (None, Some(*id), self.here()),
            Place::Paired { device, key } => {
                let names = self.paired.names();
                let name = names.iter().find(|(id, _)| id == device);
                let name = name.map_or(device.clone(), |(_, name)| (*name).to_owned());
                (Some(device.clone()), key.parse().ok(), name)
            }
        };
        let device = device.as_deref();
        let link = session.and_then(|id| self.tasks.linked(device, id));
        let row = match &state.place {
            Place::Local(id) => self.sessions.iter().find(|row| row.id == *id),
            Place::Paired { .. } => None,
        };
        let geni = self.leads().iter().any(|one| one.place == state.place);
        let status = row.map(SessionStatus::from_local);
        let tie = match status {
            _ if geni => Tie::Geni,
            Some(SessionStatus::Working | SessionStatus::Watching) => Tie::Working,
            _ => Tie::Agent,
        };
        let who = row.map(|row| {
            let profile = row.cli.as_ref().map(|cli| cli.name.clone());
            let title = computers::local(row, &self.agents.names, &self.tasks).title;
            [Some(title), profile]
        });
        let who = who.into_iter().flatten().flatten().collect::<Vec<_>>();
        let asks = status == Some(SessionStatus::Waiting);
        let waits = self.agents.dialogs.waits();
        let trouble = match () {
            () if waits => None,
            () if link.is_none() => Some("This link is no longer available.".to_owned()),
            () if device.is_some() => Some(format!(
                "Unlink it on {computer}. This computer can't change the links there."
            )),
            () if asks && !tie_holds(tie) => Some(
                "Review the pending command in this terminal before unlinking the task.".to_owned(),
            ),
            () => state.problem.clone(),
        };
        let title = link.as_ref().map(|(_, title)| title.clone());
        let page = TaskLink {
            task: Review {
                place: who.join(" · "),
                title: title.unwrap_or_else(|| "Task".into()),
                words: String::new(),
            },
            tie,
            waits: link.is_none() || device.is_some() || asks || waits,
            trouble: trouble.map(|words| Trouble { words, offer: None }),
        };
        for action in link::show_link(ctx, &page) {
            match action {
                UnlinkAction::Unlink => {
                    let Some((TaskTarget::Local(task), _)) = &link else {
                        continue;
                    };
                    let Some(session) = session else { continue };
                    if waits {
                        continue;
                    }
                    state.problem = None;
                    let task = *task;
                    let course =
                        Course::start(&mut self.client, move |host| unlink(host, task, session));
                    self.agents.dialogs.work = Some(Work::Unlink {
                        id: session,
                        course,
                    });
                }
                UnlinkAction::Open => {
                    if let Some((target, _)) = &link {
                        self.go_to_task(ctx, target.clone());
                    }
                    return false;
                }
                UnlinkAction::Repair => {}
                UnlinkAction::Close => return false,
            }
            ctx.request_repaint();
        }
        true
    }

    fn show_note(&mut self, ctx: &Context) {
        let Some(note) = &self.agents.dialogs.note else {
            return;
        };
        let now = Instant::now();
        if now >= note.until {
            self.agents.dialogs.note = None;
            return;
        }
        ctx.request_repaint_after(note.until - now);
        let offer = note.task.as_ref().map(|_| ("Open task", Said::Open));
        let narrow = view::narrow(ctx);
        let seen = view::toast(ctx, narrow, &note.words, offer, Said::Dismiss);
        let task = note.task.clone();
        for said in seen.actions {
            self.agents.dialogs.note = None;
            if said == Said::Open
                && let Some(task) = task.clone()
            {
                self.go_to_task(ctx, task);
            }
        }
    }
}

/// What the link ended with.
struct Linked {
    task: Option<u64>,
    /// What still did not happen.
    problem: Option<String>,
}

impl Link {
    fn take_tasks(&mut self, client: &Client) {
        let Some(tasks) = self.reads.as_ref().and_then(|reads| reads.take(client)) else {
            return;
        };
        self.reads = None;
        if let Ok(Ok(tasks)) = tasks {
            let open = tasks.into_iter();
            let open = open.filter(|task| !task.done && task.sessions.is_empty());
            self.tasks = open.collect();
        }
    }
}

/// Links a task to an agent that runs and gives it the instructions. Without a
/// task it saves this one first.
fn link_and_send(
    host: &mut Client,
    task: Result<Task, Action>,
    (session, pid): (u64, u32),
    words: String,
) -> Result<Linked, String> {
    let (task, new) = match task {
        Ok(task) => (task, false),
        Err(save) => match host.call(save) {
            Ok(Reply::Task(task)) => (task, true),
            Ok(Reply::Error(error)) => return Err(error),
            _ => return Err("The task is unconfirmed. Check Tasks before trying again.".into()),
        },
    };
    let link = Action::LinkTaskSession {
        task: task.id,
        version: task.version,
        links_version: task.links_version,
        session,
        linked: true,
    };
    let failed = match host.call(link) {
        Ok(Reply::Task(linked)) => return Ok(send_words(host, session, linked, words)),
        Ok(Reply::Error(error)) => error,
        _ => "The link is unconfirmed. Check the task in Tasks.".to_owned(),
    };
    if !new {
        return Err(failed);
    }
    // An agent that has no conversation yet can't be linked before its first
    // message, so the message makes the task.
    let _ = host.call(Action::RemoveTask {
        id: task.id,
        version: task.version,
        links_version: task.links_version,
    });
    let first = Action::QueueAgentTask {
        session,
        pid,
        text: words,
        image: None,
    };
    match host.call(first) {
        Ok(Reply::Task(task)) => Ok(Linked {
            task: Some(task.id),
            problem: None,
        }),
        Ok(Reply::Queued) => Ok(Linked {
            task: None,
            problem: Some("The instructions went out. Check the task in Tasks.".into()),
        }),
        _ => Err(failed),
    }
}

fn send_words(host: &mut Client, session: u64, task: Task, text: String) -> Linked {
    let send = Action::CodexSend {
        session,
        text,
        quote: None,
        draft_version: None,
    };
    let problem = match host.call(send) {
        Ok(Reply::Queued) => None,
        Ok(Reply::Error(error)) => Some(format!(
            "The task is linked. The instructions did not go out: {error}"
        )),
        _ => Some("The task is linked. Check the conversation before sending again.".into()),
    };
    Linked {
        task: Some(task.id),
        problem,
    }
}

fn unlink(host: &mut Client, task: u64, session: u64) -> Result<(), String> {
    let tasks = host.all_tasks()?;
    let task = tasks.into_iter().find(|one| one.id == task);
    let task = task.ok_or("This link is no longer available.")?;
    let unlink = Action::LinkTaskSession {
        task: task.id,
        version: task.version,
        links_version: task.links_version,
        session,
        linked: false,
    };
    match host.call(unlink) {
        Ok(Reply::Task(_)) => Ok(()),
        Ok(Reply::Error(error)) => Err(error),
        _ => Err("Check the task in Tasks.".into()),
    }
}

/// What the agent is asked to do.
fn instructions(state: &Link, existing: Option<&Task>) -> String {
    match existing {
        Some(task) => task.agent_prompt(),
        None if !state.details.trim().is_empty() => state.details.trim().to_owned(),
        None => state.name.trim().to_owned(),
    }
}

fn tie_holds(tie: Tie) -> bool {
    matches!(tie, Tie::Working | Tie::Stopped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up_host::Held;

    /// Someone closes the dialog while the host links the task.
    #[test]
    fn a_closed_link_is_there_again_when_the_host_refuses_it() {
        let host = Held::start(|_| None);
        let (mut client, _window) = host.client();
        let mut dialogs = Dialogs {
            work: Some(Work::Link {
                id: 7,
                geni: false,
                name: "Checkout".into(),
                course: Course::start(&mut client, |_| Err(String::new())),
                kept: None,
            }),
            ..Dialogs::default()
        };
        assert!(dialogs.kept_link(7).is_none());
        dialogs.keep_link(Link {
            id: 7,
            seen: (1, None),
            tasks: Vec::new(),
            reads: None,
            task: 0,
            name: "Checkout".into(),
            details: "Fix the total".into(),
            agent: None,
            problem: None,
        });
        // The same press shows the dialog that is on its way.
        assert!(dialogs.kept_link(8).is_none());
        let again = dialogs.kept_link(7).expect("the dialog");
        dialogs.keep_link(again);

        let Some(Work::Link { kept, .. }) = dialogs.work.take() else {
            panic!("the link is gone")
        };
        dialogs.refuse_link(7, kept, "The task changed.".into());
        let open = dialogs.link.as_ref().expect("the dialog");
        assert_eq!(open.details, "Fix the total");
        assert_eq!(open.problem.as_deref(), Some("The task changed."));
        assert!(!dialogs.has_note());

        // Another dialog is open by now, so a note says it.
        dialogs.refuse_link(8, None, "The task changed.".into());
        assert!(dialogs.has_note());
    }
}
