//! What the agent of one account can answer without a model: only from its own
//! account and sources. A question about anything else is refused, never
//! answered from another account.
use super::{
    Area,
    ask::{self, Intent, Question},
    scope::Recipient,
};
use chrono::NaiveDate;
use togle_session::Service;

/// A message of an Inbox, as far as answers need it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub account: String,
    pub service: Option<Service>,
    pub sender: Option<String>,
    /// A Slack channel or the key of a Jira issue, when known.
    pub channel: Option<String>,
    pub title: String,
    /// It asks for an answer, a decision or a review.
    pub asks: bool,
    pub handled: bool,
    pub snoozed: bool,
    pub seen: bool,
    /// Only its shared summary may be read.
    pub summary_only: bool,
}

impl Message {
    /// It waits for this person.
    pub fn waits(&self) -> bool {
        self.asks && !self.handled && !self.snoozed
    }

    pub fn unread(&self) -> bool {
        !self.seen && !self.handled && !self.snoozed
    }
}

/// An event of a calendar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub account: String,
    /// Days from today.
    pub day: u32,
    /// Minutes from midnight.
    pub at: u32,
    pub minutes: u32,
    pub title: String,
}

impl Event {
    pub fn until(&self) -> u32 {
        self.at + self.minutes
    }
}

/// What the agents reported.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    pub messages: Vec<Message>,
    pub events: Vec<Event>,
    /// Accounts of which only a part of the calendar was read.
    pub partial: Vec<String>,
    pub today: NaiveDate,
    /// Minutes from midnight.
    pub now: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Unavailable,
    /// The question reaches past this account and its sources.
    Scope,
    /// It is about the checks of these sources, or nothing can be read.
    Controls(Vec<Service>),
    /// What would answer it is from before a failed check.
    Stale(Vec<Service>),
    Free {
        day: u32,
        duration: u32,
        /// The first free starts in working hours.
        slots: Vec<u32>,
    },
    Events {
        day: u32,
        items: Vec<Event>,
        /// An event is to be chosen to prepare it.
        prepare: bool,
    },
    Messages {
        items: Vec<Message>,
        /// An answer is to be written to one of them.
        draft: bool,
        label: &'static str,
        /// "Work", with the people that the question named.
        description: String,
    },
}

/// The working hours that free times are looked for in: 8:30 to 18:00.
pub const WORKDAY: (u32, u32) = (8 * 60 + 30, 18 * 60);

/// Starts of free times of this length on this day, among these events.
pub fn free_slots(
    events: &[Event],
    day: u32,
    duration: u32,
    now: u32,
) -> impl Iterator<Item = u32> {
    let (from, to) = WORKDAY;
    let starts = (from..to).step_by(30);
    starts
        .filter(move |&at| at + duration <= to)
        .filter(move |&at| day > 0 || at >= now)
        .filter(move |&at| {
            events
                .iter()
                .all(|event| event.day != day || at >= event.until() || event.at >= at + duration)
        })
}

/// Questions about checks and connections, which only the controls change.
fn controls(question: &Question) -> bool {
    let words = [
        "stop",
        "refresh",
        "pause",
        "resume",
        "restart",
        "sync",
        "source",
        "sources",
        "connection",
        "connections",
        "tool",
        "tools",
        "control",
        "controls",
        "check",
        "checks",
        "monitoring",
    ];
    let release = question
        .words
        .windows(2)
        .any(|pair| pair[0] == "release" && pair[1].starts_with("check"));
    question.any(&words) && !release
}

/// The answer of this agent to `text`. `accounts` are all the accounts of the
/// area, so that a question about another one is seen.
pub fn reply(
    recipient: Option<&Recipient>,
    results: &Results,
    accounts: &[&str],
    text: &str,
) -> Answer {
    let Some(recipient) = recipient.filter(|one| one.ready()) else {
        return Answer::Unavailable;
    };
    let area = recipient.area;
    let question = ask::read(text, area, accounts, results.today);
    let outside: &[&str] = match area {
        Area::Calendar => &["inbox", "slack", "jira", "email", "emails", "github"],
        Area::Inbox => &["calendar", "calendars", "agenda"],
    };
    let command = text.starts_with(['/', '!'])
        && text[1..].starts_with(|letter: char| !letter.is_whitespace());
    let another = question
        .account
        .as_ref()
        .is_some_and(|name| *name != recipient.account);
    if another || question.together || command || question.any(outside) {
        return Answer::Scope;
    }
    let inputs: Vec<_> = recipient
        .inputs
        .iter()
        .filter(|input| question.source.is_none_or(|source| input.service == source))
        .collect();
    if inputs.is_empty() {
        return Answer::Scope;
    }
    let services: Vec<Service> = inputs.iter().map(|input| input.service).collect();
    if controls(&question) {
        return Answer::Controls(services);
    }
    let ready: Vec<_> = inputs
        .iter()
        .filter(|input| input.issue.is_none())
        .collect();
    if ready.is_empty() {
        return Answer::Controls(services);
    }
    match area {
        Area::Calendar => calendar(recipient, results, &question, services),
        Area::Inbox => inbox(recipient, results, &question, &ready_services(&ready)),
    }
}

fn ready_services(inputs: &[&&super::scope::Input]) -> Vec<Service> {
    inputs.iter().map(|input| input.service).collect()
}

fn calendar(
    recipient: &Recipient,
    results: &Results,
    question: &Question,
    services: Vec<Service>,
) -> Answer {
    let day = question.day.unwrap_or(0);
    let events: Vec<Event> = results
        .events
        .iter()
        .filter(|event| event.account == recipient.account)
        .cloned()
        .collect();
    if question.intent == Intent::Free {
        let old = recipient.inputs.iter().any(|input| input.stale);
        if old || results.partial.contains(&recipient.account) {
            return Answer::Stale(services);
        }
        let duration = question.duration.unwrap_or(30);
        let slots = free_slots(&events, day, duration, results.now)
            .filter(|&at| question.at.is_none_or(|wanted| wanted == at))
            .take(3)
            .collect();
        return Answer::Free {
            day,
            duration,
            slots,
        };
    }
    let mut items: Vec<Event> = events
        .into_iter()
        .filter(|event| event.day == day)
        .collect();
    items.sort_by_key(|event| event.at);
    Answer::Events {
        day,
        items,
        prepare: question.intent == Intent::Brief,
    }
}

fn inbox(
    recipient: &Recipient,
    results: &Results,
    question: &Question,
    ready: &[Service],
) -> Answer {
    let draft = question.intent == Intent::Reply;
    let all = draft || question.has("all") || question.has("every");
    let unread = question.has("unread");
    let own = results.messages.iter().filter(|message| {
        message.account == recipient.account
            && !message.summary_only
            && message
                .service
                .is_some_and(|service| ready.contains(&service))
    });
    let guests: Vec<&str> = {
        let senders = own.clone().filter_map(|message| message.sender.as_deref());
        let mut found: Vec<&str> = Vec::new();
        for sender in senders {
            if question.names(sender) && !found.contains(&sender) {
                found.push(sender);
            }
        }
        found
    };
    let items = own
        .filter(|message| {
            guests.is_empty()
                || message
                    .sender
                    .as_deref()
                    .is_some_and(|sender| guests.contains(&sender))
        })
        .filter(|message| {
            if unread {
                message.unread()
            } else {
                all || message.waits()
            }
        })
        .cloned()
        .collect();
    let label = match (unread, draft, all) {
        (true, ..) => "Unread messages",
        (_, true, _) => "Choose a conversation for the draft",
        (_, _, true) => "All messages",
        _ => "Needs a reply",
    };
    let mut description = recipient.account.clone();
    if !guests.is_empty() {
        description.push_str(" · ");
        description.push_str(&guests.join(", "));
    }
    Answer::Messages {
        items,
        draft,
        label,
        description,
    }
}
