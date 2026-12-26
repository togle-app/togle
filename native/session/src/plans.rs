//! Goals that two agents work on, one after the other. The first prepares a
//! change, the second reviews it, and a person decides whether the goal is
//! done. The computer that runs the agents keeps the plan and starts the
//! second one, so a plan goes on without a window.
use crate::{
    AgentProfile, Provider, TITLE_LENGTH,
    asks::{WorkIntent, is_timed_request, work_intent},
    geni_work::plain,
    is_false,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// The longest texts, in letters.
pub const TITLE: usize = 440;
pub const INSTRUCTION: usize = 800;
pub const REPORT: usize = 480;
/// How many plans a list has, unless more of them run.
pub const LISTED: usize = 60;

pub const NO_GOAL: &str = "Enter a goal and project folder.";
pub const NO_INSTRUCTIONS: &str =
    "Provide instructions for both agents or restore the suggested text.";
pub const NO_AGENTS: &str = "Choose two different available agent profiles.";
pub const READ_ONLY: &str = "Geni is set to read only. Review worker access in Settings.";
pub const KEEPS: &str = "Check the linked plan before changing this task.";
pub const PRIVATE: &str = "Leave credentials and control characters out of the goal.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Implement,
    Review,
}

impl Role {
    pub const BOTH: [Self; 2] = [Self::Implement, Self::Review];

    pub fn title(self) -> &'static str {
        match self {
            Self::Implement => "Implementation",
            Self::Review => "Review",
        }
    }

    /// What its agent is told, unless a person writes something else.
    pub fn suggested(self, goal: &str) -> String {
        let goal = goal.trim();
        match self {
            Self::Implement => {
                format!("Prepare a local change for “{goal}”. Leave it for independent review.")
            }
            Self::Review => format!(
                "Review the proposed changes for “{goal}”. Check the same revision and report any issues."
            ),
        }
    }

    /// The name of its task and of its session.
    pub fn task_title(self, goal: &str) -> String {
        let work = match self {
            Self::Implement => "Implement",
            Self::Review => "Review",
        };
        let goal = goal.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = format!("{work} · {goal}");
        if title.chars().count() <= TITLE_LENGTH {
            return title;
        }
        let short: String = title.chars().take(TITLE_LENGTH - 1).collect();
        format!("{}…", short.trim_end())
    }
}

/// The agent of a step and the instruction that a person approved for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    pub provider: Provider,
    /// The account that it runs with.
    pub profile: String,
    pub instruction: String,
}

/// A plan that a person approved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// Made where the person approved it. The same plan never starts twice.
    pub id: String,
    pub title: String,
    /// In full on this computer. Another device names it inside the folder
    /// that is shared with it, with "/" between the names.
    pub folder: String,
    pub implement: Worker,
    pub review: Worker,
}

impl Draft {
    /// Written the way it is kept, or what is wrong with it.
    pub fn checked(mut self) -> Result<Self, &'static str> {
        self.title = self.title.trim().to_owned();
        for worker in [&mut self.implement, &mut self.review] {
            worker.instruction = worker.instruction.trim().to_owned();
        }
        let workers = [&self.implement, &self.review];
        if self.title.is_empty() {
            return Err(NO_GOAL);
        }
        if workers.iter().any(|worker| worker.instruction.is_empty()) {
            return Err(NO_INSTRUCTIONS);
        }
        if workers.iter().any(|worker| worker.profile.is_empty())
            || (self.implement.provider, &self.implement.profile)
                == (self.review.provider, &self.review.profile)
        {
            return Err(NO_AGENTS);
        }
        if !plain(&self.title, TITLE)
            || workers
                .iter()
                .any(|worker| !plain(&worker.instruction, INSTRUCTION))
        {
            return Err(PRIVATE);
        }
        let named =
            (8..=64).contains(&self.id.len()) && self.id.bytes().all(|b| b.is_ascii_alphanumeric());
        if !named || self.folder.len() > 4_000 || self.folder.chars().any(char::is_control) {
            return Err(NO_GOAL);
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Implement,
    Review,
    /// Both agents are done, and a person looks at the result.
    Ready,
    Done,
    Stopped,
}

impl Phase {
    /// The step whose agent works now.
    pub fn role(self) -> Option<Role> {
        match self {
            Self::Implement => Some(Role::Implement),
            Self::Review => Some(Role::Review),
            Self::Ready | Self::Done | Self::Stopped => None,
        }
    }
}

/// Why a plan does not go on by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Held {
    /// The agent needs an answer or someone at its terminal.
    Waits,
    /// It is done, and a command that it started goes on.
    Commands,
    Failed,
    /// Someone stopped its turn.
    Interrupted,
    /// Its session ended before it was done.
    Ended,
    /// Geni may not start agents.
    ReadOnly,
    /// This agent did not start, or the device that started the plan has no
    /// access any more. A person has to resume the plan.
    NotStarted {
        role: Role,
        text: String,
    },
    /// The task or the session of the step is another one now.
    #[serde(other)]
    Changed,
}

/// One step with what its agent did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    #[serde(flatten)]
    pub worker: Worker,
    /// The name of its account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<u64>,
    /// What the agent said when it was done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

impl Step {
    /// "Claude Code"
    pub fn agent(&self) -> &'static str {
        self.worker.provider.label()
    }

    fn valid(&self) -> bool {
        plain(&self.worker.instruction, INSTRUCTION + 1)
            && plain(&self.worker.profile, 200)
            && self.account.as_deref().is_none_or(|name| plain(name, 120))
            && self
                .report
                .as_deref()
                .is_none_or(|text| plain(text, REPORT + 1))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub title: String,
    pub folder: String,
    /// The name of that folder.
    pub project: String,
    pub implement: Step,
    pub review: Step,
    pub phase: Phase,
    #[serde(default, skip_serializing_if = "is_false")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
    /// Unix time in seconds.
    pub started: i64,
    pub changed: i64,
}

impl Plan {
    pub fn step(&self, role: Role) -> &Step {
        match role {
            Role::Implement => &self.implement,
            Role::Review => &self.review,
        }
    }

    pub fn step_mut(&mut self, role: Role) -> &mut Step {
        match role {
            Role::Implement => &mut self.implement,
            Role::Review => &mut self.review,
        }
    }

    /// The agents still work on it, or would without a person's pause.
    pub fn running(&self) -> bool {
        self.phase.role().is_some()
    }

    /// The plan still says when this task is done. After someone changed a
    /// task of it, that person can put it right.
    pub fn keeps(&self, task: u64) -> bool {
        self.running() && self.held != Some(Held::Changed) && self.role_of(task).is_some()
    }

    /// The step that this task belongs to.
    pub fn role_of(&self, task: u64) -> Option<Role> {
        Role::BOTH
            .into_iter()
            .find(|&role| self.step(role).task == Some(task))
    }

    /// Another computer's words are data. Only short plain text gets in.
    pub fn valid(&self) -> bool {
        plain(&self.id, 64)
            && plain(&self.title, TITLE + 1)
            && plain(&self.project, 260)
            && self.folder.len() <= 4_000
            && !self.folder.chars().any(char::is_control)
            && self.implement.valid()
            && self.review.valid()
            && match &self.held {
                Some(Held::NotStarted { text, .. }) => plain(text, 241),
                _ => true,
            }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    List,
    /// Finished plans that the list has no more, before this one. Asked when
    /// the list says that there are some.
    Earlier {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<Mark>,
    },
    Start {
        plan: Box<Draft>,
    },
    /// The agent goes on with its step, and no further one starts.
    Pause {
        id: String,
    },
    Resume {
        id: String,
    },
    /// Ends the turn of the agent and the plan. A new plan needs a new yes.
    Stop {
        id: String,
    },
    /// A person looked at the result.
    Finish {
        id: String,
    },
}

impl Command {
    /// It changes something, so it must count once.
    pub fn writes(&self) -> bool {
        !matches!(self, Self::List | Self::Earlier { .. })
    }
}

/// The place of a plan among the earlier ones.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub started: i64,
    pub id: String,
}

/// The plans of one computer, with the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plans {
    pub plans: Vec<Plan>,
    /// Geni may not start agents there.
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
    /// There are finished plans before these.
    #[serde(default, skip_serializing_if = "is_false")]
    pub earlier: bool,
}

impl Plans {
    /// One of the plans still says when this task is done.
    pub fn keep(&self, task: u64) -> bool {
        self.plans.iter().any(|plan| plan.keeps(task))
    }

    pub fn valid(&self) -> bool {
        self.plans.iter().all(Plan::valid)
    }
}

/// Which of these agents prepares a change for the goal and which one reviews
/// it. The ones that the goal names come first, otherwise Claude Code writes
/// and Codex reviews. It is never the same one twice.
pub fn suggested_agents(profiles: &[AgentProfile], goal: &str) -> [Option<usize>; 2] {
    static NAMES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?:claude(?: code)?|codex|hermes)\b").expect("names are constant")
    });
    static REVIEWER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\b(?:review(?:ed)? (?:it )?(?:with|by) (?:claude|codex|hermes)",
            r"|(?:claude(?: code)?|codex|hermes) (?:to )?review)\b"
        ))
        .expect("the order is constant")
    });
    let goal = goal.to_lowercase();
    let mut named: Vec<usize> = Vec::new();
    for name in NAMES.find_iter(&goal) {
        let first = profiles
            .iter()
            .position(|p| p.provider.label().to_lowercase().starts_with(name.as_str()));
        if let Some(first) = first.filter(|first| !named.contains(first)) {
            named.push(first);
        }
    }
    let mut named = named.into_iter();
    let only_reviews = named.len() == 1 && REVIEWER.is_match(&goal);
    let first = if only_reviews { None } else { named.next() };
    let second = named.next();
    let other = |provider: Provider, taken: Option<usize>| {
        let free = |index: &usize| Some(*index) != taken;
        let usual = |index: &usize| profiles[*index].provider == provider;
        (0..profiles.len())
            .find(|index| free(index) && usual(index))
            .or_else(|| (0..profiles.len()).find(free))
    };
    let writer = first.or_else(|| other(Provider::Claude, second));
    let reviewer = second.or_else(|| other(Provider::Codex, writer));
    [writer, reviewer]
}

/// What the words that someone types on Today ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// A goal that two agents work on, without "/goal".
    Plan(String),
    /// A task that the person reviews first.
    Task {
        title: String,
        /// "Work" or "Personal", when the words name one.
        account: Option<&'static str>,
    },
    /// Work at a time. Geni reviews the schedule.
    Schedule,
    /// Geni starts the work in the to-dos.
    Work,
    /// Everything else goes to Geni.
    Ask,
}

/// Only an explicit request becomes a plan, a task or a schedule. A question
/// never does. Words that Geni knows as a command come before a goal, so
/// "build the site every weekday" is a schedule.
pub fn wanted(words: &str) -> Wanted {
    static TASK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:please\s+)?(?:(?:add|create|make)\s+(?:me\s+)?(?:a\s+)?(?:new\s+)?|new\s+)",
            r"(?:(work|personal)\s+)?(?:task|to-?do)\b(.*)$"
        ))
        .expect("the request for a task is constant")
    });
    static ABOUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(?:from|for|about|out of)\s+(?:this|that|the selected)\b")
            .expect("the words about an item are constant")
    });
    static NAMED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\s*(?:[:–—-]\s*|(?:to|named|called)\s+)?").expect("the lead is constant")
    });
    static DELEGATES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^/goal(?:\s|$)",
            r"|^(?:plan|start|new|create|set|give)(?: me| geni)? (?:a |an |the )?(?:new )?goal\b",
            r"|\b(?:delegate|coordinate)\b",
            r"|\b(?:claude(?: code)?|codex|hermes)\b.*\b(?:fix|implement|review|build|check|test|audit)\b",
            r"|\b(?:fix|implement|build)\b.*\b(?:review|verify|codex|claude)\b"
        ))
        .expect("the delegation is constant")
    });
    static QUESTION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:what|when|why|where|who|did|has|is|are|how)\b")
            .expect("the question words are constant")
    });
    static WORK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:please\s+)?(?:fix|implement|build|refactor|debug|improve|optimi[sz]e)\b")
            .expect("the verbs are constant")
    });
    static KNOWN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)^(?:remember (?:that )?.+|check (?:my )?to-?dos (?:hourly|daily)",
            r"|review (?:work|personal) (?:email|slack|jira|calendar) checks on .+)$"
        ))
        .expect("the commands are constant")
    });
    static SCHEDULE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:/schedule-agent|schedule (?:a |an )?(?:task|job|agent))\b")
            .expect("the request for a schedule is constant")
    });
    let words = words.trim();
    if KNOWN.is_match(words) {
        return Wanted::Ask;
    }
    match work_intent(words) {
        Some(WorkIntent::Stop) => return Wanted::Ask,
        Some(_) => return Wanted::Work,
        None => {}
    }
    if let Some(found) = TASK.captures(words) {
        let account = found.get(1).map(|account| {
            if account.as_str().eq_ignore_ascii_case("work") {
                "Work"
            } else {
                "Personal"
            }
        });
        let rest = found.get(2).map_or("", |rest| rest.as_str());
        if !ABOUT.is_match(rest) {
            let title = NAMED.replace(rest, "");
            let title = title
                .trim()
                .trim_matches(|c| c == '"' || c == '“' || c == '”');
            return Wanted::Task {
                title: title.trim().to_owned(),
                account,
            };
        }
    }
    if SCHEDULE.is_match(words) || !words.starts_with('/') && is_timed_request(words) {
        return Wanted::Schedule;
    }
    let lower = words.to_lowercase();
    if lower == "/goal" || lower.starts_with("/goal ") {
        return Wanted::Plan(words[5..].trim().to_owned());
    }
    if lower.starts_with('/') {
        return Wanted::Ask;
    }
    if WORK.is_match(&lower) || DELEGATES.is_match(&lower) && !QUESTION.is_match(&lower) {
        return Wanted::Plan(words.to_owned());
    }
    Wanted::Ask
}

/// What a paired computer says to a command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Answer {
    Plans(Plans),
    /// Why nothing changed, in words for a person.
    Refused {
        text: String,
    },
    /// This device may not do it there.
    Denied,
}

impl Answer {
    pub fn valid(&self) -> bool {
        match self {
            Self::Plans(plans) => plans.valid(),
            Self::Refused { text } => plain(text, 241),
            Self::Denied => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn worker(provider: Provider, profile: &str, instruction: &str) -> Worker {
        Worker {
            provider,
            profile: profile.into(),
            instruction: instruction.into(),
        }
    }

    fn draft() -> Draft {
        Draft {
            id: "0a1b2c3d4e5f".into(),
            title: " Fix the checkout form ".into(),
            folder: "storefront".into(),
            implement: worker(Provider::Claude, "work", " Prepare a change.\n"),
            review: worker(Provider::Codex, "work", "Review it."),
        }
    }

    #[test]
    fn a_plan_needs_a_goal_two_agents_and_both_instructions() {
        let clean = draft().checked().unwrap();
        assert_eq!(clean.title, "Fix the checkout form");
        assert_eq!(clean.implement.instruction, "Prepare a change.");
        let wrong = |change: fn(&mut Draft)| {
            let mut draft = draft();
            change(&mut draft);
            draft.checked().unwrap_err()
        };
        assert_eq!(wrong(|d| d.title = " ".into()), NO_GOAL);
        assert_eq!(
            wrong(|d| d.review.instruction = "\n".into()),
            NO_INSTRUCTIONS
        );
        assert_eq!(wrong(|d| d.review.profile = String::new()), NO_AGENTS);
        assert_eq!(wrong(|d| d.review = d.implement.clone()), NO_AGENTS);
        assert_eq!(wrong(|d| d.title = "x".repeat(TITLE + 1)), PRIVATE);
        assert_eq!(wrong(|d| d.title = "Use password=example".into()), PRIVATE);
        assert_eq!(wrong(|d| d.id = "../plan.json".into()), NO_GOAL);
        // Two accounts of the same agent are two different agents.
        let mut accounts = draft();
        accounts.review = worker(Provider::Claude, "personal", "Review it.");
        assert!(accounts.checked().is_ok());
    }

    #[test]
    fn suggested_words_name_the_goal() {
        assert_eq!(
            Role::Implement.suggested(" Check the form "),
            "Prepare a local change for “Check the form”. Leave it for independent review."
        );
        assert_eq!(
            Role::Review.suggested("Check the form"),
            "Review the proposed changes for “Check the form”. Check the same revision and report any issues."
        );
        assert_eq!(
            Role::Implement.task_title("Check\nthe  form"),
            "Implement · Check the form"
        );
        let long = Role::Review.task_title(&"form ".repeat(80));
        assert!(long.chars().count() <= TITLE_LENGTH && long.ends_with('…'));
    }

    #[test]
    fn a_goal_can_name_its_agents() {
        let profile = |provider: Provider, id: &str| AgentProfile {
            provider,
            id: id.into(),
            name: id.into(),
        };
        let all = [
            profile(Provider::Codex, "work"),
            profile(Provider::Claude, "work"),
            profile(Provider::Hermes, "home"),
        ];
        let chosen = |goal| suggested_agents(&all, goal).map(Option::unwrap);
        assert_eq!(chosen("Fix the form"), [1, 0]);
        assert_eq!(chosen("Let Codex fix the form"), [0, 1]);
        assert_eq!(
            chosen("Codex fixes it, then Claude Code reviews it"),
            [0, 1]
        );
        assert_eq!(chosen("Fix the form, reviewed by Codex"), [1, 0]);
        assert_eq!(chosen("Fix the form and ask Hermes to review"), [1, 2]);
        assert_eq!(chosen("Fix the form, reviewed by Claude"), [0, 1]);
        assert_eq!(suggested_agents(&all[..1], "Fix the form"), [Some(0), None]);
        assert_eq!(suggested_agents(&[], "Fix the form"), [None, None]);
        let two = [
            profile(Provider::Claude, "work"),
            profile(Provider::Claude, "home"),
        ];
        assert_eq!(suggested_agents(&two, "Fix the form"), [Some(0), Some(1)]);
    }

    #[test]
    fn only_an_explicit_request_becomes_a_plan_or_a_task() {
        let plan = |words: &str| Wanted::Plan(words.into());
        assert_eq!(
            wanted("Fix the checkout layout"),
            plan("Fix the checkout layout")
        );
        assert_eq!(
            wanted("please refactor the parser"),
            plan("please refactor the parser")
        );
        assert_eq!(wanted("/goal Check the export"), plan("Check the export"));
        assert_eq!(wanted("/goal"), plan(""));
        assert_eq!(
            wanted("Let Codex review the change"),
            plan("Let Codex review the change")
        );
        for question in [
            "What did Codex fix yesterday?",
            "How do I fix the build?",
            "Show today’s agenda",
            "/inbox",
            "Draft a reply to Maya",
        ] {
            assert_eq!(wanted(question), Wanted::Ask, "{question}");
        }
        let task = |title: &str, account| Wanted::Task {
            title: title.into(),
            account,
        };
        assert_eq!(
            wanted("add a task: call the vendor"),
            task("call the vendor", None)
        );
        assert_eq!(wanted("New task “Ship it”"), task("Ship it", None));
        assert_eq!(
            wanted("create a work to-do to renew the key"),
            task("renew the key", Some("Work"))
        );
        assert_eq!(
            wanted("Add a Personal task: call Kim"),
            task("call Kim", Some("Personal"))
        );
        assert_eq!(wanted("make a task from this email"), Wanted::Ask);
    }

    #[test]
    fn a_command_that_geni_knows_never_becomes_a_plan() {
        for words in [
            "Build the storefront every weekday at 9 AM",
            "Every Monday at noon, fix the broken links",
            "Schedule a task to review the export with Codex",
            "/schedule-agent Run the tests tonight",
        ] {
            assert_eq!(wanted(words), Wanted::Schedule, "{words}");
        }
        for words in ["Work through my to-dos", "Start this task"] {
            assert_eq!(wanted(words), Wanted::Work, "{words}");
        }
        for words in [
            "Remember that Claude must review every change",
            "Check my to-dos hourly",
            "Stop after this task",
            "Review Work email checks on Studio PC",
        ] {
            assert_eq!(wanted(words), Wanted::Ask, "{words}");
        }
    }

    #[test]
    fn a_newer_computer_can_hold_a_plan_for_a_new_reason() {
        let plan = json!({
            "id": "0a1b2c3d4e5f", "title": "Fix the form", "folder": "", "project": "storefront",
            "implement": {"provider": "claude", "profile": "work", "instruction": "Fix it.", "task": 4},
            "review": {"provider": "codex", "profile": "work", "instruction": "Review it."},
            "phase": "implement", "held": {"why": "too_warm", "more": 2}, "started": 10, "changed": 12,
        });
        let plan: Plan = serde_json::from_value(plan).unwrap();
        assert_eq!(plan.held, Some(Held::Changed));
        assert!(plan.valid() && plan.running() && !plan.paused);
        assert_eq!(plan.role_of(4), Some(Role::Implement));
        assert_eq!(plan.role_of(5), None);
        let same: Plan = serde_json::from_value(serde_json::to_value(&plan).unwrap()).unwrap();
        assert_eq!(same, plan);
        let command: Command =
            serde_json::from_value(json!({"op": "stop", "id": "0a1b2c3d4e5f"})).unwrap();
        assert!(command.writes() && !Command::List.writes());
    }
}
