//! What the Inbox of a phone shows, from what the computers shared.
use super::{Around, Check, Inbox, Origin, Paper, Sharing};
use eframe::egui;
use togle_native_terminal::{
    pages::{
        accounts::account,
        inbox::{
            self as page, Card, Drafting, Face, Here, InboxAction, Line, Mailbox, Said, TaskLink,
        },
    },
    theme::{Palette, palette},
    ui::{
        Symbol,
        group::{InboxList, Row as Shared},
    },
    view,
};
use togle_session::{
    InboxAccess, InboxUpdateRef, JobState, Service, group_reports::ProjectInboxItem,
};

pub(super) type Item<'a> = Shared<'a, ProjectInboxItem>;

/// The page, and what its lists and rows stand for.
pub(super) struct Shown<'a> {
    pub page: page::Inbox,
    /// The keys of the rows, in their order.
    pub order: Vec<String>,
    /// The accounts and services after the first choice, which stands for all.
    pub accounts: Vec<String>,
    pub sources: Vec<Service>,
    /// The accounts that someone can write an email from.
    pub mail: Vec<String>,
    /// The message on the screen.
    pub open: Option<&'a Item<'a>>,
    /// What its button for a task does.
    pub task: Option<Task>,
}

#[derive(Clone)]
pub(super) enum Task {
    Make(Box<Origin>),
    /// It has one there already.
    Open(String, u64),
}

/// The name of one version of a message.
pub(super) fn exact(host: &str, access: &InboxAccess) -> String {
    format!("{host}/{}/{:?}", access.grant, access.target)
}

/// A name that stays while the message and the access to it stay. The next
/// check finds the same conversation again, and what someone writes about it
/// stays with it.
pub(super) fn key(row: &Item<'_>) -> String {
    let host = row.host.id;
    match (&row.data.access, &row.data.id) {
        (Some(access), Some(id)) => {
            format!("{host}/{}/{}/{id}", access.grant, access.target.job)
        }
        (Some(access), None) => exact(host, access),
        (None, _) => format!(
            "{host}/{}/{}/{:?}",
            row.data.source,
            row.data.title,
            row.timestamp()
        ),
    }
}

/// The computer of a message, from the name of the message.
pub(super) fn host(key: &str) -> &str {
    key.split_once('/').map_or(key, |(host, _)| host)
}

/// Whether the row has this message, also after its computer marked it.
pub(super) fn same(row: &Item<'_>, id: Option<&str>, access: &InboxAccess) -> bool {
    let Some(now) = &row.data.access else {
        return false;
    };
    let place = |access: &InboxAccess| {
        let update = access.target.update;
        update.map(|update| InboxUpdateRef {
            version: 0,
            ..update
        })
    };
    let source = (&now.grant, now.target.job) == (&access.grant, access.target.job);
    source
        && match (id, row.data.id.as_deref()) {
            (None, None) => place(now) == place(access),
            (before, id) => before == id,
        }
}

pub(super) fn service(row: &Item<'_>, checks: &[Check<'_>]) -> Option<Service> {
    row.service().or_else(|| {
        let mut checks = checks.iter();
        let source =
            checks.find(|one| one.device == row.host.id && one.check.source == row.data.source)?;
        Some(source.check.service)
    })
}

pub(super) fn snoozed(item: &ProjectInboxItem) -> bool {
    let now = Here::now().now.timestamp();
    !item.handled && item.snoozed.is_some_and(|until| until > now)
}

/// The list that a message is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Turn,
    Know,
    Later,
    Handled,
}

fn part(item: &ProjectInboxItem) -> Part {
    if item.handled {
        Part::Handled
    } else if snoozed(item) {
        Part::Later
    } else if item.urgent || item.due.is_some() {
        Part::Turn
    } else {
        Part::Know
    }
}

/// Whether the page lists the message under "Your turn".
pub fn your_turn(item: &ProjectInboxItem) -> bool {
    part(item) == Part::Turn
}

/// The message as the list reads it.
struct One<'a> {
    row: &'a Item<'a>,
    service: Option<Service>,
    account: String,
    part: Part,
}

fn named(p: &Palette, name: &str) -> page::Account {
    page::Account {
        name: name.to_owned(),
        color: view::account_color(p, name),
    }
}

fn list_row(p: &Palette, one: &One<'_>, when: &Here, paper: Option<&Paper>) -> page::Row {
    let item = one.row.data;
    let (symbol, label) = page::kind(one.service);
    let written = paper
        .map(|paper| paper.reply.trim())
        .filter(|words| !words.is_empty())
        .or(item.reply.as_deref());
    let words = written.unwrap_or(&item.next);
    let mark = if item.access.is_none() {
        Some((Symbol::Lock, "Summary only".to_owned()))
    } else if let (Part::Later, Some(at)) = (one.part, item.snoozed) {
        Some((Symbol::Clock, when.until(at)))
    } else if one.part == Part::Handled {
        Some((Symbol::Check, "Handled".to_owned()))
    } else {
        let due = item.due.as_deref();
        due.map(|words| (Symbol::Calendar2, when.due(words)))
    };
    let sender = item.sender.as_deref();
    page::Row {
        key: key(one.row),
        face: sender.map_or(Face::Service(symbol), Face::of),
        name: sender.unwrap_or(label).to_owned(),
        time: when.when(one.row.data.received.or(one.row.timestamp())),
        unread: !item.seen && matches!(one.part, Part::Turn | Part::Know),
        selected: false,
        subject: item.title.clone(),
        draft: written.is_some(),
        words: words.split_whitespace().collect::<Vec<_>>().join(" "),
        account: named(p, &one.account),
        source: page::Source {
            symbol,
            words: item.channel.as_deref().unwrap_or(label).to_owned(),
        },
        mark,
    }
}

fn add<T: PartialEq>(all: &mut Vec<T>, one: T) {
    if !all.contains(&one) {
        all.push(one);
    }
}

/// What a line about a failed check says.
fn trouble(host: &str, check: &togle_session::group_reports::CheckStatus) -> Option<String> {
    let label = check.service.label();
    match check.state {
        Some(JobState::Failed) => Some(format!("The last {label} check on {host} failed.")),
        Some(JobState::Interrupted) => Some(format!("The last {label} check on {host} stopped.")),
        Some(JobState::Skipped) => Some(format!("{host} skipped the last {label} check.")),
        _ => None,
    }
}

pub(super) fn shown<'a>(
    inbox: &mut Inbox,
    ui: &egui::Ui,
    report: &'a InboxList<'a>,
    checks: &[Check<'_>],
    around: &Around<'_>,
) -> Shown<'a> {
    let (ready, offer_setup) = (around.ready, around.offer_setup);
    let p = palette(ui.visuals());
    let when = Here::now();
    let all: Vec<One<'a>> = report
        .items
        .iter()
        .map(|row| {
            let service = service(row, checks);
            One {
                row,
                service,
                account: account(&row.data.source, service),
                part: part(row.data),
            }
        })
        .collect();

    // Another page points to one version of a message.
    let mut rows = all.iter().map(|one| one.row);
    if let Some(wanted) = &inbox.open
        && let Some(row) = rows.find(|row| {
            let access = row.data.access.as_ref();
            access.is_some_and(|access| exact(row.host.id, access) == *wanted)
        })
    {
        inbox.open = Some(key(row));
    }

    // The accounts and services that someone reads.
    let mut readers: Vec<(String, Option<Service>)> = Vec::new();
    for one in checks {
        add(&mut readers, (one.account(), Some(one.check.service)));
    }
    for one in &all {
        add(&mut readers, (one.account.clone(), one.service));
    }
    let mut accounts = Vec::new();
    let mut services = Vec::new();
    for (name, service) in &readers {
        add(&mut accounts, name.clone());
        if inbox.account.as_ref().is_none_or(|chosen| chosen == name) {
            services.extend(*service);
        }
    }
    let sources: Vec<_> = Service::INBOX
        .into_iter()
        .filter(|one| services.contains(one))
        .collect();
    let mail: Vec<String> = readers
        .iter()
        .filter(|(_, service)| *service == Some(Service::Email))
        .map(|(name, _)| name.clone())
        .collect();

    let query = inbox.search.as_deref().unwrap_or_default().trim();
    let query = query.to_lowercase();
    let matches = |one: &&One<'_>| {
        let item = one.row.data;
        let words = [
            item.title.as_str(),
            &item.next,
            item.sender.as_deref().unwrap_or_default(),
            item.channel.as_deref().unwrap_or_default(),
            &one.account,
            page::kind(one.service).1,
        ];
        inbox
            .account
            .as_ref()
            .is_none_or(|name| *name == one.account)
            && inbox
                .source
                .is_none_or(|service| one.service == Some(service))
            && words.join(" ").to_lowercase().contains(&query)
    };
    let mailbox = inbox.mailbox;
    let shows = |one: &&One<'_>| match mailbox {
        Mailbox::Priority => matches!(one.part, Part::Turn | Part::Know),
        Mailbox::All => true,
        Mailbox::Later => one.part == Part::Later,
        Mailbox::Handled => one.part == Part::Handled,
    };
    let rows: Vec<&One<'_>> = all.iter().filter(matches).filter(shows).collect();
    let hidden = !query.is_empty() && rows.is_empty() && all.iter().any(|one| matches(&one));

    let group = |title: &str, wanted: Option<Part>| page::Group {
        title: title.to_owned(),
        rows: rows
            .iter()
            .filter(|one| wanted.is_none_or(|part| part == one.part))
            .map(|one| list_row(p, one, &when, inbox.papers.get(&key(one.row))))
            .collect(),
    };
    let mut groups = match mailbox {
        Mailbox::Priority => vec![
            group("Your turn", Some(Part::Turn)),
            group("Worth knowing", Some(Part::Know)),
        ],
        Mailbox::All => vec![group("All messages", None)],
        Mailbox::Later => vec![group("Snoozed", None)],
        Mailbox::Handled => vec![group("Handled", None)],
    };
    groups.retain(|group| !group.rows.is_empty());
    let order: Vec<String> = groups
        .iter()
        .flat_map(|group| group.rows.iter().map(|row| row.key.clone()))
        .collect();
    let nothing = groups.is_empty().then(|| {
        let setup = offer_setup && checks.is_empty() && report.agents.is_empty();
        match around.shared {
            Sharing::Checking => page::Nothing {
                title: "Checking your accounts".to_owned(),
                words: "New messages show here after the check.".to_owned(),
                offer: None,
            },
            _ => nothing(mailbox, all.len(), !query.is_empty(), hidden, setup),
        }
    });
    let nobody = (around.shared == Sharing::Nothing).then(|| page::Connect {
        what: "inbox".to_owned(),
        why: None,
        list: Default::default(),
        recover: Vec::new(),
    });

    let open = inbox
        .open
        .as_ref()
        .and_then(|open| all.iter().find(|one| key(one.row) == *open));
    if inbox.open.is_some() && open.is_none() {
        // The newest report does not list it with the same access.
        inbox.talk.close();
        inbox.leave();
    }
    if let Some(one) = open {
        match &one.row.data.access {
            Some(access) if inbox.talk.selected() != Some((one.row.host.id, access)) => {
                inbox.talk.select(one.row.host.id, access);
            }
            Some(_) => {}
            None => inbox.talk.close(),
        }
    }
    let task = open.and_then(|one| task(inbox, one, around));
    let detail = match open {
        Some(one) if one.row.data.access.is_some() => {
            let at = order
                .iter()
                .position(|one| Some(one) == inbox.open.as_ref());
            let place = (at.unwrap_or(0), if at.is_some() { order.len() } else { 0 });
            let link = task.as_ref().map(|task| match task {
                Task::Make(_) => TaskLink::Make,
                Task::Open(..) => TaskLink::Open("Open task".to_owned()),
            });
            let message = message(inbox, p, one, &when, place, (ready, link));
            page::Detail::Message(Box::new(message))
        }
        Some(one) => page::Detail::Summary(Box::new(summary(p, one, &when))),
        None => page::Detail::Nothing(nothing_open()),
    };

    let filter = |first: &str, rest: Vec<String>, chosen: Option<usize>| page::Filter {
        options: std::iter::once(first.to_owned()).chain(rest).collect(),
        chosen: chosen.map_or(0, |at| at + 1),
    };
    let account = inbox
        .account
        .as_ref()
        .and_then(|name| accounts.iter().position(|one| one == name));
    let source = inbox
        .source
        .and_then(|service| sources.iter().position(|one| *one == service));
    let list = page::List {
        searching: inbox.search.is_some(),
        accounts: filter("All accounts", accounts.clone(), account),
        sources: filter(
            "All sources",
            sources.iter().map(|one| one.label().to_owned()).collect(),
            source,
        ),
        managing: false,
        mailbox,
        compose: !mail.is_empty(),
        trouble: checks
            .iter()
            .filter_map(|one| trouble(one.computer, one.check))
            .collect(),
        // A phone has no profile or folder of a computer's check.
        recovery: Vec::new(),
        groups,
        nothing,
        nobody,
        summary: !all.is_empty(),
    };
    let open = open.map(|one| one.row);
    Shown {
        page: page::Inbox {
            narrow: true,
            phone: true,
            geni: false,
            window: ui.ctx().content_rect().size(),
            reading: open.is_some(),
            list,
            detail,
        },
        order,
        accounts,
        sources,
        mail,
        open,
        task,
    }
}

fn nothing_open() -> page::Nothing {
    page::Nothing {
        title: "Nothing to show".to_owned(),
        words: "Choose another view or search all messages.".to_owned(),
        offer: None,
    }
}

/// What the list says without messages.
fn nothing(
    mailbox: Mailbox,
    all: usize,
    searches: bool,
    hidden: bool,
    setup: bool,
) -> page::Nothing {
    let others = "Other conversations are still in All.";
    let (title, words) = if hidden {
        (
            "No matches in this view",
            "Matching conversations are in All.",
        )
    } else if searches {
        ("No messages found", "Try a different word or account.")
    } else if all == 0 {
        (
            "No messages yet",
            "Your agents put what needs you here after each check.",
        )
    } else {
        match mailbox {
            Mailbox::Later => ("Nothing snoozed", others),
            Mailbox::Handled => ("Nothing handled yet", others),
            Mailbox::Priority | Mailbox::All => ("You’re caught up", others),
        }
    };
    let offer = if hidden {
        Some(("Show matching messages", InboxAction::ShowMatches))
    } else if setup && all == 0 {
        Some(("Set up email with Geni", InboxAction::Find))
    } else if searches || all > 0 && mailbox != Mailbox::All {
        Some(("See all messages", InboxAction::ShowAll))
    } else {
        None
    };
    page::Nothing {
        title: title.to_owned(),
        words: words.to_owned(),
        offer: offer.map(|(words, action)| (words.to_owned(), action)),
    }
}

/// All that a computer shares of a message that this phone may not open.
fn summary(p: &Palette, one: &One<'_>, when: &Here) -> page::Summary {
    let item = one.row.data;
    let label = page::kind(one.service).1;
    let parts = [
        item.sender.clone().unwrap_or_else(|| label.to_owned()),
        item.channel.clone().unwrap_or_else(|| label.to_owned()),
        when.when(one.row.data.received.or(one.row.timestamp())),
    ];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    let host = one.row.host.name;
    page::Summary {
        account: named(p, &one.account),
        subject: item.title.clone(),
        meta: parts.join(" · "),
        words: item.next.clone(),
        note: format!(
            "To open the conversation or reply, enable Allow Inbox conversations on {host}."
        ),
    }
}

/// What someone can do about a task for the open message: open the one that it
/// has, or make one. None while its computer didn't answer.
fn task(inbox: &Inbox, one: &One<'_>, around: &Around<'_>) -> Option<Task> {
    let (item, host) = (one.row.data, one.row.host.id);
    let access = item.access.as_ref()?;
    let view = inbox.talk.view()?;
    if let Some(id) = view.task.filter(|id| (around.has_task)(host, *id)) {
        return Some(Task::Open(host.to_owned(), id));
    }
    // Only an update of a source can become a task.
    access.target.update.as_ref()?;
    Some(Task::Make(Box::new(Origin {
        host: host.to_owned(),
        access: access.clone(),
        subject: item.title.clone(),
        symbol: page::kind(one.service).0,
        account: one.account.clone(),
        suggestion: togle_native_reach::inbox_suggestion_key(item, host),
        taken: item.added || view.task.is_some(),
    })))
}

/// The new task that the conversation about a message offers. None when the
/// message has one, or when nobody can make one here.
pub(super) fn new_task(inbox: &Inbox, row: &Item<'_>, around: &Around<'_>) -> Option<Box<Origin>> {
    let service = row.service();
    let one = One {
        row,
        service,
        account: account(&row.data.source, service),
        part: part(row.data),
    };
    match task(inbox, &one, around)? {
        Task::Make(origin) => (!origin.taken).then_some(origin),
        Task::Open(..) => None,
    }
}

fn message(
    inbox: &mut Inbox,
    p: &Palette,
    one: &One<'_>,
    when: &Here,
    (place, count): (usize, usize),
    (ready, task): (bool, Option<TaskLink>),
) -> page::Message {
    let item = one.row.data;
    let host = one.row.host.name;
    let (symbol, label) = page::kind(one.service);
    let (thing, home) = page::thing(one.service);
    let view = inbox.talk.view();
    let paper = inbox.papers.entry(key(one.row)).or_default();
    if let Some(view) = view {
        paper.follow(view);
    }
    let can_ask = view.is_some_and(|view| view.can_ask);
    let unavailable = view.is_some_and(|view| !view.can_ask);
    let sender = item.sender.as_deref();
    let line = if one.service == Some(Service::Email) {
        let facts = [
            ("From", item.sender.clone()),
            ("To", Some(format!("your {} account", one.account))),
            ("Due", item.due.as_deref().map(|words| when.due(words))),
            (
                "Checked",
                Some(when.when(one.row.data.received.or(one.row.timestamp())))
                    .filter(|at| !at.is_empty()),
            ),
        ];
        let details = facts
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_owned(), value?)))
            .collect();
        Line::To {
            address: format!("your {} account", one.account),
            details,
            open: inbox.details,
        }
    } else {
        let words = match &item.channel {
            Some(channel) => format!("{label} · {channel}"),
            None => label.to_owned(),
        };
        Line::Channel(page::Source { symbol, words })
    };
    let words = page::replies(one.service, sender, item.channel.as_deref());
    let drafting = if paper.drafting.is_some() || inbox.talk.asks() {
        Drafting::Busy
    } else if can_ask && ready {
        Drafting::Ready
    } else {
        Drafting::Off
    };
    // The card offers to make a task. The bar at the top has what the card
    // doesn't.
    let (offer, task) = match task {
        Some(TaskLink::Make) if !unavailable => (Some(TaskLink::Make), None),
        task => (None, task),
    };
    let card = if unavailable {
        Card::Unavailable(format!(
            "Geni is unavailable on {host}. You can still write a reply."
        ))
    } else {
        Card::Said(Said {
            words: item.next.clone(),
            task: offer,
        })
    };
    let mut notices = Vec::new();
    if let Some(words) = view.and_then(|view| view.notice.clone()) {
        notices.push(page::Notice {
            words,
            actions: Vec::new(),
        });
    }
    if paper.other.is_some() {
        notices.push(page::Notice {
            words: "Another device changed this draft.".to_owned(),
            actions: vec![
                ("Use that one".to_owned(), InboxAction::Keep(false)),
                ("Keep mine".to_owned(), InboxAction::Keep(true)),
            ],
        });
    }
    if let Some(words) = &paper.suggested {
        notices.push(page::Notice {
            words: format!("Geni suggests: “{words}”"),
            actions: vec![
                ("Replace my draft".to_owned(), InboxAction::Suggestion(true)),
                ("Keep mine".to_owned(), InboxAction::Suggestion(false)),
            ],
        });
    }
    if paper.locked {
        notices.push(page::Notice {
            words: format!("The draft on {host} has text that stays there. Change it there."),
            actions: Vec::new(),
        });
    }
    if paper.too_long() {
        notices.push(page::Notice {
            words: "This draft is too long to share with your other devices.".to_owned(),
            actions: Vec::new(),
        });
    }
    let keeps = view.is_some_and(|view| view.note.is_some());
    page::Message {
        place,
        count,
        subject: item.title.clone(),
        account: named(p, &one.account),
        thread: (!unavailable && view.is_some()).then_some(false),
        face: sender.map_or(Face::Service(symbol), Face::of),
        name: sender.unwrap_or(label).to_owned(),
        time: when.when(one.row.data.received.or(one.row.timestamp())),
        line,
        text: Vec::new(),
        signed: false,
        notices,
        card: Some(card),
        note: Some((
            Symbol::Info,
            format!("This is your agent’s summary. The full {thing} stays in {home}."),
        )),
        reply: Some(page::Reply {
            target: words.target,
            to: words.to,
            hint: words.hint,
            review: words.review,
            open: paper.open || !paper.reply.trim().is_empty(),
            drafting,
        }),
        snoozed: keeps.then(|| snoozed(item)),
        handled: view.is_some().then_some(item.handled),
        task,
    }
}
