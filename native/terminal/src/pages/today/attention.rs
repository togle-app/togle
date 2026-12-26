//! What the Today page lists as a request: its words, its buttons and what
//! each button does. The keys of tasks and letters belong to the caller.
use super::{
    Answer, Mark, Request,
    heard::{Heard, Said, Wants},
};
use crate::{
    pages::computers::{Agent, Computer, Place},
    view::{Look, State, face_of, initials},
};
use togle_session::{Service, planner::agenda::Clock};

/// What a button of a request does.
#[derive(Clone, Debug, PartialEq)]
pub enum Press<T, L> {
    Say(Place, Said),
    Task(T),
    Agent(Place),
    Letter(L),
    /// Asks Geni for this.
    Geni(String),
    Devices,
    /// The page of the accounts that an agent can't reach.
    Accounts(Service),
}

pub struct Entry<T, L> {
    pub request: Request,
    /// One for each button.
    pub presses: Vec<Press<T, L>>,
    /// The agent whose words the open request shows.
    pub place: Option<Place>,
    /// An agent waits for an answer.
    pub waits: bool,
    /// The card of its goal shows it, so the list does not.
    pub carded: bool,
}

/// A task that someone has to answer or look at.
pub struct Pending<T> {
    /// Differs from the one of every other task.
    pub name: String,
    pub target: T,
    pub title: String,
    /// The computer that has it. None is the one that shows the page.
    pub computer: Option<String>,
    /// That computer does not answer now.
    pub offline: bool,
    /// The agent that works on it.
    pub place: Option<Place>,
    /// What the agent and its account are called, on a paired computer.
    pub account: Option<String>,
    /// The agent asks something. Without that its work is ready for review.
    pub waits: bool,
    /// It is a step of a goal that shows as a card.
    pub carded: bool,
}

/// An agent of an account that can't do its work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Differs from the one of every other problem.
    pub name: String,
    pub account: String,
    pub services: Vec<Service>,
    /// The program that it runs, empty when its computer does not say.
    pub agent: String,
    pub host: String,
    /// Its computer is offline.
    pub offline: bool,
    /// What is wrong and what helps.
    pub text: String,
}

/// One thing in the Inbox that waits for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letter<L> {
    /// Differs from the one of every other letter.
    pub name: String,
    pub key: L,
    pub title: String,
    /// The sender, when known.
    pub who: Option<String>,
    /// A Slack channel or the key of a Jira issue, when known.
    pub place: Option<String>,
    pub account: String,
    pub service: Service,
    pub due: Option<String>,
    /// The summary that the opened item starts with.
    pub text: String,
}

/// Everything that can wait for a person.
pub struct Waiting<'a, T, L> {
    pub computers: &'a [Computer],
    pub tasks: Vec<Pending<T>>,
    pub problems: Vec<Problem>,
    pub letters: Vec<Letter<L>>,
}

/// What the page knows about its agents.
pub trait Ears {
    fn heard(&self, place: &Place) -> Option<&Heard>;
    /// Why the last answer to this one did not arrive.
    fn trouble(&self, place: &Place) -> Option<&str>;
    /// Someone answered this one a moment ago. It comes back when the agent
    /// asks the next thing, or when it still waits after a while.
    fn answered(&self, place: &Place) -> bool;
}

/// Agents that ask come first, then accounts that don't work, then letters,
/// and work to review last.
pub fn entries<T: Clone, L: Clone>(
    waiting: Waiting<'_, T, L>,
    ears: &impl Ears,
) -> Vec<Entry<T, L>> {
    let computers = waiting.computers;
    let (asks, reviews): (Vec<_>, Vec<_>) = waiting.tasks.into_iter().partition(|task| task.waits);
    let known: Vec<_> = asks.iter().filter_map(|task| task.place.as_ref()).collect();
    let mut rows: Vec<_> = asks
        .iter()
        .map(|task| of_task(task, computers, ears))
        .collect();
    let many = computers.len() > 1;
    for computer in computers {
        let agents = computer.agents.iter();
        let alone = agents
            .filter(|agent| agent.state == State::Waiting && !known.contains(&&agent.place))
            .map(|agent| of_agent(computer, many, agent, ears));
        rows.extend(alone);
    }
    rows.extend(waiting.problems.iter().map(of_problem));
    rows.extend(waiting.letters.iter().map(of_letter));
    let reviews = reviews.iter();
    rows.extend(reviews.map(|task| of_task(task, computers, ears)));
    rows.retain(|row| !row.waits || row.place.as_ref().is_none_or(|p| !ears.answered(p)));
    rows
}

fn joined(parts: impl IntoIterator<Item = Option<String>>) -> String {
    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

fn of_task<T: Clone, L>(
    task: &Pending<T>,
    computers: &[Computer],
    ears: &impl Ears,
) -> Entry<T, L> {
    let place = &task.place;
    let agents = || computers.iter().flat_map(|computer| &computer.agents);
    let agent = agents().find(|agent| Some(&agent.place) == place.as_ref());
    let state = if task.waits {
        State::Waiting
    } else {
        State::Ready
    };
    // With one computer there is nothing to tell apart.
    let computer = task
        .computer
        .clone()
        .or_else(|| Some(computers.first()?.name.clone()))
        .filter(|_| computers.len() > 1);
    let account = agent.and_then(|agent| agent.account.clone());
    let detail = joined([
        computer,
        account
            .or_else(|| Some(agent?.maker.clone()))
            .or_else(|| task.account.clone()),
        Some(
            if task.offline {
                "Offline"
            } else {
                state.name()
            }
            .into(),
        ),
    ]);
    let text = Says {
        agent,
        place: place.as_ref(),
        waits: task.waits,
        offline: task.offline,
    };
    let (text, danger, wants) = text.read(ears);
    let mut keys = Keys::new(!task.offline);
    if let Some(place) = place {
        keys.answers(place, wants);
    }
    keys.leads(
        if task.waits {
            "Open task"
        } else {
            "Review task"
        },
        Press::Task(task.target.clone()),
    );
    if let (Some(place), false) = (place, keys.answered) {
        keys.add(Look::Quiet, "Open agent", Press::Agent(place.clone()));
    }
    Entry {
        request: Request {
            key: format!("task-{}", task.name),
            mark: Mark::State(state),
            title: task.title.clone(),
            detail,
            check: None,
            text,
            problem: if task.offline {
                Some("Reconnect to answer this request.".into())
            } else {
                danger
            },
            proof: None,
            buttons: keys.buttons,
        },
        presses: keys.presses,
        place: place.clone(),
        waits: task.waits,
        carded: task.carded,
    }
}

/// An agent that asks something and works on no task.
fn of_agent<T, L>(computer: &Computer, many: bool, agent: &Agent, ears: &impl Ears) -> Entry<T, L> {
    let says = Says {
        agent: Some(agent),
        place: Some(&agent.place),
        waits: true,
        offline: false,
    };
    let (text, danger, wants) = says.read(ears);
    let mut keys = Keys::new(true);
    keys.answers(&agent.place, wants);
    if !keys.opens {
        keys.leads("Open agent", Press::Agent(agent.place.clone()));
    }
    let account = agent.account.clone().unwrap_or_else(|| agent.maker.clone());
    Entry {
        request: Request {
            key: format!("agent-{}", agent.place.name()),
            mark: Mark::State(State::Waiting),
            title: agent.title.clone(),
            detail: joined([
                many.then(|| computer.name.clone()),
                Some(account),
                Some(State::Waiting.name().into()),
            ]),
            check: None,
            text,
            problem: danger,
            proof: None,
            buttons: keys.buttons,
        },
        presses: keys.presses,
        place: Some(agent.place.clone()),
        waits: true,
        carded: false,
    }
}

/// The text below a request, from what its agent says.
struct Says<'a> {
    agent: Option<&'a Agent>,
    place: Option<&'a Place>,
    waits: bool,
    offline: bool,
}

impl Says<'_> {
    /// Its words, what is wrong or dangerous about it, and what it takes.
    fn read(&self, ears: &impl Ears) -> (String, Option<String>, Option<Wants>) {
        let (text, danger, wants) = self.said(ears);
        let trouble = self.place.and_then(|place| ears.trouble(place));
        let problem = [trouble.map(str::to_owned), danger];
        let problem = problem.into_iter().flatten().collect::<Vec<_>>().join("\n");
        (text, (!problem.is_empty()).then_some(problem), wants)
    }

    fn said(&self, ears: &impl Ears) -> (String, Option<String>, Option<Wants>) {
        let heard = self.place.and_then(|place| ears.heard(place));
        let maker = self.agent.map_or("The agent", |agent| agent.maker.as_str());
        let own = |words: &str| (words.to_owned(), None, None);
        match heard {
            Some(Heard { text, danger, ask }) if !text.is_empty() => {
                // What an agent asked before is no question once it works on.
                let ask = ask.as_ref().filter(|_| self.waits);
                let wants = ask.map(|ask| ask.wants.clone());
                (text.clone(), danger.clone().filter(|_| self.waits), wants)
            }
            // The first answer is on its way. Its line is already there.
            None if !self.offline && self.agent.is_some_and(|agent| agent.reads) => own("\u{a0}"),
            _ if self.waits => own(&format!("{maker} waits for you in its own window.")),
            _ => own(&format!("{maker} is done with its turn.")),
        }
    }
}

struct Keys<T, L> {
    enabled: bool,
    /// The request can be answered right here.
    answered: bool,
    /// A yes is given in the session, so one of the answers opens it.
    opens: bool,
    buttons: Vec<Answer>,
    presses: Vec<Press<T, L>>,
}

impl<T, L> Keys<T, L> {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            answered: false,
            opens: false,
            buttons: Vec::new(),
            presses: Vec::new(),
        }
    }

    fn add(&mut self, look: Look, words: &str, press: Press<T, L>) {
        // Another page opens even while nobody can answer.
        let enabled = self.enabled || !matches!(press, Press::Say(..));
        self.buttons.push(Answer {
            look,
            words: words.to_owned(),
            leads: false,
            enabled,
        });
        self.presses.push(press);
    }

    /// The answers that the agent takes, the usual one first.
    fn answers(&mut self, place: &Place, wants: Option<Wants>) {
        let mut said = Vec::new();
        match wants {
            Some(Wants::Choice(choices)) => {
                let choices = choices.into_iter().enumerate();
                said.extend(choices.map(|(index, words)| (words, Said::Choice(index))));
            }
            Some(Wants::Decision) => {
                said.push(("Approve".to_owned(), Said::Approve));
                said.push(("Deny".to_owned(), Said::Deny));
            }
            Some(Wants::Refusal) => {
                self.answered = true;
                self.opens = true;
                self.add(Look::Primary, "Open session", Press::Agent(place.clone()));
                let refuse = Press::Say(place.clone(), Said::Deny);
                return self.add(Look::Outline, "Refuse", refuse);
            }
            Some(Wants::Window) | None => {}
        }
        self.answered = !said.is_empty();
        for (index, (words, said)) in said.into_iter().enumerate() {
            let look = if index == 0 {
                Look::Primary
            } else {
                Look::Outline
            };
            self.add(look, &words, Press::Say(place.clone(), said));
        }
    }

    /// The way to the page with everything about it.
    fn leads(&mut self, words: &str, press: Press<T, L>) {
        let look = if self.answered {
            Look::Text
        } else {
            Look::Primary
        };
        self.add(look, words, press);
        if let Some(last) = self.buttons.last_mut() {
            last.leads = true;
        }
    }
}

fn of_problem<T, L>(problem: &Problem) -> Entry<T, L> {
    let account = &problem.account;
    let title = match (problem.services.as_slice(), problem.offline) {
        ([only], _) => format!("{account} {} needs attention", only.label()),
        (_, true) => format!("{account} agent is offline"),
        (_, false) => format!("{account} agent needs attention"),
    };
    // The title names a single one.
    let several = problem
        .services
        .iter()
        .filter(|_| problem.services.len() > 1);
    let services = several.map(|service| Some(service.label().to_owned()));
    let mut keys = Keys::new(true);
    if problem.offline {
        keys.leads("View device", Press::Devices);
    } else {
        let service = problem.services.first().copied();
        let page = Press::Accounts(service.unwrap_or(Service::Email));
        keys.leads("Check agent", page);
    }
    Entry {
        request: Request {
            key: format!("job-{}", problem.name),
            mark: Mark::Plug,
            title,
            detail: joined(
                [Some(problem.agent.clone()), Some(problem.host.clone())]
                    .into_iter()
                    .chain(services),
            ),
            check: None,
            text: problem.text.clone(),
            problem: None,
            proof: None,
            buttons: keys.buttons,
        },
        presses: keys.presses,
        place: None,
        waits: false,
        carded: false,
    }
}

fn of_letter<T, L: Clone>(letter: &Letter<L>) -> Entry<T, L> {
    let service = letter.service;
    let open = match service {
        Service::Email => "Open email".to_owned(),
        service => format!("Open {}", service.label()),
    };
    let from = match &letter.who {
        Some(who) => format!(" from {who}"),
        None => String::new(),
    };
    let ask = format!(
        "Draft a reply to “{}”{from} in {} ({}).",
        letter.title,
        service.label(),
        letter.account
    );
    let mut keys = Keys::new(true);
    keys.leads(&open, Press::Letter(letter.key.clone()));
    keys.add(Look::Quiet, "Draft with Geni", Press::Geni(ask));
    let who = letter.who.as_deref().unwrap_or(&letter.account);
    Entry {
        request: Request {
            key: format!("letter-{}", letter.name),
            mark: Mark::Face(initials(who), face_of(who)),
            title: letter.title.clone(),
            detail: joined([
                letter.who.clone(),
                letter.place.clone(),
                Some(letter.account.clone()),
                letter.due.clone(),
            ]),
            check: None,
            text: letter.text.clone(),
            problem: None,
            proof: None,
            buttons: keys.buttons,
        },
        presses: keys.presses,
        place: None,
        waits: false,
        carded: false,
    }
}

pub fn title(requests: usize) -> String {
    match requests {
        0 => "You’re all caught up".into(),
        1 => "One thing needs you".into(),
        many => format!("{many} things need you"),
    }
}

/// "9:15 AM · Berlin"
pub fn time_and_place(clock: &Clock) -> String {
    let zone = clock.zone.name();
    let city = zone.rsplit('/').next().unwrap_or(zone).replace('_', " ");
    format!("{} · {city}", clock.time(clock.now))
}

#[cfg(test)]
mod tests;
