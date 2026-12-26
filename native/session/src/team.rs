//! Geni sessions. One is an agent session with a name and a goal that leads
//! other agents, also on paired computers. The computer that runs it keeps the
//! goal, the links, their rights and what was asked and sent.
use crate::{AgentProfile, AgentStatus, Provider, geni_work::plain, goals::GoalTarget};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most agents that one session can lead.
pub const MEMBERS: usize = 12;
/// The longest texts, in letters.
pub const NAME: usize = 80;
pub const PURPOSE: usize = 480;
pub const QUESTION: usize = 900;
pub const MESSAGE: usize = 1000;
/// Messages from a Geni session, as their agents record them.
pub const SENDER: &str = "geni-session";
/// How long a review counts, in seconds.
pub const REVIEW: u64 = 15 * 60;

pub const CHANGED: &str = "The session changed. Open its settings again.";

/// Why the only child of another Geni session can't lead agents itself.
pub fn only_child(parent: &str) -> String {
    format!(
        "This is the only child of {parent}. Add another child there or return that session to a regular agent first."
    )
}
pub const EXPIRED: &str = "The review expired. Check the latest messages before sending.";
pub const READ_ONLY: &str = "Worker access is read only. You can still check progress.";
pub const EMPTY: &str = "Write a message for each selected agent.";
pub const LONG: &str = "Shorten each message to 1,000 characters or fewer.";
pub const CHILD_REQUIRED: &str = "Choose at least one existing session or create a child.";
pub const NAME_CHILD: &str = "Name each new child session.";
pub const CHILD_ACCOUNT: &str = "Choose a child project in the same account.";
pub const CHILD_CLI: &str = "Choose an available CLI for each new child.";
pub const RESTRICTED: &str = "Choose read-only access for restricted sessions.";
pub const GONE: &str = "A selected session is no longer available.";
pub const MISSING: &str =
    "The original CLI profile is unavailable. Restore it in Agent profiles to resume.";

/// One agent session, for as long as its computer keeps it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Key {
    /// A computer paired with the one that keeps the Geni session. Absent for
    /// the agents that run beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub session: u64,
}

impl Key {
    pub fn here(session: u64) -> Self {
        Self {
            host: None,
            session,
        }
    }

    fn valid(&self) -> bool {
        self.host.as_deref().is_none_or(|host| plain(host, 64))
    }
}

impl From<&GoalTarget> for Key {
    fn from(target: &GoalTarget) -> Self {
        Self {
            host: target.host.clone(),
            session: target.session,
        }
    }
}

/// Why an agent gets no message now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Closed {
    /// Its computer does not answer.
    Offline,
    /// No agent runs in it.
    Stopped,
    /// Its link, its computer or the worker access allows reading only.
    ReadOnly,
    /// Only a person can see in its terminal what it needs.
    #[serde(other)]
    Terminal,
}

impl Closed {
    pub fn words(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Stopped => "Not running",
            Self::ReadOnly => "Read only",
            Self::Terminal => "Check its terminal",
        }
    }
}

/// An agent, as its own computer describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    pub key: Key,
    pub title: String,
    pub provider: Provider,
    /// The name of its account, when that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The computer that runs it.
    pub computer: String,
    pub project: String,
    pub status: AgentStatus,
    /// What it said last, or what it waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
}

impl Agent {
    /// The longest report, in letters.
    pub const REPORT: usize = 480;

    /// "Storefront (Codex on Studio PC)"
    pub fn place(&self) -> String {
        let (title, provider) = (&self.title, self.provider.label());
        format!("{title} ({provider} on {})", self.computer)
    }

    fn valid(&self) -> bool {
        self.key.valid()
            && plain(&self.title, 180)
            && self.account.as_deref().is_none_or(|name| plain(name, 60))
            && plain(&self.computer, 120)
            && plain(&self.project, 180)
            && self
                .report
                .as_deref()
                .is_none_or(|text| plain(text, Self::REPORT + 1))
    }
}

/// A Geni session in a list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lead {
    /// Its own agent session.
    pub session: u64,
    pub name: String,
    pub purpose: String,
    /// Another number after every change of its settings.
    pub revision: u64,
    /// The linked agents go on working, and nobody reads or messages them.
    pub paused: bool,
    /// The account or the CLI of its own agent is not there, or someone took
    /// its profile off the launchers.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub missing: bool,
    pub provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub status: AgentStatus,
    /// The agents that it leads, without the ones this device may not see.
    pub members: Vec<Key>,
}

impl Lead {
    pub fn valid(&self) -> bool {
        plain(&self.name, NAME)
            && plain(&self.purpose, PURPOSE)
            && self.account.as_deref().is_none_or(|name| plain(name, 60))
            && self.members.len() <= MEMBERS
            && self.members.iter().all(Key::valid)
    }
}

/// A linked agent with the right of its link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub agent: Agent,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub key: Key,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub read_only: bool,
}

/// What an agent had to do before it became a Geni session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

/// One Geni session with everything that this device may see of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub lead: Lead,
    /// The computer that keeps it.
    pub computer: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    pub members: Vec<Member>,
    /// The latest of them. `Request::Earlier` reads the ones before.
    pub turns: Vec<Turn>,
    /// There are turns before these ones.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub earlier: bool,
    /// This device may change it and send messages.
    pub writes: bool,
    /// No session here may message an agent.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub read_only: bool,
    /// Some linked agents are not shared with this device.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub hidden: bool,
}

impl View {
    /// Another computer's words are data. Only short plain text gets in.
    pub fn valid(&self) -> bool {
        self.lead.valid()
            && plain(&self.computer, 120)
            && plain(&self.project, 180)
            && self.origin.as_ref().is_none_or(|origin| {
                let texts = [&origin.asked, &origin.report].into_iter().flatten();
                plain(&origin.title, 180)
                    && texts.into_iter().all(|text| plain(text, Agent::REPORT + 1))
            })
            && self.members.len() <= MEMBERS
            && self.members.iter().all(|member| member.agent.valid())
            && self.turns.iter().all(Turn::valid)
    }
}

/// One question with its reports, or messages that went out together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub id: String,
    /// Unix time in milliseconds.
    pub at: u64,
    /// The question. Empty for messages.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asked: String,
    /// The agent whose result was handed on, by its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// What the session's own agent says to the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    pub items: Vec<Item>,
}

impl Turn {
    fn valid(&self) -> bool {
        let answer = match &self.answer {
            Some(Answer::Said { text } | Answer::Failed { text }) => {
                plain(text, Answer::LENGTH + 1)
            }
            Some(Answer::Waits) | None => true,
        };
        plain(&self.id, 64)
            && plain(&self.asked, QUESTION)
            && self.from.as_deref().is_none_or(|title| plain(title, 180))
            && answer
            && self.items.len() <= MEMBERS
            && self.items.iter().all(Item::valid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    Waits,
    Said {
        text: String,
    },
    /// Why there is no answer.
    Failed {
        text: String,
    },
}

impl Answer {
    pub const LENGTH: usize = 4_000;
}

/// One agent in a turn, as it was called then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub key: Key,
    pub title: String,
    pub provider: Provider,
    pub computer: String,
    #[serde(flatten)]
    pub said: Said,
}

impl Item {
    fn valid(&self) -> bool {
        let said = match &self.said {
            Said::Report { text, .. } => plain(text, Agent::REPORT + 1),
            Said::Sent { text, receipt } => {
                let refused = match receipt {
                    Receipt::Refused { text } => plain(text, 241),
                    _ => true,
                };
                plain(text, MESSAGE) && refused
            }
        };
        self.key.valid() && plain(&self.title, 180) && plain(&self.computer, 120) && said
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "said", rename_all = "snake_case")]
pub enum Said {
    Report {
        status: AgentStatus,
        text: String,
    },
    /// A message to this agent.
    Sent {
        text: String,
        receipt: Receipt,
    },
}

/// What is known about a message that went out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "receipt", rename_all = "snake_case")]
pub enum Receipt {
    /// Its computer has not answered yet.
    Sending,
    /// It waits until the agent can read it.
    Queued,
    /// It stands in the agent's own history.
    Received,
    /// Nobody can say whether it arrived. Togle never sends it again.
    Unconfirmed {
        /// Someone read the notice on this device.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        dismissed: bool,
    },
    /// It did not go out, for this reason.
    Refused { text: String },
}

/// Messages that wait for a person. Nothing goes out before that person sends
/// exactly these words to exactly these agents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    pub ticket: String,
    pub lead: u64,
    /// The agent whose result is handed on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Agent>,
    pub agents: Vec<Recipient>,
}

impl Review {
    pub fn valid(&self) -> bool {
        plain(&self.ticket, 64)
            && self.from.as_ref().is_none_or(Agent::valid)
            && self.agents.len() <= MEMBERS
            && self
                .agents
                .iter()
                .all(|row| row.agent.valid() && plain(&row.text, 2 * MESSAGE))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    pub agent: Agent,
    /// What it would get. A person can change it.
    pub text: String,
    pub chosen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub key: Key,
    pub text: String,
}

/// Why a review can't be sent as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub text: String,
    /// A new review of the same messages solves it.
    pub refresh: bool,
}

/// A key without a host names a session of the computer that holds the data.
/// Between two computers, the sender's sessions get its name and the
/// receiver's lose theirs.
fn move_host(host: &mut Option<String>, from: &str, to: &str) {
    match host.as_deref() {
        None => *host = Some(from.to_owned()),
        Some(named) if named == to => *host = None,
        Some(_) => {}
    }
}

impl Request {
    /// Rewrites the keys of a request that goes from one computer to another.
    pub fn rehost(&mut self, from: &str, to: &str) {
        let moved = |key: &mut Key| move_host(&mut key.host, from, to);
        match self {
            Self::Create {
                settings, children, ..
            }
            | Self::Save {
                settings, children, ..
            } => {
                settings
                    .links
                    .iter_mut()
                    .for_each(|link| moved(&mut link.key));
                for child in children {
                    move_host(&mut child.host, from, to);
                }
            }
            Self::Ask { only, .. } => only.iter_mut().for_each(moved),
            Self::Prepare {
                only, from: source, ..
            } => only.iter_mut().chain(source.iter_mut()).for_each(moved),
            Self::Check { chosen, .. } => chosen.iter_mut().for_each(moved),
            Self::Send { messages, .. } => messages
                .iter_mut()
                .for_each(|message| moved(&mut message.key)),
            Self::Dismiss { key, .. } => moved(key),
            _ => {}
        }
    }
}

impl Response {
    /// Rewrites the keys of an answer that goes from one computer to another.
    pub fn rehost(&mut self, from: &str, to: &str) {
        let moved = |key: &mut Key| move_host(&mut key.host, from, to);
        match self {
            Self::Leads { leads, .. } => leads
                .iter_mut()
                .flat_map(|lead| lead.members.iter_mut())
                .for_each(moved),
            Self::Open { view } => {
                view.lead.members.iter_mut().for_each(moved);
                view.members
                    .iter_mut()
                    .for_each(|member| moved(&mut member.agent.key));
                view.turns
                    .iter_mut()
                    .flat_map(|turn| turn.items.iter_mut())
                    .for_each(|item| moved(&mut item.key));
            }
            Self::Earlier { turns, .. } => turns
                .iter_mut()
                .flat_map(|turn| turn.items.iter_mut())
                .for_each(|item| moved(&mut item.key)),
            Self::Choices { agents, .. } => {
                agents.iter_mut().for_each(|agent| moved(&mut agent.key));
            }
            Self::Review { review } => {
                let source = review.from.iter_mut().map(|agent| &mut agent.key);
                let targets = review.agents.iter_mut().map(|row| &mut row.agent.key);
                source.chain(targets).for_each(moved);
            }
            Self::Hired { agent } => moved(&mut agent.key),
            _ => {}
        }
    }
}

/// What to tell someone whose messages went out. Nothing counts as received
/// before the agent has it.
pub fn sent_words(waits: bool, open: bool, count: usize) -> String {
    match (waits, open, count) {
        (true, ..) => "Busy agents will receive their messages after this turn.".to_owned(),
        (_, true, 1) => "The chat shows when the message arrives.".to_owned(),
        (_, true, _) => "The chat shows when each message arrives.".to_owned(),
        (.., 1) => "Message received".to_owned(),
        (.., count) => format!("{count} messages received"),
    }
}

/// A message as the agent gets it. A pasted one can hold signs that nobody
/// sees. They could carry words past the person who sends it.
pub fn message_words(text: &str) -> String {
    crate::collab::visible(text).trim().to_owned()
}

/// The words of a batch, before anything else about it is checked.
pub fn check_messages<'a>(texts: impl IntoIterator<Item = &'a str>) -> Result<(), &'static str> {
    let mut some = false;
    for text in texts {
        some = true;
        let text = message_words(text);
        if text.is_empty() {
            return Err(EMPTY);
        }
        if text.chars().count() > MESSAGE {
            return Err(LONG);
        }
    }
    if some {
        Ok(())
    } else {
        Err("Select at least one agent.")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub name: String,
    pub purpose: String,
    pub links: Vec<Link>,
}

impl Settings {
    /// Written the way they are kept, or what is wrong with them.
    pub fn clean(mut self) -> Result<Self, &'static str> {
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        self.purpose = self.purpose.trim().to_owned();
        if self.name.is_empty() {
            return Err("Enter a session name and a project folder.");
        }
        if !plain(&self.name, NAME) || !plain(&self.purpose, PURPOSE) {
            return Err("Use a shorter name and goal, and leave credentials out.");
        }
        let keys: BTreeSet<_> = self.links.iter().map(|link| &link.key).collect();
        if keys.len() != self.links.len() {
            return Err("Check the linked sessions and their access.");
        }
        if self.links.len() > MEMBERS {
            return Err("Link up to 12 agent sessions.");
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Every Geni session that this device may see.
    List,
    Open {
        lead: u64,
    },
    /// The turns before this one, for a view that says it has them.
    Earlier {
        lead: u64,
        before: String,
    },
    /// The agents that a session can lead. A session that does not exist yet
    /// goes by the account it will run with.
    Choices {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<Account>,
    },
    /// Starts an agent that leads others.
    Create {
        account: Account,
        folder: String,
        settings: Settings,
        /// New agents that start with it, all of them or none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<Child>,
    },
    /// Changes a Geni session, or makes an agent one. An agent that never was
    /// one has the revision 0.
    Save {
        lead: u64,
        revision: u64,
        settings: Settings,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        children: Vec<Child>,
    },
    Pause {
        lead: u64,
        revision: u64,
        paused: bool,
    },
    /// It is an ordinary agent again. Its terminal and its task stay.
    Return {
        lead: u64,
        revision: u64,
    },
    /// Writes down what the linked agents reported.
    Ask {
        lead: u64,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<Key>,
        /// The session's own agent answers the question from the reports.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        answer: bool,
    },
    /// Messages for a person to look at, or the result of one agent for others.
    Prepare {
        lead: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<Key>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Key>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        text: String,
    },
    /// Whether a review can still be sent to these agents.
    Check {
        ticket: String,
        chosen: Vec<Key>,
    },
    Send {
        ticket: String,
        messages: Vec<Message>,
    },
    Discard {
        ticket: String,
    },
    /// Someone looked after an unconfirmed message.
    Dismiss {
        lead: u64,
        turn: String,
        key: Key,
    },
    /// Whether Geni may message agents at all.
    Workers {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        read_only: Option<bool>,
    },
    /// The folders and agent profiles that a paired device may start a
    /// session with.
    Places,
    /// Starts one agent that a Geni session on another computer will lead.
    Hire {
        account: Account,
        folder: String,
        title: String,
        /// The name that this device gives the request, to take it back even
        /// when no answer came.
        mark: String,
    },
    /// Takes a hire of this device back. Its agent ends while it has no
    /// message, and a hire that arrives later starts none.
    Release {
        mark: String,
    },
    /// What became of a form that waits for agents on other computers.
    Finish {
        ticket: String,
    },
}

/// An agent prepared in the form of its Geni session. Its CLI starts on the
/// computer that keeps that session when the form is saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Child {
    pub account: Account,
    pub folder: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub read_only: bool,
    /// A paired computer that starts it. Absent on the computer that keeps the
    /// Geni session. Its folder is then one that it shares, with "/" between
    /// the names, and empty for the shared folder itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// The account that a new agent runs with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub provider: Provider,
    pub id: String,
}

impl Request {
    /// It changes something, so it must count once.
    pub fn writes(&self) -> bool {
        match self {
            Self::List
            | Self::Open { .. }
            | Self::Earlier { .. }
            | Self::Choices { .. }
            | Self::Prepare { .. }
            | Self::Check { .. }
            | Self::Places
            | Self::Discard { .. } => false,
            Self::Create { .. }
            | Self::Save { .. }
            | Self::Pause { .. }
            | Self::Return { .. }
            | Self::Ask { .. }
            | Self::Send { .. }
            | Self::Hire { .. }
            | Self::Release { .. }
            | Self::Finish { .. }
            | Self::Dismiss { .. } => true,
            Self::Workers { read_only } => read_only.is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Leads {
        leads: Vec<Lead>,
        /// No session here may message an agent.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        read_only: bool,
        /// This device may change them.
        writes: bool,
    },
    Open {
        view: Box<View>,
    },
    /// Turns in their order, and whether there are more before them.
    Earlier {
        turns: Vec<Turn>,
        more: bool,
    },
    Choices {
        agents: Vec<Agent>,
        /// Computers that have not answered.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        missing: Vec<String>,
    },
    Review {
        review: Box<Review>,
    },
    Checked {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<Problem>,
    },
    Saved {
        lead: u64,
    },
    Sent {
        /// The turn that shows the messages.
        turn: String,
        /// Some of them wait for an agent that works.
        waits: bool,
        /// Whether some have no receipt yet, as those that go to another
        /// computer.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        open: bool,
    },
    Workers {
        read_only: bool,
    },
    /// Where a paired device can start a session here.
    Places {
        computer: String,
        /// The folders it shares, with "/" between the names. Empty is the
        /// shared folder itself.
        folders: Vec<String>,
        /// The name of the shared folder.
        shared: String,
        profiles: Vec<AgentProfile>,
    },
    /// The agent that started for a Geni session on another computer.
    Hired {
        agent: Box<Agent>,
    },
    /// Agents still start on other computers. `Finish` takes this ticket.
    Waits {
        ticket: String,
    },
    Done,
    /// Why nothing happened, in words for a person.
    Refused {
        text: String,
    },
    /// This device may not see the Geni sessions here.
    Denied,
}

impl Response {
    /// Another computer's words are data. Only short plain text gets in.
    pub fn valid(&self) -> bool {
        match self {
            Self::Leads { leads, .. } => leads.iter().all(Lead::valid),
            Self::Open { view } => view.valid(),
            Self::Earlier { turns, .. } => turns.iter().all(Turn::valid),
            Self::Choices { agents, missing } => {
                agents.iter().all(Agent::valid) && missing.iter().all(|name| plain(name, 120))
            }
            Self::Review { review } => review.valid(),
            Self::Checked { problem } => problem.as_ref().is_none_or(|p| plain(&p.text, 240)),
            Self::Sent { turn, .. } => plain(turn, 64),
            Self::Refused { text } => plain(text, 241),
            Self::Places {
                computer,
                folders,
                shared,
                profiles,
            } => {
                plain(computer, 120)
                    && plain(shared, 180)
                    && folders.len() <= 64
                    && folders.iter().all(|folder| {
                        folder.len() <= 2_000 && !folder.chars().any(char::is_control)
                    })
                    && profiles.len() <= 500
                    && profiles
                        .iter()
                        .all(|row| plain(&row.id, 200) && plain(&row.name, 60))
            }
            Self::Hired { agent } => agent.valid(),
            Self::Waits { ticket } => plain(ticket, 64),
            Self::Saved { .. } | Self::Workers { .. } | Self::Done | Self::Denied => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(name: &str, purpose: &str, sessions: &[u64]) -> Settings {
        Settings {
            name: name.into(),
            purpose: purpose.into(),
            links: sessions
                .iter()
                .map(|&session| Link {
                    key: Key::here(session),
                    read_only: false,
                })
                .collect(),
        }
    }

    #[test]
    fn settings_are_kept_clean_and_within_their_limits() {
        let clean = settings("  Friday   release ", " Ship it.\n", &[4, 5]).clean();
        let clean = clean.unwrap();
        assert_eq!(clean.name, "Friday release");
        assert_eq!(clean.purpose, "Ship it.");
        for wrong in [
            settings(" ", "", &[]),
            settings(&"n".repeat(NAME + 1), "", &[]),
            settings("Release", &"p".repeat(PURPOSE + 1), &[]),
            settings("Release", "api_key=abcdefghijklmnop1234", &[]),
            settings("Release", "", &[4, 4]),
            settings("Release", "", &(1..=13).collect::<Vec<_>>()),
        ] {
            assert!(wrong.clone().clean().is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn every_chosen_agent_needs_a_message_of_its_own() {
        assert!(check_messages(["Run the tests"]).is_ok());
        assert!(check_messages([]).is_err());
        // A message of invisible signs says nothing either.
        for nothing in [
            "",
            " \n",
            "\u{200b}",
            " \u{2060}\n\u{feff}",
            "\u{200d}\u{fe0f}",
        ] {
            let batch = ["Run the tests", nothing];
            assert_eq!(check_messages(batch), Err(EMPTY), "{nothing:?}");
        }
        assert_eq!(message_words(" Run\u{200b} it\u{e0041}\u{202e} "), "Run it");
        for whole in ["Ready 👩‍💻 ❤️", "می‌خواهم", "One\nTwo"] {
            assert_eq!(message_words(whole), whole);
        }
        let longest = "ü".repeat(MESSAGE);
        assert!(check_messages([longest.as_str()]).is_ok());
        assert_eq!(check_messages([format!("{longest}!").as_str()]), Err(LONG));
    }

    #[test]
    fn a_newer_computer_can_add_reasons_and_leave_things_out() {
        let agent: Agent = serde_json::from_value(json!({
            "key": {"session": 4}, "title": "Storefront", "provider": "codex",
            "computer": "Studio PC", "project": "storefront", "status": "working",
            "closed": "too_new", "added": true,
        }))
        .unwrap();
        assert_eq!(agent.closed, Some(Closed::Terminal));
        assert_eq!(agent.place(), "Storefront (Codex on Studio PC)");
        assert!(agent.valid() && agent.report.is_none());
        let item: Item = serde_json::from_value(json!({
            "key": {"host": "vega", "session": 42}, "title": "Checks", "provider": "claude",
            "computer": "VEGA", "said": "sent", "text": "Go on",
            "receipt": {"receipt": "unconfirmed"},
        }))
        .unwrap();
        let Said::Sent { receipt, .. } = &item.said else {
            panic!("a message");
        };
        assert_eq!(*receipt, Receipt::Unconfirmed { dismissed: false });
        let same: Item = serde_json::from_value(serde_json::to_value(&item).unwrap()).unwrap();
        assert_eq!(same, item);
    }

    #[test]
    fn words_of_another_computer_stay_short_and_plain() {
        let lead = Lead {
            session: 4,
            name: "Friday release".into(),
            purpose: "Ship it.".into(),
            revision: 1,
            paused: false,
            missing: false,
            provider: Provider::Claude,
            account: None,
            status: AgentStatus::Idle,
            members: vec![Key::here(5)],
        };
        let leads = |lead: Lead| Response::Leads {
            leads: vec![lead],
            read_only: false,
            writes: true,
        };
        assert!(leads(lead.clone()).valid());
        let mut wrong = lead.clone();
        wrong.name = "One\u{7}".into();
        assert!(!leads(wrong).valid());
        let mut wrong = lead;
        wrong.members = (0..13).map(Key::here).collect();
        assert!(!leads(wrong).valid());
        assert!(
            !Response::Refused {
                text: "x".repeat(242)
            }
            .valid()
        );
    }

    #[test]
    fn only_requests_that_change_something_count_once() {
        assert!(!Request::Open { lead: 4 }.writes());
        assert!(!Request::Workers { read_only: None }.writes());
        assert!(
            Request::Workers {
                read_only: Some(true)
            }
            .writes()
        );
        let ask = json!({"op": "ask", "lead": 4, "text": "What is ready?"});
        let ask: Request = serde_json::from_value(ask).unwrap();
        assert!(ask.writes());
        assert!(matches!(
            ask,
            Request::Ask {
                only: None,
                answer: false,
                ..
            }
        ));
    }
}
