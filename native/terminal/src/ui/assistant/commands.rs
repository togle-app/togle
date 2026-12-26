//! What someone can type after a slash, and what it asks for. A command opens
//! a page, shows what the window knows, or prepares something that someone
//! looks at first. None of them sends, saves or starts anything by itself.
use super::Known;
use togle_session::{
    Service,
    asks::{is_timed_request, time_request, watches_while_away, work_intent},
    geni_workspace::{
        Target,
        commands::{self as typed, Page, PreferenceRequest},
        progress::updates_command,
    },
    schedules::chat,
    skills::skill_parts,
};

/// A command or a saved skill in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Without the slash.
    pub name: String,
    pub title: String,
    /// What can follow it. Someone changes it before it goes out.
    pub example: String,
}

/// Names from this workspace, for the examples.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    pub project: &'a str,
    pub host: &'a str,
}

/// A name, its title and an example. `{project}` and `{host}` become names
/// of this workspace.
type Entry = (&'static str, &'static str, &'static str);

const ALL: &[Entry] = &[
    (
        "activity",
        "Show active work, scheduled jobs and waiting questions",
        "",
    ),
    (
        "updates",
        "Filter sessions by project, host, tool or status",
        "{project}",
    ),
    (
        "goal",
        "Plan work with two agents",
        "Check the checkout form",
    ),
    ("suggested", "Review task suggestions and their sources", ""),
    ("scheduled", "Show schedules and their run history", ""),
    ("tasks", "Open Tasks", ""),
    ("agents", "Browse terminal sessions", ""),
    ("inbox", "Open Inbox", ""),
    ("meetings", "Open Calendar", ""),
    ("settings", "Review the Geni settings", ""),
    ("models", "Inspect the CLI used for normal Geni", ""),
    ("memory", "Review remembered preferences", ""),
    ("remember", "Review a new preference", "Show blockers first"),
    ("skills", "Manage saved instructions", ""),
    ("create", "Create a skill with optional {input}", ""),
    (
        "connect-profile",
        "Manage CLI profiles on this computer",
        "",
    ),
    ("setup-vps", "Review server enrollment and access", ""),
    ("email-agent", "Review email checks", ""),
    ("slack-agent", "Review Slack checks", ""),
    ("jira-agent", "Review Jira checks", ""),
    ("github-agent", "Check GitHub availability", ""),
    ("calendar", "Review calendar checks", ""),
    ("clear", "Review clearing this conversation", ""),
    ("help", "Show commands", ""),
];

/// The commands whose names `has` accepts.
pub fn list(names: Names<'_>, has: impl Fn(&str) -> bool) -> Vec<Listed> {
    let all = ALL.iter().filter(|(name, ..)| has(name));
    let rows = all.map(|&(name, title, example)| Listed {
        name: name.to_owned(),
        title: title.to_owned(),
        example: example
            .replace("{project}", names.project)
            .replace("{host}", names.host),
    });
    rows.collect()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// The window answers it by itself.
    Answer(Known),
    /// Opens a page, or a form of its own.
    Open(Target),
    /// One list of the Tasks page.
    Tasks(TaskList),
    /// Shows the form of a new task with these words in it.
    NewTask(Request),
    /// Schedules the work that these words name, at their time.
    Schedule(String),
    /// The checks of a service.
    Checks(Source),
    /// Shows a preference before a computer keeps it.
    Remember(String),
    /// Shows the form of a skill with these words in it.
    Create(String),
    /// Asks whether to clear the conversation.
    Clear,
    /// The list of the commands. It opens for an unknown one too.
    Guide { wrong: bool },
}

/// The lists of the Tasks page that a command names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskList {
    /// Every task, without a search or a filter.
    All,
    Suggested,
}

/// A task that someone asks for in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// "Work" or "Personal", when the words name it.
    pub account: Option<&'static str>,
    pub title: String,
}

impl Request {
    /// "Create a personal task to Call Kim". Only words that plainly ask for
    /// a new task count. "Make a task from this email" belongs to the
    /// conversation about the email.
    fn of(words: &str) -> Option<Self> {
        let mut rest = words.trim();
        let mut word = |choices: &[&str]| -> Option<usize> {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let first = rest[..end].to_ascii_lowercase();
            let found = choices.iter().position(|one| *one == first)?;
            rest = rest[end..].trim_start();
            Some(found)
        };
        word(&["please"]);
        if word(&["add", "create", "make"]).is_some() {
            word(&["me"]);
            word(&["a"]);
            word(&["new"]);
        } else {
            word(&["new"])?;
        }
        let account = word(&["work", "personal"]).map(|found| ["Work", "Personal"][found]);
        // The word can carry a colon or a dash right after it.
        let lower = rest.to_ascii_lowercase();
        let named = ["to-do", "todo", "task"]
            .into_iter()
            .find(|name| lower.starts_with(name))?;
        let tail = &rest[named.len()..];
        if tail.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let plain = tail.trim_start().to_ascii_lowercase();
        let refers = ["from ", "for ", "about ", "out of "]
            .into_iter()
            .any(|way| {
                plain.strip_prefix(way).is_some_and(|what| {
                    ["this", "that", "the selected"]
                        .into_iter()
                        .any(|one| what.starts_with(one))
                })
            });
        if refers {
            return None;
        }
        let mut title = tail.trim_start();
        if let Some(after) = title.strip_prefix([':', '–', '—', '-']) {
            title = after.trim_start();
        } else {
            let end = title.find(char::is_whitespace).unwrap_or(title.len());
            if ["to", "named", "called"]
                .into_iter()
                .any(|one| title[..end].eq_ignore_ascii_case(one))
            {
                title = title[end..].trim_start();
            }
        }
        let quoted = title
            .strip_prefix(['"', '“'])
            .and_then(|inner| inner.strip_suffix(['"', '”']))
            .filter(|inner| !inner.is_empty());
        Some(Self {
            account,
            title: quoted.unwrap_or(title).trim().to_owned(),
        })
    }
}

/// Which checks someone asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub service: Service,
    /// The name of an account, or nothing.
    pub account: String,
    /// The computer that checks it, when someone names one.
    pub computer: Option<String>,
}

impl Source {
    fn new(service: Service, account: &str) -> Self {
        Self {
            service,
            account: account.to_owned(),
            computer: None,
        }
    }

    /// "Review Work email checks on Studio PC"
    pub(super) fn said(words: &str) -> Option<Self> {
        let (verb, rest) = words.trim_end_matches(['.', '?']).split_once(' ')?;
        if !verb.eq_ignore_ascii_case("review") {
            return None;
        }
        let at = rest.to_ascii_lowercase().find(" checks on ")?;
        let (what, computer) = (&rest[..at], rest[at + " checks on ".len()..].trim());
        let (account, service) = what.rsplit_once(' ')?;
        let service = match service.to_ascii_lowercase().as_str() {
            "email" => Service::Email,
            "slack" => Service::Slack,
            "jira" => Service::Jira,
            "github" => Service::Github,
            "calendar" => Service::Calendar,
            _ => return None,
        };
        let computer = (!computer.is_empty()).then(|| computer.to_owned())?;
        Some(Self {
            computer: Some(computer),
            ..Self::new(service, account.trim())
        })
    }
}

impl Command {
    /// What these words ask for. Everything else goes to the model, and so
    /// does a saved skill, which `saved` knows by its name.
    pub fn of(words: &str, saved: impl Fn(&str) -> bool) -> Option<Self> {
        let words = words.trim();
        let Some((name, rest)) = skill_parts(words) else {
            return Self::said(words);
        };
        // The path of a file starts with a slash too.
        let named = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        if !name.chars().all(named) || saved(name) {
            return None;
        }
        let name = name.to_ascii_lowercase();
        Some(Self::named(&name, rest, words).unwrap_or(Self::Guide { wrong: true }))
    }

    fn named(name: &str, rest: &str, words: &str) -> Option<Self> {
        let text = || rest.to_owned();
        Some(match name {
            "" | "help" => Self::Guide { wrong: false },
            "clear" => Self::Clear,
            "activity" => Self::Answer(Known::Work),
            "suggested" if rest.is_empty() => Self::Tasks(TaskList::Suggested),
            "updates" => Self::Answer(Known::Updates(text())),
            "goal" if rest.is_empty() => Self::Open(Target::Goal(String::new())),
            "goal" => Self::Answer(Known::Goal(text())),
            "remember" => Self::Remember(text()),
            "create" => Self::Create(text()),
            "memory" => Self::Open(Target::Preferences),
            "settings" => Self::Open(Target::Settings),
            "skills" => Self::Open(Target::Skills),
            "model" | "models" => Self::Open(Target::Models),
            "connect-profile" => Self::Open(Target::Profiles),
            "setup-vps" => Self::Open(Target::ServerSetup),
            "email-agent" => Self::Checks(Source::new(Service::Email, rest)),
            "slack-agent" => Self::Checks(Source::new(Service::Slack, rest)),
            "jira-agent" => Self::Checks(Source::new(Service::Jira, rest)),
            "github-agent" => Self::Checks(Source::new(Service::Github, rest)),
            "calendar" => Self::Checks(Source::new(Service::Calendar, rest)),
            "checks" => Self::Open(Target::Checks(typed::checks_command(words)?)),
            _ => Self::Open(Target::Page(Page::requested(words)?)),
        })
    }

    /// A sentence that asks for the same thing as a command.
    fn said(words: &str) -> Option<Self> {
        // The window itself answers a request about the to-dos.
        if work_intent(words).is_some() {
            return None;
        }
        if let Some(page) = Page::requested(words) {
            return Some(Self::Open(Target::Page(page)));
        }
        if let Some(shown) = shown(words) {
            return Some(shown);
        }
        if let Some(every) = typed::checks_command(words) {
            return Some(Self::Open(Target::Checks(every)));
        }
        if let Some(source) = Source::said(words) {
            return Some(Self::Checks(source));
        }
        if let Some(preference) = typed::preference(words) {
            return Some(match preference {
                PreferenceRequest::Teach(text) => Self::Remember(text.to_owned()),
                PreferenceRequest::Open => Self::Open(Target::Preferences),
                PreferenceRequest::Settings => Self::Open(Target::Settings),
            });
        }
        // A request for a new task shows its form, which makes a schedule of
        // a title with a time. With a time that reads another way, its
        // computer reads it.
        if let Some(request) = Request::of(words) {
            let here = chat::parse(words).is_none() && chat::targeted_task(words).is_none();
            return (here || is_timed_request(&request.title)).then_some(Self::NewTask(request));
        }
        if watches_while_away(words) {
            return Some(Self::Answer(Known::Asleep));
        }
        // Other work with a time is scheduled at once.
        if is_timed_request(words) {
            return Some(Self::Schedule(words.to_owned()));
        }
        // The window has another answer for some of these, and its computer
        // reads the other ones with a time.
        if Known::of(words).is_some() || time_request(words).phrase.is_some() {
            return None;
        }
        let asked = updates_command(words)?;
        Some(Self::Answer(Known::Updates(asked.to_owned())))
    }
}

/// "Open my inbox", "Show the scheduled jobs"
fn shown(words: &str) -> Option<Command> {
    let words = words.to_lowercase();
    let words = words.trim_end_matches(['.', '?', '!']);
    let (verb, rest) = words.split_once(' ')?;
    if !matches!(verb, "open" | "show") {
        return None;
    }
    let of = |whose: &str| rest.strip_prefix(whose);
    let page = |page| Command::Open(Target::Page(page));
    Some(match of("my ").or_else(|| of("the ")).unwrap_or(rest) {
        "tasks" => page(Page::Tasks),
        "all tasks" => Command::Tasks(TaskList::All),
        "suggestions" | "suggested tasks" => Command::Tasks(TaskList::Suggested),
        "agents" | "sessions" => page(Page::Agents),
        "inbox" => page(Page::Inbox),
        "meetings" | "calendar" => page(Page::Meetings),
        "scheduled jobs" | "scheduled tasks" => page(Page::Scheduled),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(words: &str) -> Option<Command> {
        Command::of(words, |name| name == "progress")
    }

    #[test]
    fn a_command_opens_a_page_or_prepares_something() {
        let open = Command::Open;
        for (words, command) in [
            ("/", Command::Guide { wrong: false }),
            ("/help", Command::Guide { wrong: false }),
            ("/clear", Command::Clear),
            ("/activity", Command::Answer(Known::Work)),
            (
                "/updates VEGA",
                Command::Answer(Known::Updates("VEGA".into())),
            ),
            (
                "Show agent updates",
                Command::Answer(Known::Updates(String::new())),
            ),
            (
                "Get updates from Codex on VEGA",
                Command::Answer(Known::Updates("Get updates from Codex on VEGA".into())),
            ),
            ("/goal", open(Target::Goal(String::new()))),
            (
                "/goal Check the labels",
                Command::Answer(Known::Goal("Check the labels".into())),
            ),
            ("/scheduled", open(Target::Page(Page::Scheduled))),
            ("/meetings", open(Target::Page(Page::Meetings))),
            ("Open my inbox", open(Target::Page(Page::Inbox))),
            ("Show the calendar.", open(Target::Page(Page::Meetings))),
            ("Show my sessions", open(Target::Page(Page::Agents))),
            ("/Tasks", open(Target::Page(Page::Tasks))),
            (
                "/schedule-agent Run the tests",
                open(Target::Page(Page::ScheduleTask("Run the tests".into()))),
            ),
            ("/checks", open(Target::Checks(None))),
            ("/models", open(Target::Models)),
            (
                "/calendar",
                Command::Checks(Source::new(Service::Calendar, "")),
            ),
            (
                "/calendar Personal",
                Command::Checks(Source::new(Service::Calendar, "Personal")),
            ),
            (
                "Review Work email checks on Studio PC.",
                Command::Checks(Source {
                    computer: Some("Studio PC".into()),
                    ..Source::new(Service::Email, "Work")
                }),
            ),
            (
                "/remember Show blockers first",
                Command::Remember("Show blockers first".into()),
            ),
            (
                "Remember that I read mail at 9",
                Command::Remember("I read mail at 9".into()),
            ),
            ("/create", Command::Create(String::new())),
            ("/memory", open(Target::Preferences)),
            ("/suggested", Command::Tasks(TaskList::Suggested)),
            ("Show suggested tasks", Command::Tasks(TaskList::Suggested)),
            ("Show all tasks", Command::Tasks(TaskList::All)),
            ("Show scheduled tasks", open(Target::Page(Page::Scheduled))),
        ] {
            assert_eq!(of(words), Some(command), "{words}");
        }
    }

    #[test]
    fn an_unknown_command_shows_the_list_and_starts_nothing() {
        for words in ["/nothing", "/checks yearly", "/inbox now", "/usage"] {
            assert_eq!(of(words), Some(Command::Guide { wrong: true }), "{words}");
        }
    }

    #[test]
    fn a_skill_a_path_and_a_question_go_to_the_model() {
        for words in [
            "/progress VEGA",
            "/home/me/report.md is empty. Why?",
            "What is in my inbox?",
            "Open the inbox of the release team",
            "Review the release checks on Studio PC",
            "Check my email on Work PC every weekday",
            "Compare progress on Export",
            // The window answers it from what runs now.
            "Show agent status",
            "Show agent updates every weekday at 9 AM",
        ] {
            assert_eq!(of(words), None, "{words}");
        }
    }

    #[test]
    fn work_with_a_time_is_scheduled_and_to_dos_are_left_to_the_window() {
        for words in [
            "Review builds every weekday at 9 AM",
            "Tomorrow at 3 PM check the form on Remote PC",
            "Review builds every weekday at 9 AM on Remote PC",
            "Review builds on staging every weekday at 9 AM on this computer",
            "Every weekday at 9 AM, review staging",
            "Check staging in 1 minute",
            "Get updates from Codex every weekday at 9 AM",
        ] {
            assert_eq!(of(words), Some(Command::Schedule(words.into())), "{words}");
        }
        for words in ["Work through my to-dos", "Take care of my work tasks"] {
            assert_eq!(of(words), None, "{words}");
        }
    }

    #[test]
    fn a_request_to_watch_while_away_needs_no_model() {
        for words in [
            "Keep checking while my laptop is closed",
            "Can you monitor the deployment while I’m away?",
            "Please keep checking GitHub while my laptop sleeps.",
        ] {
            assert_eq!(of(words), Some(Command::Answer(Known::Asleep)), "{words}");
        }
        assert_eq!(of("What happens while my laptop is closed?"), None);
        let task = of("Create task to keep checking while my laptop is closed");
        assert!(matches!(task, Some(Command::NewTask(_))));
    }

    #[test]
    fn a_task_request_keeps_its_title_and_its_account() {
        let task = |account, title: &str| {
            Command::NewTask(Request {
                account,
                title: title.into(),
            })
        };
        for (words, command) in [
            (
                "Create a personal task to Call Kim",
                task(Some("Personal"), "Call Kim"),
            ),
            (
                "Please add a work to-do: “Send the invoice”",
                task(Some("Work"), "Send the invoice"),
            ),
            ("New task called Review builds", task(None, "Review builds")),
            (
                "New task: Check PDF export daily at 9 AM",
                task(None, "Check PDF export daily at 9 AM"),
            ),
            ("make me a new todo", task(None, "")),
            (
                "Add task - Check the preview",
                task(None, "Check the preview"),
            ),
        ] {
            assert_eq!(of(words), Some(command), "{words}");
        }
        for words in [
            "Make a task from this email",
            "Create a task out of the selected message",
            "Add a tasklist to the page",
            "What does this task do?",
        ] {
            assert!(!matches!(of(words), Some(Command::NewTask(_))), "{words}");
        }
    }

    #[test]
    fn no_skill_can_take_the_name_of_a_command() {
        for (name, ..) in ALL {
            assert!(togle_session::skills::built_in(name), "{name}");
        }
    }

    #[test]
    fn every_listed_command_works() {
        let names = Names {
            project: "Storefront",
            host: "Studio PC",
        };
        let rows = list(names, |_| true);
        for row in &rows {
            let words = format!("/{} {}", row.name, row.example);
            let command = of(&words).unwrap();
            let guide = matches!(command, Command::Guide { wrong: true });
            assert!(!guide, "{words}");
        }
        let updates = rows.iter().find(|row| row.name == "updates");
        assert_eq!(updates.unwrap().example, "Storefront");
        assert!(list(names, |name| name == "help").len() == 1);
    }
}
