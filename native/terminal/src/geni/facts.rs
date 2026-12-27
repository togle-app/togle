//! What the window knows beside Geni: the page that is open, and what the
//! questions are about that need no model. The launcher fills it in.
use crate::{
    meetings::UpcomingKey,
    services::{LetterKey, Reader},
    tasks::TaskTarget,
};
use togle_native_terminal::{
    pages::{computers::Computer, geni::Mark},
    ui::Symbol,
};
use togle_session::{Service, geni_threads::Topic};

/// Something that a press in the panel opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Thing {
    Task(TaskTarget),
    Letter(LetterKey),
    Event(UpcomingKey),
    /// A saved conversation. Its message or event is no longer in Togle.
    Past(Topic),
    /// A session of this computer.
    Session(u64),
    /// A session of a paired one, by its device and its name there.
    Paired(String, String),
    /// A computer on the Devices page. This one has no name.
    Device(String),
    /// A schedule of this computer, or an agent that reads an account.
    Job(u64),
    /// The follow-ups on the Tasks page.
    Suggestions,
    /// The page that shows what comes from there.
    Account(Service),
    NewTerminal,
}

/// The page beside the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Beside {
    Inbox,
    Calendar,
    Tasks,
    Agents,
    Devices,
    #[default]
    Other,
}

/// What someone has open on that page, or asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    /// It stays the same as long as the thing exists.
    pub id: String,
    pub thing: Thing,
    pub title: String,
    /// The account or the calendar that it comes from.
    pub place: String,
    /// None when a paired computer does not name it, or there is none.
    pub service: Option<Service>,
    /// How a question to the model calls it, such as: the task “Fix dates”.
    pub named: String,
    pub symbol: Symbol,
    /// A message in a channel or a ticket, not an email.
    pub thread: bool,
    /// The session of a task, or the task of a session.
    pub linked: Option<Thing>,
    /// Someone has a reply to this letter that nobody sent yet.
    pub drafted: bool,
}

impl Reader {
    /// Where someone looks after this agent.
    pub(super) fn thing(&self) -> Thing {
        match (self.job, &self.device) {
            (Some(job), _) => Thing::Job(job),
            (None, Some(device)) => Thing::Device(device.clone()),
            (None, None) => Thing::Account(self.service),
        }
    }
}

impl Opened {
    pub(super) fn is_event(&self) -> bool {
        match &self.thing {
            Thing::Past(topic) => topic.service == Some(Service::Calendar),
            thing => matches!(thing, Thing::Event(_)),
        }
    }

    /// Only its conversation is left.
    pub(super) fn is_past(&self) -> bool {
        matches!(self.thing, Thing::Past(_))
    }
}

/// A row of an answer.
pub struct Item {
    pub mark: Mark,
    pub title: String,
    pub detail: String,
    pub opens: Thing,
}

/// Only what the last question is about is there.
#[derive(Default)]
pub struct Facts {
    /// "Tuesday, September 15"
    pub date: String,
    /// Tasks and agents that wait for an answer or a look.
    pub waiting: Vec<Item>,
    /// The sessions of this computer among them.
    pub covered: Vec<u64>,
    /// Letters that need a reply.
    pub letters: Vec<Item>,
    /// What is still to come today.
    pub events: Vec<Item>,
    /// Those that wait come first.
    pub agents: Vec<Item>,
    pub working: usize,
    pub asking: usize,
    /// Those whose turn is over while a command of theirs still runs.
    pub left: usize,
    /// Tasks and agents that worked or waited when their computer went away.
    pub offline: usize,
    /// What starts by the clock on this computer.
    pub routines: Vec<Item>,
    pub sessions: Vec<Item>,
    pub computers: Vec<Computer>,
}

/// Everything around the panel.
#[derive(Default)]
pub struct Around {
    pub beside: Beside,
    pub open: Option<Opened>,
    /// What [`Geni::about`](super::Geni::about) names, while it is there.
    pub about: Option<Opened>,
    pub facts: Facts,
    /// The agents that read accounts. None until the schedules are known.
    pub readers: Option<Vec<Reader>>,
    /// A calendar signs in directly, without an agent.
    pub calendars: bool,
    /// The list of tasks, while the Tasks page shows.
    pub tasks: Option<crate::tasks::Listed>,
    /// Another computer that is paired, for the questions about computers.
    pub other: Option<String>,
    /// Someone records a meeting now.
    pub records: bool,
    /// A project that someone works on, for the examples.
    pub project: String,
}

/// The icon of a service.
pub fn symbol(service: Service) -> Symbol {
    match service {
        Service::Email => Symbol::Mail,
        Service::Slack => Symbol::Slack,
        Service::Jira => Symbol::Jira,
        Service::Github => Symbol::Branch,
        Service::Calendar => Symbol::Calendar2,
    }
}
