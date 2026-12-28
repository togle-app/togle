//! Who asks, what they may do and what this question has seen so far.
use super::{Host, review::Draft, topics::Topic};
#[cfg(feature = "reach-setup")]
use crate::geni::goals::remote::Reading;
use crate::geni::goals::{Audience, Sessions};
use anyhow::Result;
#[cfg(feature = "reach-setup")]
use anyhow::ensure;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use togle_session::{
    InboxUpdateRef,
    geni_work::{Detail, Marks, Open, Show},
    goals::{GoalSession, GoalState, GoalTarget, SessionUpdate},
};

/// Every phone of a group has its own grant. A new grant ends the old
/// questions and reviews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::server) enum Viewer {
    Window(u64),
    #[cfg(feature = "reach-setup")]
    Phone {
        device: String,
        grant: String,
        folder: crate::reach_setup::SharedFolder,
    },
}

impl Viewer {
    pub fn phone(&self) -> Option<&str> {
        match self {
            Self::Window(_) => None,
            #[cfg(feature = "reach-setup")]
            Self::Phone { device, .. } => Some(device),
        }
    }

    /// The only project that a phone may see.
    #[cfg(feature = "reach-setup")]
    pub fn folder(&self) -> Option<&crate::reach_setup::SharedFolder> {
        match self {
            Self::Window(_) => None,
            Self::Phone { folder, .. } => Some(folder),
        }
    }

    /// The window that an action comes from. A phone has none.
    pub fn client(&self) -> u64 {
        match self {
            Self::Window(client) => *client,
            #[cfg(feature = "reach-setup")]
            Self::Phone { .. } => u64::MAX,
        }
    }

    pub fn audience(&self, terminal: bool) -> Audience {
        let _ = terminal;
        match self {
            Self::Window(client) => Audience::Desktop(*client),
            #[cfg(feature = "reach-setup")]
            Self::Phone {
                device,
                grant,
                folder,
            } => Audience::Phone {
                device: device.clone(),
                channel: String::new(),
                grant: grant.clone(),
                folder: folder.clone(),
                terminal,
            },
        }
    }
}

/// What an operation needs from the person who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Need {
    Nothing,
    /// Setup and private data of this computer.
    Owner,
    Chat,
    /// Send, stop, answer and approve.
    Terminal,
    Yolo,
    /// To-dos and scheduled jobs.
    Tasks,
    ChangeTasks,
    /// Start an agent.
    Start,
    Inbox,
    Calendar,
    /// Plan limits of the agent accounts.
    Usage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Rights(u16);

impl Rights {
    pub const ALL: Self = Self(u16::MAX);

    #[cfg(any(feature = "reach-setup", test))]
    pub fn of(needs: impl IntoIterator<Item = (Need, bool)>) -> Self {
        let allowed = needs
            .into_iter()
            .filter_map(|(need, yes)| yes.then_some(need));
        Self(
            allowed
                .chain([Need::Nothing])
                .fold(0, |bits, need| bits | 1 << need as u8),
        )
    }

    pub fn allow(self, need: Need) -> bool {
        self.0 & (1 << need as u8) != 0
    }
}

/// Words that a person or the model may read as they are. Every other error
/// can hold a path or a detail that belongs to this computer.
#[derive(Debug)]
pub(super) struct Told(pub String);

impl std::fmt::Display for Told {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Told {}

pub(super) fn told(text: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Told(text.into()))
}

/// One agent, here or on a paired computer.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub session: GoalSession,
    /// The computer that runs the agent.
    pub host: String,
    pub project: String,
    pub marks: Marks,
    /// The last reply of an agent that has finished its turn.
    pub detail: Option<String>,
    /// Unix time in milliseconds.
    pub updated_at: u64,
}

impl Row {
    pub fn new(update: SessionUpdate, host: String) -> Self {
        let project = update.session.project.as_str();
        // A paired computer's name stands in front of its projects.
        let project = match update.session.target.host {
            Some(_) => project
                .strip_prefix(&format!("{host} · "))
                .unwrap_or(project),
            None => project,
        }
        .to_owned();
        Self {
            host,
            project,
            marks: update.marks.map(|marks| *marks).unwrap_or_default(),
            detail: update.detail,
            updated_at: update.updated_at,
            session: update.session,
        }
    }

    pub fn target(&self) -> &GoalTarget {
        &self.session.target
    }

    /// "Claude Code · Work"
    pub fn agent(&self) -> String {
        let provider = self.session.agent.label();
        match &self.marks.account {
            Some(account) => format!("{provider} · {account}"),
            None => provider.to_owned(),
        }
    }

    /// "Claude Code · Work · VEGA"
    pub fn place(&self) -> String {
        format!("{} · {}", self.agent(), self.host)
    }

    pub fn from_detail(detail: &Detail) -> Self {
        let update = SessionUpdate {
            session: detail.session.clone(),
            detail: None,
            updated_at: detail.updated_at,
            marks: Some(Box::new(detail.marks.clone())),
        };
        Self::new(update, detail.host.clone())
    }

    /// The same for a page of a client.
    pub fn update(self) -> SessionUpdate {
        SessionUpdate {
            session: self.session,
            detail: self.detail,
            updated_at: self.updated_at,
            marks: Some(Box::new(self.marks)),
        }
    }

    pub fn waiting(&self) -> bool {
        self.session.state == GoalState::Waiting
    }

    /// An agent of Togle runs it, so it can take a message.
    pub fn live(&self) -> bool {
        !self.marks.resting
    }

    pub fn status(&self) -> &'static str {
        self.marks.status(self.session.state)
    }

    pub fn order(&self) -> (u8, std::cmp::Reverse<u64>) {
        let group = match self.session.state {
            _ if self.marks.resting => 3,
            GoalState::Waiting => 0,
            GoalState::Terminal => 1,
            GoalState::Working => 2,
            GoalState::Idle => 3,
        };
        (group, std::cmp::Reverse(self.updated_at))
    }
}

/// An earlier page of a conversation. The model calls it H1, H2 and so on.
pub(super) struct Earlier {
    pub target: GoalTarget,
    pub before: String,
}

pub(super) struct Question {
    pub viewer: Viewer,
    pub context: String,
    /// The project that was open when someone asked.
    pub folder: PathBuf,
    pub words: String,
    pub topic: Topic,
    pub name: String,
    pub rights: Rights,
    /// The other computers had their time. Go on with what is here.
    pub late: bool,
    pub rows: Vec<Row>,
    /// Positions in `rows` whose last messages belong to the first facts.
    pub chosen: Vec<usize>,
    pub details: Vec<Detail>,
    pub missing: Vec<String>,
    /// The saved goal and its sessions.
    pub goal: Option<String>,
    pub members: Vec<GoalTarget>,
    /// Sessions whose last messages nobody could read.
    pub unread: Vec<GoalTarget>,
    /// Agents that can take new work, once somebody asked for them.
    pub crew: Vec<super::agents::Worker>,
    pub staffed: bool,
    pub inbox: Vec<InboxUpdateRef>,
    pub events: Vec<super::meetings::Event>,
    pub requests: Vec<(GoalTarget, Open)>,
    pub earlier: Vec<Earlier>,
    pub lists: Vec<(String, usize)>,
    #[cfg(feature = "reach-setup")]
    pub readings: Vec<Reading>,
    /// Records from outside Togle that were read before the host was locked.
    pub settled: BTreeSet<u64>,
    pub sources: Vec<GoalTarget>,
    pub drafts: Vec<Draft>,
    pub show: Option<Show>,
    pub replies: Vec<String>,
    pub calls: usize,
    pub room: usize,
    checked: Option<Instant>,
}

impl Question {
    pub fn new(viewer: Viewer, context: &str, folder: &Path, words: &str) -> Self {
        Self {
            viewer,
            context: context.into(),
            folder: folder.into(),
            topic: Topic::of(words),
            words: words.into(),
            name: String::new(),
            rights: Rights::default(),
            late: false,
            rows: Vec::new(),
            chosen: Vec::new(),
            details: Vec::new(),
            missing: Vec::new(),
            goal: None,
            members: Vec::new(),
            unread: Vec::new(),
            crew: Vec::new(),
            staffed: false,
            inbox: Vec::new(),
            events: Vec::new(),
            requests: Vec::new(),
            earlier: Vec::new(),
            lists: Vec::new(),
            #[cfg(feature = "reach-setup")]
            readings: Vec::new(),
            settled: BTreeSet::new(),
            sources: Vec::new(),
            drafts: Vec::new(),
            show: None,
            replies: Vec::new(),
            calls: 15,
            room: 14_000,
            checked: None,
        }
    }

    /// Permissions come from encrypted files. Reading them again for every
    /// look at another computer would keep the host busy.
    pub fn fresh(&self) -> bool {
        self.checked
            .is_some_and(|at| at.elapsed() < Duration::from_millis(500))
    }

    pub fn checked(&mut self) {
        self.checked = Some(Instant::now());
    }

    pub fn require(&self, need: Need) -> Result<()> {
        if self.rights.allow(need) {
            return Ok(());
        }
        Err(told(match need {
            Need::Yolo => "This phone cannot change YOLO. Check its access on the computer.",
            Need::Terminal | Need::Start => {
                "This phone cannot control agents. On the computer, check its access under Settings → Devices & access."
            }
            _ => "This is not available here. Open Togle on the computer.",
        }))
    }

    /// Position of an ID such as S3 in a list. IDs count from one.
    pub fn at<T>(list: &[T], letter: char, id: &str) -> Option<usize> {
        let index: usize = id.trim().strip_prefix(letter)?.parse().ok()?;
        (1..=list.len()).contains(&index).then(|| index - 1)
    }

    pub fn row(&self, id: &str) -> Result<&Row> {
        Self::at(&self.rows, 'S', id)
            .map(|index| &self.rows[index])
            .ok_or_else(|| told("Use a session ID from sessions_list."))
    }

    pub fn position(&self, target: &GoalTarget) -> Option<usize> {
        self.rows.iter().position(|row| row.target().same(target))
    }

    pub fn id(&self, target: &GoalTarget) -> Option<String> {
        self.position(target).map(|index| format!("S{}", index + 1))
    }

    /// The number of a waiting question or command, such as Q1.
    pub fn request(&mut self, target: &GoalTarget, open: &Open) -> String {
        let known = |row: &(GoalTarget, Open)| row.0.same(target) && row.1 == *open;
        let index = self.requests.iter().position(known).unwrap_or_else(|| {
            self.requests.push((target.clone(), open.clone()));
            self.requests.len() - 1
        });
        format!("Q{}", index + 1)
    }

    /// The last reading of a session replaces the one before.
    pub fn keep(&mut self, detail: Detail) {
        let target = &detail.session.target;
        self.details
            .retain(|known| !known.session.target.same(target));
        self.details.push(detail);
    }

    pub fn detail(&self, target: &GoalTarget) -> Option<&Detail> {
        self.details
            .iter()
            .find(|detail| detail.session.target.same(target))
    }

    /// The answer rests on this session.
    pub fn cite(&mut self, target: &GoalTarget) {
        if !self.sources.iter().any(|source| source.same(target)) {
            self.sources.push(target.clone());
        }
    }
}

impl Host {
    /// A window of this computer may do everything. A phone may do what its
    /// owner allowed, and only in the shared project.
    pub(super) fn rights(&mut self, viewer: &Viewer) -> Result<Rights> {
        match viewer {
            Viewer::Window(_) => Ok(Rights::ALL),
            #[cfg(feature = "reach-setup")]
            Viewer::Phone {
                device,
                grant,
                folder,
            } => self.reach_setup.with_phone(device, |setup, peer| {
                use togle_session::WorkspaceView as View;
                ensure!(
                    setup.geni_epoch(folder, peer)?.as_ref() == Some(grant),
                    "Geni access changed. Open Ask Geni again."
                );
                let (book, pass) = (peer.book, peer.pass);
                let access = &mut setup.access;
                let mut rights = vec![
                    (Need::Chat, access.allowed(book, pass)?),
                    (Need::Terminal, access.terminal(book, pass)?),
                    (Need::Yolo, access.yolo(book, pass)?),
                    (
                        Need::Start,
                        access.task_access(book, pass, folder, false)?.is_some(),
                    ),
                ];
                for (need, view) in [
                    (Need::Tasks, View::Tasks),
                    (Need::ChangeTasks, View::TaskChanges),
                    (Need::Inbox, View::Inbox),
                    (Need::Calendar, View::Calendar),
                    (Need::Usage, View::AgentUsage),
                ] {
                    rights.push((need, access.project(book, pass, folder, view)?));
                }
                Ok(Rights::of(rights))
            }),
        }
    }

    /// Every agent that this viewer may know about. The ones that wait for a
    /// person come first.
    pub(super) fn work_rows(&mut self, viewer: &Viewer, rights: Rights) -> Result<Vec<Row>> {
        if !rights.allow(Need::Chat) {
            return Ok(Vec::new());
        }
        let terminal = rights.allow(Need::Terminal);
        let audience = viewer.audience(terminal);
        #[cfg(feature = "reach-setup")]
        let shared = viewer.folder();
        #[cfg(not(feature = "reach-setup"))]
        let shared = None;
        let resting = self.resting_sessions(shared);
        let sessions = Sessions {
            journals: &self.cli,
            groups: self.groups.read()?,
            active_jobs: crate::server::active_sessions(&self.jobs),
        };
        let here = crate::computer::label();
        let (local, _) = sessions.roster(&audience, resting);
        let mut rows: Vec<_> = local
            .into_iter()
            .map(|update| Row::new(update, here.clone()))
            .collect();
        #[cfg(feature = "reach-setup")]
        rows.extend(
            self.geni_work
                .fleet
                .rows(viewer.phone(), terminal)
                .into_iter()
                .map(|found| Row::new(found.update, found.computer)),
        );
        rows.sort_by_key(Row::order);
        rows.truncate(256);
        Ok(rows)
    }

    /// What is known now about one agent. An agent of this computer is read
    /// again, so nothing is prepared from an old state.
    pub(super) fn current(&mut self, question: &Question, target: &GoalTarget) -> Result<Row> {
        let rows = self.work_rows(&question.viewer, question.rights)?;
        rows.into_iter()
            .find(|row| row.target().same(target))
            .ok_or_else(|| told("This session is no longer available."))
    }
}
