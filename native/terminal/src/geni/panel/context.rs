//! The page beside the panel: the line that names what is open there, the
//! questions that fit it, and what a question to the model says about it.
use super::{Act, Destination, Geni, Surroundings, desktop_name};
use crate::{
    geni::facts::{Around, Beside, Opened, Thing},
    tasks::{Listed, TaskTab},
};
use togle_native_terminal::{
    pages::{
        accounts::{Area, AreaLine, area_label},
        geni::{Above, Suggestion, Welcome},
    },
    ui::{
        Symbol,
        assistant::{CONNECT_BOTH, Command, Known},
    },
};
use togle_session::{
    asks::{WorkIntent, work_intent},
    checks::Frequency,
    credentials::contains_secret,
    geni_workspace::{
        Target,
        commands::{self, Page},
        progress::updates_command,
    },
    schedules::chat,
};

pub(super) const TOOLS: &str = "Which tools are connected to Inbox and Calendar?";
const ATTENTION: &str = "What needs my attention?";
const BRIEFING: &str = "Set up a morning briefing";
/// Stands between a question and what it is about. The conversation shows
/// only the question.
const ABOUT: &str = "\n\nThis is about ";

/// So that a press can take the reply out of the answer.
const QUOTED: &str =
    " When you write a reply to it, put only the words of the reply in a quote with “>”.";
/// The longest message that a computer takes.
const LONGEST: usize = 8_000;

/// Where the question is asked, which decides what the panel offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Where {
    /// A letter or an event, with its own conversation.
    Item,
    Inbox,
    Calendar,
    /// The Tasks page shows this tab beside the panel.
    Tasks(TaskTab),
    Devices,
    Other,
}

/// What the panel shows before the first question.
pub(super) struct Offers {
    /// The lines that say what the next question is about.
    pub above: Vec<Above>,
    pub welcome: Welcome,
    pub place: Where,
    /// What each of the suggestions does.
    pub acts: Vec<Act>,
}

type Offer = (Symbol, String, Act);

fn ask(symbol: Symbol, words: impl Into<String>) -> Offer {
    let words = words.into();
    (symbol, words.clone(), Act::Say(words))
}

/// One that the window answers itself, whatever the words are.
fn know(symbol: Symbol, words: &str, known: Known) -> Offer {
    (symbol, words.to_owned(), Act::Know(words.to_owned(), known))
}

fn count(number: usize, one: &str) -> String {
    let more = if number == 1 { "" } else { "s" };
    format!("{number} {one}{more}")
}

impl Geni {
    /// The task or the session that is open beside the main conversation.
    /// Letters and events have conversations of their own.
    fn open_beside<'a>(&self, around: &'a Around) -> Option<&'a Opened> {
        let main = self.talks.front().is_none();
        let open = around.open.as_ref().filter(|_| main);
        open.filter(|open| open.about().is_none())
    }

    /// The one that the next question is about.
    fn beside<'a>(&self, around: &'a Around) -> Option<&'a Opened> {
        self.open_beside(around).filter(|_| !self.sight.everything)
    }

    pub(super) fn place_of(&self, around: &Around) -> Where {
        if self.topic(around).is_some() {
            return Where::Item;
        }
        match self.areas.coordinating {
            Some(Area::Inbox) => return Where::Inbox,
            Some(Area::Calendar) => return Where::Calendar,
            None => {}
        }
        match around.beside {
            Beside::Inbox => Where::Inbox,
            Beside::Calendar => Where::Calendar,
            Beside::Tasks => {
                let tab = around.tasks.as_ref().map(|list| list.tab);
                Where::Tasks(tab.unwrap_or_default())
            }
            Beside::Devices => Where::Devices,
            Beside::Agents | Beside::Other => Where::Other,
        }
    }

    pub(super) fn offers(&self, around: &Surroundings<'_>) -> Offers {
        let near = around.around;
        let place = self.place_of(near);
        let topic = self.topic(near);
        let local = self.beside(near);
        let fresh = near.readers.as_ref().is_some_and(Vec::is_empty) && !near.calendars;
        let list = near.tasks.as_ref();
        let manages = self.manage && list.is_some();
        let area = matches!(place, Where::Inbox | Where::Calendar);
        let plain_main = topic.is_none() && !area && local.is_none();
        let mut rows = match (place, topic, list) {
            (Where::Item, Some(topic), _) => about(topic),
            (Where::Tasks(tab), _, Some(list)) => tasks(tab, list),
            _ if fresh => vec![
                ask(Symbol::Plug, CONNECT_BOTH),
                ask(Symbol::Tasks, "Show me active tasks"),
                ask(Symbol::Terminal, "Open a terminal"),
            ],
            (Where::Inbox, ..) => vec![
                know(Symbol::Inbox, "What needs a reply?", Known::Letters),
                know(Symbol::Reply, "Draft a reply", Known::Reply(String::new())),
                know(Symbol::Plug, "Check inbox sources", Known::Sources),
            ],
            (Where::Calendar, ..) => vec![
                know(Symbol::Calendar2, "Plan my day", Known::Agenda),
                ask(Symbol::Clock, "Find 30 free minutes"),
                know(Symbol::GeniSpark, "Prepare for a meeting", Known::Prepare),
            ],
            (Where::Devices, ..) => self.devices(around),
            _ => match local {
                Some(session) => session_rows(session),
                None => self.anywhere(),
            },
        };
        let briefing = plain_main && !fresh && !matches!(place, Where::Tasks(_));
        if briefing {
            rows.push(ask(Symbol::Sun, BRIEFING));
        }
        let (title, text) = if manages {
            tasks_welcome(list.expect("the list that is managed"))
        } else {
            let (title, text) = greeting(place, topic, fresh, local.is_some(), near);
            (title.to_owned(), text.to_owned())
        };
        let mut suggestions = Vec::new();
        let mut acts = Vec::new();
        for (symbol, words, act) in rows {
            suggestions.push(Suggestion { symbol, words });
            acts.push(act);
        }
        Offers {
            above: self.lines(near, place),
            welcome: Welcome {
                tasks: matches!(place, Where::Tasks(_)),
                title,
                text,
                suggestions,
                extra: usize::from(briefing),
            },
            place,
            acts,
        }
    }

    /// `.geni-context`: the tasks, or the session beside the panel.
    fn lines(&self, near: &Around, place: Where) -> Vec<Above> {
        let mut above = Vec::new();
        if let (Where::Tasks(tab), Some(list)) = (place, near.tasks.as_ref())
            && (self.manage || tab != TaskTab::All)
        {
            let (symbol, name) = match tab {
                TaskTab::All => (Symbol::Tasks, "All tasks"),
                TaskTab::Suggested => (Symbol::GeniSpark, "Suggested"),
                TaskTab::Scheduled => (Symbol::Clock, "Scheduled"),
            };
            let second = match self.manage {
                true => Some("All devices".to_owned()),
                false => list.selected.clone(),
            };
            let search = (!list.query.is_empty()).then(|| format!("“{}”", list.query));
            let words = [Some(name.to_owned()), second, search];
            let words: Vec<_> = words.into_iter().flatten().collect();
            above.push(Above::Tasks {
                symbol,
                words: words.join(" · "),
                back: self.manage,
            });
        }
        if let Some(line) = self.area_line(near, place) {
            above.push(Above::Area(line));
        }
        if self.open_beside(near).is_some() && !matches!(place, Where::Inbox | Where::Calendar) {
            let title = self.beside(near).map(|open| open.title.clone());
            above.push(Above::Context(title));
        }
        above
    }

    /// Which area the conversation is about, and the way back to the item
    /// that is open in it.
    fn area_line(&self, near: &Around, place: Where) -> Option<AreaLine> {
        let area = match place {
            Where::Inbox => Area::Inbox,
            Where::Calendar => Area::Calendar,
            _ => return None,
        };
        let item = near.open.as_ref().filter(|open| open.about().is_some());
        Some(AreaLine {
            area,
            label: area_label(area, None, None),
            back: self.areas.coordinating.is_some(),
            item: item.map(|open| if open.is_event() { "event" } else { "thread" }),
            clears: !self.messages.is_empty(),
        })
    }

    fn devices(&self, around: &Surroundings<'_>) -> Vec<Offer> {
        let here = desktop_name(around.paired.computer());
        let depends = |symbol, name: &str| ask(symbol, format!("What depends on {name}?"));
        let mut rows = vec![depends(Symbol::Monitor, here)];
        let other = around.around.other.as_ref();
        rows.extend(other.map(|name| depends(Symbol::Server, name)));
        rows.push(ask(Symbol::Terminal, "Check my agents"));
        rows
    }

    /// What fits when nothing in particular is open.
    fn anywhere(&self) -> Vec<Offer> {
        let mut rows = vec![
            ask(Symbol::Inbox, ATTENTION),
            know(
                Symbol::Calendar2,
                "Prepare my next meeting",
                Known::NextMeeting,
            ),
        ];
        rows.push((
            Symbol::Branch,
            "Plan a goal".to_owned(),
            Act::Plan(String::new()),
        ));
        rows
    }

    /// The command in these words, where it is typed. Work on tasks that
    /// the list hides never starts, and the Inbox and the Calendar take no
    /// schedules of the Tasks page.
    pub(super) fn command_here(&self, near: &Around, words: &str) -> Option<Command> {
        if self.talks.front().is_none() && guarded(near, words) {
            return None;
        }
        let command = self.command(words)?;
        // "What is the status of this job?" asks about the list beside it.
        let updates = matches!(command, Command::Answer(Known::Updates(_)));
        if updates && !words.trim().starts_with('/') && self.about_tasks(near, words).is_some() {
            return None;
        }
        let area = matches!(self.place_of(near), Where::Inbox | Where::Calendar);
        let job = matches!(
            command,
            Command::Schedule(_)
                | Command::Open(Target::Checks(_) | Target::Page(Page::ScheduleTask(_)))
        );
        (!area || !job).then_some(command)
    }

    /// What a question on the Tasks page asks about the list there.
    pub(super) fn about_tasks(&self, near: &Around, words: &str) -> Option<Known> {
        if guarded(near, words) {
            return Some(Known::TaskGuard);
        }
        let list = near.tasks.as_ref()?;
        let plain = words.trim().to_lowercase();
        let says = |phrases: &[&str]| phrases.iter().any(|phrase| has_words(&plain, phrase));
        let one = |known| {
            Some(match list.selected {
                Some(_) => known,
                None => Known::TaskReview,
            })
        };
        match list.tab {
            TaskTab::Suggested if says(&["why", "this suggestion", "this idea"]) => {
                return one(Known::TaskExplain);
            }
            TaskTab::Scheduled
                if says(&["this schedule", "this job", "last run", "did it run"]) =>
            {
                return one(Known::TaskExplain);
            }
            TaskTab::Scheduled if says(&["next", "upcoming", "active"]) => {
                return Some(Known::TaskUpcoming);
            }
            _ => {}
        }
        let review = match list.tab {
            TaskTab::All => says(&[
                "need me",
                "needs me",
                "need my attention",
                "needs my attention",
                "review tasks",
                "review my tasks",
                "review to-dos",
                "review my to-dos",
            ]),
            TaskTab::Suggested | TaskTab::Scheduled => says(&[
                "suggestion",
                "suggestions",
                "suggested",
                "task",
                "tasks",
                "schedule",
                "schedules",
                "scheduled",
                "job",
                "jobs",
                "routine",
                "routines",
                "review",
                "run",
                "runs",
                "paused",
            ]),
        };
        // A plain request to open a list is a command.
        let opens = plain.starts_with("open ") || plain.starts_with("show ");
        (review && !opens).then_some(Known::TaskReview)
    }

    /// What the model has to know about the page for this question. A
    /// request that its computer answers by itself has to stay as it is.
    pub(super) fn attach(
        &self,
        words: &str,
        around: &Around,
        named: Option<&str>,
    ) -> Option<String> {
        let near = || self.beside(around).map(|open| open.named.as_str());
        let topic = self.topic(around);
        let letter = topic.is_some_and(|topic| matches!(topic.thing, Thing::Letter(_)));
        let topic = topic.map(|topic| topic.named.as_str());
        let named = named.or(topic).or_else(near)?;
        if self.messages.schedule_ticket().is_some() || is_command(words) {
            return None;
        }
        let quoted = if letter { QUOTED } else { "" };
        let about = format!("{ABOUT}{named}.{quoted}");
        let whole = format!("{}{about}", words.trim());
        let sent = whole.len() <= LONGEST && !is_command(&whole) && !contains_secret(&whole);
        sent.then_some(about)
    }
}

/// The questions that fit a letter or an event.
fn about(topic: &Opened) -> Vec<Offer> {
    if topic.is_past() {
        return Vec::new();
    }
    if topic.is_event() {
        return vec![
            ask(Symbol::GeniSpark, "Prepare me for this meeting"),
            ask(Symbol::Clock, "Find a new time"),
            ask(Symbol::Calendar2, "What should I ask?"),
        ];
    }
    let (kind, last) = if topic.thread {
        ("thread", ask(Symbol::Tasks, "Create a task"))
    } else {
        ("email", ask(Symbol::Calendar2, "Find a meeting time"))
    };
    vec![
        ask(topic.symbol, format!("Summarize this {kind}")),
        ask(Symbol::Reply, "Draft a reply"),
        last,
    ]
}

fn session_rows(session: &Opened) -> Vec<Offer> {
    let mut rows = vec![
        ask(Symbol::Terminal, "Explain the latest output"),
        ask(Symbol::Usage, "Show agent activity"),
    ];
    let linked = session.linked.as_ref();
    rows.extend(linked.map(|to| {
        let act = Act::go(Destination::Thing(to.clone()));
        (Symbol::Tasks, "Open linked task".to_owned(), act)
    }));
    rows
}

fn tasks(tab: TaskTab, list: &Listed) -> Vec<Offer> {
    let explain = |words| {
        list.selected
            .as_ref()
            .map(|_| know(Symbol::GeniSpark, words, Known::TaskExplain))
    };
    match tab {
        TaskTab::Suggested => explain("Why this suggestion?")
            .into_iter()
            .chain([
                know(Symbol::Inbox, "Review my suggestions", Known::TaskReview),
                ask(Symbol::Tasks, "Show all tasks"),
            ])
            .collect(),
        TaskTab::Scheduled => [know(Symbol::Clock, "What runs next?", Known::TaskUpcoming)]
            .into_iter()
            .chain(explain("Explain this schedule"))
            .chain([know(
                Symbol::History,
                "Review my schedules",
                Known::TaskReview,
            )])
            .collect(),
        TaskTab::All => {
            let mut rows = vec![know(Symbol::GeniSpark, "What needs me?", Known::TaskReview)];
            if !list.filtered {
                rows.push(ask(Symbol::Tasks, "Work through my to-dos"));
            }
            rows.push(ask(Symbol::Inbox, "Show suggested tasks"));
            rows.push(ask(Symbol::Clock, "Show scheduled tasks"));
            rows
        }
    }
}

/// The title and the line under it before the first question.
fn greeting(
    place: Where,
    topic: Option<&Opened>,
    fresh: bool,
    local: bool,
    near: &Around,
) -> (&'static str, &'static str) {
    let has = super::local::reads(near);
    let title = match place {
        Where::Tasks(TaskTab::Suggested) => "What’s worth adding?",
        Where::Tasks(TaskTab::Scheduled) => "What should run next?",
        Where::Tasks(TaskTab::All) => "What needs attention?",
        _ if topic.is_some() => "How can I help here?",
        _ if fresh => "What can I set up?",
        Where::Inbox => "What needs attention?",
        Where::Calendar => "How does your day look?",
        _ if local => "How can I help here?",
        _ => "How can I help?",
    };
    let text = match place {
        Where::Tasks(TaskTab::Suggested) => "I can explain each idea and show where it came from.",
        Where::Tasks(TaskTab::Scheduled) => {
            "Describe a task and a time, or check what’s scheduled."
        }
        _ => match topic {
            Some(topic) if topic.is_event() => {
                "This chat stays with the event. Live audio and private questions stay separate."
            }
            Some(_) => "This conversation stays with the original thread.",
            None if fresh => "Ask about your work or connect an account.",
            None if place == Where::Inbox && has.inbox => {
                "I can find what needs a reply and draft it for you."
            }
            None if place == Where::Calendar && has.calendar => {
                "I can find time or prepare your next meeting."
            }
            None if matches!(place, Where::Inbox | Where::Calendar) => {
                "Connect an account to get started."
            }
            None if local => "Ask about the selected session or remove its context.",
            None => "Tell me what you need. Add a time to schedule it.",
        },
    };
    (title, text)
}

/// What the panel says about the list that it manages.
fn tasks_welcome(list: &Listed) -> (String, String) {
    match list.tab {
        TaskTab::Suggested => match list.suggestions.len() {
            0 => (
                "No suggestions to review".to_owned(),
                "Follow-ups from messages and meetings appear here.".to_owned(),
            ),
            number => (
                count(number, "suggestion"),
                "I can explain each idea and show where it came from.".to_owned(),
            ),
        },
        TaskTab::Scheduled => match list.schedules.first() {
            Some(next) => (
                count(list.schedules.len(), "active schedule"),
                format!("Up next · {}", next.title),
            ),
            None => (
                "No upcoming runs".to_owned(),
                "Tell me what to do and when to run it.".to_owned(),
            ),
        },
        TaskTab::All => {
            let title = match list.open.len() {
                0 => "No open computer tasks".to_owned(),
                number => count(number, "open task"),
            };
            let waits = match list.waiting {
                0 => None,
                1 => Some("1 needs input".to_owned()),
                number => Some(format!("{number} need input")),
            };
            let ready = (list.ready > 0).then(|| format!("{} ready for review", list.ready));
            let parts: Vec<_> = [waits, ready].into_iter().flatten().collect();
            let text = match parts.is_empty() {
                true => "I can help you plan and delegate work.".to_owned(),
                false => parts.join(" · "),
            };
            (title, text)
        }
    }
}

/// The question without what it said about the page.
pub(super) fn question(sent: &str) -> &str {
    match sent.rsplit_once(ABOUT) {
        Some((words, about)) if about.starts_with("the ") && about.ends_with('.') => words,
        _ => sent,
    }
}

/// Work on tasks that the list hides never starts. A search among all tasks
/// still lets someone start the task that is open.
fn guarded(near: &Around, words: &str) -> bool {
    let Some(list) = near.tasks.as_ref() else {
        return false;
    };
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let part = list.tab != TaskTab::All;
    match work_intent(&words) {
        Some(WorkIntent::Stop) => false,
        Some(WorkIntent::This) => part,
        Some(WorkIntent::All { .. }) => part || list.filtered,
        None => {
            (part || list.filtered)
                && matches!(
                    commands::checks_command(&words),
                    Some(None | Some(Frequency::Hourly | Frequency::Daily))
                )
        }
    }
}

/// Whether the words say this, as whole words.
fn has_words(said: &str, phrase: &str) -> bool {
    said.match_indices(phrase).any(|(at, _)| {
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        edge(said[..at].chars().next_back()) && edge(said[at + phrase.len()..].chars().next())
    })
}

/// The computer answers these without the model.
fn is_command(words: &str) -> bool {
    let whole = words.trim().trim_end_matches('?').trim_end();
    let whole = whole.to_ascii_lowercase();
    let named = matches!(
        whole.as_str(),
        "show activity"
            | "who is working"
            | "who's working"
            | "what are you doing"
            | "what are you doing right now"
            | "which model are you using"
            | "what model are you using"
            | "who are you"
            | "what can you do"
    );
    named
        || whole.starts_with('/')
        || commands::vps_setup(words)
        || commands::service_setup(words).is_some()
        || updates_command(words).is_some()
        || commands::goal_command(words).is_some()
        || commands::checks_command(words).is_some()
        || commands::preference(words).is_some()
        || Page::requested(words).is_some()
        || chat::targeted_task(words).is_some()
        || chat::parse(words).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{services::LetterKey, tasks::TaskTarget};

    fn letter(title: &str) -> Around {
        let key = LetterKey::from_id("21/thread");
        Around {
            beside: Beside::Inbox,
            open: Some(Opened {
                id: key.id().into(),
                thing: Thing::Letter(key),
                title: title.into(),
                place: "Work".into(),
                service: None,
                named: format!("the email “{title}” from Maya in Email (Work)"),
                symbol: Symbol::Mail,
                thread: false,
                linked: None,
                drafted: false,
            }),
            ..Around::default()
        }
    }

    fn task() -> Around {
        let mut around = letter("Fix the dates");
        around.beside = Beside::Tasks;
        if let Some(open) = &mut around.open {
            open.thing = Thing::Task(TaskTarget::Local(1));
            open.named = "the task “Fix the dates”".into();
        }
        around
    }

    /// The panel after it opened beside this page.
    fn beside(around: &Around) -> Geni {
        let mut geni = Geni::default();
        geni.turn_to(around.open.as_ref().and_then(Opened::about));
        geni
    }

    #[test]
    fn work_on_tasks_that_the_list_hides_never_starts() {
        let list = |tab, filtered| Around {
            tasks: Some(crate::tasks::Listed {
                tab,
                filtered,
                ..Default::default()
            }),
            ..Around::default()
        };
        let searched = list(TaskTab::All, true);
        let part = list(TaskTab::Suggested, false);
        let all = list(TaskTab::All, false);
        for words in [
            "Work through my to-dos",
            "Please work through  all my tasks!",
            "Check my to-dos daily",
        ] {
            assert!(guarded(&searched, words), "{words}");
            assert!(guarded(&part, words), "{words}");
            assert!(!guarded(&all, words), "{words}");
        }
        assert!(!guarded(&searched, "Start this task"));
        assert!(guarded(&part, "Start this task"));
        assert!(!guarded(&part, "Stop after this task"));
    }

    #[test]
    fn a_question_tells_the_model_what_is_open_and_the_chat_leaves_it_out() {
        let around = letter("Launch review");
        let geni = beside(&around);
        let about = geni.attach("Draft a reply", &around, None).unwrap();
        let sent = format!("Draft a reply{about}");
        let named = "the email “Launch review” from Maya in Email (Work).";
        assert_eq!(
            sent,
            format!("Draft a reply\n\nThis is about {named}{QUOTED}")
        );
        assert_eq!(question(&sent), "Draft a reply");
        for words in ["Draft a reply", "It says\n\nThis is about time"] {
            assert_eq!(question(words), words);
        }
    }

    #[test]
    fn the_main_conversation_does_not_know_the_letter_beside_it() {
        let around = letter("Launch review");
        let mut geni = beside(&around);
        assert!(geni.open_beside(&around).is_none(), "it is the topic");
        geni.turn_to(None);
        assert_eq!(geni.attach("Draft a reply", &around, None), None);
        assert!(geni.open_beside(&around).is_none());
    }

    #[test]
    fn a_task_is_what_the_main_conversation_is_about_until_someone_removes_it() {
        let around = task();
        let mut geni = beside(&around);
        let about = geni.attach("What is left?", &around, None);
        assert_eq!(
            about.as_deref(),
            Some("\n\nThis is about the task “Fix the dates”.")
        );
        let other = Some("the session “Tests”");
        let about = geni.attach("What is left?", &around, other);
        assert_eq!(
            about.as_deref(),
            Some("\n\nThis is about the session “Tests”.")
        );
        geni.sight.everything = true;
        assert_eq!(geni.attach("What is left?", &around, None), None);
        assert!(geni.open_beside(&around).is_some(), "it can come back");
    }

    #[test]
    fn a_command_and_a_question_about_everything_stay_as_they_are() {
        let around = task();
        let geni = beside(&around);
        for words in [
            "/help",
            "Who are you?",
            "Open Inbox",
            "Review open builds every weekday at 9 am",
        ] {
            assert_eq!(geni.attach(words, &around, None), None, "{words}");
        }
        let nothing = Around::default();
        assert_eq!(Geni::default().attach("Hello", &nothing, None), None);
    }

    #[test]
    fn a_title_with_a_secret_never_goes_to_the_model() {
        let around = letter("My sign-in code is 123456");
        let geni = beside(&around);
        assert_eq!(geni.attach("Draft a reply", &around, None), None);
    }

    #[test]
    fn no_suggestion_is_a_command() {
        let around = letter("Launch review");
        let geni = beside(&around);
        for words in [
            "Summarize this email",
            "Summarize this thread",
            "Draft a reply",
            "Create a task",
            "Find a meeting time",
            "Prepare me for this meeting",
            "Find a new time",
            "What should I ask?",
            "Explain the latest output",
        ] {
            assert!(Known::of(words).is_none(), "{words}");
            assert!(geni.attach(words, &around, None).is_some(), "{words}");
        }
        for words in [ATTENTION, TOOLS, BRIEFING, CONNECT_BOTH, "What needs me?"] {
            assert!(Known::of(words).is_some(), "{words}");
        }
    }
}
