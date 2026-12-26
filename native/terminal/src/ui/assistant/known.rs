//! Requests that a client answers by itself, from what it shows on its other
//! pages. They need no model, and nothing leaves the computer for them.

use togle_session::asks::{WorkIntent, work_intent};

/// The tools that a question wants to connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tools {
    Both,
    Inbox,
    Calendar,
}

/// Asks for one agent that fills the Inbox and the Calendar.
pub const CONNECT_BOTH: &str = "Connect my inbox and calendar";

/// What happens to checks when their computer sleeps, and what helps.
pub const ASLEEP: [&str; 2] = [
    "When it wakes up, Togle tries each overdue Inbox, GitHub and Calendar check once. Scheduled tasks more than 15 minutes late are skipped.",
    "To keep checking while you’re away, run Togle on a computer that stays awake and has access to your agent’s tools.",
];

/// What someone asked. Any other words go to the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    /// Agents that wait, letters that need a reply, and the next events.
    Attention,
    /// Letters that need a reply.
    Letters,
    Agenda,
    /// The agents that work or wait.
    Work,
    /// The agents that reach each account.
    Tools,
    /// A briefing on every weekday.
    Briefing,
    /// One agent for these tools of an account.
    Connect(Tools),
    Terminal,
    /// What needs the computer with this name.
    Computer(String),
    /// The sessions whose names, projects, tools, computers or states have
    /// all of these words.
    Updates(String),
    /// The steps to reach this, for someone to look at.
    Goal(String),
    /// The conversations that could be meant by a name, to reply to one. An
    /// empty name stands for those that need a reply.
    Reply(String),
    /// The meetings of today, to prepare one of them.
    Prepare,
    /// The next meeting, to prepare it.
    NextMeeting,
    /// Who reads the inbox.
    Sources,
    /// What the list beside the panel holds.
    TaskReview,
    /// The suggestion or the schedule that is open.
    TaskExplain,
    /// The schedules, by their next run.
    TaskUpcoming,
    /// Why nothing started on a list that shows only a part.
    TaskGuard,
    /// What keeps running while the user is away.
    Asleep,
    /// Work through the to-dos, or stop doing so. The window numbers the
    /// request when it sends it.
    Todos {
        intent: WorkIntent,
        ask: u32,
    },
    /// What became of a request to schedule something.
    Scheduled(Result<Box<Receipt>, String>),
}

/// The schedule that a request made. A paired computer has no number yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub title: String,
    pub line: String,
    pub job: Option<u64>,
}

const REQUESTS: &[(&str, Known)] = &[
    ("what needs my attention", Known::Attention),
    ("show my inbox priorities", Known::Letters),
    ("show today's agenda", Known::Agenda),
    ("show my agenda", Known::Agenda),
    ("what's on today", Known::Agenda),
    ("what's on my calendar today", Known::Agenda),
    ("check my agents", Known::Work),
    ("show agent activity", Known::Work),
    ("show agent status", Known::Work),
    ("show me active tasks", Known::Work),
    ("what needs me", Known::Work),
    ("which agents handle my inbox and calendar", Known::Tools),
    (
        "which tools are connected to inbox and calendar",
        Known::Tools,
    ),
    ("show my connected tools", Known::Tools),
    ("set up a morning briefing", Known::Briefing),
    ("set up my morning briefing", Known::Briefing),
    ("send me a weekday brief", Known::Briefing),
    ("connect my inbox and calendar", Known::Connect(Tools::Both)),
    ("connect inbox and calendar", Known::Connect(Tools::Both)),
    (
        "use one agent for all my tools",
        Known::Connect(Tools::Both),
    ),
    (
        "find agents for my inbox and calendar",
        Known::Connect(Tools::Both),
    ),
    ("connect my inbox", Known::Connect(Tools::Inbox)),
    ("find my inbox agent", Known::Connect(Tools::Inbox)),
    ("connect my calendar", Known::Connect(Tools::Calendar)),
    ("find my calendar agent", Known::Connect(Tools::Calendar)),
    ("plan my day", Known::Agenda),
    ("what needs a reply", Known::Letters),
    ("check inbox sources", Known::Sources),
    ("open a terminal", Known::Terminal),
    ("open a new terminal", Known::Terminal),
];

/// The words around the name of a computer.
const COMPUTERS: &[(&str, &str)] = &[
    ("what pauses if ", " goes offline"),
    ("what stops if ", " goes offline"),
    ("what depends on ", ""),
];

impl Known {
    /// A request that is one of these as a whole. A longer one can ask for
    /// more than this window knows.
    pub fn of(words: &str) -> Option<Self> {
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let words = words.replace('’', "'");
        if let Some(intent) = work_intent(&words) {
            return Some(Self::Todos { intent, ask: 0 });
        }
        let words = words.trim_end_matches(['?', '.', '!', ' ']);
        let plain = words.to_lowercase();
        if let Some((_, known)) = REQUESTS.iter().find(|(request, _)| *request == plain) {
            return Some(known.clone());
        }
        if next_meeting(&plain) {
            return Some(Self::NextMeeting);
        }
        if let Some(name) = reply_to(words) {
            return Some(Self::Reply(name.to_owned()));
        }
        COMPUTERS.iter().find_map(|(before, after)| {
            // Only names in letters that keep their length can be cut out.
            let name = plain.strip_prefix(before)?.strip_suffix(after)?;
            let from = before.len();
            let name = words.get(from..from + name.len())?.trim();
            (!name.is_empty()).then(|| Self::Computer(name.to_owned()))
        })
    }
}

/// "Prep me for my next meeting", "Brief me on the next call"
fn next_meeting(plain: &str) -> bool {
    let words = plain.strip_prefix("please ").unwrap_or(plain);
    let ways = [
        "prepare me for ",
        "prepare for ",
        "prepare me ",
        "prepare ",
        "prep me for ",
        "prep for ",
        "prep me ",
        "prep ",
        "brief me on ",
        "brief me for ",
    ];
    ways.into_iter()
        .filter_map(|way| words.strip_prefix(way))
        .any(|rest| {
            let rest = ["my ", "the "]
                .into_iter()
                .find_map(|whose| rest.strip_prefix(whose))
                .unwrap_or(rest);
            matches!(
                rest.strip_prefix("next "),
                Some("meeting" | "event" | "call" | "appointment")
            )
        })
}

/// The name in "Draft a reply to Maya". "Reply to this" names nobody.
fn reply_to(words: &str) -> Option<&str> {
    let mut rest = words;
    let mut word = |choices: &[&str]| -> bool {
        let end = rest.find(' ').unwrap_or(rest.len());
        let found = choices
            .iter()
            .any(|one| rest[..end].eq_ignore_ascii_case(one));
        if found {
            rest = rest[end..].trim_start();
        }
        found
    };
    word(&["please"]);
    if word(&["draft", "write", "prepare"]) {
        word(&["a"]);
    }
    if !word(&["reply", "respond", "response"]) || !word(&["to"]) {
        return None;
    }
    let letters = |c: char| c.is_alphabetic() || matches!(c, ' ' | '\'' | '-');
    let first = rest.split(' ').next().unwrap_or_default();
    let vague = ["this", "that", "the"]
        .iter()
        .any(|one| first.eq_ignore_ascii_case(one));
    (!vague && !rest.is_empty() && rest.chars().all(letters)).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_request_is_known_in_any_case_and_with_any_mark() {
        for (words, known) in [
            ("What needs my attention?", Known::Attention),
            ("  what needs   my attention ", Known::Attention),
            ("Show today’s agenda.", Known::Agenda),
            ("Show today's agenda", Known::Agenda),
            ("Check my agents", Known::Work),
            ("Which agents handle my inbox and calendar?", Known::Tools),
            (CONNECT_BOTH, Known::Connect(Tools::Both)),
            ("Connect Inbox and Calendar", Known::Connect(Tools::Both)),
            ("Connect my calendar", Known::Connect(Tools::Calendar)),
            (
                "What pauses if VEGA goes offline?",
                Known::Computer("VEGA".into()),
            ),
            (
                "What depends on Studio PC?",
                Known::Computer("Studio PC".into()),
            ),
        ] {
            assert_eq!(Known::of(words), Some(known), "{words}");
        }
    }

    #[test]
    fn the_next_meeting_and_a_reply_to_one_person_are_known() {
        for words in [
            "Prepare my next meeting",
            "Please prep me for the next call.",
            "Brief me on my next appointment",
        ] {
            assert_eq!(Known::of(words), Some(Known::NextMeeting), "{words}");
        }
        for (words, name) in [
            ("Draft a reply to Maya", "Maya"),
            ("Reply to Mina Park?", "Mina Park"),
            ("please write a response to O'Neil", "O'Neil"),
        ] {
            assert_eq!(Known::of(words), Some(Known::Reply(name.into())), "{words}");
        }
        for words in [
            "Draft a reply",
            "Reply to this",
            "Draft a reply to the launch thread",
            "Reply to Maya, Mina and me",
            "Prepare my next meeting notes",
        ] {
            assert_eq!(Known::of(words), None, "{words}");
        }
    }

    #[test]
    fn words_about_the_to_dos_start_and_stop_work() {
        for (words, intent) in [
            (
                "Work through my to-dos.",
                WorkIntent::All { personal: false },
            ),
            ("Start this task", WorkIntent::This),
            ("Stop after this task", WorkIntent::Stop),
        ] {
            let todos = Known::Todos { intent, ask: 0 };
            assert_eq!(Known::of(words), Some(todos), "{words}");
        }
    }

    #[test]
    fn anything_longer_goes_to_the_model() {
        for words in [
            "",
            "What needs my attention tomorrow?",
            "Check my agents and stop the tests",
            "What depends on ?",
            "Prepare me for “Launch review” at 10:00 AM today.",
        ] {
            assert_eq!(Known::of(words), None, "{words}");
        }
    }
}
