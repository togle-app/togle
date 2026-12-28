//! The words and results of the coordinators and the accounts' agents.
use super::{Place, Want, World};
use crate::{
    pages::{
        accounts::{
            Area,
            ask::{self, Intent},
            chats::Turn,
            coordinator as co,
            panel::{self as direct, FoundMark, Part, Tail},
            reply::{self, Answer, Event, Message, free_slots},
            scope::{self, Context, Coverage, Notice, Recipient},
        },
        recover::BACKGROUND,
        route::Issue,
    },
    ui::{AgentMark, Symbol},
    view::{Look, face_of, initials},
};
use chrono::Days;
use togle_session::{Provider, Service};

/// What a press in an answer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// Asks these words next.
    Say(String),
    /// Opens the message or the event on its page.
    Letter(String),
    Event(String),
    /// Asks these words for an answer in the conversation of the message.
    Draft(String, String),
    /// Prepares the event in its conversation.
    Prepare(String),
    /// Plans a meeting: days from today, the start in minutes from midnight
    /// and the length.
    Plan(u32, u32, u32),
    CheckStatus,
    AllAccounts,
    /// Asks these words in the other area.
    Area(Area, String),
    Messages,
    Meetings,
}

pub(super) fn mark(provider: Option<Provider>) -> AgentMark {
    match provider {
        Some(provider) => AgentMark::from(provider),
        None => AgentMark::of("", "Agent"),
    }
}

pub(super) fn suggestions(area: Area) -> Vec<(Symbol, &'static str)> {
    match area {
        Area::Inbox => vec![
            (Symbol::Inbox, "What needs a reply?"),
            (Symbol::Reply, "Draft a reply"),
            (Symbol::Plug, "Check inbox sources"),
        ],
        Area::Calendar => vec![
            (Symbol::Calendar2, "Plan my day"),
            (Symbol::Clock, "Find 30 free minutes"),
            (Symbol::GeniSpark, "Prepare for a meeting"),
        ],
    }
}

pub(super) fn account_suggestions(area: Area) -> Vec<(Symbol, &'static str)> {
    match area {
        Area::Inbox => vec![
            (Symbol::Inbox, "What needs a reply?"),
            (Symbol::Reply, "Draft a reply"),
        ],
        Area::Calendar => vec![
            (Symbol::Calendar2, "What’s on my calendar today?"),
            (Symbol::Clock, "Find 30 free minutes"),
        ],
    }
}

pub(super) fn welcome(context: &Context) -> co::Welcome {
    let (title, text) = match context.area {
        Area::Inbox => (
            "What needs attention?",
            "I can find what needs a reply and draft it for you.",
        ),
        Area::Calendar => (
            "How does your day look?",
            "I can find time or prepare your next meeting.",
        ),
    };
    let text = if context.agents.is_empty() {
        "Connect an account to get started."
    } else {
        text
    };
    co::Welcome {
        title: title.to_owned(),
        text: text.to_owned(),
        suggestions: suggestions(context.area)
            .into_iter()
            .map(|(symbol, words)| (symbol, words.to_owned()))
            .collect(),
    }
}

/// Who answers: "Codex · Work".
pub(super) fn by(recipient: &Recipient) -> String {
    format!("{} · {}", recipient.reader.program(), recipient.account)
}

pub(super) fn account_welcome(recipient: &Recipient) -> direct::Welcome {
    let area = recipient.area;
    // Another computer does not say which program reads its accounts.
    let who = recipient
        .reader
        .provider
        .map_or("the agent", Provider::label);
    direct::Welcome {
        mark: mark(recipient.reader.provider),
        title: format!("{} · {}", recipient.account, area.name()),
        text: format!(
            "Talk directly to {who} on {}. Only this account’s {} is in scope.",
            recipient.reader.host_name,
            area.name().to_lowercase()
        ),
        suggestions: account_suggestions(area)
            .into_iter()
            .map(|(symbol, words)| (symbol, words.to_owned()))
            .collect(),
    }
}

pub(super) fn agents(area: Area, manage: bool, listed: &[Recipient], desk: bool) -> direct::Agents {
    let rows = listed.iter().map(|one| {
        let title = one.title();
        let split = match one.split {
            true => format!(" for {}", one.sources_words()),
            false => String::new(),
        };
        let standing = one.standing();
        let state = match standing {
            scope::Standing::Connected => String::new(),
            other => format!(" · {}", other.words()),
        };
        direct::AgentRow {
            mark: mark(one.reader.provider),
            account: one.account.clone(),
            sources: one.sources_words(),
            agent: format!("{}{state}", one.reader.name()),
            open: format!("Open {title}{split}"),
            controls: format!("Controls for {title}{split}"),
        }
    });
    direct::Agents {
        area,
        manage,
        split: listed.iter().any(|one| one.split),
        rows: rows.collect(),
        desk,
    }
}

/// "9:30 AM"
fn time(minutes: u32) -> String {
    let (hour, minute) = (minutes / 60 % 24, minutes % 60);
    let half = if hour < 12 { "AM" } else { "PM" };
    let shown = match hour % 12 {
        0 => 12,
        other => other,
    };
    format!("{shown}:{minute:02} {half}")
}

/// "9:30 – 10:00 AM", or "11:30 AM – 12:00 PM".
fn range(at: u32, minutes: u32) -> String {
    let (start, end) = (time(at), time(at + minutes));
    let start = match (start.get(start.len() - 3..), end.get(end.len() - 3..)) {
        (Some(one), Some(other)) if one == other => &start[..start.len() - 3],
        _ => &start,
    };
    format!("{start} – {end}")
}

fn day_of(world: &World, day: u32, format: &str) -> String {
    let today = world.results.today;
    let date = today.checked_add_days(Days::new(u64::from(day)));
    date.unwrap_or(today).format(format).to_string()
}

/// "Tuesday, September 15"
fn day_words(world: &World, day: u32) -> String {
    day_of(world, day, "%A, %B %-d")
}

/// Why nothing can be read from a source, and what helps.
pub(super) fn trouble(issue: &Issue) -> String {
    match issue {
        Issue::Offline => "Reconnect the original computer to check this source.".to_owned(),
        Issue::Expired => "The connection expired. Restore it in Connected tools.".to_owned(),
        Issue::Missing => "The assigned tool is unavailable. Review Connected tools.".to_owned(),
        Issue::Identity => {
            "The original account or profile changed. Review Connected tools.".to_owned()
        }
        Issue::Said(words) if words.ends_with(['.', '!', '?']) => words.clone(),
        Issue::Said(words) => format!("{words}."),
    }
}

/// What clearing the conversation with a coordinator takes away.
pub(super) fn clears(label: &str, world: &World) -> co::Confirm {
    let (title, what, yes) = match world.shared_only {
        true => (
            "Clear temporary chat?",
            "This removes the recent questions from this phone.".to_owned(),
            "Clear temporary chat",
        ),
        false => (
            "Clear saved conversation?",
            format!("This clears this conversation on {}.", world.computer),
            "Clear saved chat",
        ),
    };
    co::Confirm {
        title: title.to_owned(),
        text: format!("{label} · {what} Your drafts and other conversations stay in place."),
        yes: yes.to_owned(),
    }
}

/// Where a question goes that can only be about one message or one meeting. A
/// source that did not answer could hold another one.
pub(super) fn leads(world: &World, context: &Context, text: &str) -> Option<Want> {
    let coverage = scope::coverage(context, context.account.as_deref(), context.source);
    if !coverage.notices.is_empty() {
        return None;
    }
    match context.area {
        Area::Calendar => {
            let all: Vec<Event> = events(world, &coverage, &context.account)
                .cloned()
                .collect();
            let one = next_event(&all, world.results.now).filter(|_| ask::next_meeting(text))?;
            Some(Want::AskEvent(one.id.clone(), text.trim().to_owned()))
        }
        Area::Inbox => {
            let person = ask::reply_to(text)?;
            let mut found = messages(world, &coverage, &context.account, context.source)
                .filter(|one| is_from(one, &person));
            let one = found.next().filter(|one| !one.summary_only)?;
            if found.next().is_some() {
                return None;
            }
            Some(Want::AskLetter(one.id.clone(), text.trim().to_owned()))
        }
    }
}

/// `person` is the whole name of the sender or the first one, in lower case.
fn is_from(one: &Message, person: &str) -> bool {
    one.sender.as_deref().is_some_and(|sender| {
        let name = sender.to_lowercase();
        name == person || name.split_whitespace().next() == Some(person)
    })
}

/// The messages of the accounts and sources in scope.
fn messages<'a>(
    world: &'a World,
    coverage: &'a Coverage,
    account: &'a Option<String>,
    source: Option<Service>,
) -> impl Iterator<Item = &'a Message> + Clone {
    world.results.messages.iter().filter(move |one| {
        account.as_ref().is_none_or(|name| *name == one.account)
            && source.is_none_or(|wanted| one.service == Some(wanted))
            && one
                .service
                .is_none_or(|service| coverage.allows(&one.account, service))
    })
}

fn city_day(world: &World, day: u32) -> String {
    match world.city.as_str() {
        "" => day_words(world, day),
        city => format!("{} · {city}", day_words(world, day)),
    }
}

/// The people that the question names among the senders.
fn named<'a>(
    question: &ask::Question,
    messages: impl Iterator<Item = &'a Message>,
) -> Vec<&'a str> {
    let mut found: Vec<&str> = Vec::new();
    for sender in messages.filter_map(|one| one.sender.as_deref()) {
        if question.names(sender) && !found.contains(&sender) {
            found.push(sender);
        }
    }
    found
}

fn warning(notice: &Notice) -> String {
    let why = if notice.stale {
        "Last check failed. Showing the previous results."
    } else if notice.issue == Some(Issue::Offline) {
        "Offline. Results excluded."
    } else {
        "Unavailable. Check the connection."
    };
    format!("{} · {} · {why}", notice.account, notice.service.label())
}

/// "Work + Personal · Connected sources", with the gaps below it.
fn covered(coverage: &Coverage) -> co::Part {
    let current: Vec<&str> = coverage
        .agents
        .iter()
        .filter(|one| {
            one.inputs
                .iter()
                .any(|input| coverage.allows(&one.account, input.service))
        })
        .map(|one| one.account.as_str())
        .collect();
    let line = match current.is_empty() {
        true => String::new(),
        false => format!(
            "{} · {}",
            current.join(" + "),
            if coverage.notices.is_empty() {
                "Connected sources"
            } else {
                "Partial results"
            }
        ),
    };
    co::Part::Coverage {
        line,
        warnings: coverage.notices.iter().map(warning).collect(),
    }
}

/// The asked questions, with the answer of the last one.
pub(super) fn turns(
    world: &World,
    context: &Context,
    asked: &[String],
) -> (Vec<co::Turn>, Vec<Press>) {
    let mut presses = Vec::new();
    let last = asked.len().saturating_sub(1);
    let turns = asked
        .iter()
        .enumerate()
        .map(|(index, question)| co::Turn {
            question: question.clone(),
            answer: (index == last).then(|| answer(world, context, question, &mut presses)),
        })
        .collect();
    (turns, presses)
}

struct Answering<'a> {
    presses: &'a mut Vec<Press>,
    parts: Vec<co::Part>,
}

impl Answering<'_> {
    /// Which sources are read, and the buttons of each failed check among them.
    fn covered(
        &mut self,
        world: &World,
        area: Area,
        coverage: &Coverage,
        account: Option<&str>,
        source: Option<Service>,
    ) {
        self.parts.push(covered(coverage));
        self.failed(world, area, account, source);
    }

    fn failed(
        &mut self,
        world: &World,
        area: Area,
        account: Option<&str>,
        source: Option<Service>,
    ) {
        let failed = world.recover.iter().filter(|one| {
            Area::of(one.service) == area
                && account.is_none_or(|name| name == one.account)
                && source.is_none_or(|wanted| wanted == one.service)
        });
        let cards: Vec<_> = failed.cloned().map(co::Part::Recover).collect();
        let any = !cards.is_empty();
        self.parts.extend(cards);
        if any {
            self.words(BACKGROUND);
        }
    }

    fn words(&mut self, words: impl Into<String>) {
        self.parts.push(co::Part::Words(words.into()));
    }

    fn title(&mut self, words: impl Into<String>) {
        self.parts.push(co::Part::Title(words.into()));
    }

    fn place(&mut self, press: Press) -> usize {
        self.presses.push(press);
        self.presses.len() - 1
    }

    fn button(&mut self, symbol: Option<Symbol>, words: &str, press: Press) {
        let press = self.place(press);
        self.parts.push(co::Part::Button {
            look: Look::Soft,
            symbol,
            words: words.to_owned(),
            press,
        });
    }

    /// A quiet button to a page.
    fn link(&mut self, words: &str, press: Press) {
        let press = self.place(press);
        self.parts.push(co::Part::Button {
            look: Look::Text,
            symbol: None,
            words: words.to_owned(),
            press,
        });
    }

    fn row(&mut self, mark: FoundMark, title: &str, detail: String, tail: Tail, press: Press) {
        let press = self.place(press);
        self.parts.push(co::Part::Row {
            mark,
            title: title.to_owned(),
            detail,
            strong: false,
            tail,
            press,
        });
    }

    /// A message of the summary, or one to choose for an answer.
    fn message(&mut self, one: &Message, choice: bool, press: Press) {
        let source = one.service.map_or("Inbox", Service::label);
        let source = one.channel.as_deref().unwrap_or(source);
        // An agent does not always say who sent it.
        let person = one.sender.as_deref().unwrap_or(source);
        let detail = match &one.sender {
            Some(sender) => format!("{sender} · {source} · {}", one.account),
            None => format!("{source} · {}", one.account),
        };
        let mark = FoundMark::Face(initials(person), face_of(person));
        let tail = Tail::Into(if choice { 15. } else { 14. });
        self.row(mark, &one.title, detail, tail, press);
        if let Some(co::Part::Row { strong, .. }) = self.parts.last_mut() {
            *strong = !choice;
        }
    }
}

/// What the coordinator says to one question.
fn answer(world: &World, context: &Context, text: &str, presses: &mut Vec<Press>) -> Vec<co::Part> {
    let area = context.area;
    let accounts = world.sources.accounts(area);
    let question = ask::read(text, area, &accounts, world.results.today);
    let lower = text.to_lowercase();
    let mut out = Answering {
        presses,
        parts: Vec::new(),
    };
    let other_account = matches!(
        (&context.account, &question.account),
        (Some(filter), Some(asked)) if filter != asked
    );
    let other_source = matches!(
        (context.source, question.source),
        (Some(filter), Some(asked)) if filter != asked
    );
    if other_account || other_source {
        out.words("That request is outside the selected filter.");
        out.button(None, "Ask across all accounts", Press::AllAccounts);
        return out.parts;
    }
    let sources =
        lower.contains("source") || lower.contains("connection") || lower.contains("connected");
    if sources {
        out.title(format!("{} sources", area.name()));
        let rows = context.agents.iter().map(|one| {
            let inputs: Vec<String> = one
                .inputs
                .iter()
                .map(|input| match input.summary_only {
                    true => format!("{} (summaries)", input.service.label()),
                    false => input.service.label().to_owned(),
                })
                .collect();
            (one.account.clone(), inputs.join(", "))
        });
        out.parts.push(co::Part::Sources(rows.collect()));
        let account = context.account.as_deref();
        out.failed(world, area, account, context.source);
        out.button(Some(Symbol::Clock), "Check status", Press::CheckStatus);
        return out.parts;
    }
    let calendar_words = ["calendar", "calendars", "agenda"];
    let inbox_words = ["inbox", "slack", "jira", "email", "emails", "github"];
    let cross = match area {
        Area::Inbox => {
            matches!(question.intent, Intent::Free | Intent::Brief) || question.any(&calendar_words)
        }
        Area::Calendar => question.intent == Intent::Reply || question.any(&inbox_words),
    };
    if cross {
        let target = match area {
            Area::Inbox => Area::Calendar,
            Area::Calendar => Area::Inbox,
        };
        out.words(format!(
            "Continue in {} to use its accounts and history.",
            target.name()
        ));
        out.button(
            None,
            &format!("Ask about {}", target.name()),
            Press::Area(target, text.to_owned()),
        );
        return out.parts;
    }
    let account = question.account.clone().or_else(|| context.account.clone());
    let source = question.source.or(context.source);
    let coverage = scope::coverage(context, account.as_deref(), source);
    if context.agents.is_empty() {
        out.words("Connect an account to get started.");
        return out.parts;
    }
    let readable = coverage.agents.iter().any(|one| {
        one.inputs
            .iter()
            .any(|input| coverage.allows(&one.account, input.service))
    });
    if !readable {
        out.covered(world, area, &coverage, account.as_deref(), source);
        out.words("Check the sources before trying again.");
        return out.parts;
    }
    match area {
        Area::Inbox => inbox(
            world, &coverage, &question, text, &account, source, &mut out,
        ),
        Area::Calendar => calendar(world, &coverage, &question, &account, &mut out),
    }
    out.parts
}

/// The messages that an answer can go to. A name that nobody here has leaves
/// none.
fn choose<'a>(own: impl Iterator<Item = &'a Message> + Clone, text: &str, out: &mut Answering<'_>) {
    let person = ask::reply_to(text);
    let mut found = own.filter(|one| person.as_ref().is_none_or(|name| is_from(one, name)));
    let any = found.clone().next().is_some();
    out.words(match any {
        true => "Which conversation should I use?",
        false => {
            "I couldn’t find that person in the available conversations. Choose a message in Inbox."
        }
    });
    if any && found.clone().all(|one| one.summary_only) {
        out.words("Only summaries are shared. Allow Inbox conversations on the computer to reply.");
    }
    for one in found.by_ref().filter(|one| !one.summary_only) {
        out.message(one, true, Press::Draft(one.id.clone(), text.to_owned()));
    }
    out.link("All messages", Press::Messages);
}

fn inbox(
    world: &World,
    coverage: &Coverage,
    question: &ask::Question,
    text: &str,
    account: &Option<String>,
    source: Option<Service>,
    out: &mut Answering<'_>,
) {
    let own = messages(world, coverage, account, source);
    if question.intent == Intent::Reply {
        choose(own, text, out);
        return;
    }
    let people = named(question, own.clone());
    let waiting: Vec<&Message> = own
        .filter(|one| {
            people.is_empty()
                || one
                    .sender
                    .as_deref()
                    .is_some_and(|sender| people.contains(&sender))
        })
        .filter(|one| match question.has("unread") {
            true => one.unread(),
            false => one.waits(),
        })
        .collect();
    out.covered(world, Area::Inbox, coverage, account.as_deref(), source);
    out.title("Inbox priorities");
    out.words(match waiting.len() {
        1 => "One message needs a reply.".to_owned(),
        0 if !coverage.notices.is_empty() => {
            "No priority messages in the available results.".to_owned()
        }
        0 => "You’re caught up on priority messages.".to_owned(),
        many => format!("{many} messages need a reply."),
    });
    let any = !waiting.is_empty();
    for one in waiting {
        out.message(one, false, Press::Letter(one.id.clone()));
    }
    if any {
        out.button(
            Some(Symbol::Reply),
            "Draft a reply",
            Press::Say("Draft a reply".to_owned()),
        );
    }
}

/// The events of the accounts in scope. A calendar that this computer is
/// signed in to has no agent, so no account filter leaves it in.
fn events<'a>(
    world: &'a World,
    coverage: &'a Coverage,
    account: &'a Option<String>,
) -> impl Iterator<Item = &'a Event> {
    let agents = world.sources.accounts(Area::Calendar);
    world.results.events.iter().filter(move |one| {
        account.as_ref().is_none_or(|name| *name == one.account)
            && (coverage.allows(&one.account, Service::Calendar)
                || account.is_none() && !agents.contains(&one.account.as_str()))
    })
}

fn calendar(
    world: &World,
    coverage: &Coverage,
    question: &ask::Question,
    account: &Option<String>,
    out: &mut Answering<'_>,
) {
    let day = question.day.unwrap_or(0);
    let mut found: Vec<Event> = events(world, coverage, account).cloned().collect();
    found.sort_by_key(|one| (one.day, one.at));
    match question.intent {
        Intent::Free => {
            let partial = coverage
                .agents
                .iter()
                .any(|one| world.results.partial.contains(&one.account));
            if !coverage.notices.is_empty() || partial {
                out.covered(world, Area::Calendar, coverage, account.as_deref(), None);
                out.words(
                    "I can’t confirm a free time across these calendars. Check the missing sources or choose one connected account.",
                );
                return;
            }
            let duration = question.duration.unwrap_or(30);
            out.title(city_day(world, day));
            out.covered(world, Area::Calendar, coverage, account.as_deref(), None);
            let slots: Vec<u32> = free_slots(&found, day, duration, world.results.now)
                .filter(|&at| question.at.is_none_or(|wanted| wanted == at))
                .take(3)
                .collect();
            if slots.is_empty() {
                out.words("No open slots during meeting hours.");
                return;
            }
            out.words(format!("Available for {duration} minutes"));
            for at in slots {
                let words = range(at, duration);
                if world.shared_only {
                    out.words(words);
                    continue;
                }
                let tail = Tail::Words("Schedule here".to_owned());
                let press = Press::Plan(day, at, duration);
                let mark = FoundMark::Icon(Symbol::Calendar2);
                out.row(mark, &words, String::new(), tail, press);
            }
        }
        Intent::Brief => {
            let choices: Vec<&Event> = found
                .iter()
                .filter(|one| question.day.is_none() || one.day == day)
                .collect();
            out.words(match choices.is_empty() {
                true => "No meetings on that day.",
                false => "Which meeting should I prepare?",
            });
            for one in choices {
                let detail = format!(
                    "{} · {} · {}",
                    day_of(world, one.day, "%a, %b %-d"),
                    time(one.at),
                    one.account
                );
                let mark = FoundMark::Icon(Symbol::Calendar2);
                let press = Press::Prepare(one.id.clone());
                out.row(mark, &one.title, detail, Tail::Into(17.), press);
            }
            out.link("All meetings", Press::Meetings);
        }
        _ => {
            out.covered(world, Area::Calendar, coverage, account.as_deref(), None);
            out.title(day_words(world, day));
            let today: Vec<&Event> = found.iter().filter(|one| one.day == day).collect();
            out.words(match (today.is_empty(), coverage.notices.is_empty()) {
                (false, _) => "On your calendar",
                (true, false) => "No events in the available results.",
                (true, true) => "No events on your connected calendars for this day.",
            });
            let any = !today.is_empty();
            for one in today {
                let mark = FoundMark::Time(time(one.at));
                let press = Press::Event(one.id.clone());
                out.row(
                    mark,
                    &one.title,
                    one.account.clone(),
                    Tail::Into(14.),
                    press,
                );
            }
            if any {
                out.button(
                    Some(Symbol::GeniSpark),
                    "Prepare for a meeting",
                    Press::Say("Prepare for a meeting".to_owned()),
                );
            }
        }
    }
}

/// The one event that starts next, or none when two start together or none
/// comes.
pub(super) fn next_event(events: &[Event], now: u32) -> Option<&Event> {
    let coming = events.iter().filter(|one| one.day > 0 || one.at >= now);
    let first = coming.clone().min_by_key(|one| (one.day, one.at))?;
    let same = coming
        .filter(|one| (one.day, one.at) == (first.day, first.at))
        .count();
    (same == 1).then_some(first)
}

/// The questions of one agent, the answer of the last one, the sources that
/// are not usable, and the sources that its cards stand for.
pub(super) fn direct(
    world: &World,
    recipient: &Recipient,
    turns: &[Turn],
    presses: &mut Vec<Press>,
    card: impl Fn(usize, &Place) -> direct::SourceCard,
) -> (Vec<direct::Turn>, Option<String>, Vec<Place>) {
    let missing: Vec<&str> = recipient
        .inputs
        .iter()
        .filter(|input| input.issue.is_some())
        .map(|input| input.service.label())
        .collect();
    let warning = (!missing.is_empty()).then(|| {
        format!(
            "{} unavailable. Results may be incomplete.",
            missing.join(", ")
        )
    });
    let mut cards = Vec::new();
    let last = turns.len().saturating_sub(1);
    let turns = turns
        .iter()
        .enumerate()
        .map(|(index, turn)| {
            let answer = (index == last).then(|| direct::Answer {
                mark: mark(recipient.reader.provider),
                by: by(recipient),
                parts: direct_parts(world, recipient, &turn.text, presses, &mut cards, &card),
                copy: String::new(),
            });
            direct::Turn {
                question: Some(turn.text.clone()),
                answer,
            }
        })
        .collect();
    (turns, warning, cards)
}

fn direct_parts(
    world: &World,
    recipient: &Recipient,
    text: &str,
    presses: &mut Vec<Press>,
    cards: &mut Vec<Place>,
    card: &impl Fn(usize, &Place) -> direct::SourceCard,
) -> Vec<Part> {
    let accounts = world.sources.accounts(recipient.area);
    let account = &recipient.account;
    let mut sources = |services: Vec<Service>, parts: &mut Vec<Part>| {
        let own = Place::all(recipient).into_iter();
        for source in own.filter(|one| services.contains(&one.service)) {
            parts.push(Part::Source(card(cards.len(), &source)));
            cards.push(source);
        }
    };
    let mut parts = Vec::new();
    match reply::reply(Some(recipient), &world.results, &accounts, text) {
        Answer::Unavailable => {
            parts.push(Part::Words(
                "Review this connection to continue.".to_owned(),
            ));
        }
        Answer::Scope => {
            parts.push(Part::Words(format!(
                "This chat is limited to {account} · {}. Switch agents or go back to Geni for a broader question.",
                recipient.sources_words()
            )));
            parts.push(Part::Choose("Choose another agent".to_owned()));
        }
        Answer::Controls(services) => {
            parts.push(Part::Words(
                "Review the source before changing its checks.".to_owned(),
            ));
            sources(services, &mut parts);
        }
        Answer::Stale(services) => {
            parts.push(Part::Words(
                "The last check failed. Refresh this calendar before relying on its availability."
                    .to_owned(),
            ));
            sources(services, &mut parts);
        }
        Answer::Free {
            day,
            duration,
            slots,
        } => {
            parts.push(Part::Title(city_day(world, day)));
            parts.push(Part::Words(format!(
                "{account} calendar only. Check all calendars with Calendar Geni before booking."
            )));
            if slots.is_empty() {
                parts.push(Part::Words("No matching time in working hours.".to_owned()));
            }
            parts.extend(slots.into_iter().map(|at| Part::Slot(range(at, duration))));
        }
        Answer::Events {
            day,
            items,
            prepare,
        } => {
            parts.push(Part::Title(format!(
                "{} · {account}",
                day_words(world, day)
            )));
            let words = match (items.is_empty(), prepare) {
                (true, _) => "No events in this account for that day.",
                (false, true) => "Choose an event to prepare.",
                (false, false) => "Choose an event to ask about it.",
            };
            parts.push(Part::Words(words.to_owned()));
            for one in items {
                let press = match prepare {
                    true => Press::Prepare(one.id),
                    false => Press::Event(one.id),
                };
                presses.push(press);
                parts.push(Part::Result(direct::Found {
                    mark: FoundMark::Time(time(one.at)),
                    title: one.title,
                    detail: String::new(),
                    item: presses.len() - 1,
                }));
            }
        }
        Answer::Messages {
            items,
            draft,
            label,
            description,
        } => {
            parts.push(Part::Title(label.to_owned()));
            let many = items.len();
            let kind = if many == 1 {
                "conversation"
            } else {
                "conversations"
            };
            parts.push(Part::Words(format!("{description} · {many} {kind}")));
            for one in items {
                let source = one.service.map_or("Inbox", Service::label);
                let person = one.sender.clone().unwrap_or_else(|| source.to_owned());
                presses.push(match draft {
                    true => Press::Draft(one.id, "Draft a reply".to_owned()),
                    false => Press::Letter(one.id),
                });
                parts.push(Part::Result(direct::Found {
                    mark: FoundMark::Face(initials(&person), face_of(&person)),
                    title: one.title,
                    detail: match one.sender {
                        Some(_) => format!("{person} · {source}"),
                        None => source.to_owned(),
                    },
                    item: presses.len() - 1,
                }));
            }
        }
    }
    parts
}
