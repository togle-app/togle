//! The answers that need no model. They come from what the window knows in
//! this frame, so they change while someone reads them.
use super::{Act, Destination, Drawing, Geni, alerts::Alert, context::Where, talk::Parts};
use crate::{
    geni::facts::{Around, Item, Thing, symbol},
    services::{Reader, Standing},
    tasks::{Listed, TaskTab, TaskTarget},
};
use assistant::{ASLEEP, CONNECT_BOTH, Known, Receipt, TaskList, Tools};
use eframe::egui::Id;
use togle_native_terminal::{
    pages::{
        computers::Computer,
        geni::{
            Account, Button, End, Mark, Part, Problem, Row, Service as Reached, Step, plain,
            updates,
        },
    },
    ui::{AgentMark, Symbol, assistant},
    view::{self, Look, State},
};

const BRIEF: &str = "Send me a weekday brief";
/// The rows of a list that has a page of its own.
const ROWS: usize = 6;

/// What some agent fills for a person. Until the schedules are known, nothing
/// is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Reads {
    pub inbox: bool,
    pub calendar: bool,
}

pub(super) fn reads(near: &Around) -> Reads {
    let Some(readers) = &near.readers else {
        return Reads {
            inbox: true,
            calendar: true,
        };
    };
    let any = |inbox| readers.iter().any(|one| one.service.is_inbox() == inbox);
    Reads {
        inbox: any(true),
        calendar: any(false) || near.calendars,
    }
}

impl Geni {
    /// The answer to a question of the window. `time` belongs to its form.
    pub(super) fn local<'a>(
        &self,
        draw: &Drawing<'_>,
        known: &Known,
        turn: Id,
        time: Option<&'a mut String>,
    ) -> Parts<'a> {
        let near = draw.around.around;
        let facts = &near.facts;
        let mut parts = match known {
            Known::Attention => return self.today(draw, turn),
            Known::Letters if !reads(near).inbox => return self.connection(draw, Tools::Inbox),
            Known::Agenda if !reads(near).calendar => {
                return self.connection(draw, Tools::Calendar);
            }
            Known::Connect(tools) => return self.connection(draw, *tools),
            Known::Briefing => return self.briefing(draw, time),
            Known::Letters => {
                let title = match self.place_of(near) {
                    Where::Inbox => "Inbox priorities".to_owned(),
                    _ => facts.date.clone(),
                };
                let mut parts = vec![Part::Title(title)];
                parts.extend(letters(&facts.letters));
                parts.push(open_inbox(facts.letters.first()));
                parts
            }
            Known::Agenda => {
                let mut parts = vec![Part::Title(facts.date.clone())];
                parts.extend(events(&facts.events, usize::MAX));
                parts
            }
            Known::Work => return self.work_now(draw),
            Known::Tools => return tools(near),
            Known::Terminal => {
                let new = Act::go(Destination::Thing(Thing::NewTerminal));
                let words = "Open a shell directly or choose a session to continue.";
                let mut parts = vec![
                    plain(words),
                    Part::Button(
                        Button::new(Look::Soft, "New terminal", new).lead(Symbol::Terminal),
                    ),
                ];
                parts.extend(facts.sessions.iter().take(5).map(|item| row(item, false)));
                return parts;
            }
            Known::Computer(name) => return computer(&facts.computers, name),
            Known::Updates(_) => {
                return updates(facts.sessions.iter().map(|item| result(item, false)));
            }
            Known::Goal(words) => return goal(words),
            Known::Reply(name) => return replies(&facts.letters, name),
            // The window opens the conversation by itself when it can.
            Known::Prepare | Known::NextMeeting => return meetings(&facts.events),
            Known::Sources => return sources(near),
            Known::TaskReview | Known::TaskExplain | Known::TaskUpcoming => {
                return near.tasks.as_ref().map_or_else(
                    || vec![plain("Open Tasks to see that list.")],
                    |list| tasks(known, list),
                );
            }
            Known::TaskGuard => return guard(near),
            Known::Asleep => return asleep(),
            Known::Todos { ask, .. } => return self.todo_parts(*ask),
            Known::Scheduled(outcome) => return scheduled(outcome),
        };
        parts.push(connected_tools());
        parts
    }

    /// What became of a request about the to-dos.
    fn todo_parts<'a>(&self, ask: u32) -> Parts<'a> {
        let answer = self.todos.answer(ask);
        let mut parts: Parts<'a> = answer.lines.into_iter().map(plain).collect();
        let open = answer.open.map(|task| {
            let thing = Thing::Task(TaskTarget::Local(task));
            let open = Act::go(Destination::Thing(thing));
            Button::new(Look::Soft, "Open task", open)
        });
        let stop = || Button::new(Look::Text, "Stop after this task", Act::StopTodos);
        let buttons: Vec<_> = open.into_iter().chain(answer.stops.then(stop)).collect();
        if !buttons.is_empty() {
            parts.push(Part::Buttons(buttons));
        }
        parts
    }

    /// Everything that needs someone now, and what comes next today.
    fn today<'a>(&self, draw: &Drawing<'_>, turn: Id) -> Parts<'a> {
        let near = draw.around.around;
        let facts = &near.facts;
        let has = reads(near);
        let mut parts = Vec::new();
        if let Some(account) = self.start.connected(turn) {
            parts.push(Part::Ready(format!("{account} tools ready")));
        }
        parts.push(Part::Title(facts.date.clone()));
        let waiting = self.waiting(draw);
        let calm = waiting.is_empty();
        if !calm {
            parts.push(plain("Agent questions and reviews"));
            parts.extend(waiting);
        }
        // Waiting tasks show without a question about accounts.
        if !has.inbox && !has.calendar {
            if calm {
                return unconnected();
            }
            parts.push(connected_tools());
            return parts;
        }
        if has.inbox {
            parts.extend(letters(&facts.letters));
        }
        if has.calendar {
            parts.extend(events(&facts.events, 2));
        }
        if has.inbox {
            parts.push(open_inbox(facts.letters.first()));
        }
        parts.push(connected_tools());
        let connect = |words: &str, tool: &str| {
            let press = Act::Say(format!("Connect my {tool}"));
            Part::Button(Button::new(Look::Text, words, press))
        };
        match (has.inbox, has.calendar) {
            (true, false) => parts.push(connect("Connect calendar", "calendar")),
            (false, true) => parts.push(connect("Connect inbox", "inbox")),
            _ => parts.push(Part::Step(Step {
                words: "Make this a morning brief".to_owned(),
                symbol: Symbol::ArrowRight,
                size: 14.,
                press: Act::Say(BRIEF.to_owned()),
            })),
        }
        parts
    }

    /// Tasks and agents that wait. A session that a task already names is
    /// there once.
    fn waiting<'a>(&self, draw: &Drawing<'_>) -> Parts<'a> {
        let facts = &draw.around.around.facts;
        let mut rows: Parts<'a> = facts.waiting.iter().map(|item| row(item, false)).collect();
        let host = draw.around.paired.computer();
        for (alert, notice) in self.alerts(draw.around.names, host) {
            let Alert::Agent(id) = &alert else { continue };
            if facts.covered.contains(&id.session) {
                continue;
            }
            rows.push(Part::Row(Row {
                mark: Mark::State(State::Waiting, view::phase(id.session)),
                title: notice.title,
                strong: false,
                detail: notice.detail,
                end: End::Arrow(17.),
                press: Act::Alert(alert),
            }));
        }
        rows.truncate(ROWS + 2);
        rows
    }

    /// The agents that work or wait, and what starts by the clock.
    fn work_now<'a>(&self, draw: &Drawing<'_>) -> Parts<'a> {
        let facts = &draw.around.around.facts;
        let mut words = format!("{} working · {} need input", facts.working, facts.asking);
        if facts.left > 0 {
            words.push_str(&format!(" · {} waiting", facts.left));
        }
        if facts.offline > 0 {
            words.push_str(&format!(" · {} offline", facts.offline));
        }
        let mut parts = vec![plain(words)];
        parts.extend(facts.agents.iter().take(5).map(|item| row(item, true)));
        parts.extend(facts.routines.iter().map(|item| row(item, false)));
        let usage = Button::new(Look::Text, "View agent usage", Act::go(Destination::Usage));
        parts.push(Part::Button(usage));
        parts
    }
}

/// The conversations that a reply could go to.
fn replies<'a>(letters: &[Item], name: &str) -> Parts<'a> {
    if letters.is_empty() {
        let words = match name {
            "" => "You’re caught up on priority messages.",
            _ => {
                "I couldn’t find that person in the available conversations. Choose a message in Inbox."
            }
        };
        let all = Button::new(Look::Text, "All messages", Act::go(Destination::Inbox));
        return vec![plain(words), Part::Button(all)];
    }
    let mut parts = vec![plain("Which conversation should I use?")];
    parts.extend(
        letters
            .iter()
            .take(ROWS)
            .map(|item| about(item, "Draft a reply")),
    );
    let all = Button::new(Look::Text, "All messages", Act::go(Destination::Inbox));
    parts.push(Part::Button(all));
    parts
}

/// The meetings of today, to prepare one.
fn meetings<'a>(events: &[Item]) -> Parts<'a> {
    let words = match events.is_empty() {
        true => "No meetings on that day.",
        false => "Which meeting should I prepare?",
    };
    let mut parts = vec![plain(words)];
    let rows = events.iter().take(ROWS);
    parts.extend(rows.map(|item| about(item, "Prepare me for this meeting")));
    let all = Button::new(Look::Text, "All meetings", Act::go(Destination::Meetings));
    parts.push(Part::Button(all));
    parts
}

/// A row that opens the conversation about it and asks these words there.
fn about<'a>(item: &Item, words: &str) -> Part<'a, Act> {
    let (mark, detail) = match &item.mark {
        Mark::Face(letters, tone) => (Mark::Choice(letters.clone(), *tone), item.detail.clone()),
        Mark::Time(time) => (
            Mark::Icon(Symbol::Calendar2),
            format!("{time} · {}", item.detail),
        ),
        mark => (mark.clone(), item.detail.clone()),
    };
    Part::Row(Row {
        mark,
        title: item.title.clone(),
        strong: false,
        detail,
        end: End::Arrow(15.),
        press: Act::About(item.opens.clone(), words.to_owned()),
    })
}

/// Who reads the inbox, and where to check that it still can.
fn sources<'a>(near: &Around) -> Parts<'a> {
    let readers = near.readers.as_deref().unwrap_or_default();
    let mut parts = vec![Part::Title("Inbox sources".to_owned())];
    let mut accounts: Vec<(&str, Vec<&str>)> = Vec::new();
    for reader in readers.iter().filter(|one| one.service.is_inbox()) {
        let service = reader.service.label();
        match accounts
            .iter_mut()
            .find(|(name, _)| *name == reader.account)
        {
            Some((_, services)) if services.contains(&service) => {}
            Some((_, services)) => services.push(service),
            None => accounts.push((&reader.account, vec![service])),
        }
    }
    if accounts.is_empty() {
        parts.push(Part::Small("No agent reads an account yet.".to_owned()));
    }
    let rows = accounts
        .into_iter()
        .map(|(account, services)| (account.to_owned(), services.join(", ")));
    parts.push(Part::Inputs(rows.collect()));
    let check = Button::new(Look::Soft, "Check status", Act::go(Destination::Inbox));
    parts.push(Part::Button(check.lead(Symbol::Clock)));
    parts
}

/// What the list beside the panel holds.
fn tasks<'a>(known: &Known, list: &Listed) -> Parts<'a> {
    let open_one = list.selected.as_deref();
    let (items, empty, summary) = match (known, list.tab) {
        (Known::TaskExplain, tab) => {
            let items = match tab {
                TaskTab::Suggested => &list.suggestions,
                TaskTab::Scheduled => &list.schedules,
                TaskTab::All => &list.open,
            };
            let one = items.iter().find(|item| Some(&*item.title) == open_one);
            let Some(one) = one else {
                return vec![plain("That item is no longer in this view.")];
            };
            let mut parts = vec![row(one, true)];
            parts.push(plain(match tab {
                TaskTab::Suggested => format!("Source · {}", one.detail),
                _ => "Open this schedule to review its settings.".to_owned(),
            }));
            return parts;
        }
        (Known::TaskUpcoming, _) => (
            &list.schedules,
            "No active schedules in this view.",
            "Upcoming runs, earliest first.",
        ),
        (_, TaskTab::All) => (
            &list.open,
            "No open computer tasks in this view.",
            "Tasks that need input or review come first.",
        ),
        (_, TaskTab::Suggested) => (
            &list.suggestions,
            "No suggestions to review.",
            "Add the ones you want to do. I’ll wait for you to start them.",
        ),
        (_, TaskTab::Scheduled) => (
            &list.schedules,
            "Nothing scheduled yet.",
            "You can review timing and results in each schedule.",
        ),
    };
    if items.is_empty() {
        return vec![plain(empty)];
    }
    let mut parts = vec![plain(summary)];
    parts.extend(items.iter().take(ROWS).map(|item| row(item, true)));
    parts
}

/// Why nothing started while the list shows only a part.
fn guard<'a>(near: &Around) -> Parts<'a> {
    let words = match near.tasks.as_ref().map(|list| list.tab) {
        Some(TaskTab::Suggested) => "Add a suggestion to All before asking me to work on it.",
        Some(TaskTab::Scheduled) => {
            "Choose a task in All to start work. Your schedules are unchanged."
        }
        _ => {
            "Nothing started. Choose a computer task or clear the filters before delegating. Private phone tasks stay on your phone."
        }
    };
    let all = Act::go(Destination::TaskList(TaskList::All));
    vec![
        plain(words),
        Part::Button(Button::new(Look::Soft, "Show all tasks", all)),
    ]
}

/// `.g-result` of something that the window knows.
fn row<'a>(item: &Item, strong: bool) -> Part<'a, Act> {
    Part::Row(result(item, strong))
}

fn result(item: &Item, strong: bool) -> Row<Act> {
    let size = match item.mark {
        Mark::State(..) if !strong => 17.,
        _ => 14.,
    };
    Row {
        mark: item.mark.clone(),
        title: item.title.clone(),
        strong: strong || matches!(item.mark, Mark::Face(..)),
        detail: item.detail.clone(),
        end: End::Arrow(size),
        press: Act::go(Destination::Thing(item.opens.clone())),
    }
}

fn letters<'a>(items: &[Item]) -> Parts<'a> {
    let words = match items.len() {
        0 => "You’re caught up on priority messages.".to_owned(),
        1 => "One message needs a reply.".to_owned(),
        count => format!("{count} messages need a reply."),
    };
    let rows = items.iter().take(ROWS).map(|item| row(item, true));
    [plain(words)].into_iter().chain(rows).collect()
}

fn events<'a>(items: &[Item], most: usize) -> Parts<'a> {
    let words = if items.is_empty() {
        "Nothing else on your connected calendars today."
    } else {
        "On your calendar"
    };
    let rows = items.iter().take(most).map(|item| row(item, false));
    [plain(words)].into_iter().chain(rows).collect()
}

/// Nothing waits and no account is connected.
fn unconnected<'a>() -> Parts<'a> {
    let words = "Connect Inbox and Calendar";
    let connect = Button::new(Look::Text, words, Act::Say(words.to_owned()));
    vec![
        plain("No task needs your input right now."),
        Part::Button(connect.lead(Symbol::Plug)),
    ]
}

fn open_inbox<'a>(first: Option<&Item>) -> Part<'a, Act> {
    let press = first.map_or_else(
        || Act::go(Destination::Inbox),
        |item| Act::go(Destination::Thing(item.opens.clone())),
    );
    let button = Button::new(Look::Soft, "Open inbox", press);
    Part::Button(button.tail(Symbol::ArrowRight, 14.))
}

fn connected_tools<'a>() -> Part<'a, Act> {
    let press = Act::go(Destination::Accounts);
    let button = Button::new(Look::Text, "Connected tools", press);
    Part::Button(button.lead(Symbol::Plug))
}

/// Who reaches the accounts now.
fn tools<'a>(near: &Around) -> Parts<'a> {
    let readers = near.readers.as_deref().unwrap_or_default();
    let mut parts = vec![
        Part::Title("Connected tools".to_owned()),
        plain(
            "One agent can handle email, Slack, Jira and calendar through its MCP tools. Choose which tools it uses for each account.",
        ),
    ];
    if readers.is_empty() {
        let words = match (&near.readers, near.calendars) {
            (None, _) => "Reading your connections…",
            (_, true) => "Your calendar signs in directly. No agent reads an account yet.",
            _ => "No agent reads an account yet.",
        };
        parts.push(Part::Small(words.to_owned()));
    } else {
        parts.push(Part::Agents(groups(readers, |_| true)));
    }
    let find = Act::Say(CONNECT_BOTH.to_owned());
    parts.push(Part::Button(
        Button::new(Look::Soft, "Use one agent", find).lead(Symbol::Plug),
    ));
    let manage = Act::go(Destination::Accounts);
    parts.push(Part::Button(Button::new(Look::Text, "Manage", manage)));
    parts
}

/// The accounts with the agents that reach them, the way the page draws them.
pub(super) fn groups(readers: &[Reader], wanted: impl Fn(&Reader) -> bool) -> Vec<Account<Act>> {
    let mut accounts: Vec<Account<Act>> = Vec::new();
    for reader in readers.iter().filter(|reader| wanted(reader)) {
        let place = accounts.iter().position(|one| one.name == reader.account);
        let place = place.unwrap_or_else(|| {
            accounts.push(Account {
                name: reader.account.clone(),
                agents: Vec::new(),
                problems: Vec::new(),
            });
            accounts.len() - 1
        });
        let account = &mut accounts[place];
        let press = Act::go(Destination::Thing(reader.thing()));
        let trouble = match &reader.standing {
            Standing::Trouble(words) => Some(first_sentence(words).to_owned()),
            Standing::Away => Some(format!("{} is offline", reader.host)),
            _ => None,
        };
        if let Some(words) = trouble {
            account.problems.push(Problem {
                symbol: symbol(reader.service),
                words: format!("{} · {words}", reader.service.label()),
                press: press.clone(),
            });
        }
        let name = match reader.agent {
            Some(agent) => format!("{} · {}", agent.label(), reader.host),
            None => reader.host.clone(),
        };
        let mut tool = reader.service.label().to_owned();
        if reader.standing == Standing::Checking {
            tool.push_str(" · Checking…");
        }
        if let Some(agent) = account.agents.iter_mut().find(|one| one.name == name) {
            agent.tools = format!("{} · {tool}", agent.tools);
        } else {
            account.agents.push(Reached {
                mark: match reader.agent {
                    Some(agent) => AgentMark::from(agent),
                    None => AgentMark::of("", &reader.host),
                },
                name,
                tools: tool,
                press,
            });
        }
    }
    accounts
}

fn goal<'a>(words: &str) -> Parts<'a> {
    let review = Button::new(Look::Primary, "Review plan", Act::Plan(words.to_owned()));
    vec![
        Part::Title("Proposed steps".to_owned()),
        plain("1. Prepare a local change.\n2. Ask another agent to review it."),
        plain("I’ll suggest a plan for you to review before work starts. Nothing will be sent."),
        Part::Button(review.lead(Symbol::Branch)),
    ]
}

fn first_sentence(words: &str) -> &str {
    words
        .split_once(". ")
        .map_or(words, |(first, _)| first)
        .trim_end_matches('.')
}

/// Explaining a limit never creates a schedule or calls an agent.
fn asleep<'a>() -> Parts<'a> {
    let schedules = Act::go(Destination::Scheduled);
    let devices = Act::go(Destination::Devices);
    vec![
        plain(format!(
            "This computer can’t check anything while it sleeps. {}",
            ASLEEP[0]
        )),
        plain(ASLEEP[1]),
        Part::Buttons(vec![
            Button::new(Look::Soft, "View schedules", schedules),
            Button::new(Look::Text, "View devices", devices),
        ]),
    ]
}

/// What stops while this computer is off.
fn computer<'a>(computers: &[Computer], name: &str) -> Parts<'a> {
    let same = |one: &&Computer| one.name.to_lowercase() == name.to_lowercase();
    let Some(one) = computers.iter().find(same) else {
        let all = Button::new(Look::Soft, "View devices", Act::go(Destination::Devices));
        return vec![
            plain(format!("None of your computers is called {name}.")),
            Part::Button(all.lead(Symbol::Both)),
        ];
    };
    let standing = if one.online { "Online" } else { "Offline" };
    let mut parts = vec![
        Part::Title(format!("{} · {standing}", one.name)),
        plain(
            "While this computer is offline, remote input and these checks are unavailable. Your other computers can keep working.",
        ),
    ];
    parts.extend(one.accounts.iter().map(|(service, words)| {
        Part::Row(Row {
            mark: Mark::Icon(symbol(*service)),
            title: words.clone(),
            strong: false,
            detail: String::new(),
            end: End::Arrow(17.),
            press: Act::go(Destination::Thing(Thing::Account(*service))),
        })
    }));
    parts.extend(one.routines.iter().cloned().map(Part::Small));
    let count = one.agents.iter().filter(|agent| agent.active()).count();
    let words = if count == 1 {
        "active session"
    } else {
        "active sessions"
    };
    parts.push(plain(format!("{count} {words}")));
    let view = Act::go(Destination::Thing(Thing::Device(one.key())));
    parts.push(Part::Button(
        Button::new(Look::Soft, "View device", view).lead(Symbol::Both),
    ));
    parts
}

/// What became of a request to schedule something.
fn scheduled<'a>(outcome: &Result<Box<Receipt>, String>) -> Parts<'a> {
    let receipt = match outcome {
        Ok(receipt) => receipt,
        Err(problem) => return vec![plain(problem.clone())],
    };
    let title = Part::Title(receipt.title.clone());
    let mut parts = vec![title, plain(receipt.line.clone())];
    if let Some(job) = receipt.job {
        let view = Act::go(Destination::Thing(Thing::Job(job)));
        parts.push(Part::Button(Button::new(Look::Soft, "View schedule", view)));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sleep_answer_only_offers_navigation() {
        let answer = asleep();
        let [Part::Words(_), Part::Words(_), Part::Buttons(buttons)] = answer.as_slice() else {
            panic!("Expected an explanation and navigation");
        };
        let actions: Vec<_> = buttons.iter().map(|button| button.press.clone()).collect();
        assert_eq!(
            actions,
            [
                Act::go(Destination::Scheduled),
                Act::go(Destination::Devices)
            ]
        );
    }
}
